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
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use bytes::{Buf, BytesMut};
use hyper_util::client::legacy::connect::{Connected, Connection};
use openssl::error::ErrorStack;
use openssl::ssl::{
    ConnectConfiguration, ErrorCode, HandshakeError, MidHandshakeSslStream, SslStream,
};
use openssl::x509::X509VerifyResult;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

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

#[derive(Debug)]
pub(crate) enum TlsFailure {
    Setup(ErrorStack),
    Connection(io::Error),
    Untrusted(X509VerifyResult),
    Protocol(openssl::ssl::Error),
}

impl fmt::Display for TlsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setup(_) => f.write_str("TLS cannot be set up for the connection"),
            Self::Connection(_) => f.write_str("the connection failed during the TLS handshake"),
            Self::Untrusted(result) => write!(
                f,
                "the certificate of the host is not trusted: {}",
                result.error_string()
            ),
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
            Self::Untrusted(_) => None,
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
                return Err(classify_handshake_failure(halfway));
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

fn classify_handshake_failure(halfway: MidHandshakeSslStream<Ciphertext>) -> TlsFailure {
    let verified = halfway.ssl().verify_result();
    if verified != X509VerifyResult::OK {
        return TlsFailure::Untrusted(verified);
    }
    match halfway.into_error().into_io_error() {
        Ok(failed_connection) => TlsFailure::Connection(failed_connection),
        Err(protocol) => TlsFailure::Protocol(protocol),
    }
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
