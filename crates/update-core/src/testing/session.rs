// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::convert::Infallible;
use std::future::{self, Future};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use release::Release;

use super::build_offered_release;
use super::pieces::MemoryPieces;
use crate::{
    DownloadProgress, PayloadFacts, Piece, PieceSource, PieceStore, RangeOut, Session,
    SessionFailure, SessionListener, StreamStop,
};

#[derive(Debug, Default)]
pub(crate) struct Heard {
    pub(crate) ready: Option<PayloadFacts>,
    pub(crate) failures: Vec<SessionFailure<String, String>>,
    pub(crate) progress: Vec<DownloadProgress>,
}

#[derive(Default)]
pub(crate) struct RecordingListener {
    pub(crate) heard: Mutex<Heard>,
    changed: Condvar,
}

impl RecordingListener {
    fn record(&self, change: impl FnOnce(&mut Heard)) {
        change(&mut self.heard.lock().unwrap());
        self.changed.notify_all();
    }

    /// The download progress reported so far, once `reached` holds for it.
    pub(crate) fn wait_for_progress(
        &self,
        reached: impl Fn(&[DownloadProgress]) -> bool,
    ) -> Vec<DownloadProgress> {
        self.changed
            .wait_while(self.heard.lock().unwrap(), |heard| {
                !reached(&heard.progress)
            })
            .unwrap()
            .progress
            .clone()
    }

    pub(crate) fn wait_for_outcome(&self) -> Option<PayloadFacts> {
        let heard = self
            .changed
            .wait_while(self.heard.lock().unwrap(), |heard| {
                heard.ready.is_none() && heard.failures.is_empty()
            })
            .unwrap();
        heard.ready
    }
}

impl SessionListener<String, String> for RecordingListener {
    fn on_ready(&self, payload: &PayloadFacts) {
        self.record(|heard| heard.ready = Some(*payload));
    }

    fn on_retrying(&self, _piece: &Piece, _problem: &String, _failed_tries: u32) {}

    fn on_download_progress(&self, progress: DownloadProgress) {
        self.record(|heard| heard.progress.push(progress));
    }

    fn on_failed(&self, failure: SessionFailure<String, String>) {
        self.record(|heard| heard.failures.push(failure));
    }
}

#[derive(Default)]
struct Received(Vec<u8>);

impl RangeOut for Received {
    type Failure = Infallible;

    fn send(&mut self, bytes: Vec<u8>) -> Result<(), Infallible> {
        self.0.extend_from_slice(&bytes);
        Ok(())
    }

    fn wait_until_left(&self) -> impl Future<Output = Infallible> {
        future::pending()
    }
}

pub(crate) struct RunningSession {
    pub(crate) session: Session<String, String>,
    pub(crate) listener: Arc<RecordingListener>,
    runtime: tokio::runtime::Runtime,
    work: tokio::task::JoinHandle<()>,
}

impl RunningSession {
    pub(crate) fn open(release: &Release, root: &Path, pieces: &Arc<MemoryPieces>) -> Self {
        Self::open_with_sources(release, root, vec![Box::new(Arc::clone(pieces))])
    }

    /// A session of `release` that fetches from `sources` in their order.
    pub(crate) fn open_with_sources(
        release: &Release,
        root: &Path,
        sources: Vec<Box<dyn PieceSource<String, String>>>,
    ) -> Self {
        let offered = build_offered_release(release);
        let store = PieceStore::open(root, offered.payload().sha256).unwrap();
        let listener = Arc::new(RecordingListener::default());
        let reported: Arc<dyn SessionListener<String, String>> = listener.clone();
        let (session, run) = Session::open(offered, store, sources, reported);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let work = runtime.spawn(run);
        Self {
            session,
            listener,
            runtime,
            work,
        }
    }

    pub(crate) fn read(&self, range: Range<u64>) -> Result<Vec<u8>, StreamStop<Infallible>> {
        let mut received = Received::default();
        self.session.write_range(range, &mut received)?;
        Ok(received.0)
    }

    pub(crate) fn close(self) {
        let Self {
            session,
            runtime,
            work,
            ..
        } = self;
        drop(session);
        runtime.block_on(work).unwrap();
    }
}
