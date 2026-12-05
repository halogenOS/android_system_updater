// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

mod fault;

pub use fault::{OperationFault, PlanFault};

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use byte_io::to_len;
use prost::Message;
use release::{BuildTime, Image, PartitionName, ReleaseParts, UncompressedPayload, payload_images};
use sha256::Sha256Digest;
use update_metadata::{
    DeltaArchiveManifest, InstallOperation, PartitionUpdate, PayloadHeader, install_operation,
};

use crate::download_retries::compute_download_retries;
use crate::offered::OfferedRelease;
use crate::piece::ImageInput;
use crate::{PayloadFacts, Piece};

/// Where the bytes of the payload come from, read from the signed metadata of the release. Each
/// operation writes the bytes of its image as they are, so an operation is a slice of its image.
#[derive(Debug)]
pub(crate) struct PayloadPlan {
    facts: PlannedFacts,
    metadata_len: u64,
    images: Vec<PlannedImage>,
    signatures: Vec<u8>,
    signatures_start: u64,
    last_users: BTreeMap<Piece, usize>,
}

/// The facts of a payload read from its plan, before the session knows which of its bytes it
/// downloads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlannedFacts {
    pub(crate) size: u64,
    pub(crate) sha256: Sha256Digest,
    pub(crate) metadata_size: u64,
    pub(crate) download_retries: i32,
}

impl PlannedFacts {
    pub(crate) fn with_download_size(self, download_size: u64) -> PayloadFacts {
        PayloadFacts {
            size: self.size,
            sha256: self.sha256,
            metadata_size: self.metadata_size,
            download_retries: self.download_retries,
            download_size,
        }
    }
}

#[derive(Debug)]
pub(crate) struct PlannedImage {
    pub(crate) partition: PartitionName,
    pub(crate) start: u64,
    pub(crate) operations: Vec<PlannedOperation>,
    pub(crate) input: ImageInput,
}

impl PlannedImage {
    pub(crate) fn end(&self) -> u64 {
        self.start + self.operations.last().map_or(0, PlannedOperation::end)
    }

    pub(crate) fn operation_at(&self, offset: u64) -> usize {
        self.operations
            .partition_point(|operation| operation.end() <= offset)
    }

    pub(crate) fn start_of(&self, operation: &PlannedOperation) -> u64 {
        self.start + operation.offset
    }
}

#[derive(Debug)]
pub(crate) struct PlannedOperation {
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) sha256: Sha256Digest,
}

impl PlannedOperation {
    pub(crate) fn end(&self) -> u64 {
        self.offset + self.len
    }

    pub(crate) fn matches(&self, bytes: &[u8]) -> bool {
        Sha256Digest::of(bytes) == self.sha256
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Segment {
    Metadata,
    Image(usize),
    Signatures,
}

impl PayloadPlan {
    /// The plan of the payload of `offered`, whose metadata file is `metadata_file`. A built
    /// image takes an unfree file as installed when `holds` says that a source has the installed
    /// file.
    ///
    /// # Errors
    ///
    /// Fails at the first fault of [`PlanFault`] in the order of its variants.
    pub(crate) fn new(
        offered: &OfferedRelease,
        metadata_file: &[u8],
        holds: &dyn Fn(&Piece) -> bool,
    ) -> Result<Self, PlanFault> {
        let parts = offered.release().parts();
        let payload = offered.payload();
        let manifest = read_signed_manifest(parts, payload, metadata_file)?;
        let metadata_len = to_len(metadata_file.len());
        let (images, data_len) = plan_images(parts, &manifest, metadata_len, holds)?;
        let signatures = payload.signatures.as_bytes().to_vec();
        let size = check_layout(&manifest, payload, metadata_len, data_len, &signatures)?;
        let download_retries =
            compute_download_retries(images.iter().filter_map(|image| image.input.waited_bytes()))
                .ok_or(PlanFault::RetriesBeyondInt)?;
        Ok(Self {
            facts: PlannedFacts {
                size,
                sha256: payload.sha256,
                metadata_size: payload.metadata_size,
                download_retries,
            },
            metadata_len,
            signatures,
            signatures_start: metadata_len + data_len,
            last_users: find_last_users_of_pieces(&images),
            images,
        })
    }

    pub(crate) fn facts(&self) -> PlannedFacts {
        self.facts
    }

    pub(crate) fn metadata_len(&self) -> u64 {
        self.metadata_len
    }

    pub(crate) fn signatures(&self) -> &[u8] {
        &self.signatures
    }

    pub(crate) fn signatures_start(&self) -> u64 {
        self.signatures_start
    }

    pub(crate) fn images(&self) -> &[PlannedImage] {
        &self.images
    }

    pub(crate) fn segment_at(&self, offset: u64) -> Segment {
        if offset < self.metadata_len {
            Segment::Metadata
        } else if offset >= self.signatures_start {
            Segment::Signatures
        } else {
            Segment::Image(self.images.partition_point(|image| image.end() <= offset))
        }
    }

    /// Every piece of the plan, each once.
    pub(crate) fn list_pieces(&self) -> BTreeSet<Piece> {
        self.last_users.keys().copied().collect()
    }

    pub(crate) fn list_pieces_last_used_in(
        &self,
        images: Range<usize>,
    ) -> impl Iterator<Item = Piece> {
        self.last_users
            .iter()
            .filter(move |(_, last)| images.contains(*last))
            .map(|(piece, _)| *piece)
    }
}

fn find_last_users_of_pieces(images: &[PlannedImage]) -> BTreeMap<Piece, usize> {
    images
        .iter()
        .enumerate()
        .flat_map(|(index, image)| {
            image
                .input
                .pieces()
                .iter()
                .map(move |piece| (*piece, index))
        })
        .collect()
}

fn read_signed_manifest(
    parts: &ReleaseParts,
    payload: &UncompressedPayload,
    metadata_file: &[u8],
) -> Result<DeltaArchiveManifest, PlanFault> {
    if Piece::from(payload.metadata_file)
        != (Piece {
            sha256: Sha256Digest::of(metadata_file),
            size: to_len(metadata_file.len()),
        })
    {
        return Err(PlanFault::MetadataFileDiffers);
    }
    let manifest = read_manifest(metadata_file, payload.metadata_size)?;
    let listed_time = parts.package.facts.build.timestamp.seconds();
    if manifest.max_timestamp != Some(listed_time) {
        return Err(PlanFault::TimestampDiffers {
            signed: manifest.max_timestamp,
            listed: listed_time,
        });
    }
    Ok(manifest)
}

fn plan_images(
    parts: &ReleaseParts,
    manifest: &DeltaArchiveManifest,
    metadata_len: u64,
    holds: &dyn Fn(&Piece) -> bool,
) -> Result<(Vec<PlannedImage>, u64), PlanFault> {
    let listed: BTreeMap<_, _> = payload_images(&parts.images, &parts.package.partitions).collect();
    let mut images = Vec::with_capacity(manifest.partitions.len());
    let mut planned = BTreeSet::new();
    let mut data_len = 0;
    for update in &manifest.partitions {
        let not_listed = || PlanFault::PartitionNotListed {
            partition: update.partition_name.clone(),
        };
        let partition: PartitionName = update.partition_name.parse().map_err(|_| not_listed())?;
        let image = listed.get(&partition).ok_or_else(not_listed)?;
        if !planned.insert(partition.clone()) {
            return Err(PlanFault::PartitionUpdatedTwice { partition });
        }
        if let Some(build) = parts.package.facts.partition_builds.get(&partition) {
            check_version(&partition, update, build.timestamp)?;
        }
        let operations =
            plan_operations(&partition, update, image, data_len, block_size(manifest))?;
        let input = ImageInput::of(&partition, image, holds).ok_or_else(|| {
            PlanFault::ImageWithoutFile {
                partition: partition.clone(),
            }
        })?;
        let start = metadata_len + data_len;
        data_len += image.size();
        images.push(PlannedImage {
            partition,
            start,
            operations,
            input,
        });
    }
    if let Some(partition) = listed
        .keys()
        .find(|partition| !planned.contains(*partition))
    {
        return Err(PlanFault::PartitionNotSigned {
            partition: (*partition).clone(),
        });
    }
    Ok((images, data_len))
}

fn check_layout(
    manifest: &DeltaArchiveManifest,
    payload: &UncompressedPayload,
    metadata_len: u64,
    data_len: u64,
    signatures: &[u8],
) -> Result<u64, PlanFault> {
    let signatures_len = to_len(signatures.len());
    if manifest.signatures_offset != Some(data_len)
        || manifest.signatures_size != Some(signatures_len)
    {
        return Err(PlanFault::SignaturesPlace {
            offset: manifest.signatures_offset,
            size: manifest.signatures_size,
            data_len,
            signatures_len,
        });
    }
    let size = metadata_len + data_len + signatures_len;
    if size != payload.size {
        return Err(PlanFault::SizeDiffers {
            planned: size,
            listed: payload.size,
        });
    }
    Ok(size)
}

fn block_size(manifest: &DeltaArchiveManifest) -> u64 {
    u64::from(manifest.block_size())
}

fn read_manifest(
    metadata_file: &[u8],
    metadata_size: u64,
) -> Result<DeltaArchiveManifest, PlanFault> {
    let header: [u8; PayloadHeader::LEN] = metadata_file
        .get(..PayloadHeader::LEN)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(PlanFault::MetadataLayout)?;
    let header = PayloadHeader::parse(&header).map_err(PlanFault::Header)?;
    let manifest_end = to_len(PayloadHeader::LEN)
        .checked_add(header.manifest_len)
        .ok_or(PlanFault::MetadataLayout)?;
    let file_len = manifest_end.checked_add(u64::from(header.metadata_signature_len));
    if manifest_end != metadata_size || file_len != Some(to_len(metadata_file.len())) {
        return Err(PlanFault::MetadataLayout);
    }
    let manifest = metadata_file
        .get(PayloadHeader::LEN..)
        .and_then(|rest| rest.get(..usize::try_from(header.manifest_len).ok()?))
        .ok_or(PlanFault::MetadataLayout)?;
    DeltaArchiveManifest::decode(manifest).map_err(PlanFault::Manifest)
}

/// Checks that the signed version of `partition`, which `update_engine` compares with the running
/// image, is the build time listed for it by the release.
fn check_version(
    partition: &PartitionName,
    update: &PartitionUpdate,
    listed: BuildTime,
) -> Result<(), PlanFault> {
    let signed = update.version.as_deref();
    if signed.and_then(|version| version.parse::<i64>().ok()) == Some(listed.seconds()) {
        return Ok(());
    }
    Err(PlanFault::PartitionTimeDiffers {
        partition: partition.clone(),
        signed: signed.map(str::to_owned),
        listed,
    })
}

fn plan_operations(
    partition: &PartitionName,
    update: &PartitionUpdate,
    image: &Image,
    data_start: u64,
    block_size: u64,
) -> Result<Vec<PlannedOperation>, PlanFault> {
    let info = update.new_partition_info.as_ref();
    let image_sha256 = image.sha256();
    if info.and_then(|info| info.size) != Some(image.size())
        || info.and_then(|info| info.hash.as_deref()) != Some(image_sha256.as_bytes())
    {
        return Err(PlanFault::PartitionInfoDiffers {
            partition: partition.clone(),
        });
    }
    let mut operations = Vec::with_capacity(update.operations.len());
    let mut offset = 0;
    for (index, operation) in update.operations.iter().enumerate() {
        let fault = |fault| PlanFault::Operation {
            partition: partition.clone(),
            index,
            fault,
        };
        let planned = plan_operation(operation, offset, data_start, block_size).map_err(fault)?;
        offset = planned.end();
        operations.push(planned);
    }
    if offset != image.size() {
        return Err(PlanFault::ImageNotCovered {
            partition: partition.clone(),
            covered: offset,
        });
    }
    Ok(operations)
}

fn plan_operation(
    operation: &InstallOperation,
    offset: u64,
    data_start: u64,
    block_size: u64,
) -> Result<PlannedOperation, OperationFault> {
    if operation.r#type() != install_operation::Type::Replace {
        return Err(OperationFault::NotReplace);
    }
    let [extent] = operation.dst_extents.as_slice() else {
        return Err(OperationFault::Extents);
    };
    let len = operation.data_length.ok_or(OperationFault::Length)?;
    let extent_start = extent
        .start_block
        .and_then(|block| block.checked_mul(block_size));
    let extent_len = extent
        .num_blocks
        .and_then(|blocks| blocks.checked_mul(block_size));
    if extent_start != Some(offset) || extent_len != Some(len) {
        return Err(OperationFault::Extents);
    }
    if operation.data_offset != Some(data_start + offset) {
        return Err(OperationFault::DataOffset);
    }
    let sha256 = operation
        .data_sha256_hash
        .as_deref()
        .and_then(|hash| hash.try_into().ok())
        .map(|hash: [u8; 32]| Sha256Digest::from(hash))
        .ok_or(OperationFault::Hash)?;
    Ok(PlannedOperation {
        offset,
        len,
        sha256,
    })
}

#[cfg(test)]
#[path = "plan/tests.rs"]
mod tests;
