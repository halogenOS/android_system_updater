// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, mpsc};

use payload_server::{ClientLeft, PayloadBody, PayloadServer, ResponseOut};
use release::ReleaseTag;
use sha256::Sha256Digest;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use update_core::PayloadFacts;

use super::{
    EndFailure, OpenPayload, PayloadListener, PayloadLocation, PayloadSession, PayloadSetup,
    SessionOpener,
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
    }
}

#[derive(Debug, Eq, PartialEq)]
enum SessionStep {
    Opened(ReleaseTag),
    EndStarted(ReleaseTag),
    Ended(ReleaseTag),
}

struct TestSessions {
    steps: mpsc::Sender<SessionStep>,
    reporters: mpsc::Sender<SessionReporter>,
    may_end: watch::Receiver<bool>,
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

    async fn read_offered_release(&self, _tag: ReleaseTag) -> Result<(), Problem> {
        Ok(())
    }

    async fn open(
        &self,
        tag: ReleaseTag,
        (): (),
        _pieces: &Path,
        reporter: SessionReporter,
    ) -> Result<TestSession, Problem> {
        self.steps.send(SessionStep::Opened(tag)).unwrap();
        self.reporters.send(reporter).unwrap();
        Ok(TestSession {
            tag,
            steps: self.steps.clone(),
            may_end: self.may_end.clone(),
        })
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
    Failed,
}

struct TestListener(mpsc::Sender<Heard>);

impl PayloadListener for TestListener {
    fn on_ready(&self, location: &PayloadLocation) {
        self.0.send(Heard::Ready(location.clone())).unwrap();
    }

    fn on_retrying(&self, _problem: &Problem, _failed_tries: u32) {}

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
        let runtime = Runtime::new().unwrap();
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
            },
            server: runtime.block_on(PayloadServer::start()).unwrap(),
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
