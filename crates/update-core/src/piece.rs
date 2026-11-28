// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use release::{
    BuiltImage, FetchedFile, FileFacts, Image, ImageDelivery, PartitionName, Release, WrittenImage,
};
use sha256::Sha256Digest;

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
    pub(crate) fn of(partition: &PartitionName, image: &Image) -> Option<Self> {
        let mut pieces = image.pieces(partition).map(Piece::from);
        Some(match image.delivery() {
            ImageDelivery::Streamed => Self::Streamed(pieces.next()?),
            ImageDelivery::Waited => Self::Waited(pieces.next()?),
            ImageDelivery::Built(built) => Self::Built {
                image: built.clone(),
                pieces: pieces.collect::<BTreeSet<_>>().into_iter().collect(),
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

/// The bytes that the payload of `release` is made from, each piece counted once, with the
/// metadata file of the payload when the release lists one: what updaterd fetches for it when it
/// has none of its pieces.
#[must_use]
pub fn compute_download_size(release: &Release) -> u64 {
    release
        .payload_pieces()
        .map(Piece::from)
        .collect::<BTreeSet<_>>()
        .iter()
        .map(|piece| piece.size)
        .sum()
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
}
