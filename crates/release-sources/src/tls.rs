// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! A TLS client stream of the `openssl` crate driven by tokio: the TLS library reads and writes
//! ciphertext in memory, and the stream moves it to and from the TCP connection whenever the
//! library needs more bytes or has bytes to send.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::future;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, ready};

use bytes::{Buf, BytesMut};
use hyper_util::client::legacy::connect::{Connected, Connection};
use openssl::error::ErrorStack;
use openssl::ssl::{
    ConnectConfiguration, ErrorCode, HandshakeError, MidHandshakeSslStream, SslStream,
};
use openssl::x509::{X509, X509NameRef, X509Ref, X509VerifyResult};
use sha256::Sha256Digest;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use url::Url;

/// The longest TLS record on the wire, so that one read from the connection can receive a whole
/// record: a header of 5 bytes and a body of at most 2^14 + 256 bytes (RFC 8446 section 5.2,
/// <https://www.rfc-editor.org/rfc/rfc8446#section-5.2>, checked 2026-11-28).
const LONGEST_RECORD: usize = (1 << 14) + 256 + 5;

/// The ciphertext read and written by the TLS library, in memory. A read does not find bytes until
/// the stream moved them in from the connection, and fails as an early end once the host closed
/// the connection after the last of them. The library returns that failure as the failure of
/// the connection, with `ErrorCode::SYSCALL`
/// (<https://docs.rs/openssl/0.10.64/openssl/ssl/struct.ErrorCode.html#associatedconstant.SYSCALL>,
/// checked 2026-11-29).
#[derive(Debug)]
struct Ciphertext {
    received: VecDeque<u8>,
    to_send: BytesMut,
    peer_closed: bool,
    arriving: Vec<u8>,
}

impl Ciphertext {
    fn new() -> Self {
        Self {
            received: VecDeque::new(),
            to_send: BytesMut::new(),
            peer_closed: false,
            arriving: vec![0; LONGEST_RECORD],
        }
    }
}

impl Read for Ciphertext {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match (self.received.is_empty(), self.peer_closed) {
            (true, false) => Err(io::ErrorKind::WouldBlock.into()),
            (true, true) => Err(io::ErrorKind::UnexpectedEof.into()),
            (false, _) => self.received.read(buf),
        }
    }
}

impl Write for Ciphertext {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.to_send.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Details of a server certificate rejected during a TLS handshake.
#[derive(Clone, Eq, PartialEq)]
pub struct UntrustedCertificate {
    /// The DER-encoded X.509 certificate presented by the server.
    pub der: Vec<u8>,
    /// The SHA-256 digest of `der`.
    pub sha256: Sha256Digest,
    /// The formatted subject distinguished name.
    pub subject: String,
    /// The formatted issuer distinguished name.
    pub issuer: String,
    /// Subject Alternative Names (DNS names and IP addresses).
    pub sans: Vec<String>,
    /// Validity start time formatted by OpenSSL.
    pub not_before: String,
    /// Validity end time formatted by OpenSSL.
    pub not_after: String,
    /// Whether OpenSSL reported a self-signed certificate.
    pub is_self_signed: bool,
    /// OpenSSL's verification error string.
    pub verify_error: String,
}

impl fmt::Debug for UntrustedCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UntrustedCertificate")
            .field("der_len", &self.der.len())
            .field("sha256", &self.sha256)
            .field("subject", &self.subject)
            .field("issuer", &self.issuer)
            .field("sans", &self.sans)
            .field("not_before", &self.not_before)
            .field("not_after", &self.not_after)
            .field("is_self_signed", &self.is_self_signed)
            .field("verify_error", &self.verify_error)
            .finish()
    }
}

/// Why a user-accepted certificate cannot be pinned to an origin.
#[derive(Debug)]
pub enum PinnedCertificateError {
    /// The URL is not an `https://` URL with a host.
    NotHttps,
    /// The accepted certificate bytes are not valid DER-encoded X.509.
    InvalidDer(ErrorStack),
}

impl fmt::Display for PinnedCertificateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHttps => f.write_str("the address is not an https address with a host"),
            Self::InvalidDer(_) => f.write_str("the accepted certificate is not valid X.509 DER"),
        }
    }
}

impl Error for PinnedCertificateError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotHttps => None,
            Self::InvalidDer(source) => Some(source),
        }
    }
}

/// A single leaf server certificate accepted by the user for one exact HTTPS `(host, port)` origin.
#[derive(Clone, Eq, PartialEq)]
pub struct PinnedCertificate {
    pub(crate) origin_host: String,
    pub(crate) origin_port: u16,
    pub(crate) der: Vec<u8>,
    pub(crate) sha256: Sha256Digest,
}

impl PinnedCertificate {
    /// Pins `der` strictly to the `(host, port)` origin of `url`.
    ///
    /// # Errors
    ///
    /// Fails when `url` is not an `https://` URL with a host, or when `der` is not a valid
    /// DER-encoded X.509 certificate.
    pub fn for_url(url: &Url, der: Vec<u8>) -> Result<Self, PinnedCertificateError> {
        if url.scheme() != "https" {
            return Err(PinnedCertificateError::NotHttps);
        }
        let host = url.host_str().ok_or(PinnedCertificateError::NotHttps)?;
        let port = url
            .port_or_known_default()
            .ok_or(PinnedCertificateError::NotHttps)?;
        let _valid = X509::from_der(&der).map_err(PinnedCertificateError::InvalidDer)?;
        let sha256 = Sha256Digest::of(&der);
        Ok(Self {
            origin_host: normalize_origin_host(host),
            origin_port: port,
            der,
            sha256,
        })
    }
}

impl fmt::Debug for PinnedCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedCertificate")
            .field("origin_host", &self.origin_host)
            .field("origin_port", &self.origin_port)
            .field("der_len", &self.der.len())
            .field("sha256", &self.sha256)
            .finish()
    }
}

pub(crate) fn normalize_origin_host(host: &str) -> String {
    host.strip_prefix('[')
        .and_then(|stripped| stripped.strip_suffix(']'))
        .unwrap_or(host)
        .to_ascii_lowercase()
}

/// OpenSSL/BoringSSL `X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT`
/// (`external/boringssl/src/include/openssl/x509.h:2981`, checked 2026-12-13).
const X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT: std::ffi::c_int = 18;

#[derive(Default)]
pub(crate) struct CapturedUntrusted {
    certificate: Option<UntrustedCertificate>,
    has_leaf: bool,
    verify_errors: Vec<String>,
    saw_self_signed: bool,
}

impl CapturedUntrusted {
    pub(crate) fn record(
        &mut self,
        leaf: Option<&X509Ref>,
        error: X509VerifyResult,
        is_leaf: bool,
    ) {
        self.record_error(error);
        if let Some(cert) = leaf
            && (self.certificate.is_none() || (is_leaf && !self.has_leaf))
            && let Some(extracted) = extract_certificate_fields(cert)
        {
            self.certificate = Some(extracted);
            self.has_leaf = is_leaf;
        }
    }

    fn record_error(&mut self, error: X509VerifyResult) {
        if error.as_raw() == X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT {
            self.saw_self_signed = true;
        }
        if error != X509VerifyResult::OK {
            let message = error.error_string();
            if !self
                .verify_errors
                .iter()
                .any(|existing| existing == message)
            {
                self.verify_errors.push(message.to_owned());
            }
        }
    }

    fn finalize(
        mut self,
        peer_leaf: Option<&X509Ref>,
        final_verified: X509VerifyResult,
    ) -> Option<UntrustedCertificate> {
        self.record_error(final_verified);
        let mut certificate = self
            .certificate
            .or_else(|| peer_leaf.and_then(extract_certificate_fields))?;
        certificate.is_self_signed = self.saw_self_signed;
        certificate.verify_error = self.verify_errors.join("; ");
        Some(certificate)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum HandshakeVerification<'a> {
    Platform(&'a Mutex<CapturedUntrusted>),
    Pinned(&'a AtomicBool),
}

#[derive(Debug)]
pub(crate) enum TlsFailure {
    Setup(ErrorStack),
    Connection(io::Error),
    Untrusted {
        result: X509VerifyResult,
        certificate: Option<Box<UntrustedCertificate>>,
    },
    PinnedCertificateMismatch,
    Protocol(openssl::ssl::Error),
}

impl fmt::Display for TlsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setup(_) => f.write_str("TLS cannot be set up for the connection"),
            Self::Connection(_) => f.write_str("the connection failed during the TLS handshake"),
            Self::Untrusted { result, .. } => write!(
                f,
                "the certificate of the host is not trusted: {}",
                result.error_string()
            ),
            Self::PinnedCertificateMismatch => {
                f.write_str("the host presented a different certificate than the accepted one")
            }
            Self::Protocol(_) => f.write_str("the TLS handshake with the host failed"),
        }
    }
}

impl Error for TlsFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Setup(source) => Some(source),
            Self::Connection(source) => Some(source),
            Self::Protocol(source) => Some(source),
            Self::Untrusted { .. } | Self::PinnedCertificateMismatch => None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct TlsStream {
    tcp: TcpStream,
    tls: SslStream<Ciphertext>,
    shutdown_sent: bool,
}

pub(crate) async fn connect_tls(
    config: ConnectConfiguration,
    name: &str,
    mut tcp: TcpStream,
    verification: HandshakeVerification<'_>,
) -> Result<TlsStream, TlsFailure> {
    let mut handshake = config.connect(name, Ciphertext::new());
    loop {
        let mut halfway = match handshake {
            Ok(tls) => {
                let mut stream = TlsStream {
                    tcp,
                    tls,
                    shutdown_sent: false,
                };
                future::poll_fn(|cx| stream.poll_send(cx))
                    .await
                    .map_err(TlsFailure::Connection)?;
                return Ok(stream);
            }
            Err(HandshakeError::SetupFailure(stack)) => return Err(TlsFailure::Setup(stack)),
            Err(HandshakeError::Failure(halfway)) => {
                return Err(classify_handshake_failure(halfway, verification));
            }
            Err(HandshakeError::WouldBlock(halfway)) => halfway,
        };
        let ciphertext = halfway.get_mut();
        future::poll_fn(|cx| send(&mut tcp, ciphertext, cx))
            .await
            .map_err(TlsFailure::Connection)?;
        future::poll_fn(|cx| receive(&mut tcp, ciphertext, cx))
            .await
            .map_err(TlsFailure::Connection)?;
        handshake = halfway.handshake();
    }
}

fn classify_handshake_failure(
    halfway: MidHandshakeSslStream<Ciphertext>,
    verification: HandshakeVerification<'_>,
) -> TlsFailure {
    let verified = halfway.ssl().verify_result();
    match verification {
        HandshakeVerification::Pinned(rejected) => {
            if verified != X509VerifyResult::OK || rejected.load(Ordering::Relaxed) {
                return TlsFailure::PinnedCertificateMismatch;
            }
        }
        HandshakeVerification::Platform(captured_untrusted) => {
            if verified != X509VerifyResult::OK {
                let peer_leaf = halfway.ssl().peer_certificate();
                let captured = captured_untrusted
                    .lock()
                    .map(|mut guard| std::mem::take(&mut *guard))
                    .unwrap_or_default();
                let certificate = captured
                    .finalize(peer_leaf.as_deref(), verified)
                    .map(Box::new);
                return TlsFailure::Untrusted {
                    result: verified,
                    certificate,
                };
            }
        }
    }
    match halfway.into_error().into_io_error() {
        Ok(failed_connection) => TlsFailure::Connection(failed_connection),
        Err(protocol) => TlsFailure::Protocol(protocol),
    }
}

fn extract_certificate_fields(cert: &X509Ref) -> Option<UntrustedCertificate> {
    let der = cert.to_der().ok()?;
    let sha256 = Sha256Digest::of(&der);
    Some(UntrustedCertificate {
        der,
        sha256,
        subject: format_x509_name(cert.subject_name()),
        issuer: format_x509_name(cert.issuer_name()),
        sans: extract_sans(cert),
        not_before: cert.not_before().to_string(),
        not_after: cert.not_after().to_string(),
        is_self_signed: false,
        verify_error: String::new(),
    })
}

fn format_x509_name(name: &X509NameRef) -> String {
    name.entries()
        .map(|entry| {
            let key = entry.object().nid().short_name().unwrap_or("?");
            let value = entry.data().as_utf8().map_or_else(
                |_| String::from_utf8_lossy(entry.data().as_slice()).into_owned(),
                |utf8| utf8.to_string(),
            );
            format!("{key}={value}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn extract_sans(cert: &X509Ref) -> Vec<String> {
    let Some(names) = cert.subject_alt_names() else {
        return Vec::new();
    };
    names
        .iter()
        .filter_map(|name| {
            if let Some(dns) = name.dnsname() {
                return Some(dns.to_owned());
            }
            let ip = name.ipaddress()?;
            match ip.len() {
                4 => <[u8; 4]>::try_from(ip)
                    .ok()
                    .map(|bytes| IpAddr::V4(Ipv4Addr::from(bytes)).to_string()),
                16 => <[u8; 16]>::try_from(ip)
                    .ok()
                    .map(|bytes| IpAddr::V6(Ipv6Addr::from(bytes)).to_string()),
                _ => None,
            }
        })
        .collect()
}

fn send(
    tcp: &mut TcpStream,
    ciphertext: &mut Ciphertext,
    cx: &mut Context<'_>,
) -> Poll<io::Result<()>> {
    while !ciphertext.to_send.is_empty() {
        let sent = ready!(Pin::new(&mut *tcp).poll_write(cx, &ciphertext.to_send))?;
        if sent == 0 {
            return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
        }
        ciphertext.to_send.advance(sent);
    }
    Poll::Ready(Ok(()))
}

fn receive(
    tcp: &mut TcpStream,
    ciphertext: &mut Ciphertext,
    cx: &mut Context<'_>,
) -> Poll<io::Result<()>> {
    let mut arrived = ReadBuf::new(&mut ciphertext.arriving);
    ready!(Pin::new(&mut *tcp).poll_read(cx, &mut arrived))?;
    let filled = arrived.filled();
    if filled.is_empty() {
        ciphertext.peer_closed = true;
    }
    ciphertext.received.extend(filled);
    Poll::Ready(Ok(()))
}

impl TlsStream {
    fn poll_send(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        send(&mut self.tcp, self.tls.get_mut(), cx)
    }

    fn poll_receive(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        receive(&mut self.tcp, self.tls.get_mut(), cx)
    }

    fn poll_move_ciphertext_for(
        &mut self,
        failure: openssl::ssl::Error,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        match failure.code() {
            ErrorCode::WANT_READ => {
                let _sent_or_waiting_for_room = self.poll_send(cx)?;
                self.poll_receive(cx)
            }
            ErrorCode::WANT_WRITE => self.poll_send(cx),
            _ => Poll::Ready(Err(convert_openssl_error_to_io(failure))),
        }
    }
}

fn convert_openssl_error_to_io(failure: openssl::ssl::Error) -> io::Error {
    failure.into_io_error().unwrap_or_else(io::Error::other)
}

impl AsyncRead for TlsStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            match this.tls.ssl_read(buf.initialize_unfilled()) {
                Ok(read) => {
                    buf.advance(read);
                    return Poll::Ready(Ok(()));
                }
                Err(closed) if closed.code() == ErrorCode::ZERO_RETURN => {
                    return Poll::Ready(Ok(()));
                }
                Err(failure) => ready!(this.poll_move_ciphertext_for(failure, cx))?,
            }
        }
    }
}

impl AsyncWrite for TlsStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        ready!(this.poll_send(cx))?;
        loop {
            match this.tls.ssl_write(bytes) {
                Ok(written) => {
                    let _sent_or_waiting_for_room = this.poll_send(cx)?;
                    return Poll::Ready(Ok(written));
                }
                Err(failure) => ready!(this.poll_move_ciphertext_for(failure, cx))?,
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_send(cx))?;
        Pin::new(&mut this.tcp).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.shutdown_sent {
            let _close_notify_written = this.tls.shutdown().map_err(convert_openssl_error_to_io)?;
            this.shutdown_sent = true;
        }
        ready!(this.poll_send(cx))?;
        Pin::new(&mut this.tcp).poll_shutdown(cx)
    }
}

impl Connection for TlsStream {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}
