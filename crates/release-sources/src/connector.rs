// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::FutureExt;
use futures::future::BoxFuture;
use http::Uri;
use http::uri::Scheme;
use hyper_util::rt::TokioIo;
use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode};
use openssl::x509::X509;
use openssl::x509::store::X509StoreBuilder;
use openssl::x509::verify::X509CheckFlags;
use sha256::Sha256Digest;
use subtle::ConstantTimeEq;
use tokio::net::TcpStream;
use tower_service::Service;
use transfer_retry::TransferFailure;

use crate::tls::{
    CapturedUntrusted, HandshakeVerification, PinnedCertificate, TlsFailure, TlsStream,
    UntrustedCertificate, connect_tls, normalize_origin_host,
};
use crate::{TlsSetupFailure, TrustRoots};

/// The port of HTTPS where an address does not set one (RFC 9110 section 4.2.2,
/// <https://www.rfc-editor.org/rfc/rfc9110#section-4.2.2>, checked 2026-11-28).
const HTTPS_PORT: u16 = 443;

/// How long a try waits for a connection to a host, its TLS handshake included. A product
/// choice: a host that has not sent a response by then counts as unreachable for this try,
/// and the next try connects anew.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct OriginPinnedConnector {
    origin_host: String,
    origin_port: u16,
    expected_der: Arc<[u8]>,
    expected_sha256: Sha256Digest,
    connector: SslConnector,
}

impl OriginPinnedConnector {
    fn new(pinned: PinnedCertificate) -> Result<Self, TlsSetupFailure> {
        let cert = X509::from_der(&pinned.der).map_err(TlsSetupFailure)?;
        let mut store = X509StoreBuilder::new().map_err(TlsSetupFailure)?;
        store.add_cert(cert).map_err(TlsSetupFailure)?;

        let mut builder =
            SslConnector::builder(SslMethod::tls_client()).map_err(TlsSetupFailure)?;
        builder.set_cert_store(store.build());

        Ok(Self {
            origin_host: pinned.origin_host,
            origin_port: pinned.origin_port,
            expected_der: Arc::from(pinned.der),
            expected_sha256: pinned.sha256,
            connector: builder.build(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct TlsConnector {
    platform: SslConnector,
    pinned: Option<OriginPinnedConnector>,
}

impl TlsConnector {
    pub(crate) fn new(roots: TrustRoots) -> Result<Self, TlsSetupFailure> {
        let mut builder =
            SslConnector::builder(SslMethod::tls_client()).map_err(TlsSetupFailure)?;
        builder.set_cert_store(roots.0);
        Ok(Self {
            platform: builder.build(),
            pinned: None,
        })
    }

    pub(crate) fn with_pinned(&self, pinned: PinnedCertificate) -> Result<Self, TlsSetupFailure> {
        Ok(Self {
            platform: self.platform.clone(),
            pinned: Some(OriginPinnedConnector::new(pinned)?),
        })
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
                TlsFailure::Setup(_)
                | TlsFailure::Untrusted { .. }
                | TlsFailure::PinnedCertificateMismatch
                | TlsFailure::Protocol(_),
            ) => TransferFailure::ClientRefused,
        }
    }

    pub(crate) fn untrusted_certificate(&self) -> Option<&UntrustedCertificate> {
        match self {
            Self::Tls(TlsFailure::Untrusted { certificate, .. }) => certificate.as_deref(),
            _ => None,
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
        let this = self.clone();
        async move {
            let name = match (address.scheme(), address.host()) {
                (Some(scheme), Some(host)) if *scheme == Scheme::HTTPS => {
                    normalize_origin_host(host)
                }
                _ => return Err(ConnectFailure::NotHttps),
            };
            let port = address.port_u16().unwrap_or(HTTPS_PORT);
            let pinned_origin = this
                .pinned
                .as_ref()
                .filter(|pin| pin.origin_host == name && pin.origin_port == port);
            let mut config = pinned_origin
                .map_or(&this.platform, |pin| &pin.connector)
                .configure()
                .map_err(|setup| ConnectFailure::Tls(TlsFailure::Setup(setup)))?;
            let captured_untrusted = Arc::new(Mutex::new(CapturedUntrusted::default()));
            let pin_rejected = Arc::new(AtomicBool::new(false));
            if let Some(pin) = pinned_origin {
                let expected_der = Arc::clone(&pin.expected_der);
                let expected_sha256 = pin.expected_sha256;
                let rejected = Arc::clone(&pin_rejected);
                config.set_verify_callback(SslVerifyMode::PEER, move |_preverify_ok, ctx| {
                    if ctx.error_depth() > 0 {
                        return true;
                    }
                    let matched = ctx
                        .current_cert()
                        .and_then(|current| current.to_der().ok())
                        .is_some_and(|der| {
                            let digest = Sha256Digest::of(&der);
                            bool::from(der.as_slice().ct_eq(&expected_der))
                                && bool::from(digest.as_bytes().ct_eq(expected_sha256.as_bytes()))
                        });
                    if !matched {
                        rejected.store(true, Ordering::Relaxed);
                    }
                    matched
                });
            } else {
                let param = config.param_mut();
                param.set_hostflags(X509CheckFlags::NO_PARTIAL_WILDCARDS);
                match name.parse::<IpAddr>() {
                    Ok(ip) => param.set_ip(ip),
                    Err(_) => param.set_host(&name),
                }
                .map_err(|setup| ConnectFailure::Tls(TlsFailure::Setup(setup)))?;
                // X509_VERIFY_PARAM is configured directly above; disable rust-openssl's
                // built-in hostname verification so BoringSSL (whose SSL_CTX callback is
                // replaced by set_verify_callback) and OpenSSL share the exact same path
                // without duplicate setup or dead ex_data, while keeping SNI enabled.
                config.set_verify_hostname(false);
                let slot = Arc::clone(&captured_untrusted);
                config.set_verify_callback(SslVerifyMode::PEER, move |preverify_ok, ctx| {
                    if !preverify_ok {
                        let chain_leaf = ctx.chain().and_then(|chain| chain.iter().next());
                        let is_leaf = chain_leaf.is_some() || ctx.error_depth() == 0;
                        let leaf = chain_leaf.or_else(|| ctx.current_cert());
                        if let Ok(mut guard) = slot.lock() {
                            guard.record(leaf, ctx.error(), is_leaf);
                        }
                    }
                    preverify_ok
                });
            }
            let verification = if pinned_origin.is_some() {
                HandshakeVerification::Pinned(&pin_rejected)
            } else {
                HandshakeVerification::Platform(&captured_untrusted)
            };
            let connected = async {
                let tcp = TcpStream::connect((name.as_str(), port))
                    .await
                    .map_err(ConnectFailure::Tcp)?;
                if let Err(error) = tcp.set_nodelay(true) {
                    log::warn!("TCP_NODELAY could not be set for {name}: {error}");
                }
                connect_tls(config, &name, tcp, verification)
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
