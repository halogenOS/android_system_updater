// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::future::{self, Future};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use payload_server::{ClientLeft, PayloadBody, PayloadServer, ResponseOut};
use release::ReleaseTag;
use sha256::Sha256Digest;
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::watch;
use tokio::time::sleep;
use update_core::{DownloadProgress, PayloadFacts, StockHost};

use super::{
    EndFailure, Ending, OpenPayload, PayloadListener, PayloadLocation, PayloadSession,
    PayloadSetup, SessionOpener,
};
use crate::care_map_file::read_care_map_in;
use crate::{LocalFault, Problem, SessionReporter};

const CARE_MAP: &[u8] = b"the care map of the release";

fn build_payload_facts() -> PayloadFacts {
    PayloadFacts {
        size: 10,
        sha256: Sha256Digest::of(b"payload"),
        metadata_size: 4,
        download_retries: 3,
        download_size: 8,
    }
}

#[derive(Debug, Eq, PartialEq)]
enum SessionStep {
    Opened(ReleaseTag),
    OpenDropped(ReleaseTag),
    EndStarted(ReleaseTag),
    Ended(ReleaseTag),
}

struct TestSessions {
    steps: mpsc::Sender<SessionStep>,
    reporters: mpsc::Sender<SessionReporter>,
    may_end: watch::Receiver<bool>,
    opens_complete: bool,
}

struct UncompletedOpen {
    tag: ReleaseTag,
    steps: mpsc::Sender<SessionStep>,
}

impl Drop for UncompletedOpen {
    fn drop(&mut self) {
        self.steps.send(SessionStep::OpenDropped(self.tag)).unwrap();
    }
}

struct TestSession {
    tag: ReleaseTag,
    steps: mpsc::Sender<SessionStep>,
    may_end: watch::Receiver<bool>,
}

struct TestBody;

impl PayloadBody for TestBody {
    type Stop = ClientLeft;

    fn size(&self) -> u64 {
        build_payload_facts().size
    }

    fn write_range(
        &self,
        _range: Range<u64>,
        _out: &mut ResponseOut<ClientLeft>,
    ) -> Result<(), ClientLeft> {
        Err(ClientLeft)
    }
}

impl SessionOpener for TestSessions {
    type Offered = ();
    type Session = TestSession;

    fn read_offered_release(
        &self,
        _tag: ReleaseTag,
    ) -> impl Future<Output = Result<(), Problem>> + Send {
        future::ready(Ok(()))
    }

    fn open(
        &self,
        tag: ReleaseTag,
        (): (),
        _allowed_stock_hosts: BTreeSet<StockHost>,
        _pieces: &Path,
        reporter: SessionReporter,
    ) -> impl Future<Output = Result<TestSession, Problem>> + Send {
        self.steps.send(SessionStep::Opened(tag)).unwrap();
        self.reporters.send(reporter).unwrap();
        let session = TestSession {
            tag,
            steps: self.steps.clone(),
            may_end: self.may_end.clone(),
        };
        let uncompleted = (!self.opens_complete).then(|| UncompletedOpen {
            tag,
            steps: self.steps.clone(),
        });
        async move {
            if let Some(uncompleted) = uncompleted {
                future::pending::<()>().await;
                drop(uncompleted);
            }
            Ok(session)
        }
    }
}

impl PayloadSession for TestSession {
    type Body = TestBody;

    fn build_body(&self, _facts: &PayloadFacts) -> Arc<TestBody> {
        Arc::new(TestBody)
    }

    fn care_map(&self) -> Option<&[u8]> {
        Some(CARE_MAP)
    }

    async fn end(&mut self) {
        self.steps.send(SessionStep::EndStarted(self.tag)).unwrap();
        drop(self.may_end.wait_for(|may_end| *may_end).await.unwrap());
        self.steps.send(SessionStep::Ended(self.tag)).unwrap();
    }
}

enum Heard {
    Ready(PayloadLocation),
    Progress(DownloadProgress),
    Failed,
}

struct TestListener(mpsc::Sender<Heard>);

impl PayloadListener for TestListener {
    fn on_ready(&self, location: &PayloadLocation) {
        self.0.send(Heard::Ready(location.clone())).unwrap();
    }

    fn on_retrying(&self, _problem: &Problem, _failed_tries: u32) {}

    fn on_progress(&self, progress: DownloadProgress) {
        self.0.send(Heard::Progress(progress)).unwrap();
    }

    fn on_failed(&self, _problem: &Problem) {
        self.0.send(Heard::Failed).unwrap();
    }
}

struct Harness {
    runtime: Runtime,
    setup: Arc<PayloadSetup<TestSessions>>,
    steps: mpsc::Receiver<SessionStep>,
    reporters: mpsc::Receiver<SessionReporter>,
    let_sessions_end: watch::Sender<bool>,
    _folder: TempDir,
}

impl Harness {
    fn new(sessions_may_end: bool) -> Self {
        Self::build(Runtime::new().unwrap(), sessions_may_end, true)
    }

    /// A harness whose opens never complete, on a runtime whose clock moves only when no task
    /// can advance.
    fn with_uncompleted_opens() -> Self {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        Self::build(runtime, true, false)
    }

    /// Runs the tasks of a harness made by [`Self::with_uncompleted_opens`] until none of them
    /// can advance.
    fn run_until_idle(&self) {
        self.runtime
            .block_on(async { sleep(Duration::from_secs(1)).await });
    }

    fn build(runtime: Runtime, sessions_may_end: bool, opens_complete: bool) -> Self {
        let folder = TempDir::new().unwrap();
        let (steps, steps_received) = mpsc::channel();
        let (reporters, reporters_received) = mpsc::channel();
        let (let_sessions_end, may_end) = watch::channel(sessions_may_end);
        let care_map_folder = folder.path().join("care-map");
        std::fs::create_dir(&care_map_folder).unwrap();
        let setup = PayloadSetup {
            opener: TestSessions {
                steps,
                reporters,
                may_end,
                opens_complete,
            },
            server: Arc::new(runtime.block_on(PayloadServer::start()).unwrap()),
            pieces: folder.path().join("pieces"),
            care_map_folder,
        };
        Self {
            runtime,
            setup: Arc::new(setup),
            steps: steps_received,
            reporters: reporters_received,
            let_sessions_end,
            _folder: folder,
        }
    }

    fn open(
        &self,
        tag: ReleaseTag,
        previous: Option<&OpenPayload>,
    ) -> (OpenPayload, mpsc::Receiver<Heard>) {
        let (heard, hearing) = mpsc::channel();
        let payload = OpenPayload::open(
            self.runtime.handle().clone(),
            Arc::clone(&self.setup),
            tag,
            BTreeSet::new(),
            Arc::new(TestListener(heard)),
            previous.map(OpenPayload::ender),
            (),
        );
        (payload, hearing)
    }
}

fn build_release_tag(text: &str) -> ReleaseTag {
    text.parse().unwrap()
}

#[test]
fn applied_while_preparing_is_not_serving() {
    let harness = Harness::new(true);
    let (payload, _hearing) = harness.open(build_release_tag("20261128.1200.1-tb"), None);
    let _reporter = harness.reporters.recv().unwrap();

    assert_eq!(payload.applied(), Err(EndFailure::NotServing));
}

#[test]
fn applied_after_a_failure_of_a_sent_payload_writes_the_care_map() {
    let harness = Harness::new(true);
    let (payload, hearing) = harness.open(build_release_tag("20261128.1200.1-tb"), None);
    let reporter = harness.reporters.recv().unwrap();
    let stored_piece = harness.setup.pieces.join("piece");
    std::fs::create_dir(&harness.setup.pieces).unwrap();
    std::fs::write(&stored_piece, b"piece").unwrap();

    reporter.report_ready(build_payload_facts());
    let Heard::Ready(location) = hearing.recv().unwrap() else {
        panic!("the payload failed before it was sent");
    };
    reporter.report_failure(Problem::LocalFault(LocalFault::StorageFails));
    assert!(matches!(hearing.recv().unwrap(), Heard::Failed));

    assert_eq!(payload.applied(), Ok(()));
    assert_eq!(location.sha256, build_payload_facts().sha256);
    assert_eq!(
        read_care_map_in(&harness.setup.care_map_folder).unwrap(),
        CARE_MAP
    );
    assert!(!harness.setup.pieces.exists());
}

#[test]
fn an_open_waits_for_the_session_task_of_the_previous_one() {
    let harness = Harness::new(false);
    let first = build_release_tag("20261128.1200.1-tb");
    let second = build_release_tag("20261128.1300.2-tb");
    let (first_payload, _first_hearing) = harness.open(first, None);
    assert_eq!(harness.steps.recv().unwrap(), SessionStep::Opened(first));

    let (_second_payload, _second_hearing) = harness.open(second, Some(&first_payload));
    assert_eq!(
        harness.steps.recv().unwrap(),
        SessionStep::EndStarted(first)
    );
    harness.let_sessions_end.send(true).unwrap();

    assert_eq!(harness.steps.recv().unwrap(), SessionStep::Ended(first));
    assert_eq!(harness.steps.recv().unwrap(), SessionStep::Opened(second));
}

#[test]
fn the_location_lists_the_bytes_that_the_session_downloads() {
    let harness = Harness::new(true);
    let (_payload, hearing) = harness.open(build_release_tag("20261128.1200.1-tb"), None);
    let reporter = harness.reporters.recv().unwrap();
    reporter.report_ready(build_payload_facts());
    let Heard::Ready(location) = hearing.recv().unwrap() else {
        panic!("the payload was not sent");
    };
    assert_eq!(location.download_bytes, 8);
}

#[test]
fn the_progress_of_the_session_reaches_the_listener_after_the_location_first_and_last_at_once() {
    let harness = Harness::new(true);
    let (_payload, hearing) = harness.open(build_release_tag("20261128.1200.1-tb"), None);
    let reporter = harness.reporters.recv().unwrap();
    let progress = |downloaded| DownloadProgress {
        downloaded,
        total: 8,
    };
    reporter.report_progress(progress(0));
    reporter.report_ready(build_payload_facts());
    assert!(matches!(hearing.recv().unwrap(), Heard::Ready(_)));
    assert!(matches!(hearing.recv().unwrap(), Heard::Progress(heard) if heard == progress(0)));
    reporter.report_progress(progress(8));
    assert!(matches!(hearing.recv().unwrap(), Heard::Progress(heard) if heard == progress(8)));
}

#[test]
fn a_close_drops_an_open_that_has_not_completed() {
    let harness = Harness::with_uncompleted_opens();
    let tag = build_release_tag("20261128.1200.1-tb");
    let (payload, _hearing) = harness.open(tag, None);
    harness.run_until_idle();
    assert_eq!(harness.steps.try_recv(), Ok(SessionStep::Opened(tag)));

    let ender = payload.ender();
    let closed = harness.runtime.block_on(async {
        tokio::select! {
            closed = ender.end(Ending::Closed) => closed,
            () = sleep(Duration::from_hours(1)) => {
                panic!("the close waits for an open that never completes")
            }
        }
    });

    assert_eq!(closed, Ok(()));
    assert_eq!(harness.steps.try_recv(), Ok(SessionStep::OpenDropped(tag)));
}
