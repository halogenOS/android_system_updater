// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The fetch of one piece into the store, from the first source that has it.

use std::io;
use std::sync::Arc;

use bytes::Bytes;
use release::{ContinuedTransfer, FileFacts, ResumedFetch};
use tokio::sync::{mpsc, watch};

use crate::session::SessionContext;
use crate::store::{PieceWriter, WriteFailure, WritingRight};
use crate::work::SessionWork;
use crate::{
    FetchFailure, Piece, PieceFailure, PieceMismatch, PieceSink, PieceSource, RetryReport,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Restarts(u64);

impl Restarts {
    fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReadableBytes {
    pub(crate) resumed_from: u64,
    pub(crate) len: u64,
    pub(crate) restarts: Restarts,
}

impl ReadableBytes {
    /// Counts one more restart and clears the readable bytes before the writer from byte 0
    /// replaces the stored bytes. When the count differs from the count returned to a stream
    /// before it read, the stream read bytes from before the restart.
    fn start_over(&mut self) {
        *self = Self {
            restarts: self.restarts.next(),
            ..Self::default()
        };
    }
}

pub(crate) type Progress = watch::Sender<ReadableBytes>;

struct Writing {
    writer: PieceWriter,
    right: WritingRight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WriterStart {
    Resumed,
    FromStart,
}

struct PieceRetries<P, D> {
    context: Arc<SessionContext<P, D>>,
    piece: Piece,
}

impl<P, D> RetryReport<P> for PieceRetries<P, D> {
    fn report_failed_try(&self, problem: &P, failed_tries: u32) {
        self.context
            .listener
            .on_retrying(&self.piece, problem, failed_tries);
    }
}

enum WriterEnd {
    Stored,
    NotContinued {
        continued: ContinuedTransfer,
        right: WritingRight,
    },
}

/// Fetches `piece` into the store from the first source that has it, with its writer starting
/// at `start`, and stores it, unless the store has it already. A piece whose stored bytes cannot
/// be continued is fetched once more from byte 0. The readable bytes of the piece are reported
/// to `progress`, those stored by an earlier fetch included, which a stream checks operation by
/// operation before it sends them.
pub(crate) async fn fetch_into_store<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    context: &Arc<SessionContext<P, D>>,
    piece: Piece,
    mut start: WriterStart,
    progress: Option<Progress>,
    work: &SessionWork,
) -> Result<(), PieceFailure<P, D>> {
    let right = context.store.acquire_writing_right(piece.sha256).await;
    let (stored, mut right) = {
        let context = Arc::clone(context);
        work.run(move || (context.store.holds(&piece), right)).await
    };
    if stored.map_err(PieceFailure::Store)? {
        return Ok(());
    }
    let source = context.source_of(&piece).ok_or(PieceFailure::NoSource)?;
    let retries = PieceRetries {
        context: Arc::clone(context),
        piece,
    };
    let listed = FileFacts::from(piece);
    loop {
        if let (WriterStart::FromStart, Some(progress)) = (start, &progress) {
            progress.send_modify(ReadableBytes::start_over);
        }
        let writing = open_writing(context, piece, start, right, work).await?;
        let WriterEnd::NotContinued {
            continued,
            right: released,
        } = fetch_with(source, writing, progress.clone(), work, &retries).await?
        else {
            return Ok(());
        };
        if ResumedFetch::judge(listed, continued) != ResumedFetch::FetchFromStart {
            return Err(PieceFailure::Mismatch(PieceMismatch::Differs {
                size: piece.size,
                sha256: piece.sha256,
            }));
        }
        start = WriterStart::FromStart;
        right = released;
    }
}

async fn open_writing<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    context: &Arc<SessionContext<P, D>>,
    piece: Piece,
    start: WriterStart,
    right: WritingRight,
    work: &SessionWork,
) -> Result<Writing, PieceFailure<P, D>> {
    let context = Arc::clone(context);
    work.run(move || {
        let writer = match start {
            WriterStart::Resumed => context.store.open_writer(piece, &right),
            WriterStart::FromStart => context.store.create_writer(piece, &right),
        };
        writer.map(|writer| Writing { writer, right })
    })
    .await
    .map_err(PieceFailure::Store)
}

async fn fetch_with<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    source: &dyn PieceSource<P, D>,
    writing: Writing,
    progress: Option<Progress>,
    work: &SessionWork,
    retries: &PieceRetries<P, D>,
) -> Result<WriterEnd, PieceFailure<P, D>> {
    let resumed = writing.writer.resumed_from() > 0;
    let (end, writing) = if writing.writer.written() < writing.writer.piece().size {
        write_fetched(source, writing, progress, work, retries).await
    } else {
        (FetchEnd::Finish, writing)
    };
    match end {
        FetchEnd::Finish => match finish_writer(writing, work).await {
            (Ok(()), _) => Ok(WriterEnd::Stored),
            (Err(PieceMismatch::Differs { size, sha256 }), right) if resumed => {
                Ok(WriterEnd::NotContinued {
                    continued: ContinuedTransfer::Received(FileFacts { size, sha256 }),
                    right,
                })
            }
            (Err(mismatch), _) => Err(PieceFailure::Mismatch(mismatch)),
        },
        FetchEnd::RangeRefused(_) if resumed => Ok(WriterEnd::NotContinued {
            continued: ContinuedTransfer::RangeRefused,
            right: work
                .run(move || {
                    drop(writing.writer);
                    writing.right
                })
                .await,
        }),
        FetchEnd::RangeRefused(problem) => {
            Err(end_failed_fetch(PieceFailure::Refused(problem), writing, work).await)
        }
        FetchEnd::Failed(failure) => Err(end_failed_fetch(failure, writing, work).await),
    }
}

enum FetchEnd<P, D> {
    Finish,
    RangeRefused(P),
    Failed(PieceFailure<P, D>),
}

/// A failed write takes precedence over the failure reported by the source, because the source
/// only returns `WriteRefused` once the channel closes.
fn settle<P, D>(
    fetched: Result<(), FetchFailure<P, D>>,
    written: Result<(), WriteFailure>,
) -> FetchEnd<P, D> {
    let failure = match (written, fetched) {
        (Err(WriteFailure::Store(error)), _) | (Ok(()), Err(FetchFailure::Store(error))) => {
            PieceFailure::Store(error)
        }
        (Err(WriteFailure::PastSize), _) => PieceFailure::Mismatch(PieceMismatch::PastSize),
        (Ok(()), Ok(()) | Err(FetchFailure::WriteRefused)) => return FetchEnd::Finish,
        (Ok(()), Err(FetchFailure::RangeRefused(problem))) => {
            return FetchEnd::RangeRefused(problem);
        }
        (Ok(()), Err(FetchFailure::Refused(problem))) => PieceFailure::Refused(problem),
        (Ok(()), Err(FetchFailure::HostConsentRequired(host))) => {
            PieceFailure::HostConsentRequired(host)
        }
        (Ok(()), Err(FetchFailure::Differs(difference))) => PieceFailure::Differs(difference),
        (Ok(()), Err(FetchFailure::Unreadable(error))) => PieceFailure::Unreadable(error),
        (Ok(()), Err(FetchFailure::PauseNotDrawn { after, source })) => {
            PieceFailure::PauseNotDrawn { after, source }
        }
    };
    FetchEnd::Failed(failure)
}

async fn finish_writer(
    writing: Writing,
    work: &SessionWork,
) -> (Result<(), PieceMismatch>, WritingRight) {
    work.run(move || (writing.writer.finish(), writing.right))
        .await
}

async fn end_failed_fetch<P, D>(
    failure: PieceFailure<P, D>,
    writing: Writing,
    work: &SessionWork,
) -> PieceFailure<P, D> {
    match failure {
        PieceFailure::Differs(_) | PieceFailure::Mismatch(_) => {
            work.run(move || writing.writer.discard()).await;
        }
        PieceFailure::NoSource
        | PieceFailure::Refused(_)
        | PieceFailure::HostConsentRequired(_)
        | PieceFailure::StorageFull { .. }
        | PieceFailure::Store(_)
        | PieceFailure::Unreadable(_)
        | PieceFailure::PauseNotDrawn { .. } => work.run(move || drop(writing)).await,
    }
    failure
}

async fn write_fetched<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    source: &dyn PieceSource<P, D>,
    mut writing: Writing,
    progress: Option<Progress>,
    work: &SessionWork,
    retries: &PieceRetries<P, D>,
) -> (FetchEnd<P, D>, Writing) {
    let piece = writing.writer.piece();
    let (sink, arriving) = PieceSink::open(writing.writer.written(), work.clone());
    let context = Arc::clone(&retries.context);
    let (fetched, (written, writing)) = futures::join!(
        source.fetch(&piece, sink, retries),
        work.run(move || {
            let report = |writer: &PieceWriter| {
                if let Some(progress) = &progress {
                    progress.send_modify(|readable| {
                        readable.resumed_from = writer.resumed_from();
                        readable.len = writer.written();
                    });
                }
                context.record_stored(&writer.piece(), writer.written());
            };
            let written = write_arriving(&mut writing.writer, arriving, report);
            (written, writing)
        }),
    );
    (settle(fetched, written), writing)
}

/// Writes the chunks of `arriving` with `writer` until the source drops its sink, and makes each
/// chunk readable once it is written: the writer flushes after each chunk, which is one arrival of
/// bytes from the network. `report` hears of the bytes stored before the first chunk and after
/// each chunk. A failed write or flush ends the loop, which closes the channel for the source.
fn write_arriving(
    writer: &mut PieceWriter,
    mut arriving: mpsc::Receiver<Bytes>,
    report: impl Fn(&PieceWriter),
) -> Result<(), WriteFailure> {
    report(writer);
    while let Some(chunk) = arriving.blocking_recv() {
        writer.write(&chunk)?;
        writer.flush().map_err(WriteFailure::Store)?;
        report(writer);
    }
    Ok(())
}

pub(crate) fn with_storage_needed<P, D>(
    failure: PieceFailure<P, D>,
    needed: impl FnOnce() -> u64,
) -> PieceFailure<P, D> {
    let is_full = |error: &io::Error| error.kind() == io::ErrorKind::StorageFull;
    match failure {
        PieceFailure::Mismatch(PieceMismatch::Commit(error)) | PieceFailure::Store(error)
            if is_full(&error) =>
        {
            PieceFailure::StorageFull { needed: needed() }
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "fetch/tests.rs"]
mod tests;
