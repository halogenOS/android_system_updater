// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::future::Future;
use std::ops::Range;
use std::sync::Weak;

use payload_server::{ClientLeft, PayloadBody, ResponseOut};
use release_sources::{Difference, HostProblem};
use update_core::{RangeOut, Session, StreamStop};

/// The payload sent by a session while the session is open. The payload does not extend the
/// life of the session: a closed session ends the responses that read from it.
pub struct SessionBody {
    session: Weak<Session<HostProblem, Difference>>,
    size: u64,
}

impl SessionBody {
    pub(crate) fn new(session: Weak<Session<HostProblem, Difference>>, size: u64) -> Self {
        Self { session, size }
    }

    pub(crate) fn write_range_to<E>(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<E>,
    ) -> Result<(), StreamStop<ClientLeft>> {
        self.session
            .upgrade()
            .ok_or(StreamStop::SessionClosed)?
            .write_range(range, &mut ResponseRange(out))
    }
}

impl PayloadBody for SessionBody {
    type Stop = StreamStop<ClientLeft>;

    fn size(&self) -> u64 {
        self.size
    }

    fn write_range(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<Self::Stop>,
    ) -> Result<(), Self::Stop> {
        self.write_range_to(range, out)
    }
}

struct ResponseRange<'a, E>(&'a mut ResponseOut<E>);

impl<E> RangeOut for ResponseRange<'_, E> {
    type Failure = ClientLeft;

    fn send(&mut self, bytes: Vec<u8>) -> Result<(), ClientLeft> {
        self.0.send(bytes)
    }

    fn wait_until_left(&self) -> impl Future<Output = ClientLeft> {
        self.0.wait_until_left()
    }
}
