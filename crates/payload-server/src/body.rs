// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::ops::Range;

use bytes::Bytes;
use hyper::body::Frame;
use tokio::sync::mpsc;

/// The client of a response stopped reading it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClientLeft;

impl fmt::Display for ClientLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the client stopped reading the response")
    }
}

impl Error for ClientLeft {}

/// A payload sent by a server.
pub trait PayloadBody: Send + Sync + 'static {
    /// Why the bytes of a range stopped before its end.
    type Stop: Error + Send + Sync + 'static;

    /// The length of the payload in bytes.
    fn size(&self) -> u64;

    /// Sends the bytes of `range` to `out` in order. It blocks, so the server runs it on a thread
    /// for blocking work.
    ///
    /// # Errors
    ///
    /// Stops when the client left, and when the bytes cannot be produced.
    fn write_range(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<Self::Stop>,
    ) -> Result<(), Self::Stop>;
}

/// The response that receives the bytes of a range in order. `E` is the error with which the
/// payload ends the response.
pub struct ResponseOut<E> {
    pub(crate) frames: mpsc::Sender<Result<Frame<Bytes>, E>>,
}

impl<E> ResponseOut<E> {
    /// Sends `bytes` to the client once it has read the bytes before them. It blocks.
    ///
    /// # Errors
    ///
    /// Fails once the client stopped reading the response.
    pub fn send(&mut self, bytes: Vec<u8>) -> Result<(), ClientLeft> {
        self.frames
            .blocking_send(Ok(Frame::data(Bytes::from(bytes))))
            .map_err(|_client_gone| ClientLeft)
    }

    /// Sends `bytes` asynchronously to the client once it has read the bytes before them.
    ///
    /// # Errors
    ///
    /// Fails once the client stopped reading the response.
    pub async fn send_async(&mut self, bytes: Bytes) -> Result<(), ClientLeft> {
        self.frames
            .send(Ok(Frame::data(bytes)))
            .await
            .map_err(|_client_gone| ClientLeft)
    }

    /// Waits until the client stops reading the response.
    pub async fn wait_until_left(&self) -> ClientLeft {
        self.frames.closed().await;
        ClientLeft
    }
}
