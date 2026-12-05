// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! A release of four small payload images, one of each kind of image, with its payload as the
//! signing run writes it. One unfree file of the built image is edited, so the files fetched for
//! it differ from the file that the image installs.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;

use byte_io::{MemorySource, to_len};
use fs_read::testing::bytes::incompressible;
use image_build::{FileToFill, mask_unfree_data};
use ota_package::{PayloadImage, PayloadImageSource, write_payload_on_threads};
use release::{
    Base64Bytes, BuiltImage, ChunkOperation, ChunkOperationKind, Content, Delta, DeltaPiece,
    DeltaPieces, Edit, FormatVersion, GitRepository, Image, ImagePath, PartitionName, Release,
    ReleaseParts, RepositoryPath, Signature, Source, SourceBlob, SourceIndex, StockPackage,
    UncompressedPayload, WrittenImage,
};
use sha256::Sha256Digest;
use sparse_image::{raw_image, write_sparse_image};

use crate::fake_build::{BUILT_AT, DEVICE, PATCH_LEVEL, build_package, build_package_facts};
use crate::{CertificateDer, OfferedRelease, RunningBuild};

const EXT4_IMAGE: &[u8] = include_bytes!(
    "../../../../../../build/dist-package/crates/image-build/tests/fixtures/ext4.simg"
);
/// The length of the operations that ota-package writes.
pub(crate) const OPERATION_LEN: usize = 2 * 1024 * 1024;
const BLOCK_LEN: usize = 4096;
const CERTIFICATE_DER: [u8; 3] = [1, 2, 3];

pub(crate) struct TestRelease {
    pub(crate) release: Release,
    pub(crate) payload: Vec<u8>,
    pub(crate) metadata_file: Vec<u8>,
    /// The files fetched for the payload, by their SHA-256.
    pub(crate) files: BTreeMap<Sha256Digest, Vec<u8>>,
    /// The unfree files of `system` as the image installs them, by their SHA-256.
    pub(crate) installed: BTreeMap<Sha256Digest, Vec<u8>>,
}

impl TestRelease {
    pub(crate) fn build_json(&self) -> String {
        self.release.to_json().unwrap()
    }

    pub(crate) fn build_changed_release(&self, edit: impl FnOnce(&mut ReleaseParts)) -> Release {
        let mut parts = self.release.parts().clone();
        edit(&mut parts);
        Release::new(parts).unwrap()
    }
}

pub(crate) fn build_running_build() -> RunningBuild {
    RunningBuild {
        device: DEVICE.parse().unwrap(),
        built_at: (BUILT_AT - 1).try_into().unwrap(),
        security_patch: PATCH_LEVEL.parse().unwrap(),
        partitions: Box::new(BTreeMap::new()),
        certificates: vec![CertificateDer(CERTIFICATE_DER.to_vec())],
    }
}

fn build_written_image(bytes: &[u8]) -> WrittenImage {
    WrittenImage {
        sha256: Sha256Digest::of(bytes),
        size: to_len(bytes.len()),
    }
}

fn parse_partition_name(name: &str) -> PartitionName {
    name.parse().unwrap()
}

/// An unfree file of the system image: its path, its content, the bytes installed in the image
/// and the files fetched for it.
struct UnfreeFile {
    path: ImagePath,
    content: Content,
    installed: Vec<u8>,
    fetched: Vec<Vec<u8>>,
}

struct BuiltSystem {
    image: Vec<u8>,
    free_bytes: Vec<u8>,
    unfree: Vec<UnfreeFile>,
}

/// `installed` as the blob at `name`, without an edit.
fn build_fetched_file(name: &str, installed: Vec<u8>) -> UnfreeFile {
    let blob = SourceBlob {
        source: SourceIndex(0),
        path: RepositoryPath::from_str(&format!("system/{name}")).unwrap(),
        sha256: Sha256Digest::of(&installed),
        size: to_len(installed.len()),
    };
    UnfreeFile {
        path: ImagePath::from_str(name).unwrap(),
        content: Content::Fetched { blob, edit: None },
        fetched: vec![installed.clone()],
        installed,
    }
}

/// `installed` as a blob whose line 5 reads `line five` and the delta file that edits it back,
/// so that the files fetched for it differ from the installed file.
fn build_edited_file(name: &str, installed: Vec<u8>) -> UnfreeFile {
    let blob_bytes = [&installed[..35], b"line five\n", &installed[42..]].concat();
    let delta_file = DeltaPieces(vec![
        DeltaPiece::Copy { offset: 0, len: 35 },
        DeltaPiece::Literal {
            bytes: Base64Bytes::new(b"line 5\n".to_vec()),
        },
        DeltaPiece::Copy {
            offset: 45,
            len: to_len(installed.len()) - 42,
        },
    ])
    .to_json()
    .unwrap();
    let content = Content::Fetched {
        blob: SourceBlob {
            source: SourceIndex(0),
            path: RepositoryPath::from_str(&format!("system/{name}")).unwrap(),
            sha256: Sha256Digest::of(&blob_bytes),
            size: to_len(blob_bytes.len()),
        },
        edit: Some(Edit {
            delta: Delta::File {
                sha256: Sha256Digest::of(&delta_file),
                size: to_len(delta_file.len()),
            },
            sha256: Sha256Digest::of(&installed),
            size: to_len(installed.len()),
        }),
    };
    UnfreeFile {
        path: ImagePath::from_str(name).unwrap(),
        content,
        installed,
        fetched: vec![blob_bytes, delta_file],
    }
}

fn build_system_image() -> BuiltSystem {
    let mut lines: Vec<u8> = (0..10_000)
        .flat_map(|n| format!("line {n}\n").into_bytes())
        .collect();
    lines.truncate(40_000);
    let unfree = vec![
        build_edited_file("lines.txt", lines),
        build_fetched_file("random.bin", incompressible(6000, 7)),
        build_fetched_file("short.txt", b"a short file of the image\n".to_vec()),
    ];
    let raw = raw_image(Rc::new(MemorySource::new(EXT4_IMAGE.to_vec()))).unwrap();
    let mut image = vec![0; usize::try_from(raw.len()).unwrap()];
    raw.read_at(0, &mut image).unwrap();
    let fills: Vec<_> = unfree
        .iter()
        .map(|file| {
            FileToFill::from_our_copy(
                &file.path,
                &file.content,
                Rc::new(MemorySource::new(file.installed.clone())),
            )
        })
        .collect();
    let masked = mask_unfree_data(Rc::new(MemorySource::new(image.clone())), &fills).unwrap();
    let mut free_bytes = Vec::new();
    write_sparse_image(&masked, &mut free_bytes).unwrap();
    BuiltSystem {
        image,
        free_bytes,
        unfree,
    }
}

fn build_chunk_operations(image: &[u8]) -> Vec<ChunkOperation> {
    image
        .chunks(OPERATION_LEN)
        .map(|chunk| ChunkOperation {
            kind: ChunkOperationKind::Replace,
            size: to_len(chunk.len()),
            sha256: Sha256Digest::of(chunk),
        })
        .collect()
}

struct ImageBytes {
    boot: Vec<u8>,
    dtbo: Vec<u8>,
    modem: Vec<u8>,
    system: BuiltSystem,
}

struct SignedPayload {
    partitions: BTreeMap<PartitionName, Vec<ChunkOperation>>,
    payload: Vec<u8>,
    metadata_file: Vec<u8>,
    metadata_size: u64,
    signatures: Vec<u8>,
}

fn build_signed_payload(images: &ImageBytes) -> SignedPayload {
    let payload_images = [
        ("boot", &images.boot),
        ("dtbo", &images.dtbo),
        ("modem", &images.modem),
        ("system", &images.system.image),
    ];
    let partitions: BTreeMap<_, _> = payload_images
        .iter()
        .map(|(name, image)| (parse_partition_name(name), build_chunk_operations(image)))
        .collect();
    let signature = Signature::new(vec![7; 256]).unwrap();
    let mut payload = Vec::new();
    let framing = write_payload_on_threads(
        &build_package_facts(),
        &partitions,
        &signature,
        &signature,
        payload_images
            .iter()
            .map(|(name, image)| PayloadImageSource {
                image: PayloadImage {
                    partition: parse_partition_name(name),
                    size: to_len(image.len()),
                    sha256: Sha256Digest::of(image),
                },
                source: Rc::new(MemorySource::new((*image).clone())),
            })
            .collect(),
        |bytes| payload.extend_from_slice(bytes),
    )
    .unwrap();
    SignedPayload {
        partitions,
        payload,
        metadata_file: framing.head().to_vec(),
        metadata_size: to_len(framing.header_and_manifest().len()),
        signatures: framing.tail().to_vec(),
    }
}

fn build_release_images(images: &ImageBytes) -> BTreeMap<PartitionName, Image> {
    let system = &images.system;
    [
        (
            "boot",
            Image::Shipped {
                sha256: Sha256Digest::of(&images.boot),
                size: to_len(images.boot.len()),
            },
        ),
        (
            "dtbo",
            Image::Fetched {
                blob: SourceBlob {
                    source: SourceIndex(0),
                    path: "images/dtbo.img".parse().unwrap(),
                    sha256: Sha256Digest::of(&images.dtbo),
                    size: to_len(images.dtbo.len()),
                },
            },
        ),
        (
            "modem",
            Image::Stock {
                source: SourceIndex(1),
                partition: parse_partition_name("modem"),
                sha256: Sha256Digest::of(&images.modem),
                size: to_len(images.modem.len()),
            },
        ),
        (
            "system",
            Image::Built(BuiltImage {
                size: to_len(system.image.len()),
                sha256: Sha256Digest::of(&system.image),
                free_bytes: build_written_image(&system.free_bytes),
                unfree_files: system
                    .unfree
                    .iter()
                    .map(|file| (file.path.clone(), file.content.clone()))
                    .collect(),
            }),
        ),
    ]
    .into_iter()
    .map(|(name, image)| (parse_partition_name(name), image))
    .collect()
}

fn build_sources() -> Vec<Source> {
    vec![
        Source::Git(GitRepository {
            repository: "maker/vendor".parse().unwrap(),
            commit: "0123456789abcdef0123456789abcdef01234567".parse().unwrap(),
        }),
        Source::ImageArchive {
            parts: vec![StockPackage {
                file_name: "firmware.7z".parse().unwrap(),
                address: "https://example.com/firmware.7z".parse().unwrap(),
                sha256: Sha256Digest::of(b"firmware"),
                size: 8,
            }],
        },
    ]
}

/// The release, with an image of 2 MiB and 8 KiB for `boot`, so that `boot` has two operations.
pub(crate) fn build_test_release() -> TestRelease {
    let images = ImageBytes {
        boot: incompressible(OPERATION_LEN + 2 * BLOCK_LEN, 1),
        dtbo: incompressible(2 * BLOCK_LEN, 2),
        modem: incompressible(3 * BLOCK_LEN, 3),
        system: build_system_image(),
    };
    let signed = build_signed_payload(&images);
    let parts = ReleaseParts {
        format: FormatVersion::LATEST,
        device: DEVICE.parse().unwrap(),
        build: "build1".parse().unwrap(),
        requirements: Vec::new(),
        sources: build_sources(),
        images: build_release_images(&images),
        install: Vec::new(),
        package: build_package(
            build_package_facts(),
            signed.partitions,
            Some(UncompressedPayload {
                metadata_file: build_written_image(&signed.metadata_file),
                metadata_size: signed.metadata_size,
                signatures: Base64Bytes::new(signed.signatures),
                sha256: Sha256Digest::of(&signed.payload),
                size: to_len(signed.payload.len()),
            }),
        ),
    };
    let ImageBytes {
        boot,
        dtbo,
        modem,
        system,
    } = images;
    let installed = system
        .unfree
        .iter()
        .map(|file| (Sha256Digest::of(&file.installed), file.installed.clone()))
        .collect();
    let files = [
        boot,
        dtbo,
        modem,
        system.free_bytes,
        signed.metadata_file.clone(),
    ]
    .into_iter()
    .chain(system.unfree.into_iter().flat_map(|file| file.fetched))
    .map(|bytes| (Sha256Digest::of(&bytes), bytes))
    .collect();
    TestRelease {
        release: Release::new(parts).unwrap(),
        payload: signed.payload,
        metadata_file: signed.metadata_file,
        files,
        installed,
    }
}

pub(crate) fn build_offered_release(release: &Release) -> OfferedRelease {
    let payload = release
        .parts()
        .package
        .uncompressed_payload
        .clone()
        .unwrap();
    OfferedRelease::new(Arc::new(release.clone()), payload)
}
