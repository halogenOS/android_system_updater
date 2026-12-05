// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The window of the stream: it fetches the pieces of the image of the newest request and of
//! the image after it, and deletes each piece once the images from there on do not need it.
//! Two images and the pieces shared by them bound the disk use, and the fetches continue while
//! the stream waits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;
use std::panic;
use std::sync::Arc;

use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use futures::stream::{self, BoxStream, SelectAll};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinError, JoinSet};

use crate::download::DownloadTally;
use crate::fetch::{ReadableBytes, Restarts, WriterStart, fetch_into_store, with_storage_needed};
use crate::piece::ImageInput;
use crate::plan::PayloadPlan;
use crate::plan::PlannedImage;
use crate::session::SessionContext;
use crate::work::SessionWork;
use crate::{Piece, PieceFailure, SessionFailure};

const WINDOW_IMAGES: usize = 2;

/// The most fetches run by a window at once. A product choice: about the number of connections
/// opened by a browser to one host, enough to fill the bandwidth without overloading the host.
pub(crate) const FETCHES_IN_FLIGHT: usize = 6;

type FetchId = u64;

/// Receives the count of restarts of the fetch of the piece streamed for the image. The count is
/// `None` when the image has no streamed piece or when no fetch of the streamed piece is in
/// flight. When the stream cannot send the bytes read after the reply, it sends this count back
/// in an `UnusableRead`.
pub(crate) type WindowReply = oneshot::Sender<Result<Option<Restarts>, RequestEnd>>;

pub(crate) enum WindowMessage<P, D> {
    Want(ImageRequest),
    Unusable(UnusableRead),
    Fail(SessionFailure<P, D>),
}

pub(crate) struct ImageRequest {
    pub(crate) image: usize,
    pub(crate) through: Through,
    pub(crate) reply: WindowReply,
}

struct ReadRequest {
    restarts_before_check: Option<Restarts>,
    request: ImageRequest,
}

/// A report from a stream: for an operation in a piece missing from the store, the stream read
/// bytes that differ from the signed manifest or failed to read the bytes, so the stream cannot
/// send them. The window sends the reply once the stream can read the operation again. That
/// happens in three cases: the fetch in flight makes the bytes readable, because it started over
/// from byte 0 after the stream read them or because it started after the window sent a reply
/// while no fetch for the piece was in flight; a fetch that starts at byte 0 covers an operation
/// in bytes stored by an earlier fetch; or the stored piece is readable.
pub(crate) struct UnusableRead {
    pub(crate) image: usize,
    pub(crate) piece: Piece,
    pub(crate) operation: Range<u64>,
    pub(crate) restarts: Option<Restarts>,
    pub(crate) reply: WindowReply,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Through {
    /// None: the request only reports where the stream is.
    Nothing,
    Bytes(u64),
    Whole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RequestEnd {
    Superseded,
    SessionFailed,
}

struct FetchDone<P, D> {
    fetch: FetchId,
    piece: Piece,
    result: Result<(), PieceFailure<P, D>>,
}

struct InFlight {
    fetch: FetchId,
    abort: AbortHandle,
    readable: watch::Receiver<ReadableBytes>,
}

pub(crate) struct Window<P, D> {
    context: Arc<SessionContext<P, D>>,
    plan: Arc<PayloadPlan>,
    work: SessionWork,
    position: Option<usize>,
    pending: Vec<ImageRequest>,
    stored: BTreeSet<Piece>,
    queued: VecDeque<Piece>,
    in_flight: BTreeMap<Piece, InFlight>,
    fetches: JoinSet<FetchDone<P, D>>,
    last_fetch: FetchId,
    readable_changes: SelectAll<BoxStream<'static, ()>>,
    failed: bool,
}

impl<P: Send + Sync + 'static, D: Send + Sync + 'static> Window<P, D> {
    pub(crate) async fn run(
        context: Arc<SessionContext<P, D>>,
        plan: Arc<PayloadPlan>,
        work: SessionWork,
        mut requests: mpsc::Receiver<WindowMessage<P, D>>,
        mut downloads: watch::Receiver<DownloadTally>,
    ) {
        let mut window = Self {
            context,
            plan,
            work,
            position: None,
            pending: Vec::new(),
            stored: BTreeSet::new(),
            queued: VecDeque::new(),
            in_flight: BTreeMap::new(),
            fetches: JoinSet::new(),
            last_fetch: 0,
            readable_changes: SelectAll::new(),
            failed: false,
        };
        loop {
            let is_ready: fn(&Self, &ImageRequest) -> bool = tokio::select! {
                message = requests.next() => {
                    match message {
                        Some(WindowMessage::Want(request)) => window.want(request).await,
                        Some(WindowMessage::Unusable(read)) => window.read_again(read).await,
                        Some(WindowMessage::Fail(failure)) => window.fail(failure),
                        None => return,
                    }
                    Self::is_ready
                }
                Some(()) = window.readable_changes.next() => Self::are_bytes_readable,
                Ok(()) = downloads.changed() => {
                    let progress = downloads.borrow_and_update().progress();
                    window.context.listener.on_download_progress(progress);
                    continue;
                }
                Some(joined) = window.fetches.join_next() => {
                    window.handle_finished_fetch(joined);
                    Self::is_ready
                }
            };
            window.answer_ready(is_ready);
        }
    }

    async fn want(&mut self, request: ImageRequest) {
        if self.failed {
            let _stream_gone = request.reply.send(Err(RequestEnd::SessionFailed));
            return;
        }
        let image = request.image;
        let passed_from = self.position.replace(image);
        let (kept, superseded) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|pending| pending.image != image && self.is_in_window(pending.image));
        self.pending = kept;
        for pending in superseded {
            let _stream_gone = pending.reply.send(Err(RequestEnd::Superseded));
        }
        self.pending.push(request);
        if passed_from != Some(image)
            && let Err(failure) = self.refresh(passed_from.unwrap_or(0), image).await
        {
            self.fail(failure);
        }
    }

    async fn read_again(&mut self, read: UnusableRead) {
        let UnusableRead {
            image,
            piece,
            operation,
            restarts,
            reply,
        } = read;
        let through = match self.readable_of(&piece) {
            Some(readable)
                if restarts != Some(readable.restarts) || operation.end > readable.len =>
            {
                Through::Bytes(operation.end)
            }
            Some(readable) if operation.start < readable.resumed_from => {
                self.start_fetch(piece, WriterStart::FromStart);
                Through::Bytes(operation.end)
            }
            Some(_) | None => Through::Whole,
        };
        self.want(ImageRequest {
            image,
            through,
            reply,
        })
        .await;
    }

    fn compute_window_range(&self) -> Range<usize> {
        let images = self.plan.images().len();
        let start = self
            .position
            .map_or(images, |position| position.min(images));
        start..images.min(start + WINDOW_IMAGES)
    }

    fn is_in_window(&self, image: usize) -> bool {
        self.compute_window_range().contains(&image)
    }

    fn window_images(&self) -> &[PlannedImage] {
        &self.plan.images()[self.compute_window_range()]
    }

    fn collect_window_pieces(&self) -> (Vec<Piece>, BTreeSet<Piece>) {
        let mut set = BTreeSet::new();
        let order = self
            .window_images()
            .iter()
            .flat_map(|image| image.input.pieces().iter().copied())
            .filter(|piece| set.insert(*piece))
            .collect();
        (order, set)
    }

    async fn refresh(
        &mut self,
        passed_from: usize,
        position: usize,
    ) -> Result<(), SessionFailure<P, D>> {
        let (order, wanted) = self.collect_window_pieces();
        self.in_flight.retain(|piece, fetch| {
            let keep = wanted.contains(piece);
            if !keep {
                fetch.abort.abort();
            }
            keep
        });
        let passed: Vec<_> = self
            .plan
            .list_pieces_last_used_in(passed_from..position)
            .collect();
        let mut rights = Vec::with_capacity(passed.len());
        for piece in passed {
            let _passed_piece_was_stored = self.stored.remove(&piece);
            rights.push((
                piece,
                self.context.store.acquire_writing_right(piece.sha256).await,
            ));
        }
        let context = Arc::clone(&self.context);
        self.work
            .run(move || {
                for (piece, right) in &rights {
                    context.store.delete(piece, right)?;
                }
                context.pass(rights.into_iter().map(|(piece, _)| piece), &wanted);
                Ok(())
            })
            .await
            .map_err(SessionFailure::Store)?;
        self.queued = order
            .into_iter()
            .filter(|piece| !self.stored.contains(piece) && !self.in_flight.contains_key(piece))
            .collect();
        self.start_fetches();
        Ok(())
    }

    fn start_fetches(&mut self) {
        while self.in_flight.len() < FETCHES_IN_FLIGHT
            && let Some(piece) = self.queued.pop_front()
        {
            self.start_fetch(piece, WriterStart::Resumed);
        }
    }

    fn start_fetch(&mut self, piece: Piece, start: WriterStart) {
        self.last_fetch += 1;
        let fetch = self.last_fetch;
        let context = Arc::clone(&self.context);
        let (progress, readable) = watch::channel(ReadableBytes::default());
        let work = self.work.clone();
        let abort = self.fetches.spawn(async move {
            let result = fetch_into_store(&context, piece, start, Some(progress), &work).await;
            FetchDone {
                fetch,
                piece,
                result,
            }
        });
        self.readable_changes
            .push(build_change_stream(readable.clone()));
        let in_flight = InFlight {
            fetch,
            abort,
            readable,
        };
        if let Some(replaced) = self.in_flight.insert(piece, in_flight) {
            replaced.abort.abort();
        }
    }

    fn is_current(&self, piece: &Piece, fetch: FetchId) -> bool {
        self.in_flight
            .get(piece)
            .is_some_and(|in_flight| in_flight.fetch == fetch)
    }

    fn readable_of(&self, piece: &Piece) -> Option<ReadableBytes> {
        self.in_flight
            .get(piece)
            .map(|in_flight| *in_flight.readable.borrow())
    }

    fn handle_finished_fetch(&mut self, joined: Result<FetchDone<P, D>, JoinError>) {
        let done = match joined.map_err(JoinError::try_into_panic) {
            Ok(done) => done,
            Err(Ok(panic)) => panic::resume_unwind(panic),
            Err(Err(_cancelled_with_the_window_moving_on)) => return,
        };
        if !self.is_current(&done.piece, done.fetch) {
            return;
        }
        let FetchDone { piece, result, .. } = done;
        let _known_to_be_this_fetch = self.in_flight.remove(&piece);
        match result {
            Ok(()) => {
                let _stored_either_way = self.stored.insert(piece);
                self.start_fetches();
            }
            Err(failure) => {
                let failure = with_storage_needed(failure, || self.compute_storage_needed());
                self.fail(SessionFailure::Piece { piece, failure });
            }
        }
    }

    fn compute_storage_needed(&self) -> u64 {
        let (_, pieces) = self.collect_window_pieces();
        let unstored: Vec<Piece> = pieces
            .into_iter()
            .filter(|piece| !self.stored.contains(piece))
            .collect();
        let pieces_left: u64 = unstored
            .iter()
            .map(|piece| piece.size - self.readable_of(piece).map_or(0, |readable| readable.len))
            .sum();
        pieces_left + self.context.compute_scratch_needed(&unstored)
    }

    fn fail(&mut self, failure: SessionFailure<P, D>) {
        if self.failed {
            return;
        }
        self.failed = true;
        self.context.listener.on_failed(failure);
        self.queued.clear();
        for (_, fetch) in std::mem::take(&mut self.in_flight) {
            fetch.abort.abort();
        }
        for pending in self.pending.drain(..) {
            let _stream_gone = pending.reply.send(Err(RequestEnd::SessionFailed));
        }
    }

    fn answer_ready(&mut self, is_ready: fn(&Self, &ImageRequest) -> bool) {
        let pending = std::mem::take(&mut self.pending);
        let (ready, waiting): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .map(|request| ReadRequest {
                restarts_before_check: self.restarts(request.image),
                request,
            })
            .partition(|read| is_ready(self, &read.request));
        self.pending = waiting.into_iter().map(|read| read.request).collect();
        for read in ready {
            let _stream_gone = read.request.reply.send(Ok(read.restarts_before_check));
        }
    }

    fn restarts(&self, image: usize) -> Option<Restarts> {
        let piece = self.streamed_piece(image)?;
        self.readable_of(piece).map(|readable| readable.restarts)
    }

    fn is_ready(&self, request: &ImageRequest) -> bool {
        let Some(image) = self.plan.images().get(request.image) else {
            return true;
        };
        match (&image.input, request.through) {
            (_, Through::Nothing) => true,
            (ImageInput::Streamed(piece), Through::Bytes(_)) => {
                self.stored.contains(piece) || self.are_bytes_readable(request)
            }
            (input, Through::Whole | Through::Bytes(_)) => input
                .pieces()
                .iter()
                .all(|piece| self.stored.contains(piece)),
        }
    }

    /// Whether the fetch of the image streamed for `request` made the bytes awaited by the
    /// request readable. A change of the readable bytes affects only these requests, so the
    /// window checks them without walking the pieces of the other images.
    fn are_bytes_readable(&self, request: &ImageRequest) -> bool {
        match (self.streamed_piece(request.image), request.through) {
            (Some(piece), Through::Bytes(end)) => {
                self.readable_of(piece).map_or(0, |readable| readable.len) >= end
            }
            _ => false,
        }
    }

    fn streamed_piece(&self, image: usize) -> Option<&Piece> {
        match self.plan.images().get(image).map(|image| &image.input) {
            Some(ImageInput::Streamed(piece)) => Some(piece),
            _ => None,
        }
    }
}

fn build_change_stream(readable: watch::Receiver<ReadableBytes>) -> BoxStream<'static, ()> {
    stream::unfold(readable, |mut readable| async move {
        readable.changed().await.ok().map(|()| ((), readable))
    })
    .boxed()
}
