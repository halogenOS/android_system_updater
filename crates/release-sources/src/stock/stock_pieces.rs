// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet, btree_map};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use release::{ImagePath, Origin, PartitionName, Release, Source, SourceIndex, StockPackage};
use sha256::Sha256Digest;
use update_core::{Piece, PoisonTolerantMutex};

use crate::stock::stored_firmware::build_image_path;

#[derive(Clone, Debug)]
pub(crate) struct StockPiece {
    pub(crate) files: Arc<[StockPackage]>,
    pub(crate) read: StockRead,
}

#[derive(Clone, Debug)]
pub(crate) enum StockRead {
    PackageFile {
        partition: PartitionName,
        path: ImagePath,
    },
    ArchiveFile(ArchiveFileRead),
    ArchiveImage {
        partition: PartitionName,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ArchiveFileRead {
    pub(crate) image: Arc<ExtractedImage>,
    pub(crate) path: ImagePath,
}

#[derive(Debug)]
pub(crate) struct ExtractedImage {
    pub(crate) partition: PartitionName,
    pub(crate) path: PathBuf,
    /// The length of the image, once an extraction read it from the archive. An extraction locks
    /// it while it writes the file at `path`, so that one extraction of the image runs at a time.
    pub(crate) extracted_len: PoisonTolerantMutex<Option<u64>>,
}

impl StockPiece {
    pub(crate) fn extracted_image(&self) -> Option<&ExtractedImage> {
        match &self.read {
            StockRead::ArchiveFile(file) => Some(&file.image),
            StockRead::PackageFile { .. } | StockRead::ArchiveImage { .. } => None,
        }
    }
}

pub(crate) fn index_stock_pieces(release: &Release, folder: &Path) -> BTreeMap<Piece, StockPiece> {
    let mut files: BTreeMap<SourceIndex, Arc<[StockPackage]>> = BTreeMap::new();
    let mut images: BTreeMap<(SourceIndex, PartitionName), Arc<ExtractedImage>> = BTreeMap::new();
    release
        .payload_pieces()
        .filter_map(|file| {
            let (source, read) = match file.origin {
                Origin::Stock {
                    source,
                    partition,
                    path,
                } => match release.source(source) {
                    Source::OtaPackage(_) => (
                        source,
                        StockRead::PackageFile {
                            partition: partition.clone(),
                            path: path.clone(),
                        },
                    ),
                    Source::ImageArchive { parts } => {
                        let image =
                            images
                                .entry((source, partition.clone()))
                                .or_insert_with(|| {
                                    Arc::new(ExtractedImage {
                                        partition: partition.clone(),
                                        path: build_image_path(folder, parts, partition),
                                        extracted_len: PoisonTolerantMutex::new(None),
                                    })
                                });
                        (
                            source,
                            StockRead::ArchiveFile(ArchiveFileRead {
                                image: Arc::clone(image),
                                path: path.clone(),
                            }),
                        )
                    }
                    Source::Git(_) => return None,
                },
                Origin::StockImage { source, partition } => (
                    source,
                    StockRead::ArchiveImage {
                        partition: partition.clone(),
                    },
                ),
                Origin::Source { .. }
                | Origin::FreeBytes { .. }
                | Origin::Delta { .. }
                | Origin::ShippedImage { .. }
                | Origin::PayloadMetadata => return None,
            };
            let files = files
                .entry(source)
                .or_insert_with(|| release.source(source).stock_packages().into());
            Some((
                Piece::from(file),
                StockPiece {
                    files: Arc::clone(files),
                    read,
                },
            ))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct StockUses {
    pieces: BTreeSet<Piece>,
    files: BTreeMap<Sha256Digest, usize>,
    images: BTreeMap<PathBuf, usize>,
}

impl StockUses {
    pub(crate) fn add(&mut self, piece: Piece, stock: &StockPiece) {
        if self.pieces.insert(piece) {
            for file in stock.files.iter() {
                *self.files.entry(file.sha256).or_default() += 1;
            }
            if let Some(image) = stock.extracted_image() {
                *self.images.entry(image.path.clone()).or_default() += 1;
            }
        }
    }

    pub(crate) fn remove<'s>(
        &mut self,
        piece: &Piece,
        stock: &'s StockPiece,
    ) -> (Vec<StockPackage>, Option<&'s ExtractedImage>) {
        if self.pieces.remove(piece) {
            for file in stock.files.iter() {
                count_down(&mut self.files, file.sha256);
            }
            if let Some(image) = stock.extracted_image() {
                count_down(&mut self.images, image.path.clone());
            }
        }
        let unused_files = stock
            .files
            .iter()
            .filter(|file| !self.files.contains_key(&file.sha256))
            .cloned()
            .collect();
        let unused_image = stock
            .extracted_image()
            .filter(|image| !self.images.contains_key(&image.path));
        (unused_files, unused_image)
    }
}

fn count_down<K: Ord>(counts: &mut BTreeMap<K, usize>, key: K) {
    if let btree_map::Entry::Occupied(mut count) = counts.entry(key) {
        *count.get_mut() -= 1;
        if *count.get() == 0 {
            let _count_known_to_be_zero = count.remove();
        }
    }
}
