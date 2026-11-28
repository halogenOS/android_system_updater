// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use futures::FutureExt;
use futures::future::BoxFuture;
use release::{FileFacts, Origin, RawFetch, Release, lfs_pointer};
use sha256::Sha256Digest;
use update_core::{FetchFailure, Piece, PieceSink, PieceSource, RetryReport};
use url::Url;

use crate::address::{AddressError, parse_address};
use crate::transfer::{Document, PieceRange, RangeSink, transfer_document, transfer_range};
use crate::{Difference, Host, HostDifference, HostDifferenceKind, HostProblem, HostRequest};

/// The files of the git repositories from which a release uses files, fetched from the raw
/// address of each file, or from its Git LFS address where the repository has a pointer instead.
pub struct GitBlobs {
    host: Arc<dyn Host>,
    addresses: BTreeMap<Piece, BlobAddresses>,
}

struct BlobAddresses {
    raw: Url,
    lfs: Url,
}

impl GitBlobs {
    /// The files of the git repositories of `release`, fetched from `host`.
    ///
    /// # Errors
    ///
    /// Fails when the address of a file is not a URL.
    pub fn new(host: Arc<dyn Host>, release: &Release) -> Result<Self, AddressError> {
        let addresses = release
            .payload_pieces()
            .filter_map(|file| match file.origin {
                Origin::Source { source, path } => Some((Piece::from(file), source, path)),
                Origin::FreeBytes { .. }
                | Origin::Stock { .. }
                | Origin::Delta { .. }
                | Origin::ShippedImage { .. }
                | Origin::StockImage { .. }
                | Origin::PayloadMetadata => None,
            })
            .map(|(piece, source, path)| {
                let repository = release.git_repository(source);
                Ok((
                    piece,
                    BlobAddresses {
                        raw: parse_address(&repository.address(path))?,
                        lfs: parse_address(&repository.lfs_address(path))?,
                    },
                ))
            })
            .collect::<Result<_, AddressError>>()?;
        Ok(Self { host, addresses })
    }
}

impl PieceSource<HostProblem, Difference> for GitBlobs {
    fn holds(&self, piece: &Piece) -> bool {
        self.addresses.contains_key(piece)
    }

    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        into: PieceSink,
        retries: &'a dyn RetryReport<HostProblem>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<HostProblem, Difference>>> {
        async move {
            let addresses = &self.addresses[piece];
            let host = &*self.host;
            let mut range = PieceRange::of(into, piece);
            match probe_raw_blob(host, &addresses.raw, piece, retries).await? {
                RawBlob::Small(bytes) => {
                    let already_stored = byte_io::clamp_len(range.wanted().start, bytes.len());
                    range.write(bytes.slice(already_stored..)).await
                }
                RawBlob::Large => transfer_range(host, &addresses.raw, &mut range, retries).await,
                RawBlob::InLfs => transfer_range(host, &addresses.lfs, &mut range, retries).await,
            }
        }
        .boxed()
    }
}

enum RawBlob {
    /// The whole listed file, as it is no longer than a Git LFS pointer.
    Small(Bytes),
    /// More bytes than a Git LFS pointer contains, so the repository has the listed file itself,
    /// or none of it.
    Large,
    InLfs,
}

/// Reads the raw address of `piece` up to one byte past the length of its Git LFS pointer, which
/// shows whether the repository has the file or the pointer.
async fn probe_raw_blob(
    host: &dyn Host,
    address: &Url,
    piece: &Piece,
    retries: &dyn RetryReport<HostProblem>,
) -> Result<RawBlob, FetchFailure<HostProblem, Difference>> {
    let listed = FileFacts::from(*piece);
    let probe_len = byte_io::to_len(lfs_pointer(piece.sha256, piece.size).len()) + 1;
    let request = HostRequest {
        range: Some(0..probe_len),
        ..HostRequest::file(address)
    };
    let document = transfer_document(host, request, probe_len, retries).await?;
    let bytes = match document {
        Document::Received { bytes, .. } if byte_io::to_len(bytes.len()) < probe_len => bytes,
        Document::Received { .. } | Document::Longer { .. } => return Ok(RawBlob::Large),
    };
    let found = FileFacts {
        size: byte_io::to_len(bytes.len()),
        sha256: Sha256Digest::of(&bytes),
    };
    match RawFetch::judge(listed, found) {
        RawFetch::ListedFile => Ok(RawBlob::Small(Bytes::from(bytes))),
        RawFetch::LfsPointer => Ok(RawBlob::InLfs),
        RawFetch::OtherBytes => Err(FetchFailure::Differs(
            HostDifference::new(address, HostDifferenceKind::OtherBytes).into(),
        )),
    }
}

#[cfg(test)]
#[path = "git_blobs/tests.rs"]
mod tests;
