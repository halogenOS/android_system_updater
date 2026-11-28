// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::sync::Arc;

use futures::FutureExt;
use futures::future::BoxFuture;
use release::Release;
use update_core::{FetchFailure, Piece, PieceSink, PieceSource, RetryReport};
use url::Url;

use crate::transfer::{PieceRange, transfer_range};
use crate::{Difference, Host, HostProblem};

/// The files published by a release beside its manifest.
pub struct ReleaseAssets {
    host: Arc<dyn Host>,
    addresses: BTreeMap<Piece, Url>,
}

impl ReleaseAssets {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        release: &Release,
        address_of: impl Fn(&str) -> Url,
    ) -> Self {
        let addresses = release
            .payload_pieces()
            .filter_map(|file| {
                let name = file.origin.release_file()?.name();
                Some((Piece::from(file), address_of(&name)))
            })
            .collect();
        Self { host, addresses }
    }
}

impl PieceSource<HostProblem, Difference> for ReleaseAssets {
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
            let mut range = PieceRange::of(into, piece);
            transfer_range(&*self.host, &self.addresses[piece], &mut range, retries).await
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use update_core::test_pieces::build_piece;

    use super::*;
    use crate::address::FolderAddress;
    use crate::testing::{HostedFile, MemoryHost, build_test_release, fetch_piece};

    #[tokio::test]
    async fn published_files_are_fetched_from_their_address() {
        let test = build_test_release();
        let host = MemoryHost::with([
            (
                "https://release.example/boot.img",
                HostedFile::of(&test.boot),
            ),
            (
                "https://release.example/free-bytes-vendor.img",
                HostedFile::of(&test.free_bytes),
            ),
        ]);
        let folder = FolderAddress::parse("https://release.example").unwrap();
        let assets = ReleaseAssets::new(host, &test.release, |name| {
            folder.build_address_under([name])
        });
        for file in [&test.boot, &test.free_bytes] {
            assert_eq!(fetch_piece(&assets, file, 0).await.unwrap(), *file);
        }
        assert!(!assets.holds(&build_piece(&test.dtbo)));
    }
}
