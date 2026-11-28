// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::convert::Infallible;
use std::future;
use std::panic;

use tokio::sync::mpsc;
use tokio::task::JoinError;

/// Leaves a session open while its blocking work writes files: a closed session ends only
/// after the last copy of this value drops, so the blocking work of a session never writes
/// while the next session for the same payload runs.
#[derive(Clone)]
pub(crate) struct SessionWork {
    _session_open: mpsc::Sender<Infallible>,
}

pub(crate) struct WorkEnded(mpsc::Receiver<Infallible>);

impl WorkEnded {
    pub(crate) async fn wait(mut self) {
        if let Some(never) = self.0.recv().await {
            match never {}
        }
    }
}

impl SessionWork {
    pub(crate) fn new() -> (Self, WorkEnded) {
        let (open, ended) = mpsc::channel(1);
        (
            Self {
                _session_open: open,
            },
            WorkEnded(ended),
        )
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let open = self.clone();
        run_blocking(move || {
            let done = work();
            drop(open);
            done
        })
        .await
    }
}

/// Runs `work` on a thread for blocking work of the tokio runtime and returns what it returns. A
/// panic of `work` continues in the caller.
pub async fn run_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work)
        .await
        .map_err(JoinError::try_into_panic)
    {
        Ok(done) => done,
        Err(Ok(panic)) => panic::resume_unwind(panic),
        Err(Err(_runtime_shutting_down_drops_the_caller)) => future::pending().await,
    }
}
