// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;

use image_build::StoredImageBuildError;
use release::PartitionName;

use crate::{Piece, PieceMismatch, PlanFault, StockHost};

/// Why a session cannot send the payload. The session reports it once to the listener.
#[derive(Debug)]
pub enum SessionFailure<P, D> {
    /// The metadata file is longer than updaterd reads into memory.
    MetadataTooLarge {
        /// The size of the metadata file listed by the release.
        size: u64,
        /// The longest metadata file read by updaterd.
        limit: u64,
    },
    /// The signed metadata does not describe the payload listed by the release.
    Plan(PlanFault),
    /// A piece cannot be stored.
    Piece {
        /// The piece that cannot be stored.
        piece: Piece,
        /// Why it cannot be stored.
        failure: PieceFailure<P, D>,
    },
    /// A stored piece cannot be read.
    PieceUnreadable {
        /// The piece that cannot be read.
        piece: Piece,
        /// Why the read failed.
        source: io::Error,
    },
    /// The bytes of an operation differ from the hash in the signed manifest.
    OperationDiffers {
        /// The partition of the operation.
        partition: PartitionName,
        /// The index of the operation among those of its partition.
        operation: usize,
    },
    /// The image of a partition cannot be built from its stored pieces.
    Build {
        /// The partition whose image cannot be built.
        partition: PartitionName,
        /// Why the image cannot be built.
        source: StoredImageBuildError,
    },
    /// The store of the pieces fails.
    Store(io::Error),
}

/// Why a piece is not stored.
#[derive(Debug)]
pub enum PieceFailure<P, D> {
    /// The sources of the session do not have the piece.
    NoSource,
    /// The host failed, and a later request may fail too.
    Refused(P),
    /// Contacting the host requires user approval that was not granted.
    HostConsentRequired(StockHost),
    /// The bytes from the source are not the piece listed by the release.
    Differs(D),
    /// The bytes have another size or SHA-256 than the piece lists.
    Mismatch(PieceMismatch),
    /// The disk is full.
    StorageFull {
        /// The number of bytes still to be stored by the window.
        needed: u64,
    },
    /// The store of the pieces fails.
    Store(io::Error),
    /// The source cannot read the bytes of the piece on the phone.
    Unreadable(io::Error),
    /// A try failed with `after`, and the random source of the system failed to draw the pause
    /// before the next try.
    PauseNotDrawn {
        /// Why the try failed.
        after: P,
        /// Why the pause cannot be drawn.
        source: io::Error,
    },
}

impl<P, D> fmt::Display for SessionFailure<P, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetadataTooLarge { size, limit } => write!(
                f,
                "the metadata file has {size} bytes, more than the {limit} bytes that are read"
            ),
            Self::Plan(_) => f.write_str("the signed metadata does not describe the payload"),
            Self::Piece { piece, .. } => {
                write!(f, "the piece {} cannot be stored", piece.sha256)
            }
            Self::PieceUnreadable { piece, .. } => {
                write!(f, "the stored piece {} cannot be read", piece.sha256)
            }
            Self::OperationDiffers {
                partition,
                operation,
            } => write!(
                f,
                "operation {operation} of {partition} differs from the signed manifest"
            ),
            Self::Build { partition, .. } => write!(f, "the image of {partition} cannot be built"),
            Self::Store(_) => f.write_str("the store of the pieces fails"),
        }
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for SessionFailure<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Plan(source) => Some(source),
            Self::Piece { failure, .. } => Some(failure),
            Self::PieceUnreadable { source, .. } | Self::Store(source) => Some(source),
            Self::Build { source, .. } => Some(source),
            Self::MetadataTooLarge { .. } | Self::OperationDiffers { .. } => None,
        }
    }
}

impl<P: fmt::Display, D> fmt::Display for PieceFailure<P, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSource => f.write_str("the sources of the session do not have the piece"),
            Self::Refused(_) => f.write_str("the host rejected the piece"),
            Self::HostConsentRequired(host) => write!(f, "host {host} was not approved"),
            Self::Differs(_) => f.write_str("the source has other bytes than the release lists"),
            Self::Mismatch(_) => f.write_str("the written bytes are not the listed piece"),
            Self::StorageFull { needed } => {
                write!(f, "the disk is full, and {needed} more bytes are needed")
            }
            Self::Store(_) => f.write_str("the store of the pieces fails"),
            Self::Unreadable(_) => f.write_str("the source cannot read the piece on the phone"),
            Self::PauseNotDrawn { after, .. } => {
                write!(
                    f,
                    "the pause before the next try cannot be drawn after {after}"
                )
            }
        }
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for PieceFailure<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Refused(problem) => Some(problem),
            Self::Differs(difference) => Some(difference),
            Self::Mismatch(source) => Some(source),
            Self::Store(source) | Self::Unreadable(source) | Self::PauseNotDrawn { source, .. } => {
                Some(source)
            }
            Self::NoSource | Self::HostConsentRequired(_) | Self::StorageFull { .. } => None,
        }
    }
}

impl fmt::Display for PieceMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PastSize => f.write_str("the bytes go past the listed size of the piece"),
            Self::Differs { size, sha256 } => write!(
                f,
                "the {size} bytes written, of SHA-256 {sha256}, differ from the piece"
            ),
            Self::Commit(_) => f.write_str("the piece cannot be moved to its name"),
        }
    }
}

impl Error for PieceMismatch {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Commit(source) => Some(source),
            Self::PastSize | Self::Differs { .. } => None,
        }
    }
}
