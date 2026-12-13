// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Direct HTTPS streaming of `payload.bin` from a remote OTA ZIP archive through the process
//! loopback [`PayloadServer`], without buffering the archive on disk.

use std::error::Error;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use byte_range::ByteSpan;
use futures::StreamExt;
use http::StatusCode;
use http::header::{CONTENT_RANGE, ETAG};
use payload_server::{ClientLeft, PayloadBody, PayloadServer, ResponseOut, ServedPayload, Token};
use release::ReleaseName;
use release_sources::{
    Host, HostProblem, HostRequest, HttpHost, PinnedCertificate, RedactedAddress,
    RemoteOtaInspection, RemoteOtaInvalid, RemoteOtaPackage, RequestFailure, draw_pause_spread,
    inspect_remote_ota_zip, parse_https_url,
};
use sha256::Sha256Digest;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};
use transfer_retry::{TransferFailure, pause_before_retry};
use update_core::{DEFAULT_DOWNLOAD_RETRIES, DownloadProgress, PoisonTolerantMutex, run_blocking};
use url::Url;

use crate::care_map_file::set_care_map;
use crate::lifecycle::{EndRequest, Ending, open_payload_with_task};
use crate::problem::{HostAnswer, HostFault, convert_to_signed_count};
use crate::progress_throttle::ProgressThrottle;
use crate::reports::{SessionReporter, SessionReports, open_session_reports, receive_once};
use crate::served_body::ServedBody;
use crate::{
    EndFailure, LocalFault, OpenPayload, PayloadEnder, PayloadListener, PayloadLocation, Problem,
    join_causes,
};

type BodyStream = futures::stream::BoxStream<'static, Result<bytes::Bytes, TransferFailure>>;

struct ValidatedChunk {
    body: BodyStream,
    end: u64,
}
/// Why a [`RemoteZipBody`] stopped before the end of its requested range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RemoteZipStop {
    /// The client stopped reading the response.
    ClientLeft,
    /// The payload session was closed.
    SessionClosed,
    /// The upstream transfer failed fatally and reported the problem to the listener.
    SessionFailed,
}

impl fmt::Display for RemoteZipStop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ClientLeft => "the client stopped reading the response",
            Self::SessionClosed => "the remote payload session is closed",
            Self::SessionFailed => "the remote payload transfer failed",
        })
    }
}

impl Error for RemoteZipStop {}

/// Streams `payload.bin` byte ranges directly from a remote OTA ZIP archive over HTTP `Range`
/// requests, retrying transient failures from the exact last delivered offset.
pub(crate) struct RemoteZipBody {
    runtime: Handle,
    host: Arc<dyn Host>,
    url: Url,
    archive_size: u64,
    payload_offset: u64,
    payload_size: u64,
    expected_etag: PoisonTolerantMutex<Option<String>>,
    reporter: Arc<SessionReporter>,
    closed: watch::Receiver<bool>,
    max_delivered: AtomicU64,
}

impl RemoteZipBody {
    pub(crate) fn write_range_to<E>(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<E>,
    ) -> Result<(), RemoteZipStop> {
        self.runtime.block_on(self.stream_range(range, out))
    }

    async fn stream_range<E>(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<E>,
    ) -> Result<(), RemoteZipStop> {
        let mut cursor = range.start;
        let mut failed_tries = 0_u32;
        let mut closed = self.closed.clone();

        while cursor < range.end {
            if *closed.borrow() {
                return Err(RemoteZipStop::SessionClosed);
            }
            let Some(remote_start) = self.payload_offset.checked_add(cursor) else {
                self.report_host_differs(HostAnswer::OtherRange);
                return Err(RemoteZipStop::SessionFailed);
            };
            let Some(remote_end) = self.payload_offset.checked_add(range.end) else {
                self.report_host_differs(HostAnswer::OtherRange);
                return Err(RemoteZipStop::SessionFailed);
            };
            let remote_range = remote_start..remote_end;

            let response = match self.fetch_response(&remote_range, out, &mut closed).await? {
                Ok(response) => response,
                Err(failure) => {
                    failed_tries = failed_tries.saturating_add(1);
                    self.wait_or_fail_retry(failure, failed_tries, out, &mut closed)
                        .await?;
                    continue;
                }
            };

            let mut chunk = match self.validate_response(response, &remote_range, cursor)? {
                Ok(validated) => validated,
                Err(failure) => {
                    failed_tries = failed_tries.saturating_add(1);
                    self.wait_or_fail_retry(failure, failed_tries, out, &mut closed)
                        .await?;
                    continue;
                }
            };

            let stream_failure = self
                .forward_chunks(
                    &mut chunk.body,
                    &mut cursor,
                    chunk.end,
                    out,
                    &mut closed,
                    &mut failed_tries,
                )
                .await?;
            if let Some(failure) = stream_failure {
                failed_tries = failed_tries.saturating_add(1);
                self.wait_or_fail_retry(failure, failed_tries, out, &mut closed)
                    .await?;
            }
        }
        Ok(())
    }

    async fn fetch_response<E>(
        &self,
        remote_range: &Range<u64>,
        out: &ResponseOut<E>,
        closed: &mut watch::Receiver<bool>,
    ) -> Result<Result<release_sources::HostResponse, TransferFailure>, RemoteZipStop> {
        let request = HostRequest {
            range: Some(remote_range.clone()),
            ..HostRequest::remote_file(&self.url)
        };
        let result = tokio::select! {
            biased;
            () = wait_until_closed(closed) => return Err(RemoteZipStop::SessionClosed),
            ClientLeft = out.wait_until_left() => return Err(RemoteZipStop::ClientLeft),
            response = self.host.get(request) => response,
        };
        match result {
            Ok(response) => Ok(Ok(response)),
            Err(RequestFailure::Transfer(failure)) => Ok(Err(failure)),
            Err(RequestFailure::HostNotAllowed(_)) => Ok(Err(TransferFailure::ClientRefused)),
        }
    }

    fn validate_response(
        &self,
        response: release_sources::HostResponse,
        remote_range: &Range<u64>,
        cursor: u64,
    ) -> Result<Result<ValidatedChunk, TransferFailure>, RemoteZipStop> {
        match response.status {
            StatusCode::PARTIAL_CONTENT => {
                let Some((span, total)) = response
                    .headers
                    .get(CONTENT_RANGE)
                    .and_then(ByteSpan::parse_content_range_with_length)
                else {
                    self.report_host_differs(HostAnswer::OtherRange);
                    return Err(RemoteZipStop::SessionFailed);
                };
                let sent = span.range();
                if sent.start != remote_range.start || sent.end > remote_range.end {
                    self.report_host_differs(HostAnswer::OtherRange);
                    return Err(RemoteZipStop::SessionFailed);
                }
                if total != Some(self.archive_size) {
                    log::warn!(
                        "remote OTA size changed during streaming from {}",
                        RedactedAddress::origin_of(&self.url)
                    );
                    self.report_host_differs(HostAnswer::OtherBytes);
                    return Err(RemoteZipStop::SessionFailed);
                }
                let actual_etag = response
                    .headers
                    .get(ETAG)
                    .and_then(|value| value.to_str().ok());
                let etag_ok =
                    self.expected_etag
                        .with(|expected| match (expected.as_deref(), actual_etag) {
                            (Some(expected_tag), Some(actual)) => actual == expected_tag,
                            (Some(_), None) => false,
                            (None, Some(appeared)) => {
                                *expected = Some(appeared.to_owned());
                                true
                            }
                            (None, None) => true,
                        });
                if !etag_ok {
                    log::warn!(
                        "remote OTA ETag changed during streaming from {}",
                        RedactedAddress::origin_of(&self.url)
                    );
                    self.report_host_differs(HostAnswer::OtherBytes);
                    return Err(RemoteZipStop::SessionFailed);
                }
                let chunk_payload_end = cursor + (sent.end - sent.start);
                Ok(Ok(ValidatedChunk {
                    body: response.body,
                    end: chunk_payload_end,
                }))
            }
            StatusCode::OK => {
                self.report_host_differs(HostAnswer::OtherRange);
                Err(RemoteZipStop::SessionFailed)
            }
            status => Ok(Err(TransferFailure::of_response(status, &response.headers))),
        }
    }

    async fn forward_chunks<E>(
        &self,
        body: &mut futures::stream::BoxStream<'static, Result<bytes::Bytes, TransferFailure>>,
        cursor: &mut u64,
        chunk_end: u64,
        out: &mut ResponseOut<E>,
        closed: &mut watch::Receiver<bool>,
        failed_tries: &mut u32,
    ) -> Result<Option<TransferFailure>, RemoteZipStop> {
        while *cursor < chunk_end {
            let next = tokio::select! {
                biased;
                () = wait_until_closed(closed) => return Err(RemoteZipStop::SessionClosed),
                ClientLeft = out.wait_until_left() => return Err(RemoteZipStop::ClientLeft),
                chunk = body.next() => chunk,
            };
            let Some(chunk) = next else {
                return Ok(Some(TransferFailure::Connection));
            };
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(failure) => return Ok(Some(failure)),
            };
            let take = byte_io::clamp_len(chunk_end - *cursor, chunk.len());
            if take == 0 {
                continue;
            }
            let slice = chunk.slice(..take);
            tokio::select! {
                biased;
                () = wait_until_closed(closed) => return Err(RemoteZipStop::SessionClosed),
                sent = out.send_async(slice) => {
                    if sent.is_err() {
                        return Err(RemoteZipStop::ClientLeft);
                    }
                }
            }
            *cursor += byte_io::to_len(take);
            *failed_tries = 0;
            let reached = (*cursor).min(self.payload_size);
            let previous = self.max_delivered.fetch_max(reached, Ordering::Relaxed);
            if reached > previous {
                self.reporter.report_progress(DownloadProgress {
                    downloaded: reached,
                    total: self.payload_size,
                });
            }
        }
        Ok(None)
    }

    async fn wait_or_fail_retry<E>(
        &self,
        failure: TransferFailure,
        failed_tries: u32,
        out: &ResponseOut<E>,
        closed: &mut watch::Receiver<bool>,
    ) -> Result<(), RemoteZipStop> {
        let now = SystemTime::now();
        let problem = HostProblem::origin_only(&self.url, failure);
        let Some(pause) = pause_before_retry(&problem.failure, failed_tries, now) else {
            log::error!(
                "remote payload transfer from {} refused: {}",
                problem.address,
                join_causes(&problem)
            );
            self.reporter
                .report_failure(Problem::of_refused(&problem, now));
            return Err(RemoteZipStop::SessionFailed);
        };
        let Ok(spread) = draw_pause_spread() else {
            self.reporter
                .report_failure(Problem::LocalFault(LocalFault::ServingFails));
            return Err(RemoteZipStop::SessionFailed);
        };
        log::warn!(
            "remote payload range from {} failed {failed_tries} times, retrying: {}",
            problem.address,
            join_causes(&problem)
        );
        self.reporter
            .report_retrying(Problem::of_retried(&problem, now), failed_tries);
        tokio::select! {
            biased;
            () = wait_until_closed(closed) => Err(RemoteZipStop::SessionClosed),
            ClientLeft = out.wait_until_left() => Err(RemoteZipStop::ClientLeft),
            () = tokio::time::sleep(pause.pick(spread)) => Ok(()),
        }
    }

    fn report_host_differs(&self, answer: HostAnswer) {
        self.reporter
            .report_failure(Problem::HostDiffers(HostFault {
                address: RedactedAddress::origin_of(&self.url),
                answer,
            }));
    }
}

impl PayloadBody for RemoteZipBody {
    type Stop = RemoteZipStop;

    fn size(&self) -> u64 {
        self.payload_size
    }

    fn write_range(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<Self::Stop>,
    ) -> Result<(), Self::Stop> {
        self.write_range_to(range, out)
    }
}

/// Parameters for opening a remote OTA ZIP payload over HTTPS.
pub struct RemoteUrlRequest {
    /// The `https://` URL of the remote OTA ZIP archive.
    pub url: String,
    /// Optional user-accepted DER-encoded leaf certificate pinned strictly to the URL's origin.
    pub accepted_cert_der: Option<Vec<u8>>,
    /// The SHA-256 digest of `payload.bin` verified during inspection.
    pub expected_file_hash: Sha256Digest,
}

impl fmt::Debug for RemoteUrlRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteUrlRequest")
            .field("url", &"<redacted>")
            .field("has_accepted_cert", &self.accepted_cert_der.is_some())
            .field("expected_file_hash", &self.expected_file_hash)
            .finish()
    }
}

/// Shared runtime setup for inspecting and streaming remote OTA ZIP URLs.
pub struct RemoteUrlSetup {
    device: ReleaseName,
    base_host: Arc<HttpHost>,
    server: Arc<PayloadServer<ServedBody>>,
    care_map_folder: PathBuf,
}

impl RemoteUrlSetup {
    /// Creates a setup using `base_host` (with platform trust roots), `server`, and
    /// `care_map_folder` for `device`.
    #[must_use]
    pub fn new(
        device: ReleaseName,
        base_host: Arc<HttpHost>,
        server: Arc<PayloadServer<ServedBody>>,
        care_map_folder: PathBuf,
    ) -> Self {
        Self {
            device,
            base_host,
            server,
            care_map_folder,
        }
    }

    /// Inspects `raw_url` using `base_host`, or an origin-pinned host when `accepted_cert_der` is
    /// non-empty.
    ///
    /// # Errors
    ///
    /// Fails with [`LocalFault::TlsSetupFails`] if building the pinned TLS client fails.
    pub async fn inspect_url(
        &self,
        raw_url: &str,
        accepted_cert_der: Option<&[u8]>,
    ) -> Result<RemoteOtaInspection, LocalFault> {
        let host = match self.build_host_for_url(raw_url, accepted_cert_der)? {
            HostSelection::Host(host) => host,
            HostSelection::Invalid(reason) => return Ok(RemoteOtaInspection::Invalid(reason)),
            HostSelection::Problem(problem) => return Ok(RemoteOtaInspection::Problem(problem)),
        };
        Ok(inspect_remote_ota_zip(host.as_ref(), raw_url, self.device.as_str()).await)
    }

    /// Opens a streaming remote OTA payload on the loopback [`PayloadServer`] once `previous` has
    /// closed, verifying `request.expected_file_hash` before serving.
    pub fn open_url_payload(
        self: &Arc<Self>,
        runtime: Handle,
        request: RemoteUrlRequest,
        listener: Arc<dyn PayloadListener>,
        previous: Option<PayloadEnder>,
        dropped_at_end: impl Send + 'static,
    ) -> OpenPayload {
        let setup = Arc::clone(self);
        let work_runtime = runtime.clone();
        open_payload_with_task(runtime, move |ends| async move {
            let RemoteUrlRequest {
                url: raw_url,
                accepted_cert_der,
                expected_file_hash,
            } = request;
            let host_selection = setup.build_host_for_url(&raw_url, accepted_cert_der.as_deref());
            let work = RemoteUrlWork {
                runtime: work_runtime,
                server: Arc::clone(&setup.server),
                care_map_folder: setup.care_map_folder.clone(),
                device: setup.device.as_str().to_owned(),
                listener,
            };
            work.run(raw_url, host_selection, expected_file_hash, previous, ends)
                .await;
            drop(dropped_at_end);
        })
    }

    fn build_host_for_url(
        &self,
        raw_url: &str,
        accepted_cert_der: Option<&[u8]>,
    ) -> Result<HostSelection, LocalFault> {
        let url = match parse_https_url(raw_url) {
            Ok(url) => url,
            Err(reason) => return Ok(HostSelection::Invalid(reason)),
        };
        match accepted_cert_der.filter(|der| !der.is_empty()) {
            None => {
                let concrete = Arc::clone(&self.base_host);
                Ok(HostSelection::Host(concrete))
            }
            Some(der) => {
                let Ok(pinned) = PinnedCertificate::for_url(&url, der.to_vec()) else {
                    return Ok(HostSelection::Problem(HostProblem::origin_only(
                        &url,
                        TransferFailure::ClientRefused,
                    )));
                };
                let pinned_host = self.base_host.with_pinned(pinned).map_err(|failure| {
                    log::error!(
                        "the pinned TLS client cannot be built: {}",
                        join_causes(&failure)
                    );
                    LocalFault::TlsSetupFails
                })?;
                Ok(HostSelection::Host(Arc::new(pinned_host)))
            }
        }
    }
}

enum HostSelection {
    Host(Arc<dyn Host>),
    Invalid(RemoteOtaInvalid),
    Problem(HostProblem),
}

struct ActiveRemote {
    payload: ServedPayload<ServedBody>,
    care_map: Option<Vec<u8>>,
    close_body: watch::Sender<bool>,
}

impl ActiveRemote {
    fn close_stream(&self) {
        let _already_closed = self.close_body.send_replace(true);
    }
}

struct RemoteUrlWork {
    runtime: Handle,
    server: Arc<PayloadServer<ServedBody>>,
    care_map_folder: PathBuf,
    device: String,
    listener: Arc<dyn PayloadListener>,
}

impl RemoteUrlWork {
    async fn run(
        self,
        raw_url: String,
        host_selection: Result<HostSelection, LocalFault>,
        expected_file_hash: Sha256Digest,
        previous: Option<PayloadEnder>,
        mut ends: mpsc::Receiver<EndRequest>,
    ) {
        if let Some(previous) = previous {
            previous.close().await;
        }
        let host = match host_selection {
            Ok(HostSelection::Host(host)) => host,
            Ok(HostSelection::Invalid(reason)) => {
                self.listener.on_failed(&Problem::of_remote_invalid(reason));
                return answer_end(ends.recv().await, None, &self.care_map_folder).await;
            }
            Ok(HostSelection::Problem(problem)) => {
                self.listener
                    .on_failed(&Problem::of_host_transfer(&problem, SystemTime::now()));
                return answer_end(ends.recv().await, None, &self.care_map_folder).await;
            }
            Err(fault) => {
                self.listener.on_failed(&Problem::LocalFault(fault));
                return answer_end(ends.recv().await, None, &self.care_map_folder).await;
            }
        };
        let url = match parse_https_url(&raw_url) {
            Ok(url) => url,
            Err(reason) => {
                self.listener.on_failed(&Problem::of_remote_invalid(reason));
                return answer_end(ends.recv().await, None, &self.care_map_folder).await;
            }
        };

        let inspected = tokio::select! {
            inspected = inspect_remote_ota_zip(host.as_ref(), &raw_url, &self.device) => inspected,
            request = ends.recv() => return answer_end(request, None, &self.care_map_folder).await,
        };
        let package = match verify_inspected_package(inspected, &url, expected_file_hash) {
            Ok(package) => package,
            Err(problem) => {
                self.listener.on_failed(&problem);
                return answer_end(ends.recv().await, None, &self.care_map_folder).await;
            }
        };

        let (reporter, mut reports) = open_session_reports();
        let reporter = Arc::new(reporter);
        let mut active = match self.prepare_and_serve(host, url, package, reporter).await {
            Ok(active) => Some(active),
            Err(problem) => {
                self.listener.on_failed(&problem);
                None
            }
        };

        let mut throttle = ProgressThrottle::default();
        let request = loop {
            let serving = active.is_some();
            tokio::select! {
                request = ends.recv() => break request,
                Some(problem) = receive_once(&mut reports.failed), if serving => {
                    if let Some(current) = active.take() {
                        current.payload.fail();
                        current.close_stream();
                    }
                    self.listener.on_failed(&problem);
                }
                Ok(()) = reports.retrying.changed(), if serving => {
                    report_retry(&mut reports, self.listener.as_ref());
                }
                Ok(()) = reports.progress.changed(), if serving => {
                    offer_progress(&mut reports, &mut throttle, self.listener.as_ref());
                }
                () = sleep_until(throttle.release_time().unwrap_or_else(Instant::now)),
                    if serving && throttle.release_time().is_some() =>
                {
                    if let Some(progress) = throttle.release(Instant::now()) {
                        self.listener.on_progress(progress);
                    }
                }
                failure = self.server.wait_until_stopped(), if serving => {
                    log::error!("the payload server stopped: {}", join_causes(&*failure));
                    if let Some(current) = active.take() {
                        current.payload.fail();
                        current.close_stream();
                    }
                    self.listener.on_failed(&Problem::LocalFault(LocalFault::ServingFails));
                }
            }
        };
        if let Some(current) = &active {
            current.close_stream();
        }
        answer_end(request, active, &self.care_map_folder).await;
    }

    async fn prepare_and_serve(
        &self,
        host: Arc<dyn Host>,
        url: Url,
        package: Box<RemoteOtaPackage>,
        reporter: Arc<SessionReporter>,
    ) -> Result<ActiveRemote, Problem> {
        let folder = self.care_map_folder.clone();
        run_blocking(move || set_care_map(&folder, None))
            .await
            .map_err(|failure| {
                log::error!(
                    "the care map of an earlier update cannot be deleted: {}",
                    join_causes(&failure)
                );
                Problem::LocalFault(LocalFault::StorageFails)
            })?;
        let token = Token::draw().map_err(|failure| {
            log::error!("the server cannot draw a token: {}", join_causes(&failure));
            Problem::LocalFault(LocalFault::ServingFails)
        })?;
        let size =
            convert_to_signed_count(package.payload_size).map_err(Problem::ReleaseInvalid)?;
        let metadata_size =
            convert_to_signed_count(package.metadata_size).map_err(Problem::ReleaseInvalid)?;
        let location = PayloadLocation {
            url: self.server.payload_uri().to_string(),
            size,
            sha256: package.file_hash,
            metadata_hash: Some(package.metadata_hash),
            metadata_size,
            token: token.clone(),
            download_retries: DEFAULT_DOWNLOAD_RETRIES,
            download_bytes: size,
        };
        let (close_body, closed) = watch::channel(false);
        let body = RemoteZipBody {
            runtime: self.runtime.clone(),
            host,
            url,
            archive_size: package.archive_size,
            payload_offset: package.payload_offset,
            payload_size: package.payload_size,
            expected_etag: PoisonTolerantMutex::new(package.etag),
            reporter,
            closed,
            max_delivered: AtomicU64::new(0),
        };
        let payload = self
            .server
            .serve(Arc::new(ServedBody::remote_zip(body)), token);
        self.listener.on_ready(&location);
        Ok(ActiveRemote {
            payload,
            care_map: package.care_map,
            close_body,
        })
    }
}

fn verify_inspected_package(
    inspected: RemoteOtaInspection,
    url: &Url,
    expected_file_hash: Sha256Digest,
) -> Result<Box<RemoteOtaPackage>, Problem> {
    let package = match inspected {
        RemoteOtaInspection::Ready(package) => package,
        RemoteOtaInspection::UntrustedCertificate { .. } => {
            return Err(Problem::Refused(HostFault {
                address: RedactedAddress::origin_of(url),
                answer: HostAnswer::ClientRefused,
            }));
        }
        RemoteOtaInspection::Invalid(reason) => return Err(Problem::of_remote_invalid(reason)),
        RemoteOtaInspection::Problem(problem) => {
            return Err(Problem::of_host_transfer(&problem, SystemTime::now()));
        }
    };
    if package.file_hash != expected_file_hash {
        log::warn!(
            "remote OTA file hash changed before streaming from {}",
            RedactedAddress::origin_of(url)
        );
        return Err(Problem::HostDiffers(HostFault {
            address: RedactedAddress::origin_of(url),
            answer: HostAnswer::OtherBytes,
        }));
    }
    Ok(package)
}

async fn answer_end(
    request: Option<EndRequest>,
    active: Option<ActiveRemote>,
    care_map_folder: &std::path::Path,
) {
    let Some(EndRequest { ending, reply }) = request else {
        return;
    };
    let ended = match (ending, active) {
        (Ending::Closed, _dropped) => Ok(()),
        (Ending::Applied, Some(active)) => {
            let ActiveRemote {
                payload, care_map, ..
            } = active;
            drop(payload);
            let folder = care_map_folder.to_path_buf();
            run_blocking(move || set_care_map(&folder, care_map.as_deref()))
                .await
                .map_err(|failure| {
                    log::error!("the care map cannot be written: {}", join_causes(&failure));
                    EndFailure::LocalFault(LocalFault::StorageFails)
                })
        }
        (Ending::Applied, None) => Err(EndFailure::NotServing),
    };
    let _caller_gone = reply.send(ended);
}

fn offer_progress(
    reports: &mut SessionReports,
    throttle: &mut ProgressThrottle,
    listener: &dyn PayloadListener,
) {
    let progress = *reports.progress.borrow_and_update();
    if let Some(progress) = progress.and_then(|progress| throttle.offer(progress, Instant::now())) {
        listener.on_progress(progress);
    }
}

fn report_retry(reports: &mut SessionReports, listener: &dyn PayloadListener) {
    if let Some(retry) = &*reports.retrying.borrow_and_update() {
        listener.on_retrying(&retry.problem, retry.failed_tries);
    }
}

async fn wait_until_closed(closed: &mut watch::Receiver<bool>) {
    loop {
        if *closed.borrow_and_update() {
            return;
        }
        if closed.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "remote_zip/tests.rs"]
mod tests;
