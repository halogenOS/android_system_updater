// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use byte_file::{
    FileSource, PartialFile, partial_path, remove_folder_if_present, remove_if_present,
};
use byte_io::{ByteSource, to_len};
use sha256::{RunningDigest, Sha256Digest};
use tokio::sync::OwnedMutexGuard;

use crate::{KeyedLocks, Piece};

const SCRATCH_NAME: &str = "scratch";

/// The pieces of one payload, each in a file named by its SHA-256. A stored piece always has the
/// listed bytes: a piece is moved to its name only after its size and SHA-256 are checked. The
/// pieces can always be fetched again, so the store may lose any of them. The store blocks while
/// it reads and writes, so callers run it on threads for blocking work.
#[derive(Debug)]
pub struct PieceStore {
    dir: PathBuf,
    /// The lock of each piece opened by a writer, so that one writer of a piece writes at
    /// a time.
    writing: KeyedLocks<Sha256Digest>,
}

pub(crate) type WritingRight = OwnedMutexGuard<()>;

impl PieceStore {
    /// The store of the payload whose SHA-256 is `payload`, in a folder of that name in `root`.
    /// It stores the pieces of earlier sessions of that payload and deletes the stores of every
    /// other payload, since a phone updates to one payload at a time.
    ///
    /// # Errors
    ///
    /// Fails when `root` cannot be read, another store cannot be deleted, or the folder cannot be
    /// made.
    pub fn open(root: &Path, payload: Sha256Digest) -> io::Result<Self> {
        let name = payload.to_string();
        fs::create_dir_all(root)?;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if entry.file_name() != name.as_str() {
                remove_entry(&entry.path())?;
            }
        }
        let dir = root.join(name);
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            writing: KeyedLocks::default(),
        })
    }

    /// Deletes the stores of every payload in `root`, once the phone has updated.
    ///
    /// # Errors
    ///
    /// Fails when a store exists and cannot be deleted.
    pub fn delete_all(root: &Path) -> io::Result<()> {
        remove_folder_if_present(root)
    }

    /// Creates the folder for files stored by a source while it fetches, then returns the path of
    /// the folder. Deleting the store deletes the folder too.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be made.
    pub fn create_scratch_dir(&self) -> io::Result<PathBuf> {
        let scratch = self.dir.join(SCRATCH_NAME);
        fs::create_dir_all(&scratch)?;
        Ok(scratch)
    }

    pub(crate) async fn acquire_writing_right(&self, sha256: Sha256Digest) -> WritingRight {
        self.writing.lock(sha256).await
    }

    /// Whether the store already holds the complete verified bytes of `piece`.
    ///
    /// # Errors
    ///
    /// Fails when the metadata of the stored piece cannot be read.
    pub fn holds(&self, piece: &Piece) -> io::Result<bool> {
        match fs::metadata(self.build_stored_path(&piece.sha256)) {
            Ok(metadata) => Ok(metadata.is_file() && metadata.len() == piece.size),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The bytes of `piece` that the store has: the length of the stored piece, else of its
    /// partial file, else 0.
    pub(crate) fn stored_len(&self, piece: &Piece) -> io::Result<u64> {
        let stored = self.build_stored_path(&piece.sha256);
        match fs::metadata(&stored) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::metadata(partial_path(&stored)?) {
                    Err(partial) if partial.kind() == io::ErrorKind::NotFound => Ok(0),
                    measured => measured.map(|metadata| metadata.len()),
                }
            }
            measured => measured.map(|metadata| metadata.len()),
        }
    }

    pub(crate) fn open_writer(
        &self,
        piece: Piece,
        right: &WritingRight,
    ) -> io::Result<PieceWriter> {
        let target = self.build_stored_path(&piece.sha256);
        let (file, stored) = PartialFile::reopen(&target)?;
        if stored.len > piece.size {
            file.discard()?;
            return self.create_writer(piece, right);
        }
        Ok(PieceWriter {
            piece,
            file: file.kept_when_dropped(),
            digest: stored.digest,
            written: stored.len,
            resumed_from: stored.len,
        })
    }

    pub(crate) fn create_writer(
        &self,
        piece: Piece,
        _right: &WritingRight,
    ) -> io::Result<PieceWriter> {
        Ok(PieceWriter {
            piece,
            file: PartialFile::create(&self.build_stored_path(&piece.sha256))?.kept_when_dropped(),
            digest: RunningDigest::default(),
            written: 0,
            resumed_from: 0,
        })
    }

    pub(crate) fn open_piece(&self, sha256: &Sha256Digest) -> io::Result<FileSource> {
        let stored = self.build_stored_path(sha256);
        match FileSource::open(&stored) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match FileSource::open(&partial_path(&stored)?) {
                    Err(partial) if partial.kind() == io::ErrorKind::NotFound => {
                        FileSource::open(&stored)
                    }
                    opened => opened,
                }
            }
            opened => opened,
        }
    }

    pub(crate) fn read_exactly(
        &self,
        sha256: &Sha256Digest,
        offset: u64,
        len: u64,
    ) -> io::Result<Vec<u8>> {
        Ok(self.open_piece(sha256)?.read_exactly(offset, len)?)
    }

    pub(crate) fn delete(&self, piece: &Piece, _right: &WritingRight) -> io::Result<()> {
        let stored = self.build_stored_path(&piece.sha256);
        remove_if_present(&partial_path(&stored)?)?;
        remove_if_present(&stored)
    }

    fn build_stored_path(&self, sha256: &Sha256Digest) -> PathBuf {
        self.dir.join(sha256.to_string())
    }
}

fn remove_entry(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Writes the bytes of one piece into the store as they arrive. Dropped before
/// [`finish`](Self::finish), it leaves the bytes for the next writer for the piece. It blocks
/// while it writes.
pub(crate) struct PieceWriter {
    piece: Piece,
    file: PartialFile,
    digest: RunningDigest,
    written: u64,
    resumed_from: u64,
}

/// The writer of a piece failed to write bytes. The session has the reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteRefused;

#[derive(Debug)]
pub(crate) enum WriteFailure {
    Store(io::Error),
    PastSize,
}

/// Why a written piece is not stored.
#[derive(Debug)]
pub enum PieceMismatch {
    /// The bytes go past the listed size of the piece.
    PastSize,
    /// The bytes have another size or SHA-256 than the piece lists.
    Differs {
        /// The number of bytes written.
        size: u64,
        /// The SHA-256 of the bytes written.
        sha256: Sha256Digest,
    },
    /// The piece cannot be moved to its name.
    Commit(io::Error),
}

impl PieceWriter {
    pub(crate) fn piece(&self) -> Piece {
        self.piece
    }

    pub(crate) fn written(&self) -> u64 {
        self.written
    }

    pub(crate) fn resumed_from(&self) -> u64 {
        self.resumed_from
    }

    /// Appends `bytes` to the piece. They are readable once [`flush`](Self::flush) returns. After
    /// a failure this writer does not append more bytes to the piece.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), WriteFailure> {
        let len = to_len(bytes.len());
        if self.written + len > self.piece.size {
            return Err(WriteFailure::PastSize);
        }
        self.file.write_all(bytes).map_err(WriteFailure::Store)?;
        self.digest.update(bytes);
        self.written += len;
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    pub(crate) fn discard(self) {
        delete_partial(self.file, self.piece);
    }

    pub(crate) fn finish(self) -> Result<(), PieceMismatch> {
        let sha256 = self.digest.finish();
        if self.written != self.piece.size || sha256 != self.piece.sha256 {
            delete_partial(self.file, self.piece);
            return Err(PieceMismatch::Differs {
                size: self.written,
                sha256,
            });
        }
        self.file.commit().map_err(PieceMismatch::Commit)
    }
}

/// Deletes the bytes of `piece` in `file`. When it cannot delete them, it logs the failure and
/// leaves the bytes for the next writer for the piece, which fetches the piece again from
/// byte 0 once the bytes differ from it.
fn delete_partial(file: PartialFile, piece: Piece) {
    if let Err(failure) = file.discard() {
        log::warn!(
            "the partial file of piece {} cannot be deleted: {failure}",
            piece.sha256
        );
    }
}

#[cfg(test)]
#[path = "store/tests.rs"]
mod tests;
