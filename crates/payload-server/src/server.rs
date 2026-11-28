// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, PoisonError};

use http::uri::Scheme;
use http::{StatusCode, Uri};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::{PayloadBody, Token};

mod accept;
mod connection;
mod response;

pub use accept::AcceptFailure;

const PAYLOAD_PATH: &str = "/payload";

enum Serving<B> {
    Open(Arc<B>),
    Failed,
    Closed,
}

impl<B> Serving<B> {
    fn body(&self) -> Result<Arc<B>, StatusCode> {
        match self {
            Self::Open(body) => Ok(Arc::clone(body)),
            Self::Failed => Err(StatusCode::INTERNAL_SERVER_ERROR),
            Self::Closed => Err(StatusCode::GONE),
        }
    }
}

struct Payload<B> {
    token: Token,
    serving: Serving<B>,
}

/// Every payload given to the server, each found by its token. The server never removes an
/// entry, so a request with the token of a closed payload gets 410 Gone.
struct Payloads<B>(Mutex<Vec<Payload<B>>>);

impl<B> Payloads<B> {
    fn with<T>(&self, use_payloads: impl FnOnce(&mut Vec<Payload<B>>) -> T) -> T {
        use_payloads(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Sends the payloads of a process on the loopback address, one at a time, until it is dropped
/// or it stops accepting connections.
pub struct PayloadServer<B> {
    payload_uri: Uri,
    payloads: Arc<Payloads<B>>,
    accepting: JoinHandle<()>,
    stopped: watch::Receiver<Option<Arc<AcceptFailure>>>,
}

/// Why a payload server cannot start.
#[derive(Debug)]
pub enum StartFailure {
    /// The server cannot bind a port of the loopback address.
    Bind(io::Error),
    /// The address of the bound socket cannot be read.
    LocalAddress(io::Error),
    /// The address of the socket does not make a URI.
    Uri(http::Error),
}

impl fmt::Display for StartFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bind(_) => "the server cannot bind a port of the loopback address",
            Self::LocalAddress(_) => "the address of the bound socket cannot be read",
            Self::Uri(_) => "the address of the socket does not make a URI",
        })
    }
}

impl Error for StartFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Bind(source) | Self::LocalAddress(source) => Some(source),
            Self::Uri(source) => Some(source),
        }
    }
}

impl<B: PayloadBody> PayloadServer<B> {
    /// Listens on a free port of the loopback address, without a payload to send yet.
    ///
    /// # Errors
    ///
    /// Fails when the server cannot bind a port of the loopback address or read its address.
    pub async fn start() -> Result<Self, StartFailure> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(StartFailure::Bind)?;
        let address = listener.local_addr().map_err(StartFailure::LocalAddress)?;
        let payload_uri = Uri::builder()
            .scheme(Scheme::HTTP)
            .authority(address.to_string())
            .path_and_query(PAYLOAD_PATH)
            .build()
            .map_err(StartFailure::Uri)?;
        let payloads = Arc::new(Payloads(Mutex::new(Vec::new())));
        let (stop, stopped) = watch::channel(None);
        let accepting = tokio::spawn({
            let payloads = Arc::clone(&payloads);
            async move {
                let failure = accept::accept_connections(listener, payloads).await;
                let _no_earlier_failure = stop.send_replace(Some(Arc::new(failure)));
            }
        });
        Ok(Self {
            payload_uri,
            payloads,
            accepting,
            stopped,
        })
    }

    /// Waits until the server stops accepting connections, and returns why.
    pub async fn wait_until_stopped(&self) -> Arc<AcceptFailure> {
        let mut stopped = self.stopped.clone();
        loop {
            if let Some(failure) = stopped.borrow_and_update().as_ref() {
                return Arc::clone(failure);
            }
            if stopped.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }

    /// The address to request a payload from.
    #[must_use]
    pub fn payload_uri(&self) -> &Uri {
        &self.payload_uri
    }

    /// Sends `body` to the requests with `token`, and closes the payload sent before.
    #[must_use]
    pub fn serve(&self, body: Arc<B>, token: Token) -> ServedPayload<B> {
        let index = self.payloads.with(|payloads| {
            for earlier in payloads.iter_mut() {
                if matches!(earlier.serving, Serving::Open(_)) {
                    earlier.serving = Serving::Closed;
                }
            }
            payloads.push(Payload {
                token,
                serving: Serving::Open(body),
            });
            payloads.len() - 1
        });
        ServedPayload {
            payloads: Arc::clone(&self.payloads),
            index,
        }
    }
}

impl<B> Drop for PayloadServer<B> {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

/// A payload sent by a server. Dropping it closes it.
pub struct ServedPayload<B> {
    payloads: Arc<Payloads<B>>,
    index: usize,
}

impl<B> ServedPayload<B> {
    /// Returns 500 Internal Server Error for every later request for the payload.
    pub fn fail(&self) {
        self.set(Serving::Failed);
    }

    /// Returns 410 Gone for every later request for the payload.
    pub fn close(&self) {
        self.set(Serving::Closed);
    }

    fn set(&self, serving: Serving<B>) {
        self.payloads
            .with(|payloads| payloads[self.index].serving = serving);
    }
}

impl<B> Drop for ServedPayload<B> {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
#[path = "server/tests.rs"]
mod tests;
