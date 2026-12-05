// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::future;
use std::time::SystemTime;

use release_sources::{Difference, HostProblem};
use tokio::sync::{oneshot, watch};
use update_core::{
    DownloadProgress, PayloadFacts, Piece, PoisonTolerantMutex, SessionFailure, SessionListener,
};

use crate::Problem;
use crate::join_causes;

/// Where a session reports to the payload work. A session is ready once and fails once:
/// later reports of either kind are dropped. The work reads only the latest of the retries and
/// the latest download progress.
pub struct SessionReporter {
    ready: PoisonTolerantMutex<Option<oneshot::Sender<PayloadFacts>>>,
    failed: PoisonTolerantMutex<Option<oneshot::Sender<Problem>>>,
    retrying: watch::Sender<Option<Retry>>,
    progress: watch::Sender<Option<DownloadProgress>>,
}

pub(crate) struct Retry {
    pub(crate) problem: Problem,
    pub(crate) failed_tries: u32,
}

pub(crate) struct SessionReports {
    pub(crate) ready: Option<oneshot::Receiver<PayloadFacts>>,
    pub(crate) failed: Option<oneshot::Receiver<Problem>>,
    pub(crate) retrying: watch::Receiver<Option<Retry>>,
    pub(crate) progress: watch::Receiver<Option<DownloadProgress>>,
}

pub(crate) fn open_session_reports() -> (SessionReporter, SessionReports) {
    let (ready, ready_received) = oneshot::channel();
    let (failed, failure_received) = oneshot::channel();
    let (retrying, retries) = watch::channel(None);
    let (progress, progress_received) = watch::channel(None);
    (
        SessionReporter {
            ready: PoisonTolerantMutex::new(Some(ready)),
            failed: PoisonTolerantMutex::new(Some(failed)),
            retrying,
            progress,
        },
        SessionReports {
            ready: Some(ready_received),
            failed: Some(failure_received),
            retrying: retries,
            progress: progress_received,
        },
    )
}

impl SessionReporter {
    pub(crate) fn report_ready(&self, facts: PayloadFacts) {
        send_once(&self.ready, facts);
    }

    pub(crate) fn report_retrying(&self, problem: Problem, failed_tries: u32) {
        let _older_retry = self.retrying.send_replace(Some(Retry {
            problem,
            failed_tries,
        }));
    }

    pub(crate) fn report_progress(&self, progress: DownloadProgress) {
        let _older_progress = self.progress.send_replace(Some(progress));
    }

    pub(crate) fn report_failure(&self, problem: Problem) {
        send_once(&self.failed, problem);
    }
}

impl SessionListener<HostProblem, Difference> for SessionReporter {
    fn on_ready(&self, payload: &PayloadFacts) {
        self.report_ready(*payload);
    }

    fn on_retrying(&self, piece: &Piece, problem: &HostProblem, failed_tries: u32) {
        log::warn!(
            "the piece {} failed to arrive {failed_tries} times, and updaterd fetches it again: {}",
            piece.sha256,
            join_causes(problem)
        );
        self.report_retrying(
            Problem::of_retried(problem, SystemTime::now()),
            failed_tries,
        );
    }

    fn on_download_progress(&self, progress: DownloadProgress) {
        self.report_progress(progress);
    }

    fn on_failed(&self, failure: SessionFailure<HostProblem, Difference>) {
        log::error!(
            "updaterd cannot send the payload: {}",
            join_causes(&failure)
        );
        self.report_failure(Problem::of_session(&failure, SystemTime::now()));
    }
}

fn send_once<T>(slot: &PoisonTolerantMutex<Option<oneshot::Sender<T>>>, value: T) {
    let sender = slot.with(Option::take);
    if let Some(sender) = sender {
        let _payload_ended = sender.send(value);
    }
}

/// The value sent to `slot`, or none when the sender paired with `slot` is dropped. Once the
/// function has returned, the slot is empty, so a later call waits forever.
pub(crate) async fn receive_once<T>(slot: &mut Option<oneshot::Receiver<T>>) -> Option<T> {
    let value = match slot {
        Some(receiver) => receiver.await.ok(),
        None => future::pending().await,
    };
    *slot = None;
    value
}
