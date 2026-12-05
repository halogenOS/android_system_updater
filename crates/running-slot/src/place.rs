// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Where the running slot holds a piece, and the reads of its bytes from there.

use std::fs::File;
use std::num::NonZeroUsize;
use std::rc::Rc;

use byte_file::FileSource;
use byte_io::{BodyPass, ByteSource, Scratch, SliceSource, SourceBody, SourceError};
use fs_read::{ImageFiles, InodeNumber};
use release::PartitionName;
use update_core::{Piece, PieceSink, WriteRefused};

use crate::SlotReadError;

/// The bytes read from a partition and handed on at a time. A product choice: large enough for
/// sequential reads of flash storage, small next to the memory of a phone.
pub(crate) const READ_LEN: NonZeroUsize =
    NonZeroUsize::new(1024 * 1024).expect("1 MiB is not zero");

/// Where the running slot holds a piece.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Place {
    /// The piece is the image at the start of the partition.
    Whole { partition: PartitionName },
    /// The piece is the regular file of this inode in the filesystem of the partition.
    File {
        partition: PartitionName,
        inode: InodeNumber,
    },
}

impl Place {
    pub(crate) fn partition(&self) -> &PartitionName {
        match self {
            Self::Whole { partition } | Self::File { partition, .. } => partition,
        }
    }
}

/// Why a copy of a held piece into a sink stopped.
#[derive(Debug)]
pub(crate) enum CopyStop {
    /// The bytes cannot be read from the running slot.
    Unreadable(SlotReadError),
    /// The store failed to write the bytes.
    WriteRefused,
}

impl From<SlotReadError> for CopyStop {
    fn from(error: SlotReadError) -> Self {
        Self::Unreadable(error)
    }
}

impl From<SourceError> for CopyStop {
    fn from(error: SourceError) -> Self {
        Self::Unreadable(SlotReadError::Read(error))
    }
}

/// Writes the bytes of `piece`, held at `place` in the partition `partition`, into `into` after
/// the bytes it already received. It blocks.
pub(crate) fn copy_piece(
    partition: File,
    place: &Place,
    piece: Piece,
    mut into: PieceSink,
) -> Result<(), CopyStop> {
    let from = into.received();
    let source = open_partition(partition)?;
    visit_piece_bytes(source, place, piece, from, |bytes| {
        into.blocking_write(bytes)
            .map_err(|WriteRefused| CopyStop::WriteRefused)
    })
}

/// `partition` as a source of its bytes, measured by seeking to its end.
pub(crate) fn open_partition(partition: File) -> Result<Rc<dyn ByteSource>, SlotReadError> {
    let source = FileSource::from_file(partition).map_err(SlotReadError::Measure)?;
    Ok(Rc::new(source))
}

/// Passes the bytes of `piece`, held at `place` in `partition`, from byte `from` on to `visit`.
pub(crate) fn visit_piece_bytes<E: From<SlotReadError> + From<SourceError>>(
    partition: Rc<dyn ByteSource>,
    place: &Place,
    piece: Piece,
    from: u64,
    visit: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    let mut scratch = Scratch::new(READ_LEN);
    match place {
        Place::Whole { .. } => {
            let rest = piece.size.saturating_sub(from);
            let slice = SliceSource::new(partition, from, rest)?;
            let body = SourceBody::new(Rc::new(slice));
            let _passed_the_rest: u64 =
                BodyPass::open(&body)?.visit_next(rest, &mut scratch, visit)?;
        }
        Place::File { inode, .. } => {
            let files = ImageFiles::open(partition).map_err(SlotReadError::Filesystem)?;
            let file = files
                .file_by_inode(*inode)
                .map_err(SlotReadError::Filesystem)?
                .ok_or(SlotReadError::FileGone { inode: *inode })?;
            let mut pass = BodyPass::open(&*file.body)?;
            let _skipped_bytes_already_received: u64 =
                pass.visit_next(from, &mut scratch, |_| Ok::<(), E>(()))?;
            let _passed_the_rest: u64 = pass.visit_next(u64::MAX, &mut scratch, visit)?;
        }
    }
    Ok(())
}
