// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::FutureExt;
use futures::future::BoxFuture;
use http::Uri;
use http::uri::Scheme;
use hyper_util::rt::TokioIo;
use openssl::ssl::{SslConnector, SslMethod};
use tokio::net::TcpStream;
use tower_service::Service;
use transfer_retry::TransferFailure;

use crate::tls::{TlsFailure, TlsStream, connect_tls};
use crate::{TlsSetupFailure, TrustRoots};

/// The port of HTTPS where an address does not set one (RFC 9110 section 4.2.2,
/// <https://www.rfc-editor.org/rfc/rfc9110#section-4.2.2>, checked 2026-11-28).
const HTTPS_PORT: u16 = 443;

/// How long a try waits for a connection to a host, its TLS handshake included. A product
/// choice: a host that has not sent a response by then counts as unreachable for this try,
/// and the next try connects anew.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub(crate) struct TlsConnector(SslConnector);

impl TlsConnector {
    pub(crate) fn new(roots: TrustRoots) -> Result<Self, TlsSetupFailure> {
        let mut builder =
            SslConnector::builder(SslMethod::tls_client()).map_err(TlsSetupFailure)?;
        builder.set_cert_store(roots.0);
        Ok(Self(builder.build()))
    }
}

#[derive(Debug)]
pub(crate) enum ConnectFailure {
    NotHttps,
    TimedOut,
    Tcp(io::Error),
    Tls(TlsFailure),
}

impl ConnectFailure {
    pub(crate) fn classify_for_transfer(&self) -> TransferFailure {
        match self {
            Self::TimedOut | Self::Tcp(_) | Self::Tls(TlsFailure::Connection(_)) => {
                TransferFailure::Connection
            }
            Self::NotHttps
            | Self::Tls(
                TlsFailure::Setup(_) | TlsFailure::Untrusted(_) | TlsFailure::Protocol(_),
            ) => TransferFailure::ClientRefused,
        }
    }
}

impl fmt::Display for ConnectFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHttps => f.write_str("the address is not an https address with a host"),
            Self::TimedOut => write!(
                f,
                "the connection to the host did not open within {} seconds",
                CONNECT_TIMEOUT.as_secs()
            ),
            Self::Tcp(_) => f.write_str("the connection to the host failed"),
            Self::Tls(_) => f.write_str("the TLS connection to the host cannot be set up"),
        }
    }
}

impl Error for ConnectFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Tcp(source) => Some(source),
            Self::Tls(source) => Some(source),
            Self::NotHttps | Self::TimedOut => None,
        }
    }
}

impl Service<Uri> for TlsConnector {
    type Response = TokioIo<TlsStream>;
    type Error = ConnectFailure;
    type Future = BoxFuture<'static, Result<Self::Response, ConnectFailure>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), ConnectFailure>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, address: Uri) -> Self::Future {
        let connector = self.0.clone();
        async move {
            let name = match (address.scheme(), address.host()) {
                (Some(scheme), Some(host)) if *scheme == Scheme::HTTPS => host.to_owned(),
                _ => return Err(ConnectFailure::NotHttps),
            };
            let port = address.port_u16().unwrap_or(HTTPS_PORT);
            let config = connector
                .configure()
                .map_err(|setup| ConnectFailure::Tls(TlsFailure::Setup(setup)))?;
            let connected = async {
                let tcp = TcpStream::connect((name.as_str(), port))
                    .await
                    .map_err(ConnectFailure::Tcp)?;
                if let Err(error) = tcp.set_nodelay(true) {
                    log::warn!("TCP_NODELAY could not be set for {name}: {error}");
                }
                connect_tls(config, &name, tcp)
                    .await
                    .map_err(ConnectFailure::Tls)
            };
            tokio::time::timeout(CONNECT_TIMEOUT, connected)
                .await
                .map_err(|_elapsed| ConnectFailure::TimedOut)?
                .map(TokioIo::new)
        }
        .boxed()
    }
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct PlainConnector;

#[cfg(test)]
impl Service<Uri> for PlainConnector {
    type Response = TokioIo<TcpStream>;
    type Error = ConnectFailure;
    type Future = BoxFuture<'static, Result<Self::Response, ConnectFailure>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), ConnectFailure>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, address: Uri) -> Self::Future {
        async move {
            let authority = address.authority().ok_or(ConnectFailure::NotHttps)?;
            TcpStream::connect(authority.as_str())
                .await
                .map(TokioIo::new)
                .map_err(ConnectFailure::Tcp)
        }
        .boxed()
    }
}
