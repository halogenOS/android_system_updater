// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use payload_server::{PayloadBody, PayloadServer, ServedPayload, Token};
use release::ReleaseTag;
use sha256::Sha256Digest;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};
use update_core::{DownloadProgress, PayloadFacts, StockHost, run_blocking};

use crate::care_map_file::{apply_care_map_and_clean_pieces, set_care_map};
use crate::join_causes;
use crate::progress_throttle::ProgressThrottle;
use crate::reports::{SessionReporter, SessionReports, open_session_reports, receive_once};
use crate::{LocalFault, Problem, convert_to_signed_count};

/// Opens the sessions that send the payloads of releases.
pub trait SessionOpener: Send + Sync + 'static {
    /// A release offered to the running build.
    type Offered: Send;
    /// The session of the payload of an offered release.
    type Session: PayloadSession;

    /// The release `tag`, read and judged. The payload work drops the returned future when the
    /// payload is closed before the release is read.
    fn read_offered_release(
        &self,
        tag: ReleaseTag,
    ) -> impl Future<Output = Result<Self::Offered, Problem>> + Send;

    /// Opens the session of the payload of `offered`, the release `tag`, allowing stock firmware
    /// downloads only from hosts in `allowed_stock_hosts`. The session reports to `reporter` and
    /// stores the pieces of the payload in `pieces`. The payload work drops the returned future
    /// when the payload is closed or replaced before the session is open, so work that the future
    /// leaves running must not change `pieces` after that.
    fn open(
        &self,
        tag: ReleaseTag,
        offered: Self::Offered,
        allowed_stock_hosts: BTreeSet<StockHost>,
        pieces: &Path,
        reporter: SessionReporter,
    ) -> impl Future<Output = Result<Self::Session, Problem>> + Send;
}

/// The session of an open payload.
pub trait PayloadSession: Send + 'static {
    /// The payload sent by the server from the session.
    type Body: PayloadBody;

    /// The payload of the session, once the session reported `facts`.
    fn build_body(&self, facts: &PayloadFacts) -> Arc<Self::Body>;

    /// The care map of the release for `update_verifier`; none when the release does not have one.
    fn care_map(&self) -> Option<&[u8]>;

    /// Ends the session and waits until its work, blocking work included, has ended, so that
    /// the store used by the session stops changing.
    fn end(&mut self) -> impl Future<Output = ()> + Send;
}

/// What every open payload works with.
pub struct PayloadSetup<O: SessionOpener> {
    /// The opener of the sessions.
    pub opener: O,
    /// The one server of the payloads of the process. It returns 410 Gone to the token of a
    /// closed payload, so that `update_engine` ends its transfer at once.
    pub server: Arc<PayloadServer<<O::Session as PayloadSession>::Body>>,
    /// The folder of the stores of the pieces of payloads.
    pub pieces: PathBuf,
    /// The folder in which `update_verifier` reads the care map of the new slot.
    pub care_map_folder: PathBuf,
}

/// Where the work of a payload reports what happens to the payload.
pub trait PayloadListener: Send + Sync + 'static {
    /// The payload is sent at `location`.
    fn on_ready(&self, location: &PayloadLocation);
    /// A file of the payload failed to arrive `failed_tries` times with `problem` and updaterd
    /// fetches it again.
    fn on_retrying(&self, problem: &Problem, failed_tries: u32);
    /// The payload downloaded more of its bytes, as [`DownloadProgress`] counts them: `total` is
    /// the `download_bytes` of the location. Reports are spaced out so that they do not flood
    /// the listener; the first one and the one of the whole download come at once.
    fn on_progress(&self, progress: DownloadProgress);
    /// The payload cannot be sent. Requests for the payload fail after this call.
    fn on_failed(&self, problem: &Problem);
}

/// Where `update_engine` reads a payload from, and the facts to check the payload against. The
/// sizes fit the signed 64-bit count with which apps read them.
#[derive(Clone, Debug)]
pub struct PayloadLocation {
    /// The address of the payload.
    pub url: String,
    /// The size of the payload in bytes, `FILE_SIZE` of `update_engine`.
    pub size: i64,
    /// The SHA-256 of the payload, `FILE_HASH` of `update_engine` in Base64.
    pub sha256: Sha256Digest,
    /// The SHA-256 of the payload metadata (`METADATA_HASH` of `update_engine` in Base64), present
    /// when streaming a remote OTA ZIP payload.
    pub metadata_hash: Option<Sha256Digest>,
    /// The size of the header and the manifest of the payload, `METADATA_SIZE` of
    /// `update_engine`.
    pub metadata_size: i64,
    /// The token whose authorization is the value of the `Authorization` header field of the
    /// requests, `AUTHORIZATION` of `update_engine`.
    pub token: Token,
    /// The retries of a stalled transfer, `DOWNLOAD_RETRY` of `update_engine`.
    pub download_retries: i32,
    /// The bytes that updaterd downloads for the payload, as
    /// [`PayloadFacts::download_size`] counts them.
    pub download_bytes: i64,
}

impl PayloadLocation {
    fn of(facts: &PayloadFacts, url: String, token: Token) -> Result<Self, Problem> {
        Ok(Self {
            url,
            size: convert_to_signed_count(facts.size).map_err(Problem::ReleaseInvalid)?,
            sha256: facts.sha256,
            metadata_hash: None,
            metadata_size: convert_to_signed_count(facts.metadata_size)
                .map_err(Problem::ReleaseInvalid)?,
            token,
            download_retries: facts.download_retries,
            download_bytes: convert_to_signed_count(facts.download_size)
                .map_err(Problem::ReleaseInvalid)?,
        })
    }
}

/// A payload sent by the server until it is closed or applied, or this handle is dropped.
pub struct OpenPayload {
    ender: PayloadEnder,
    runtime: Handle,
}

/// A way to end an open payload from code that does not have the `OpenPayload`.
#[derive(Clone)]
pub struct PayloadEnder(mpsc::Sender<EndRequest>);

#[derive(Clone, Copy)]
pub(crate) enum Ending {
    Closed,
    Applied,
}

/// Why a payload did not end as applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndFailure {
    /// The payload is not sent: it was never sent, or it was closed or applied before.
    NotServing,
    /// updaterd cannot do its work on this phone, as when the care map cannot be written.
    LocalFault(LocalFault),
}

pub(crate) struct EndRequest {
    pub(crate) ending: Ending,
    pub(crate) reply: oneshot::Sender<Result<(), EndFailure>>,
}

pub(crate) fn open_payload_with_task<F>(
    runtime: Handle,
    run: impl FnOnce(mpsc::Receiver<EndRequest>) -> F,
) -> OpenPayload
where
    F: Future<Output = ()> + Send + 'static,
{
    let (ends, requests) = mpsc::channel(1);
    let _ends_with_the_payload = runtime.spawn(run(requests));
    OpenPayload {
        ender: PayloadEnder(ends),
        runtime,
    }
}

impl OpenPayload {
    /// Opens the payload of the release `tag`, allowing stock firmware downloads only from hosts
    /// in `allowed_stock_hosts`, reported to `listener`, once the payload of `previous` has ended.
    /// Its work runs on `runtime` until the payload ends, and then drops `dropped_at_end`.
    pub fn open<O: SessionOpener>(
        runtime: Handle,
        setup: Arc<PayloadSetup<O>>,
        tag: ReleaseTag,
        allowed_stock_hosts: BTreeSet<StockHost>,
        listener: Arc<dyn PayloadListener>,
        previous: Option<PayloadEnder>,
        dropped_at_end: impl Send + 'static,
    ) -> Self {
        let work = PayloadWork { setup, listener };
        open_payload_with_task(runtime, move |requests| async move {
            work.run(tag, allowed_stock_hosts, previous, requests).await;
            drop(dropped_at_end);
        })
    }

    /// The handle that ends this payload.
    #[must_use]
    pub fn ender(&self) -> PayloadEnder {
        self.ender.clone()
    }

    /// Closes the payload and waits until it is closed. It blocks, so it runs outside the
    /// runtime.
    pub fn close(&self) {
        let _ended_before = self.runtime.block_on(self.ender.end(Ending::Closed));
    }

    /// Ends the payload as applied by `update_engine` and waits until it has ended. It blocks,
    /// so it runs outside the runtime.
    ///
    /// # Errors
    ///
    /// Fails when the payload is not sent, and when the care map cannot be written.
    pub fn applied(&self) -> Result<(), EndFailure> {
        self.runtime.block_on(self.ender.end(Ending::Applied))
    }
}

impl Drop for OpenPayload {
    fn drop(&mut self) {
        let (reply, _not_awaited) = oneshot::channel();
        let _ending_already = self.ender.0.try_send(EndRequest {
            ending: Ending::Closed,
            reply,
        });
    }
}

impl PayloadEnder {
    /// Closes the payload and waits until its work has ended.
    pub async fn close(&self) {
        let _ended_before = self.end(Ending::Closed).await;
    }

    async fn end(&self, ending: Ending) -> Result<(), EndFailure> {
        let (reply, ended) = oneshot::channel();
        self.0
            .send(EndRequest { ending, reply })
            .await
            .map_err(|_ended_before| EndFailure::NotServing)?;
        ended
            .await
            .map_err(|_ended_before| EndFailure::NotServing)?
    }
}

struct Served<S: PayloadSession> {
    session: S,
    payload: ServedPayload<S::Body>,
}

enum Phase<S: PayloadSession> {
    Preparing(S),
    Serving(S, ServedPayload<S::Body>),
    Failed(Option<Served<S>>),
}

impl<S: PayloadSession> Phase<S> {
    async fn end_session(self) -> Option<Served<S>> {
        match self {
            Self::Preparing(mut session) => {
                session.end().await;
                None
            }
            Self::Serving(mut session, payload) => {
                session.end().await;
                Some(Served { session, payload })
            }
            Self::Failed(served) => served,
        }
    }

    fn is_serving(&self) -> bool {
        matches!(self, Self::Serving(..))
    }
}

struct PayloadWork<O: SessionOpener> {
    setup: Arc<PayloadSetup<O>>,
    listener: Arc<dyn PayloadListener>,
}

impl<O: SessionOpener> PayloadWork<O> {
    async fn run(
        self,
        tag: ReleaseTag,
        allowed_stock_hosts: BTreeSet<StockHost>,
        previous: Option<PayloadEnder>,
        mut ends: mpsc::Receiver<EndRequest>,
    ) {
        if let Some(previous) = previous {
            let _ended_before = previous.end(Ending::Closed).await;
        }
        let offered = tokio::select! {
            offered = self.setup.opener.read_offered_release(tag) => offered,
            request = ends.recv() => return self.answer(request, None).await,
        };
        let (reporter, mut reports) = open_session_reports();
        let mut throttle = ProgressThrottle::default();
        let opened = tokio::select! {
            opened = self.open(tag, offered, allowed_stock_hosts, reporter) => opened,
            request = ends.recv() => return self.answer(request, None).await,
        };
        let mut phase = match opened {
            Ok(session) => Phase::Preparing(session),
            Err(problem) => {
                self.listener.on_failed(&problem);
                Phase::Failed(None)
            }
        };
        let request = loop {
            tokio::select! {
                request = ends.recv() => break request,
                Some(facts) = receive_once(&mut reports.ready) => {
                    phase = self.clear_care_map_and_serve(phase, &facts).await;
                }
                Some(problem) = receive_once(&mut reports.failed) => {
                    phase = self.fail(phase, &problem).await;
                }
                Ok(()) = reports.retrying.changed() => self.report_retry(&mut reports),
                Ok(()) = reports.progress.changed(), if phase.is_serving() => {
                    self.offer_progress(&mut reports, &mut throttle);
                }
                () = sleep_until(throttle.release_time().unwrap_or_else(Instant::now)),
                    if phase.is_serving() && throttle.release_time().is_some() =>
                {
                    self.report_progress(throttle.release(Instant::now()));
                }
                failure = self.setup.server.wait_until_stopped(), if phase.is_serving() => {
                    log::error!("the payload server stopped: {}", join_causes(&*failure));
                    let problem = Problem::LocalFault(LocalFault::ServingFails);
                    phase = self.fail(phase, &problem).await;
                }
            }
        };
        let served = phase.end_session().await;
        self.answer(request, served).await;
    }

    async fn open(
        &self,
        tag: ReleaseTag,
        offered: Result<O::Offered, Problem>,
        allowed_stock_hosts: BTreeSet<StockHost>,
        reporter: SessionReporter,
    ) -> Result<O::Session, Problem> {
        self.setup
            .opener
            .open(
                tag,
                offered?,
                allowed_stock_hosts,
                &self.setup.pieces,
                reporter,
            )
            .await
    }

    fn offer_progress(&self, reports: &mut SessionReports, throttle: &mut ProgressThrottle) {
        let progress = *reports.progress.borrow_and_update();
        self.report_progress(
            progress.and_then(|progress| throttle.offer(progress, Instant::now())),
        );
    }

    fn report_progress(&self, progress: Option<DownloadProgress>) {
        if let Some(progress) = progress {
            self.listener.on_progress(progress);
        }
    }

    fn report_retry(&self, reports: &mut SessionReports) {
        if let Some(retry) = &*reports.retrying.borrow_and_update() {
            self.listener
                .on_retrying(&retry.problem, retry.failed_tries);
        }
    }

    async fn clear_care_map_and_serve(
        &self,
        phase: Phase<O::Session>,
        facts: &PayloadFacts,
    ) -> Phase<O::Session> {
        let Phase::Preparing(session) = phase else {
            return phase;
        };
        let ready = async {
            self.clear_care_map().await?;
            let token = Token::draw().map_err(|failure| {
                log::error!("the server cannot draw a token: {}", join_causes(&failure));
                Problem::LocalFault(LocalFault::ServingFails)
            })?;
            PayloadLocation::of(facts, self.setup.server.payload_uri().to_string(), token)
        };
        match ready.await {
            Ok(location) => {
                let payload = self
                    .setup
                    .server
                    .serve(session.build_body(facts), location.token.clone());
                self.listener.on_ready(&location);
                Phase::Serving(session, payload)
            }
            Err(problem) => self.fail(Phase::Preparing(session), &problem).await,
        }
    }

    async fn clear_care_map(&self) -> Result<(), Problem> {
        let folder = self.setup.care_map_folder.clone();
        run_blocking(move || set_care_map(&folder, None))
            .await
            .map_err(|failure| {
                log::error!(
                    "the care map of an earlier update cannot be deleted: {}",
                    join_causes(&failure)
                );
                Problem::LocalFault(LocalFault::StorageFails)
            })
    }

    async fn fail(&self, phase: Phase<O::Session>, problem: &Problem) -> Phase<O::Session> {
        match &phase {
            Phase::Preparing(_) => {}
            Phase::Serving(_, payload) => payload.fail(),
            Phase::Failed(_) => return phase,
        }
        let served = phase.end_session().await;
        self.listener.on_failed(problem);
        Phase::Failed(served)
    }

    async fn answer(&self, request: Option<EndRequest>, served: Option<Served<O::Session>>) {
        let Some(EndRequest { ending, reply }) = request else {
            return;
        };
        let ended = match (ending, served) {
            (Ending::Closed, _closed_when_dropped) => Ok(()),
            (Ending::Applied, Some(served)) => self.apply(served).await,
            (Ending::Applied, None) => Err(EndFailure::NotServing),
        };
        let _caller_gone = reply.send(ended);
    }

    async fn apply(&self, served: Served<O::Session>) -> Result<(), EndFailure> {
        let Served { session, payload } = served;
        drop(payload);
        let care_map = session.care_map().map(<[u8]>::to_vec);
        apply_care_map_and_clean_pieces(
            self.setup.care_map_folder.clone(),
            self.setup.pieces.clone(),
            care_map,
        )
        .await
        .map_err(EndFailure::LocalFault)
    }
}

#[cfg(test)]
#[path = "lifecycle/tests.rs"]
mod tests;
