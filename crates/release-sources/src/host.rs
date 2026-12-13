// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::ops::Range;

use bytes::Bytes;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use http::{HeaderMap, StatusCode};
use transfer_retry::TransferFailure;
use update_core::StockHost;
use url::Url;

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

/// The hosts from which releases, the files published with them and stock firmware are fetched,
/// contacted over HTTP.
pub trait Host: Send + Sync {
    /// Sends `request` and returns the response once its header has arrived.
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>>;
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
