// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use release::{
    BuiltImage, Content, FetchedFile, FileFacts, Image, ImageDelivery, Origin, PartitionName,
    Release, WrittenImage, payload_images,
};
use sha256::Sha256Digest;

use crate::StockHost;

/// A file that the payload is made from, known by its SHA-256 and size. Each source reads from
/// the release which pieces it has.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Piece {
    /// The SHA-256 of the file.
    pub sha256: Sha256Digest,
    /// The length of the file in bytes.
    pub size: u64,
}

impl From<FetchedFile<'_>> for Piece {
    fn from(file: FetchedFile<'_>) -> Self {
        Self {
            sha256: file.sha256,
            size: file.size,
        }
    }
}

impl From<WrittenImage> for Piece {
    fn from(file: WrittenImage) -> Self {
        Self {
            sha256: file.sha256,
            size: file.size,
        }
    }
}

impl Piece {
    /// The file that `content` installs in its image, as the running slot holds it.
    #[must_use]
    pub fn installed(content: &Content) -> Self {
        Self {
            sha256: content.sha256(),
            size: content.size(),
        }
    }
}

impl From<Piece> for FileFacts {
    fn from(piece: Piece) -> Self {
        Self {
            size: piece.size,
            sha256: piece.sha256,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ImageInput {
    Streamed(Piece),
    Waited(Piece),
    Built {
        image: BuiltImage,
        pieces: Vec<Piece>,
    },
}

impl ImageInput {
    /// The input of `image` for `partition`. An unfree file of a built image is planned as its
    /// installed file when `holds` says that a source has it, and as the files fetched for it
    /// otherwise.
    pub(crate) fn of(
        partition: &PartitionName,
        image: &Image,
        holds: &dyn Fn(&Piece) -> bool,
    ) -> Option<Self> {
        let mut pieces = image.pieces(partition).map(Piece::from);
        Some(match image.delivery() {
            ImageDelivery::Streamed => Self::Streamed(pieces.next()?),
            ImageDelivery::Waited => Self::Waited(pieces.next()?),
            ImageDelivery::Built(built) => Self::Built {
                image: built.clone(),
                pieces: plan_built_pieces(built, holds),
            },
        })
    }

    pub(crate) fn pieces(&self) -> &[Piece] {
        match self {
            Self::Streamed(piece) | Self::Waited(piece) => std::slice::from_ref(piece),
            Self::Built { pieces, .. } => pieces,
        }
    }

    pub(crate) fn waited_bytes(&self) -> Option<u64> {
        match self {
            Self::Streamed(_) => None,
            Self::Waited(_) | Self::Built { .. } => {
                Some(self.pieces().iter().map(|piece| piece.size).sum())
            }
        }
    }
}

/// The pieces of a built image, each once and in order: its free bytes, and for each unfree file
/// the installed file when `holds` says that a source has it, else the files fetched for it.
fn plan_built_pieces(built: &BuiltImage, holds: &dyn Fn(&Piece) -> bool) -> Vec<Piece> {
    let free_bytes = Piece::from(built.free_bytes);
    let unfree = built.unfree_files.values().flat_map(|content| {
        let installed = Piece::installed(content);
        if holds(&installed) {
            vec![installed]
        } else {
            content.fetched_files().map(Piece::from).collect()
        }
    });
    std::iter::once(free_bytes)
        .chain(unfree)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The bytes that the payload of `release` is made from, each piece counted once, with the
/// metadata file of the payload when the release lists one: what updaterd fetches for it when it
/// has none of its pieces.
#[must_use]
pub fn compute_download_size(release: &Release) -> u64 {
    compute_needed_download_size(release, &|_| false)
}

/// The bytes that updaterd downloads for the payload of `release` when it has none of its pieces
/// stored, and the pieces for which `holds` is true are read on the phone instead: each piece
/// counted once, with the metadata file of the payload when the release lists one. An unfree file
/// of a built image whose installed file `holds` lists counts neither its installed file nor
/// the files fetched for it.
#[must_use]
pub fn compute_needed_download_size(release: &Release, holds: &dyn Fn(&Piece) -> bool) -> u64 {
    let parts = release.parts();
    let metadata = parts
        .package
        .uncompressed_payload
        .iter()
        .map(|payload| Piece::from(payload.metadata_file));
    let images = payload_images(&parts.images, &parts.package.partitions)
        .filter_map(|(partition, image)| ImageInput::of(partition, image, holds))
        .flat_map(|input| input.pieces().to_vec());
    metadata
        .chain(images)
        .filter(|piece| !holds(piece))
        .collect::<BTreeSet<_>>()
        .iter()
        .map(|piece| piece.size)
        .sum()
}

/// The distinct, normalized, sorted host names of stock firmware packages referenced by payload
/// pieces of `release` that `holds` does not provide. An unfree file of a built image whose
/// installed file `holds` lists does not need its stock firmware package.
///
/// # Errors
///
/// Returns the first error returned by `holds`.
pub fn try_needed_stock_firmware_hosts<E>(
    release: &Release,
    mut holds: impl FnMut(&Piece) -> Result<bool, E>,
) -> Result<Vec<StockHost>, E> {
    let parts = release.parts();
    let mut sources = BTreeSet::new();
    for (_partition, image) in payload_images(&parts.images, &parts.package.partitions) {
        match image {
            Image::Stock {
                source,
                sha256,
                size,
                ..
            } => {
                let piece = Piece {
                    sha256: *sha256,
                    size: *size,
                };
                if !holds(&piece)? {
                    let _already_needed = sources.insert(*source);
                }
            }
            Image::Built(built) => {
                for content in built.unfree_files.values() {
                    if holds(&Piece::installed(content))? {
                        continue;
                    }
                    for fetched in content.fetched_files() {
                        if !holds(&Piece::from(fetched))?
                            && let Origin::Stock { source, .. } = fetched.origin
                        {
                            let _already_needed = sources.insert(source);
                        }
                    }
                }
            }
            Image::Shipped { .. } | Image::Fetched { .. } => {}
        }
    }
    Ok(sources
        .into_iter()
        .flat_map(|source| release.source(source).stock_packages())
        .filter_map(|package| StockHost::parse(package.address.host()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// The distinct, normalized, sorted host names of stock firmware packages referenced by payload
/// pieces of `release`.
#[must_use]
pub fn compute_stock_firmware_hosts(release: &Release) -> Vec<StockHost> {
    match try_needed_stock_firmware_hosts::<std::convert::Infallible>(release, |_| Ok(false)) {
        Ok(hosts) => hosts,
        Err(never) => match never {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::build_test_release;

    #[test]
    fn the_download_size_counts_every_piece_of_the_payload_once() {
        let test = build_test_release();
        let listed: u64 = test
            .files
            .values()
            .map(|file| byte_io::to_len(file.len()))
            .sum();
        assert_eq!(compute_download_size(&test.release), listed);
    }

    fn find_edited_content(release: &Release) -> &Content {
        release.parts().images[&"system".parse().unwrap()]
            .built()
            .unwrap()
            .unfree_files
            .values()
            .find(|content| content.edit().is_some())
            .unwrap()
    }

    #[test]
    fn the_needed_download_size_leaves_out_the_fetched_files_of_a_held_installed_file() {
        let test = build_test_release();
        let edited = find_edited_content(&test.release);
        let held = Piece::installed(edited);
        let fetched: u64 = edited.fetched_files().map(|file| file.size).sum();
        assert_eq!(
            compute_needed_download_size(&test.release, &|piece| *piece == held),
            compute_download_size(&test.release) - fetched
        );
    }

    #[test]
    fn the_needed_download_size_leaves_out_a_held_whole_image() {
        let test = build_test_release();
        let boot = &test.release.parts().images[&"boot".parse().unwrap()];
        let held = Piece {
            sha256: boot.sha256(),
            size: boot.size(),
        };
        assert_eq!(
            compute_needed_download_size(&test.release, &|piece| *piece == held),
            compute_download_size(&test.release) - boot.size()
        );
    }

    #[test]
    fn the_needed_download_size_with_nothing_held_is_the_download_size() {
        let test = build_test_release();
        assert_eq!(
            compute_needed_download_size(&test.release, &|_| false),
            compute_download_size(&test.release)
        );
    }
}
