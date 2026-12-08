// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The pieces of a release that the slot from which the phone booted already holds, found by
//! reading the partitions of that slot and hashing their bytes, and written from there into the
//! store of a session instead of being downloaded.

#![forbid(unsafe_code)]

mod index;
mod place;
mod read_error;

pub use read_error::SlotReadError;

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::sync::Arc;

use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use release::{PartitionName, Release, payload_images};
use update_core::{FetchFailure, Piece, PieceSink, PieceSource, RetryReport, run_blocking};

use crate::index::{IndexedPartition, index_partition};
use crate::place::{CopyStop, Place, copy_piece};

/// Opens a partition of the slot from which the phone booted, for reading.
pub trait PartitionOpener: Send + Sync {
    /// Opens `partition`, a partition name without slot suffix, of the running slot, read-only.
    ///
    /// # Errors
    ///
    /// Fails with [`io::ErrorKind::NotFound`] when the running slot has no such partition or the
    /// opener may not read it, and with another error when the opener itself fails.
    fn open(&self, partition: &PartitionName) -> io::Result<File>;
}

/// How far an index of the running slot is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexProgress {
    /// The partitions read and hashed so far.
    pub indexed: usize,
    /// The partitions to read and hash.
    pub total: usize,
}

/// The pieces of a release that the running slot holds, found by reading and hashing them once,
/// with the partitions that hold them open for the session.
#[derive(Debug, Default)]
pub struct RunningSlot {
    partitions: BTreeMap<PartitionName, File>,
    held: BTreeMap<Piece, Place>,
}

impl RunningSlot {
    /// Reads and hashes the running partition of every payload image of `release`, each on its
    /// own thread for blocking work, opened with `opener`. A whole image is held when the
    /// partition starts with its bytes; an unfree file of a built image is held when the
    /// filesystem of the partition has a regular file at its path with the bytes that the image
    /// installs. Anything else, a partition that cannot be opened or read included, is not held
    /// and logged once per partition: the index never fails. It reports to `report` how many
    /// partitions it has read, before the first and after each, when the index is watched. Where
    /// two partitions hold the same piece, the one listed first by the release holds it.
    pub async fn index(
        release: &Release,
        opener: Arc<dyn PartitionOpener>,
        report: Option<&(dyn Fn(IndexProgress) + Sync)>,
    ) -> Self {
        let parts = release.parts();
        let mut indexing: FuturesUnordered<_> =
            payload_images(&parts.images, &parts.package.partitions)
                .enumerate()
                .map(|(listed_at, (partition, image))| {
                    let (partition, image, opener) =
                        (partition.clone(), image.clone(), Arc::clone(&opener));
                    async move {
                        let indexed =
                            run_blocking(move || index_partition(&*opener, partition, &image))
                                .await;
                        (listed_at, indexed)
                    }
                })
                .collect();
        let total = indexing.len();
        let report_indexed = |indexed| {
            if let Some(report) = report {
                report(IndexProgress { indexed, total });
            }
        };
        report_indexed(0);
        let mut finished = Vec::with_capacity(total);
        while let Some(indexed) = indexing.next().await {
            finished.push(indexed);
            report_indexed(finished.len());
        }
        finished.sort_unstable_by_key(|(listed_at, _)| *listed_at);
        finished
            .into_iter()
            .filter_map(|(_, indexed)| indexed)
            .fold(
                Self::default(),
                |mut slot,
                 IndexedPartition {
                     partition,
                     file,
                     held,
                 }| {
                    if !held.is_empty() {
                        for (piece, place) in held {
                            let _first_place_kept = slot.held.entry(piece).or_insert(place);
                        }
                        let _one_entry_per_partition = slot.partitions.insert(partition, file);
                    }
                    slot
                },
            )
    }

    /// Whether the running slot holds `piece`.
    #[must_use]
    pub fn holds(&self, piece: &Piece) -> bool {
        self.held.contains_key(piece)
    }

    /// The bytes of the pieces that the running slot holds, each piece counted once.
    #[must_use]
    pub fn held_bytes(&self) -> u64 {
        self.held.keys().map(|piece| piece.size).sum()
    }

    fn open_place(&self, piece: &Piece) -> Result<(File, Place), SlotReadError> {
        let place = self.held.get(piece).ok_or(SlotReadError::NotHeld)?;
        let partition = self
            .partitions
            .get(place.partition())
            .ok_or(SlotReadError::NotHeld)?;
        let file = partition.try_clone().map_err(SlotReadError::Duplicate)?;
        Ok((file, place.clone()))
    }
}

impl<P: Send + Sync, D: Send + Sync> PieceSource<P, D> for RunningSlot {
    fn holds(&self, piece: &Piece) -> bool {
        RunningSlot::holds(self, piece)
    }

    /// Writes the bytes of `piece` from the running slot into `into` on a thread for blocking
    /// work, after the bytes already received. It does not retry: the source is local, and a read
    /// error after the index is a fault of the storage of the phone.
    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        into: PieceSink,
        _local_reads_are_not_retried: &'a dyn RetryReport<P>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<P, D>>> {
        let piece = *piece;
        let opened = self.open_place(&piece);
        Box::pin(async move {
            let (file, place) = opened.map_err(|error| FetchFailure::Unreadable(error.into()))?;
            run_blocking(move || copy_piece(file, &place, piece, into))
                .await
                .map_err(|stop| match stop {
                    CopyStop::Unreadable(error) => FetchFailure::Unreadable(error.into()),
                    CopyStop::WriteRefused => FetchFailure::WriteRefused,
                })
        })
    }

    fn fetches_over_network(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
