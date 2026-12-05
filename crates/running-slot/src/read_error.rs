// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;

use byte_io::SourceError;
use fs_read::{FsReadError, InodeNumber};

/// Why the bytes of a piece cannot be read from the running slot.
#[derive(Debug)]
pub enum SlotReadError {
    /// The running slot does not hold the piece.
    NotHeld,
    /// The descriptor of the partition cannot be duplicated for the read.
    Duplicate(io::Error),
    /// The length of the partition cannot be measured.
    Measure(io::Error),
    /// The bytes of the partition cannot be read.
    Read(SourceError),
    /// The filesystem of the partition cannot be read.
    Filesystem(FsReadError),
    /// The filesystem of the partition no longer has a regular file at the inode found by the
    /// index.
    FileGone {
        /// The number of the inode.
        inode: InodeNumber,
    },
}

impl From<SourceError> for SlotReadError {
    fn from(error: SourceError) -> Self {
        Self::Read(error)
    }
}

impl fmt::Display for SlotReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHeld => f.write_str("the running slot does not hold the piece"),
            Self::Duplicate(_) => {
                f.write_str("the descriptor of the partition cannot be duplicated")
            }
            Self::Measure(_) => f.write_str("the length of the partition cannot be measured"),
            Self::Read(_) => f.write_str("the bytes of the partition cannot be read"),
            Self::Filesystem(_) => f.write_str("the filesystem of the partition cannot be read"),
            Self::FileGone { inode } => write!(
                f,
                "the filesystem of the partition has no regular file at inode {}",
                inode.get()
            ),
        }
    }
}

impl Error for SlotReadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Duplicate(source) | Self::Measure(source) => Some(source),
            Self::Read(source) => Some(source),
            Self::Filesystem(source) => Some(source),
            Self::NotHeld | Self::FileGone { .. } => None,
        }
    }
}

impl From<SlotReadError> for io::Error {
    fn from(error: SlotReadError) -> Self {
        Self::other(error)
    }
}
