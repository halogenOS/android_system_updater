// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::ops::Range;
use std::time::SystemTime;

use byte_range::ByteSpan;
use bytes::Bytes;
use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use http::header::{CONTENT_RANGE, ETAG};
use http::{HeaderMap, StatusCode};
use transfer_retry::{TransferFailure, pause_before_retry};
use update_core::{FetchFailure, Piece, PieceSink, RetryReport, WriteRefused};
use url::Url;

use crate::address::RedactedAddress;
use crate::{
    Difference, Host, HostDifference, HostDifferenceKind, HostRequest, HostResponse, RequestFailure,
};

/// Why a host could not give the bytes of a file.
#[derive(Debug)]
pub struct HostProblem {
    /// The address of the file.
    pub address: RedactedAddress,
    /// Why the transfer from the address failed.
    pub failure: TransferFailure,
}

impl HostProblem {
    /// The transfer `failure` at `address`. It stores the address without the parts that can
    /// contain a secret.
    #[must_use]
    pub fn new(address: &Url, failure: TransferFailure) -> Self {
        Self {
            address: RedactedAddress::of(address),
            failure,
        }
    }

    /// The transfer `failure` at `address`, storing only the origin (`scheme://host[:port]`) so
    /// paths that may contain self-contained tokens are never logged or reported.
    #[must_use]
    pub fn origin_only(address: &Url, failure: TransferFailure) -> Self {
        Self {
            address: RedactedAddress::origin_of(address),
            failure,
        }
    }
}

impl fmt::Display for HostProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the transfer from {} failed", self.address)
    }
}

impl Error for HostProblem {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.failure)
    }
}

pub(crate) type StatusFailure = fn(StatusCode, &HeaderMap) -> TransferFailure;

enum TryFailure {
    /// The try failed in a way that a later try may not.
    Transfer(TransferFailure),
    Stopped(FetchFailure<HostProblem, Difference>),
}

trait Attempt: Send {
    type Done;

    fn attempt(&mut self) -> BoxFuture<'_, Result<Self::Done, TryFailure>>;
}

enum Settled<T> {
    Done(T),
    TryAgain,
}

struct Tries<'a> {
    address: &'a Url,
    report: &'a dyn RetryReport<HostProblem>,
    failed: u32,
}

impl<'a> Tries<'a> {
    async fn run<A: Attempt>(
        address: &'a Url,
        report: &'a dyn RetryReport<HostProblem>,
        mut attempt: A,
    ) -> Result<A::Done, FetchFailure<HostProblem, Difference>> {
        let mut tries = Self {
            address,
            report,
            failed: 0,
        };
        loop {
            if let Settled::Done(done) = tries.settle(attempt.attempt().await).await? {
                return Ok(done);
            }
        }
    }

    async fn settle<T>(
        &mut self,
        tried: Result<T, TryFailure>,
    ) -> Result<Settled<T>, FetchFailure<HostProblem, Difference>> {
        let failure = match tried {
            Ok(done) => return Ok(Settled::Done(done)),
            Err(TryFailure::Stopped(stop)) => return Err(stop),
            Err(TryFailure::Transfer(failure)) => failure,
        };
        self.failed += 1;
        let pause = pause_before_retry(&failure, self.failed, SystemTime::now());
        let problem = HostProblem::new(self.address, failure);
        let Some(pause) = pause else {
            return Err(FetchFailure::Refused(problem));
        };
        let spread = match draw_pause_spread() {
            Ok(spread) => spread,
            Err(source) => {
                return Err(FetchFailure::PauseNotDrawn {
                    after: problem,
                    source,
                });
            }
        };
        self.report.report_failed_try(&problem, self.failed);
        tokio::time::sleep(pause.pick(spread)).await;
        Ok(Settled::TryAgain)
    }
}

/// A random share of the longest pause in `[0.0, 1.0]`, so that clients that failed together do
/// not retry together.
///
/// # Errors
///
/// Fails when the operating system random source cannot be read.
pub fn draw_pause_spread() -> io::Result<f64> {
    getrandom::u32()
        .map(|random| f64::from(random) / f64::from(u32::MAX))
        .map_err(io::Error::from)
}

pub(crate) trait RangeSink: Send {
    fn wanted(&self) -> Range<u64>;

    /// Whether the sink can receive every byte of the file from byte 0, for a host that sent the
    /// whole file. A sink that returns `false` skips the bytes before [`wanted`](Self::wanted).
    fn accepts_whole_file(&self) -> bool {
        false
    }

    /// Makes a sink that accepts the whole file receive it from byte 0.
    fn restart_from_byte_0(&mut self) {}

    fn write(
        &mut self,
        bytes: Bytes,
    ) -> BoxFuture<'_, Result<(), FetchFailure<HostProblem, Difference>>>;
}

pub(crate) struct PieceRange {
    sink: PieceSink,
    size: u64,
}

impl PieceRange {
    pub(crate) fn of(sink: PieceSink, piece: &Piece) -> Self {
        Self {
            sink,
            size: piece.size,
        }
    }
}

impl RangeSink for PieceRange {
    fn wanted(&self) -> Range<u64> {
        self.sink.received()..self.size
    }

    fn write(
        &mut self,
        bytes: Bytes,
    ) -> BoxFuture<'_, Result<(), FetchFailure<HostProblem, Difference>>> {
        Box::pin(async move {
            self.sink
                .write(bytes)
                .await
                .map_err(|WriteRefused| FetchFailure::WriteRefused)
        })
    }
}

pub(crate) async fn transfer_range(
    host: &dyn Host,
    address: &Url,
    sink: &mut dyn RangeSink,
    retries: &dyn RetryReport<HostProblem>,
) -> Result<(), FetchFailure<HostProblem, Difference>> {
    Tries::run(
        address,
        retries,
        RangeAttempt {
            host,
            address,
            sink,
        },
    )
    .await
}

struct RangeAttempt<'a> {
    host: &'a dyn Host,
    address: &'a Url,
    sink: &'a mut dyn RangeSink,
}

impl Attempt for RangeAttempt<'_> {
    type Done = ();

    fn attempt(&mut self) -> BoxFuture<'_, Result<(), TryFailure>> {
        Box::pin(try_range(self.host, self.address, self.sink))
    }
}

async fn try_range(
    host: &dyn Host,
    address: &Url,
    sink: &mut dyn RangeSink,
) -> Result<(), TryFailure> {
    let asked = sink.wanted();
    if asked.is_empty() {
        return Ok(());
    }
    let response = host
        .get(HostRequest {
            range: Some(asked.clone()),
            ..HostRequest::file(address)
        })
        .await
        .map_err(try_failure_of_request)?;
    let skipped = match response.status {
        StatusCode::PARTIAL_CONTENT => {
            let sent = response
                .headers
                .get(CONTENT_RANGE)
                .and_then(ByteSpan::parse_content_range)
                .map(ByteSpan::range);
            if !sent.is_some_and(|sent| sent.start == asked.start && sent.end <= asked.end) {
                return Err(TryFailure::Stopped(FetchFailure::Differs(
                    HostDifference::new(address, HostDifferenceKind::OtherRange).into(),
                )));
            }
            0
        }
        StatusCode::OK if sink.accepts_whole_file() => {
            sink.restart_from_byte_0();
            0
        }
        StatusCode::OK => asked.start,
        StatusCode::RANGE_NOT_SATISFIABLE => {
            return Err(TryFailure::Stopped(FetchFailure::RangeRefused(
                HostProblem::new(
                    address,
                    TransferFailure::of_response(response.status, &response.headers),
                ),
            )));
        }
        status => {
            return Err(TryFailure::Transfer(TransferFailure::of_response(
                status,
                &response.headers,
            )));
        }
    };
    let wanted = sink.wanted();
    let len = wanted.end - wanted.start;
    let received = copy_body(response.body, skipped, len, sink).await?;
    if received < len {
        return Err(TryFailure::Stopped(FetchFailure::Differs(
            HostDifference::new(
                address,
                HostDifferenceKind::EndedEarly {
                    received: wanted.start + received,
                },
            )
            .into(),
        )));
    }
    Ok(())
}

async fn copy_body(
    mut body: BoxStream<'static, Result<Bytes, TransferFailure>>,
    mut skipped: u64,
    wanted: u64,
    sink: &mut dyn RangeSink,
) -> Result<u64, TryFailure> {
    let mut written = 0;
    while written < wanted {
        let Some(chunk) = body.next().await else {
            break;
        };
        let chunk = chunk.map_err(TryFailure::Transfer)?;
        let after_skipped = chunk.slice(byte_io::clamp_len(skipped, chunk.len())..);
        skipped = skipped.saturating_sub(byte_io::to_len(chunk.len()));
        let taken =
            after_skipped.slice(..byte_io::clamp_len(wanted - written, after_skipped.len()));
        let len = byte_io::to_len(taken.len());
        if len > 0 {
            sink.write(taken).await.map_err(TryFailure::Stopped)?;
        }
        written += len;
    }
    Ok(written)
}

pub(crate) async fn transfer_document(
    host: &dyn Host,
    request: HostRequest<'_>,
    limit: u64,
    retries: &dyn RetryReport<HostProblem>,
) -> Result<Document, FetchFailure<HostProblem, Difference>> {
    let address = request.address;
    Tries::run(
        address,
        retries,
        DocumentAttempt {
            host,
            request,
            limit,
        },
    )
    .await
}

struct DocumentAttempt<'a> {
    host: &'a dyn Host,
    request: HostRequest<'a>,
    limit: u64,
}

impl Attempt for DocumentAttempt<'_> {
    type Done = Document;

    fn attempt(&mut self) -> BoxFuture<'_, Result<Document, TryFailure>> {
        Box::pin(async {
            read_document(self.host, self.request.clone(), self.limit)
                .await
                .map_err(try_failure_of_request)
        })
    }
}

fn try_failure_of_request(failure: RequestFailure) -> TryFailure {
    match failure {
        RequestFailure::Transfer(transfer) => TryFailure::Transfer(transfer),
        RequestFailure::HostNotAllowed(host) => {
            TryFailure::Stopped(FetchFailure::HostConsentRequired(host))
        }
    }
}

pub(crate) enum Document {
    Received {
        bytes: Vec<u8>,
        entity_tag: Option<String>,
    },
    Longer {
        received: u64,
    },
}

pub(crate) async fn read_document(
    host: &dyn Host,
    request: HostRequest<'_>,
    limit: u64,
) -> Result<Document, RequestFailure> {
    let response = host.get(request).await?;
    read_body(response, limit, TransferFailure::of_response)
        .await
        .map_err(RequestFailure::Transfer)
}

pub(crate) async fn read_body(
    response: HostResponse,
    limit: u64,
    failure_of: StatusFailure,
) -> Result<Document, TransferFailure> {
    if !response.status.is_success() {
        return Err(failure_of(response.status, &response.headers));
    }
    let entity_tag = response
        .headers
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut body = response.body;
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        bytes.extend_from_slice(&chunk?);
        let received = byte_io::to_len(bytes.len());
        if received > limit {
            return Ok(Document::Longer { received });
        }
    }
    Ok(Document::Received { bytes, entity_tag })
}

#[cfg(test)]
#[path = "transfer/tests.rs"]
mod tests;
