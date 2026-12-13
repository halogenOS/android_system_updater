// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::ops::Range;

use bytes::Bytes;
use futures::FutureExt;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use http::{HeaderMap, StatusCode};
use transfer_retry::TransferFailure;
use update_core::StockHost;
use url::Url;

use crate::tls::UntrustedCertificate;

/// Why a [`Host::get`] request did not produce a response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RequestFailure {
    /// The transfer from the host failed.
    Transfer(TransferFailure),
    /// The target host is not in the request's allowed host set.
    HostNotAllowed(StockHost),
}

impl From<TransferFailure> for RequestFailure {
    fn from(failure: TransferFailure) -> Self {
        Self::Transfer(failure)
    }
}

impl fmt::Display for RequestFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transfer(failure) => failure.fmt(f),
            Self::HostNotAllowed(host) => write!(f, "host {host} was not approved"),
        }
    }
}

impl Error for RequestFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Transfer(failure) => Some(failure),
            Self::HostNotAllowed(_) => None,
        }
    }
}

/// Why a [`Host::get_detailed`] request did not produce a response, preserving untrusted
/// certificate details when TLS verification rejects a server certificate.
#[derive(Debug)]
pub enum DetailedRequestFailure {
    /// The TLS handshake failed because `host` on `port` presented an untrusted certificate.
    UntrustedCertificate {
        /// The host that presented the untrusted certificate.
        host: String,
        /// The TCP port of the host that presented the untrusted certificate.
        port: u16,
        /// Details of the untrusted certificate.
        certificate: Box<UntrustedCertificate>,
    },
    /// Any other request failure.
    Request(RequestFailure),
}

impl DetailedRequestFailure {
    /// Converts this detailed failure into a standard [`RequestFailure`], collapsing untrusted
    /// certificate rejections into [`TransferFailure::ClientRefused`].
    #[must_use]
    pub fn into_request_failure(self) -> RequestFailure {
        match self {
            Self::UntrustedCertificate { .. } => {
                RequestFailure::Transfer(TransferFailure::ClientRefused)
            }
            Self::Request(failure) => failure,
        }
    }
}

impl fmt::Display for DetailedRequestFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UntrustedCertificate { host, .. } => {
                write!(f, "the certificate of {host} is not trusted")
            }
            Self::Request(failure) => failure.fmt(f),
        }
    }
}

impl Error for DetailedRequestFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::UntrustedCertificate { .. } => None,
            Self::Request(failure) => Some(failure),
        }
    }
}

/// The hosts from which releases, the files published with them and stock firmware are fetched,
/// contacted over HTTP.
pub trait Host: Send + Sync {
    /// Sends `request` and returns the response once its header has arrived.
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>>;

    /// Sends `request` like [`get`](Self::get), preserving [`UntrustedCertificate`] details when
    /// a TLS handshake rejects an untrusted certificate.
    fn get_detailed<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, DetailedRequestFailure>> {
        async move {
            self.get(request)
                .await
                .map_err(DetailedRequestFailure::Request)
        }
        .boxed()
    }
}

/// A GET request.
#[derive(Clone, Debug)]
pub struct HostRequest<'a> {
    /// The address of the document or file.
    pub address: &'a Url,
    /// The requested bytes; the whole file when none.
    pub range: Option<Range<u64>>,
    /// The entity tag of the copy already on the client, so that the host does not send an
    /// unchanged document again.
    pub entity_tag: Option<&'a str>,
    /// The header fields required by the API of the host, besides those of the range and the
    /// entity tag.
    pub fields: HeaderMap,
    /// When present, every host contacted for this request, including both the initial address and
    /// every redirect target, must appear in this set.
    pub allowed_hosts: Option<&'a BTreeSet<StockHost>>,
    /// When true, logs redact the address to its origin (`scheme://host[:port]`) without the path.
    pub redact_path: bool,
}

impl<'a> HostRequest<'a> {
    /// A request for the whole file at `address`.
    #[must_use]
    pub fn file(address: &'a Url) -> Self {
        Self {
            address,
            range: None,
            entity_tag: None,
            fields: HeaderMap::new(),
            allowed_hosts: None,
            redact_path: false,
        }
    }

    /// A request for a user-supplied URL whose path may hold a secret token and must not appear in
    /// logs.
    #[must_use]
    pub fn remote_file(address: &'a Url) -> Self {
        Self {
            redact_path: true,
            ..Self::file(address)
        }
    }
}

/// The response to a [`HostRequest`].
pub struct HostResponse {
    /// The status of the response.
    pub status: StatusCode,
    /// The header fields of the response.
    pub headers: HeaderMap,
    /// The body; a failure ends it.
    pub body: BoxStream<'static, Result<Bytes, TransferFailure>>,
}
