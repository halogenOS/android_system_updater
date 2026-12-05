// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex};

use bytes::Bytes;
use futures::channel::oneshot;
use futures::future::BoxFuture;
use sha256::Sha256Digest;

use crate::{FetchFailure, Piece, PieceSink, PieceSource, RetryReport, WriteRefused};

pub(crate) struct MemoryPieces {
    files: BTreeMap<Sha256Digest, Vec<u8>>,
    over_network: bool,
    log: Mutex<FetchLog>,
    logged: Condvar,
    next_fetch: Mutex<BTreeMap<Sha256Digest, NextFetch>>,
    failed_deletions: Mutex<BTreeMap<Sha256Digest, u32>>,
}

#[derive(Default)]
struct NextFetch {
    holds: BTreeMap<usize, oneshot::Receiver<()>>,
    failed_draw: Option<usize>,
    range_refused: bool,
    other_bytes: bool,
    unreadable: bool,
}

#[derive(Clone, Default)]
pub(crate) struct FetchLog {
    pub(crate) started: Vec<Sha256Digest>,
    pub(crate) written: Vec<Sha256Digest>,
    pub(crate) passed: Vec<Sha256Digest>,
}

impl FetchLog {
    pub(crate) fn started_of(&self, sha256: Sha256Digest) -> usize {
        self.started
            .iter()
            .filter(|started| **started == sha256)
            .count()
    }
}

impl MemoryPieces {
    /// A source that fetches `files` over the network.
    pub(crate) fn new(files: BTreeMap<Sha256Digest, Vec<u8>>) -> Self {
        Self::with_place(files, true)
    }

    /// A source that reads `files` on the phone, as the running slot does.
    pub(crate) fn on_phone(files: BTreeMap<Sha256Digest, Vec<u8>>) -> Self {
        Self::with_place(files, false)
    }

    fn with_place(files: BTreeMap<Sha256Digest, Vec<u8>>, over_network: bool) -> Self {
        Self {
            files,
            over_network,
            log: Mutex::new(FetchLog::default()),
            logged: Condvar::new(),
            next_fetch: Mutex::new(BTreeMap::new()),
            failed_deletions: Mutex::new(BTreeMap::new()),
        }
    }

    pub(crate) fn fail_deletions(&self, sha256: Sha256Digest, passes: u32) {
        let _first_failures = self.failed_deletions.lock().unwrap().insert(sha256, passes);
    }

    pub(crate) fn fail_draw(&self, sha256: Sha256Digest, offset: usize) {
        self.change_next_fetch(sha256, |next| next.failed_draw = Some(offset));
    }

    pub(crate) fn refuse_range(&self, sha256: Sha256Digest) {
        self.change_next_fetch(sha256, |next| next.range_refused = true);
    }

    pub(crate) fn fail_read(&self, sha256: Sha256Digest) {
        self.change_next_fetch(sha256, |next| next.unreadable = true);
    }

    pub(crate) fn serve_other_bytes(&self, sha256: Sha256Digest) {
        self.change_next_fetch(sha256, |next| next.other_bytes = true);
    }

    pub(crate) fn hold(&self, sha256: Sha256Digest, offset: usize) -> oneshot::Sender<()> {
        let (open, held) = oneshot::channel();
        self.change_next_fetch(sha256, |next| {
            let _first_hold = next.holds.insert(offset, held);
        });
        open
    }

    fn change_next_fetch(&self, sha256: Sha256Digest, change: impl FnOnce(&mut NextFetch)) {
        change(self.next_fetch.lock().unwrap().entry(sha256).or_default());
    }

    pub(crate) fn hold_back_fetch(&self, sha256: Sha256Digest) -> oneshot::Sender<()> {
        self.hold(sha256, 0)
    }

    pub(crate) fn log(&self) -> FetchLog {
        self.log.lock().unwrap().clone()
    }

    pub(crate) fn wait_for(&self, reached: impl Fn(&FetchLog) -> bool) -> FetchLog {
        self.logged
            .wait_while(self.log.lock().unwrap(), |log| !reached(log))
            .unwrap()
            .clone()
    }

    fn record(&self, change: impl FnOnce(&mut FetchLog)) {
        change(&mut self.log.lock().unwrap());
        self.logged.notify_all();
    }
}

impl PieceSource<String, String> for Arc<MemoryPieces> {
    fn holds(&self, piece: &Piece) -> bool {
        self.files.contains_key(&piece.sha256)
    }

    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        mut into: PieceSink,
        _retries: &'a dyn RetryReport<String>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<String, String>>> {
        Box::pin(async move {
            let NextFetch {
                holds,
                failed_draw,
                range_refused,
                other_bytes,
                unreadable,
            } = self
                .next_fetch
                .lock()
                .unwrap()
                .remove(&piece.sha256)
                .unwrap_or_default();
            self.record(|log| log.started.push(piece.sha256));
            if range_refused {
                return Err(FetchFailure::RangeRefused(
                    "the host sent 416 Range Not Satisfiable".to_owned(),
                ));
            }
            if unreadable {
                return Err(FetchFailure::Unreadable(io::ErrorKind::InvalidData.into()));
            }
            let mut bytes = Cow::Borrowed(self.files[&piece.sha256].as_slice());
            if other_bytes {
                bytes.to_mut()[0] ^= 1;
            }
            let bytes = &bytes[..failed_draw.unwrap_or(bytes.len())];
            let ends = holds
                .into_iter()
                .map(|(offset, held)| (offset, Some(held)))
                .chain([(bytes.len(), None)]);
            let mut from = usize::try_from(into.received()).unwrap();
            for (end, held) in ends {
                if end > from {
                    into.write(Bytes::copy_from_slice(&bytes[from..end]))
                        .await
                        .map_err(|WriteRefused| FetchFailure::WriteRefused)?;
                    from = end;
                }
                if let Some(held) = held {
                    let _opened_or_dropped = held.await;
                }
            }
            if failed_draw.is_some() {
                return Err(FetchFailure::PauseNotDrawn {
                    after: "the host timed out".to_owned(),
                    source: io::ErrorKind::Unsupported.into(),
                });
            }
            self.record(|log| log.written.push(piece.sha256));
            Ok(())
        })
    }

    fn fetches_over_network(&self) -> bool {
        self.over_network
    }

    fn delete_files_of_passed_piece(&self, piece: &Piece) -> io::Result<()> {
        self.record(|log| log.passed.push(piece.sha256));
        match self.failed_deletions.lock().unwrap().get_mut(&piece.sha256) {
            Some(failures) if *failures > 0 => {
                *failures -= 1;
                Err(io::ErrorKind::PermissionDenied.into())
            }
            _ => Ok(()),
        }
    }
}
