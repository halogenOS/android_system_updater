// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::io;
use std::mem;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};

use futures::FutureExt;
use futures::channel::mpsc;
use futures::future::{AbortHandle, Abortable, BoxFuture};
use sha256::Sha256Digest;
use tokio::sync::watch;

use crate::download::DownloadTally;
use crate::fetch::{WriterStart, fetch_into_store, with_storage_needed};
use crate::offered::OfferedRelease;
use crate::plan::PayloadPlan;
use crate::window::{Window, WindowMessage};
use crate::work::{SessionWork, run_blocking};
use crate::{
    DownloadProgress, Piece, PieceSource, PieceStore, PoisonTolerantMutex, SessionFailure,
};

/// The longest metadata file read by a session into memory: the header, the manifest and the
/// metadata signature of a payload. A product choice of the updater: the most memory spent on
/// the metadata of one payload.
const METADATA_FILE_LIMIT: u64 = 16 * 1024 * 1024;

/// The slots for the requests to the window, besides the slots of the senders. Every stream sends
/// with a sender of its own and waits for the reply before it sends again. Each sender of the
/// channel has a slot of its own, so the requests do not need another slot.
const SHARED_REQUEST_SLOTS: usize = 0;

/// What a session reports about the payload once the payload can be sent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PayloadFacts {
    /// The length of the payload in bytes.
    pub size: u64,
    /// The SHA-256 of the payload.
    pub sha256: Sha256Digest,
    /// The length of the header and the manifest of the payload, `METADATA_SIZE` of
    /// `update_engine`.
    pub metadata_size: u64,
    /// The `DOWNLOAD_RETRY` needed by the payload.
    pub download_retries: i32,
    /// The bytes that the session downloads over the network for the payload: for the metadata
    /// file of the payload and each piece of the plan, counted once, whose first source that has
    /// it fetches over the network, the bytes of it that earlier sessions did not store. Pieces
    /// read on the phone, as from the running slot, and bytes stored by earlier sessions do not
    /// count, so on a phone without stored pieces it is the
    /// [`compute_needed_download_size`](crate::compute_needed_download_size) of the release with
    /// the pieces that the sources on the phone hold.
    pub download_size: u64,
}

/// Where a session reports what happens to it.
pub trait SessionListener<P, D>: Send + Sync {
    /// The payload can be sent.
    fn on_ready(&self, payload: &PayloadFacts);
    /// The try `failed_tries` to fetch `piece` failed with `problem`, and the source tries again.
    fn on_retrying(&self, piece: &Piece, problem: &P, failed_tries: u32);
    /// The session downloaded more of the bytes that it downloads over the network, as
    /// [`DownloadProgress`] counts them. Reports start once the payload can be sent and come from
    /// one task, in order. When bytes arrive faster than the listener takes reports, one report
    /// covers all bytes since the report before.
    fn on_download_progress(&self, progress: DownloadProgress);
    /// The session cannot send the payload, for the reason `failure`.
    fn on_failed(&self, failure: SessionFailure<P, D>);
}

pub(crate) struct SessionContext<P, D> {
    pub(crate) offered: OfferedRelease,
    pub(crate) store: PieceStore,
    pub(crate) sources: Vec<Box<dyn PieceSource<P, D>>>,
    pub(crate) listener: Arc<dyn SessionListener<P, D>>,
    downloads: watch::Sender<DownloadTally>,
    undeleted: PoisonTolerantMutex<BTreeSet<Piece>>,
}

impl<P, D> SessionContext<P, D> {
    pub(crate) fn source_of(&self, piece: &Piece) -> Option<&dyn PieceSource<P, D>> {
        self.source_index_of(piece)
            .map(|index| &*self.sources[index])
    }

    /// Counts the bytes of `piece` that the store now has, `stored_len`, toward the download of
    /// the session. It does nothing for a piece not fetched over the network.
    pub(crate) fn record_stored(&self, piece: &Piece, stored_len: u64) {
        let _changed_or_not = self
            .downloads
            .send_if_modified(|tally| tally.record_stored(piece, stored_len));
    }

    fn source_index_of(&self, piece: &Piece) -> Option<usize> {
        self.sources.iter().position(|source| source.holds(piece))
    }

    pub(crate) fn compute_scratch_needed(&self, pieces: &[Piece]) -> u64 {
        let mut fetched_by: BTreeMap<usize, Vec<Piece>> = BTreeMap::new();
        for piece in pieces {
            if let Some(index) = self.source_index_of(piece) {
                fetched_by.entry(index).or_default().push(*piece);
            }
        }
        fetched_by
            .iter()
            .map(|(index, pieces)| self.sources[*index].compute_scratch_needed(pieces))
            .sum()
    }

    pub(crate) fn pass(&self, passed: impl IntoIterator<Item = Piece>, wanted: &BTreeSet<Piece>) {
        let retried = self.undeleted.with(mem::take);
        let kept: Vec<Piece> = retried
            .into_iter()
            .chain(passed)
            .filter(|piece| !wanted.contains(piece))
            .filter(|piece| self.delete_for(piece).is_err())
            .collect();
        self.undeleted.with(|undeleted| undeleted.extend(kept));
    }

    fn delete_for(&self, piece: &Piece) -> Result<(), FilesKept> {
        let mut kept = false;
        for source in &self.sources {
            if let Err(failure) = source.delete_files_of_passed_piece(piece) {
                log::warn!("a source cannot delete the files stored for a passed piece: {failure}");
                kept = true;
            }
        }
        if kept { Err(FilesKept) } else { Ok(()) }
    }
}

struct FilesKept;

pub(crate) struct Prepared {
    pub(crate) plan: Arc<PayloadPlan>,
    pub(crate) metadata: Vec<u8>,
    pub(crate) facts: PayloadFacts,
}

pub(crate) struct SessionShared<P, D> {
    pub(crate) context: Arc<SessionContext<P, D>>,
    pub(crate) prepared: OnceLock<Prepared>,
    pub(crate) requests: mpsc::Sender<WindowMessage<P, D>>,
}

/// A session that sends the payload of one release, with a store, a window and a listener.
/// Dropping it does not delete the stored pieces, so the next session for the same payload
/// continues from them.
pub struct Session<P, D> {
    pub(crate) shared: Arc<SessionShared<P, D>>,
    run: AbortHandle,
}

/// The work of a session, for the caller to run on a tokio runtime: it fetches the metadata,
/// plans the payload, reports the session ready and then runs its window. Once the session is
/// closed, it ends when the blocking work of the session has ended.
pub struct SessionRun(BoxFuture<'static, ()>);

impl Future for SessionRun {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.0.as_mut().poll(cx)
    }
}

impl<P: Send + Sync + 'static, D: Send + Sync + 'static> Session<P, D> {
    /// A session of the payload of `offered` that fetches pieces from `sources`, in the order
    /// given, into `store`.
    #[must_use]
    pub fn open(
        offered: OfferedRelease,
        store: PieceStore,
        sources: Vec<Box<dyn PieceSource<P, D>>>,
        listener: Arc<dyn SessionListener<P, D>>,
    ) -> (Self, SessionRun) {
        let (requests, received) = mpsc::channel(SHARED_REQUEST_SLOTS);
        let (downloads, download_changes) = watch::channel(DownloadTally::default());
        let shared = Arc::new(SessionShared {
            context: Arc::new(SessionContext {
                offered,
                store,
                sources,
                listener,
                downloads,
                undeleted: PoisonTolerantMutex::default(),
            }),
            prepared: OnceLock::new(),
            requests,
        });
        let (work, work_ended) = SessionWork::new();
        let run_shared = Arc::clone(&shared);
        let serve = async move {
            let context = Arc::clone(&run_shared.context);
            match prepare(&context, &work).await {
                Ok(prepared) => {
                    let plan = Arc::clone(&prepared.plan);
                    let facts = prepared.facts;
                    let _set_only_here = run_shared.prepared.set(prepared);
                    context.listener.on_ready(&facts);
                    Window::run(context, plan, work, received, download_changes).await;
                }
                Err(failure) => context.listener.on_failed(failure),
            }
        };
        let (run, registration) = AbortHandle::new_pair();
        let end_context = Arc::clone(&shared.context);
        let session_run = async move {
            let _ended_or_closed = Abortable::new(serve, registration).await;
            work_ended.wait().await;
            run_blocking(move || end_context.pass([], &BTreeSet::new())).await;
        };
        (Self { shared, run }, SessionRun(session_run.boxed()))
    }
}

impl<P, D> Session<P, D> {
    /// Ends the fetches and the streams of the session, including streams that still use the
    /// session.
    pub fn close(&self) {
        self.run.abort();
    }
}

impl<P, D> Drop for Session<P, D> {
    fn drop(&mut self) {
        self.close();
    }
}

async fn prepare<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    context: &Arc<SessionContext<P, D>>,
    work: &SessionWork,
) -> Result<Prepared, SessionFailure<P, D>> {
    let piece = Piece::from(context.offered.payload().metadata_file);
    if piece.size > METADATA_FILE_LIMIT {
        return Err(SessionFailure::MetadataTooLarge {
            size: piece.size,
            limit: METADATA_FILE_LIMIT,
        });
    }
    let metadata_before = count_network_pieces(context, BTreeSet::from([piece]), work)
        .await
        .map_err(SessionFailure::Store)?;
    fetch_into_store(context, piece, WriterStart::Resumed, None, work)
        .await
        .map_err(|failure| SessionFailure::Piece {
            piece,
            failure: with_storage_needed(failure, || piece.size),
        })?;
    let read = Arc::clone(context);
    let metadata = work
        .run(move || read.store.read_exactly(&piece.sha256, 0, piece.size))
        .await
        .map_err(|source| SessionFailure::PieceUnreadable { piece, source })?;
    let plan = PayloadPlan::new(&context.offered, &metadata, &|piece| {
        context.source_of(piece).is_some()
    })
    .map_err(SessionFailure::Plan)?;
    let mut stored = count_network_pieces(context, plan.list_pieces(), work)
        .await
        .map_err(SessionFailure::Store)?;
    stored.extend(metadata_before);
    let tally = DownloadTally::new(stored).with_stored_whole(&piece);
    let facts = plan.facts().with_download_size(tally.progress().total);
    let _replaced_the_empty_tally = context.downloads.send_replace(tally);
    Ok(Prepared {
        plan: Arc::new(plan),
        metadata,
        facts,
    })
}

/// Each of `pieces` whose first source that has it fetches over the network, with the bytes of
/// it already stored.
async fn count_network_pieces<P: Send + Sync + 'static, D: Send + Sync + 'static>(
    context: &Arc<SessionContext<P, D>>,
    pieces: BTreeSet<Piece>,
    work: &SessionWork,
) -> io::Result<BTreeMap<Piece, u64>> {
    let fetched: Vec<Piece> = pieces
        .into_iter()
        .filter(|piece| {
            context
                .source_of(piece)
                .is_some_and(PieceSource::fetches_over_network)
        })
        .collect();
    let context = Arc::clone(context);
    work.run(move || {
        fetched
            .into_iter()
            .map(|piece| Ok((piece, context.store.stored_len(&piece)?)))
            .collect()
    })
    .await
}

#[cfg(test)]
#[path = "session/tests.rs"]
mod tests;
