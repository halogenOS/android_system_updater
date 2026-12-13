// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io;
use std::sync::Arc;

use bytes::Bytes;
use futures::future::BoxFuture;
use tokio::sync::mpsc;

use crate::work::SessionWork;
use crate::{Piece, StockHost, WriteRefused};

/// A place that has pieces of a release, built for one session from the release. `P` is the
/// description of a failed transfer given by the source, and `D` the description of bytes from
/// the source that are not the piece.
pub trait PieceSource<P, D>: Send + Sync {
    /// Whether this source has `piece`.
    fn holds(&self, piece: &Piece) -> bool;

    /// Writes `piece`, which the source has, into `into`, after the bytes already received by
    /// `into`. Temporary failures are retried inside the future, each failed try reported to
    /// `retries`. The future ends with the piece written or with a failure that is not
    /// temporary, and dropping it ends the retries.
    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        into: PieceSink,
        retries: &'a dyn RetryReport<P>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<P, D>>>;

    /// The bytes still to be stored by the source before it can write `pieces`, besides the bytes
    /// of `pieces` themselves, computed from the facts available to the source. A file stored for
    /// several pieces counts once.
    fn compute_scratch_needed(&self, _pieces: &[Piece]) -> u64 {
        0
    }

    /// Notifies the source that the session no longer needs `piece`, so the source deletes the
    /// files stored only for pieces no longer needed by the session. A call for a piece that
    /// was passed before deletes those files again. It blocks.
    ///
    /// # Errors
    ///
    /// Fails when a file cannot be deleted.
    fn delete_files_of_passed_piece(&self, _piece: &Piece) -> io::Result<()> {
        Ok(())
    }

    /// Whether the source fetches its pieces over the network, so that their bytes count toward
    /// the download of the session. A source that reads pieces on the phone answers `false`.
    fn fetches_over_network(&self) -> bool {
        true
    }
}

impl<P, D, T: PieceSource<P, D> + ?Sized> PieceSource<P, D> for Arc<T> {
    fn holds(&self, piece: &Piece) -> bool {
        (**self).holds(piece)
    }

    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        into: PieceSink,
        retries: &'a dyn RetryReport<P>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<P, D>>> {
        (**self).fetch(piece, into, retries)
    }

    fn compute_scratch_needed(&self, pieces: &[Piece]) -> u64 {
        (**self).compute_scratch_needed(pieces)
    }

    fn delete_files_of_passed_piece(&self, piece: &Piece) -> io::Result<()> {
        (**self).delete_files_of_passed_piece(piece)
    }

    fn fetches_over_network(&self) -> bool {
        (**self).fetches_over_network()
    }
}

/// Where a source reports each failed try of a transfer that it retries.
pub trait RetryReport<P>: Send + Sync {
    /// The try `failed_tries` failed with `problem`, and the source tries again.
    fn report_failed_try(&self, problem: &P, failed_tries: u32);
}

/// Why a source could not write a piece.
#[derive(Debug)]
pub enum FetchFailure<P, D> {
    /// The host failed, and a later request may fail too.
    Refused(P),
    /// Contacting the host requires user approval that was not granted.
    HostConsentRequired(StockHost),
    /// The host does not have bytes for the range requested by the fetch.
    RangeRefused(P),
    /// The bytes from the source are not the piece listed by the release.
    Differs(D),
    /// The store failed to write the bytes. The session has the reason.
    WriteRefused,
    /// The source failed to store bytes that it needs for the piece on the phone.
    Store(io::Error),
    /// The source cannot read the bytes of the piece on the phone.
    Unreadable(io::Error),
    /// A try failed with `after`, and the random source of the system failed to draw the pause
    /// before the next try.
    PauseNotDrawn {
        /// Why the try failed.
        after: P,
        /// Why the pause cannot be drawn.
        source: io::Error,
    },
}

/// A tokio channel needs at least one slot.
const CHUNKS_WAITING_FOR_THE_WRITER: usize = 1;

/// Where a source writes the bytes of a piece, in their order, after those already received by
/// the store. A thread for blocking work writes them to the store. The session does not end
/// while a source has the sink.
pub struct PieceSink {
    bytes: mpsc::Sender<Bytes>,
    received: u64,
    _session_open: SessionWork,
}

impl PieceSink {
    /// A sink after `received` bytes, with the receiver of the bytes written to it by a source.
    pub(crate) fn open(received: u64, work: SessionWork) -> (Self, mpsc::Receiver<Bytes>) {
        let (bytes, written) = mpsc::channel(CHUNKS_WAITING_FOR_THE_WRITER);
        let sink = Self {
            bytes,
            received,
            _session_open: work,
        };
        (sink, written)
    }

    /// A sink for the tests of a source, after `received` bytes, with the receiver of the bytes
    /// written to it by the source.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn for_tests(received: u64) -> (Self, mpsc::Receiver<Bytes>) {
        let (work, _ended_unwatched) = SessionWork::new();
        Self::open(received, work)
    }

    /// The number of bytes of the piece already received by the store, from which a transfer
    /// continues.
    #[must_use]
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Writes the next `bytes` of the piece.
    ///
    /// # Errors
    ///
    /// Fails when the store fails to write bytes, then and after.
    pub async fn write(&mut self, bytes: Bytes) -> Result<(), WriteRefused> {
        let len = byte_io::to_len(bytes.len());
        self.bytes
            .send(bytes)
            .await
            .map_err(|_store_refused| WriteRefused)?;
        self.received += len;
        Ok(())
    }

    /// Writes the next `bytes` of the piece from a thread for blocking work.
    ///
    /// # Errors
    ///
    /// Fails when the store fails to write bytes, then and after.
    pub fn blocking_write(&mut self, bytes: &[u8]) -> Result<(), WriteRefused> {
        self.bytes
            .blocking_send(Bytes::copy_from_slice(bytes))
            .map_err(|_store_refused| WriteRefused)?;
        self.received += byte_io::to_len(bytes.len());
        Ok(())
    }
}
