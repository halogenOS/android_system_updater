// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;

use url::Url;

use crate::StockProblem;
use crate::address::RedactedAddress;

/// Why the bytes from a source for a piece are not the piece listed by the release.
#[derive(Debug)]
pub enum Difference {
    /// The host sent other bytes than the release lists.
    Host(HostDifference),
    /// The stock firmware cannot be read as the release describes it.
    Stock(StockProblem),
}

/// Bytes sent by a host for a file, which are not the file listed by the release.
#[derive(Debug)]
pub struct HostDifference {
    /// The address of the file.
    pub address: RedactedAddress,
    /// How the bytes differ from the file.
    pub kind: HostDifferenceKind,
}

/// How the bytes sent by a host differ from the file listed by the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostDifferenceKind {
    /// The host sent fewer bytes than the file contains.
    EndedEarly {
        /// The bytes of the file that arrived.
        received: u64,
    },
    /// The host sent other bytes than the release lists.
    OtherBytes,
    /// The host sent a range that does not start where the request expected, or ends after it.
    OtherRange,
    /// The host sent a document that does not parse.
    UnreadableDocument,
}

impl HostDifference {
    /// The difference `kind` of the bytes from `address`. It stores the address without the
    /// parts that can contain a secret.
    #[must_use]
    pub fn new(address: &Url, kind: HostDifferenceKind) -> Self {
        Self {
            address: RedactedAddress::of(address),
            kind,
        }
    }
}

impl fmt::Display for HostDifference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let address = &self.address;
        match self.kind {
            HostDifferenceKind::EndedEarly { received } => {
                write!(
                    formatter,
                    "the transfer from {address} ended after {received} bytes"
                )
            }
            HostDifferenceKind::OtherBytes => {
                write!(
                    formatter,
                    "{address} has other bytes than the release lists"
                )
            }
            HostDifferenceKind::OtherRange => {
                write!(
                    formatter,
                    "the host at {address} sent another range than requested"
                )
            }
            HostDifferenceKind::UnreadableDocument => {
                write!(
                    formatter,
                    "the host at {address} sent a document that does not parse"
                )
            }
        }
    }
}

impl Error for HostDifference {}

impl From<HostDifference> for Difference {
    fn from(difference: HostDifference) -> Self {
        Self::Host(difference)
    }
}

impl From<StockProblem> for Difference {
    fn from(problem: StockProblem) -> Self {
        Self::Stock(problem)
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Host(_) => "the host sent other bytes than the release lists",
            Self::Stock(_) => "the stock firmware cannot be read",
        })
    }
}

impl Error for Difference {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Host(difference) => Some(difference),
            Self::Stock(problem) => Some(problem),
        }
    }
}
