// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The index of one partition of the running slot: which pieces of its image it holds, checked
//! by reading and hashing their bytes.

use std::fs::File;
use std::io;
use std::rc::Rc;

use byte_io::{ByteSource, Scratch};
use fs_read::{ImageFile, ImageFiles};
use release::{BuiltImage, Content, Image, ImageDelivery, ImagePath, PartitionName};
use sha256::{RunningDigest, Sha256Digest};
use update_core::{Piece, join_causes};

use crate::place::{Place, READ_LEN, open_partition, visit_piece_bytes};
use crate::{PartitionOpener, SlotReadError};

/// A partition of the running slot with the pieces found in it.
pub(crate) struct IndexedPartition {
    pub(crate) partition: PartitionName,
    pub(crate) file: File,
    pub(crate) held: Vec<(Piece, Place)>,
}

/// The pieces of `image` that the running partition `partition`, opened with `opener`, holds;
/// none when the partition cannot be opened or read. It logs what it found, and why it found
/// nothing. It blocks.
pub(crate) fn index_partition(
    opener: &dyn PartitionOpener,
    partition: PartitionName,
    image: &Image,
) -> Option<IndexedPartition> {
    let file = match opener.open(&partition) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            log::info!(
                "the running slot has no {partition} partition that updaterd may read, so its \
                 pieces come from other sources: {}",
                join_causes(&error)
            );
            return None;
        }
        Err(error) => {
            log::warn!(
                "the {partition} partition of the running slot cannot be opened, so its pieces \
                 come from other sources: {}",
                join_causes(&error)
            );
            return None;
        }
    };
    let found = file
        .try_clone()
        .map_err(SlotReadError::Duplicate)
        .and_then(open_partition)
        .and_then(|source| find_held_pieces(source, &partition, image));
    match found {
        Ok(held) => {
            log::info!(
                "the running slot holds {} pieces of {partition} with {} bytes",
                held.len(),
                held.iter().map(|(piece, _)| piece.size).sum::<u64>()
            );
            Some(IndexedPartition {
                partition,
                file,
                held,
            })
        }
        Err(error) => {
            log::warn!(
                "the {partition} partition of the running slot cannot be read, so its pieces \
                 come from other sources: {}",
                join_causes(&error)
            );
            None
        }
    }
}

/// The pieces of `image` that `source`, the running partition `partition`, holds.
pub(crate) fn find_held_pieces(
    source: Rc<dyn ByteSource>,
    partition: &PartitionName,
    image: &Image,
) -> Result<Vec<(Piece, Place)>, SlotReadError> {
    match image.delivery() {
        ImageDelivery::Streamed | ImageDelivery::Waited => {
            Ok(find_whole_image(source, partition, image)?
                .into_iter()
                .collect())
        }
        ImageDelivery::Built(built) => find_installed_files(source, partition, built),
    }
}

/// The image as a piece placed at the start of the partition, when the partition starts with
/// its bytes.
fn find_whole_image(
    source: Rc<dyn ByteSource>,
    partition: &PartitionName,
    image: &Image,
) -> Result<Option<(Piece, Place)>, SlotReadError> {
    let piece = Piece {
        sha256: image.sha256(),
        size: image.size(),
    };
    if source.len() < piece.size {
        log::info!(
            "the running {partition} partition has {} bytes, fewer than the {} bytes of the image",
            source.len(),
            piece.size
        );
        return Ok(None);
    }
    let place = Place::Whole {
        partition: partition.clone(),
    };
    let mut digest = RunningDigest::default();
    visit_piece_bytes(source, &place, piece, 0, |bytes| {
        digest.update(bytes);
        Ok::<(), SlotReadError>(())
    })?;
    if digest.finish() != piece.sha256 {
        log::info!("the running {partition} partition differs from the image of the release");
        return Ok(None);
    }
    Ok(Some((piece, place)))
}

/// A regular file of the partition at the path of an unfree file, of the size of the installed
/// file.
struct Candidate<'a> {
    content: &'a Content,
    file: ImageFile,
}

/// The unfree files of `built` that the filesystem of the partition holds as the image installs
/// them, each placed at its inode. Files of another size are not read; the others are read in
/// the order of their data on the partition.
fn find_installed_files(
    source: Rc<dyn ByteSource>,
    partition: &PartitionName,
    built: &BuiltImage,
) -> Result<Vec<(Piece, Place)>, SlotReadError> {
    let files = ImageFiles::open(source).map_err(SlotReadError::Filesystem)?;
    let mut candidates = Vec::new();
    let mut missing = Vec::new();
    for (path, content) in &built.unfree_files {
        match files
            .file(path.as_str())
            .map_err(SlotReadError::Filesystem)?
        {
            Some(file) if file.body.len() == content.size() => {
                candidates.push((
                    file.data_start().map_err(SlotReadError::Filesystem)?,
                    Candidate { content, file },
                ));
            }
            Some(_) | None => missing.push(path),
        }
    }
    candidates.sort_by_key(|(start, _)| *start);
    let mut scratch = Scratch::new(READ_LEN);
    let mut held = Vec::new();
    for (_, Candidate { content, file }) in candidates {
        let installed = Piece::installed(content);
        if Sha256Digest::of_body(&*file.body, &mut scratch)? == installed.sha256 {
            held.push((
                installed,
                Place::File {
                    partition: partition.clone(),
                    inode: file.inode(),
                },
            ));
        }
    }
    log_files_not_held(partition, built, &missing, held.len());
    Ok(held)
}

fn log_files_not_held(
    partition: &PartitionName,
    built: &BuiltImage,
    missing: &[&ImagePath],
    held: usize,
) {
    let differing = built.unfree_files.len() - missing.len() - held;
    if let Some(first) = missing.first() {
        log::info!(
            "the running {partition} partition lacks {} unfree files of the release at their \
             size, first {first}",
            missing.len()
        );
    }
    if differing > 0 {
        log::info!(
            "{differing} unfree files of the running {partition} partition differ from the \
             release"
        );
    }
}
