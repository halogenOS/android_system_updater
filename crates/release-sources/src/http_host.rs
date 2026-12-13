// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::error::Error;
use std::io;
use std::time::Duration;

use byte_range::ByteSpan;
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt, stream};
use http::header::{
    AUTHORIZATION, COOKIE, IF_NONE_MATCH, LOCATION, PROXY_AUTHORIZATION, RANGE, USER_AGENT,
};
use http::{HeaderMap, HeaderValue, Request, Response, StatusCode, Uri};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::Connect;
use hyper_util::rt::TokioExecutor;
use transfer_retry::TransferFailure;
use update_core::StockHost;
use url::Url;

use crate::address::RedactedAddress;
use crate::allowed_hosts::check_host_allowed;
use crate::connector::{ConnectFailure, TlsConnector};
use crate::host::DetailedRequestFailure;
use crate::tls::{PinnedCertificate, UntrustedCertificate, normalize_origin_host};
use crate::{Host, HostRequest, HostResponse, RequestFailure, TlsSetupFailure, TrustRoots};

/// How long a transfer waits for the header of a response and for the next bytes of its body.
/// A product choice: a response without new bytes for this long counts as broken, and the next
/// try continues after the bytes that arrived.
const READ_TIMEOUT: Duration = Duration::from_mins(1);

/// The most redirects that one request follows. A product choice: GitHub redirects a release
/// file once, to the host that stores it, and the limit allows a host that moves the file again.
/// The limit stops a loop of redirects.
const REDIRECT_LIMIT: usize = 10;

/// The statuses of a redirect whose `Location` the client follows with the same GET request
/// (RFC 9110 section 15.4, <https://www.rfc-editor.org/rfc/rfc9110#section-15.4>, checked
/// 2026-11-28).
const REDIRECTS: [StatusCode; 5] = [
    StatusCode::MOVED_PERMANENTLY,
    StatusCode::FOUND,
    StatusCode::SEE_OTHER,
    StatusCode::TEMPORARY_REDIRECT,
    StatusCode::PERMANENT_REDIRECT,
];

const CREDENTIALS: [http::HeaderName; 3] = [AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION];

/// A [`Host`] contacted over HTTP/1.1 with TLS, which only sends requests to `https` addresses.
pub struct HttpHost {
    client: HttpClient<TlsConnector>,
    connector: TlsConnector,
    user_agent: HeaderValue,
}

impl HttpHost {
    /// A client that sends `user_agent` to hosts and trusts the certificates of `roots` only.
    ///
    /// # Errors
    ///
    /// Fails when the TLS library cannot be set up.
    ///
    /// # Panics
    ///
    /// Panics when `user_agent` has a character not allowed in a header field.
    pub fn new(user_agent: &'static str, roots: TrustRoots) -> Result<Self, TlsSetupFailure> {
        let connector = TlsConnector::new(roots)?;
        Ok(Self::from_connector(
            connector,
            HeaderValue::from_static(user_agent),
        ))
    }

    /// Derives a client sharing this client's platform trust store and `User-Agent`, adding
    /// `pinned` strictly for its exact `(host, port)` origin.
    ///
    /// # Errors
    ///
    /// Fails when the TLS library cannot be set up or the pinned certificate cannot be parsed.
    pub fn with_pinned(&self, pinned: PinnedCertificate) -> Result<Self, TlsSetupFailure> {
        let connector = self.connector.with_pinned(pinned)?;
        Ok(Self::from_connector(connector, self.user_agent.clone()))
    }

    fn from_connector(connector: TlsConnector, user_agent: HeaderValue) -> Self {
        Self {
            client: HttpClient::new(connector.clone(), user_agent.clone(), READ_TIMEOUT),
            connector,
            user_agent,
        }
    }
}

impl Host for HttpHost {
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        self.client.get(request)
    }

    fn get_detailed<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, DetailedRequestFailure>> {
        self.client.get_detailed(request)
    }
}

pub(crate) struct HttpClient<C> {
    client: Client<C, Empty<Bytes>>,
    user_agent: HeaderValue,
    read_timeout: Duration,
}

impl<C: Connect + Clone + Send + Sync + 'static> HttpClient<C> {
    pub(crate) fn new(connector: C, user_agent: HeaderValue, read_timeout: Duration) -> Self {
        Self {
            client: Client::builder(TokioExecutor::new()).build(connector),
            user_agent,
            read_timeout,
        }
    }

    fn build_header_fields(&self, request: &HostRequest<'_>) -> Option<HeaderMap> {
        let mut fields = request.fields.clone();
        let _no_earlier_field_to_keep = fields.insert(USER_AGENT, self.user_agent.clone());
        if let Some(range) = &request.range {
            let _no_earlier_field_to_keep =
                fields.insert(RANGE, ByteSpan::of(range)?.build_range_field());
        }
        if let Some(entity_tag) = request.entity_tag {
            let _no_earlier_field_to_keep =
                fields.insert(IF_NONE_MATCH, HeaderValue::from_str(entity_tag).ok()?);
        }
        Some(fields)
    }

    async fn get_following_detailed(
        &self,
        address: &Url,
        mut fields: HeaderMap,
        allowed_hosts: Option<&BTreeSet<StockHost>>,
        redact_path: bool,
    ) -> Result<Response<Incoming>, DetailedRequestFailure> {
        let mut address = address.clone();
        if let Some(allowed) = allowed_hosts {
            check_host_allowed(&address, allowed).map_err(DetailedRequestFailure::Request)?;
        }
        for _redirect in 0..=REDIRECT_LIMIT {
            let response = self.send_detailed(&address, &fields, redact_path).await?;
            let Some(target) = read_redirect_target(&address, &response) else {
                return Ok(response);
            };
            if let Some(allowed) = allowed_hosts {
                check_host_allowed(&target, allowed).map_err(DetailedRequestFailure::Request)?;
            }
            if !is_same_origin(&address, &target) {
                for credential in &CREDENTIALS {
                    let _credential_not_sent_to_another_origin = fields.remove(credential);
                }
            }
            address = target;
        }
        log::warn!(
            "{} redirects more than {REDIRECT_LIMIT} times",
            redact_for_log(&address, redact_path)
        );
        Err(DetailedRequestFailure::Request(RequestFailure::Transfer(
            TransferFailure::ClientRefused,
        )))
    }

    async fn send_detailed(
        &self,
        address: &Url,
        fields: &HeaderMap,
        redact_path: bool,
    ) -> Result<Response<Incoming>, DetailedRequestFailure> {
        let uri: Uri = address.as_str().parse().map_err(|_not_a_uri| {
            DetailedRequestFailure::Request(RequestFailure::Transfer(
                TransferFailure::ClientRefused,
            ))
        })?;
        let mut request = Request::new(Empty::new());
        *request.uri_mut() = uri;
        request.headers_mut().clone_from(fields);
        match tokio::time::timeout(self.read_timeout, self.client.request(request)).await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(failure)) => {
                let classified = log_transfer_failure(
                    address,
                    redact_path,
                    &failure,
                    classify_request_failure(&failure),
                );
                if let Some(certificate) = extract_untrusted_certificate(&failure)
                    && let Some(host) = address.host_str()
                    && let Some(port) = address.port_or_known_default()
                {
                    return Err(DetailedRequestFailure::UntrustedCertificate {
                        host: normalize_origin_host(host),
                        port,
                        certificate: Box::new(certificate),
                    });
                }
                Err(DetailedRequestFailure::Request(RequestFailure::Transfer(
                    classified,
                )))
            }
            Err(_elapsed) => {
                log::warn!(
                    "{} did not send a response within {:?}",
                    redact_for_log(address, redact_path),
                    self.read_timeout
                );
                Err(DetailedRequestFailure::Request(RequestFailure::Transfer(
                    TransferFailure::Connection,
                )))
            }
        }
    }

    pub(crate) fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        async move {
            self.get_detailed(request)
                .await
                .map_err(DetailedRequestFailure::into_request_failure)
        }
        .boxed()
    }

    pub(crate) fn get_detailed<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, DetailedRequestFailure>> {
        async move {
            let fields =
                self.build_header_fields(&request)
                    .ok_or(DetailedRequestFailure::Request(RequestFailure::Transfer(
                        TransferFailure::ClientRefused,
                    )))?;
            let response = self
                .get_following_detailed(
                    request.address,
                    fields,
                    request.allowed_hosts,
                    request.redact_path,
                )
                .await?;
            let (parts, body) = response.into_parts();
            Ok(HostResponse {
                status: parts.status,
                headers: parts.headers,
                body: build_body_stream(
                    request.address.clone(),
                    request.redact_path,
                    body,
                    self.read_timeout,
                )
                .boxed(),
            })
        }
        .boxed()
    }
}

fn build_body_stream(
    address: Url,
    redact_path: bool,
    body: Incoming,
    read_timeout: Duration,
) -> impl futures::Stream<Item = Result<Bytes, TransferFailure>> + Send {
    stream::unfold(Some(body), move |body| {
        let address = address.clone();
        async move {
            let mut body = body?;
            loop {
                match tokio::time::timeout(read_timeout, body.frame()).await {
                    Err(_elapsed) => {
                        log::warn!(
                            "{} did not send bytes for {read_timeout:?}",
                            redact_for_log(&address, redact_path)
                        );
                        return Some((Err(TransferFailure::Connection), None));
                    }
                    Ok(None) => return None,
                    Ok(Some(Err(failure))) => {
                        let failed = log_transfer_failure(
                            &address,
                            redact_path,
                            &failure,
                            classify_hyper_failure(&failure),
                        );
                        return Some((Err(failed), None));
                    }
                    Ok(Some(Ok(frame))) => {
                        if let Ok(bytes) = frame.into_data() {
                            return Some((Ok(bytes), Some(body)));
                        }
                    }
                }
            }
        }
    })
}

fn read_redirect_target(address: &Url, response: &Response<Incoming>) -> Option<Url> {
    if !REDIRECTS.contains(&response.status()) {
        return None;
    }
    let location = response.headers().get(LOCATION)?.to_str().ok()?;
    address.join(location).ok()
}

/// Whether `left` and `right` have the same scheme, host and port (RFC 6454 section 4,
/// <https://www.rfc-editor.org/rfc/rfc6454#section-4>, checked 2026-11-28).
fn is_same_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn redact_for_log(address: &Url, redact_path: bool) -> RedactedAddress {
    if redact_path {
        RedactedAddress::origin_of(address)
    } else {
        RedactedAddress::of(address)
    }
}

fn log_transfer_failure(
    address: &Url,
    redact_path: bool,
    cause: &dyn Error,
    failure: TransferFailure,
) -> TransferFailure {
    log::warn!(
        "the transfer from {} failed: {cause:?}",
        redact_for_log(address, redact_path)
    );
    failure
}

fn extract_untrusted_certificate(
    failure: &hyper_util::client::legacy::Error,
) -> Option<UntrustedCertificate> {
    failure
        .source()
        .and_then(<dyn Error>::downcast_ref::<ConnectFailure>)
        .and_then(ConnectFailure::untrusted_certificate)
        .cloned()
}

/// Why a transfer ended with `failure` of the client. The client gives the failure of
/// the connector or of hyper only as its source
/// (<https://docs.rs/hyper-util/0.1.20/hyper_util/client/legacy/struct.Error.html>, checked
/// 2026-11-29).
fn classify_request_failure(failure: &hyper_util::client::legacy::Error) -> TransferFailure {
    let cause = failure.source();
    if let Some(connect) = cause.and_then(<dyn Error>::downcast_ref::<ConnectFailure>) {
        return connect.classify_for_transfer();
    }
    cause
        .and_then(<dyn Error>::downcast_ref::<hyper::Error>)
        .map_or(TransferFailure::ClientRefused, classify_hyper_failure)
}

/// The kinds of `io::Error` of a connection that broke or ended early, which may not occur again
/// on a new connection (<https://doc.rust-lang.org/std/io/enum.ErrorKind.html>, checked
/// 2026-11-29).
const BROKEN_CONNECTION: [io::ErrorKind; 9] = [
    io::ErrorKind::BrokenPipe,
    io::ErrorKind::ConnectionAborted,
    io::ErrorKind::ConnectionReset,
    io::ErrorKind::HostUnreachable,
    io::ErrorKind::NetworkDown,
    io::ErrorKind::NetworkUnreachable,
    io::ErrorKind::NotConnected,
    io::ErrorKind::TimedOut,
    io::ErrorKind::UnexpectedEof,
];

fn classify_hyper_failure(failure: &hyper::Error) -> TransferFailure {
    if failure.is_incomplete_message()
        || failure.is_closed()
        || failure.is_canceled()
        || failure.is_timeout()
        || failure.is_shutdown()
        || is_connection_broken(failure)
    {
        TransferFailure::Connection
    } else {
        TransferFailure::ClientRefused
    }
}

/// Whether reading from or writing to the connection failed with an error of [`BROKEN_CONNECTION`].
/// hyper does not have a predicate for it. hyper 1.8.1 sets the `io::Error` of the connection as
/// the `Error::source` of its own failure (`Error::new_io` and `Error::new_body` in its
/// `src/error.rs`), and its documentation calls the type of a source unstable
/// (<https://docs.rs/hyper/1.8.1/hyper/struct.Error.html#source>, checked 2026-11-29).
fn is_connection_broken(failure: &hyper::Error) -> bool {
    failure
        .source()
        .and_then(<dyn Error>::downcast_ref::<io::Error>)
        .is_some_and(|failed| BROKEN_CONNECTION.contains(&failed.kind()))
}

#[cfg(test)]
#[path = "http_host/tests.rs"]
mod tests;
