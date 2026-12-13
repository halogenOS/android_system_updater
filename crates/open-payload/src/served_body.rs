// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::ops::Range;

use payload_server::{ClientLeft, PayloadBody, ResponseOut};
use update_core::StreamStop;

use crate::remote_zip::{RemoteZipBody, RemoteZipStop};
use crate::session_body::SessionBody;

/// A payload served by the process loopback [`PayloadServer`](payload_server::PayloadServer):
/// either a published release assembled from pieces or a remote OTA ZIP streamed over HTTPS.
pub struct ServedBody(ServedBodyKind);

enum ServedBodyKind {
    Release(SessionBody),
    RemoteZip(RemoteZipBody),
}

impl ServedBody {
    pub(crate) fn release(body: SessionBody) -> Self {
        Self(ServedBodyKind::Release(body))
    }

    pub(crate) fn remote_zip(body: RemoteZipBody) -> Self {
        Self(ServedBodyKind::RemoteZip(body))
    }
}

/// Why a [`ServedBody`] stopped before the end of its requested range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServedBodyStop(ServedBodyStopKind);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ServedBodyStopKind {
    Release(StreamStop<ClientLeft>),
    RemoteZip(RemoteZipStop),
}

impl fmt::Display for ServedBodyStop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            ServedBodyStopKind::Release(stop) => stop.fmt(f),
            ServedBodyStopKind::RemoteZip(stop) => stop.fmt(f),
        }
    }
}

impl Error for ServedBodyStop {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.0 {
            ServedBodyStopKind::Release(stop) => Some(stop),
            ServedBodyStopKind::RemoteZip(stop) => Some(stop),
        }
    }
}

impl PayloadBody for ServedBody {
    type Stop = ServedBodyStop;

    fn size(&self) -> u64 {
        match &self.0 {
            ServedBodyKind::Release(body) => body.size(),
            ServedBodyKind::RemoteZip(body) => body.size(),
        }
    }

    fn write_range(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<Self::Stop>,
    ) -> Result<(), Self::Stop> {
        match &self.0 {
            ServedBodyKind::Release(body) => body
                .write_range_to(range, out)
                .map_err(|stop| ServedBodyStop(ServedBodyStopKind::Release(stop))),
            ServedBodyKind::RemoteZip(body) => body
                .write_range_to(range, out)
                .map_err(|stop| ServedBodyStop(ServedBodyStopKind::RemoteZip(stop))),
        }
    }
}
