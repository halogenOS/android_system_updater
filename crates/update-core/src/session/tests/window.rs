// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::future::{self, Future};
use std::sync::Arc;
use std::thread;

use byte_io::to_len;
use release::{Content, Image, ImagePath, Release, SourceBlob, SourceIndex};

use super::*;
use crate::testing::{FetchLog, MemoryPieces, OPERATION_LEN, RunningSession, build_test_release};
use crate::window::FETCHES_IN_FLIGHT;
use crate::{RangeOut, StreamStop};

#[test]
fn the_window_fetches_the_image_of_the_request_and_the_next_one() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let delays: Vec<_> = test
        .files
        .keys()
        .filter(|sha256| **sha256 != Sha256Digest::of(&test.metadata_file))
        .map(|sha256| pieces.hold_back_fetch(*sha256))
        .collect();
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    let _metadata = running.read(0..10).unwrap();

    let log = pieces.wait_for(|log| log.started.len() == 3);
    let started: BTreeSet<_> = log.started[1..].iter().copied().collect();
    let first_two = BTreeSet::from([
        compute_image_sha256(&test, "boot"),
        compute_image_sha256(&test, "dtbo"),
    ]);
    assert_eq!(started, first_two);
    drop(delays);
    running.close();
}

#[test]
fn closing_a_session_ends_the_streams_that_wait_for_pieces() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let boot = compute_image_sha256(&test, "boot");
    let _boot_delay = pieces.hold_back_fetch(boot);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let ended = thread::scope(|scope| {
        let waiting = scope.spawn(|| running.read(boot_start..boot_start + 10));
        let _boot_started = pieces.wait_for(|log| log.started.contains(&boot));
        running.session.close();
        waiting.join().unwrap()
    });

    assert_eq!(ended, Err(StreamStop::SessionClosed));
    running.close();
}

#[test]
fn a_newer_request_supersedes_one_outside_the_window_and_passed_pieces_are_deleted() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let boot = compute_image_sha256(&test, "boot");
    let boot_delay = pieces.hold_back_fetch(boot);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);
    let modem_start = compute_image_start(&test, 2);

    let superseded = thread::scope(|scope| {
        let waiting = scope.spawn(|| running.read(boot_start..boot_start + 10));
        let _boot_started = pieces.wait_for(|log| log.started.contains(&boot));
        let modem = running.read(modem_start..modem_start + 10).unwrap();
        assert_eq!(
            modem,
            test.payload[usize::try_from(modem_start).unwrap()..][..10]
        );
        waiting.join().unwrap()
    });

    assert_eq!(superseded, Err(StreamStop::Superseded));
    let store = PieceStore::open(
        root.path(),
        build_offered_release(&test.release).payload().sha256,
    )
    .unwrap();
    assert!(!store.holds(&build_image_piece(&test, "boot")).unwrap());
    drop(boot_delay);
    running.close();
}

#[test]
fn a_request_behind_the_window_fetches_its_pieces_again() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot = compute_image_sha256(&test, "boot");
    let boot_start = compute_image_start(&test, 0);
    let second_operation = boot_start + to_len(OPERATION_LEN);

    let _boot = running.read(boot_start..boot_start + 10).unwrap();
    let modem_start = compute_image_start(&test, 2);
    let _modem = running.read(modem_start..modem_start + 10).unwrap();
    let again = running
        .read(second_operation..second_operation + 10)
        .unwrap();

    assert_eq!(
        again,
        test.payload[usize::try_from(second_operation).unwrap()..][..10]
    );
    assert_eq!(pieces.log().started_of(boot), 2);
    running.close();
}

struct LeftReceiver;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReceiverLeft;

impl RangeOut for LeftReceiver {
    type Failure = ReceiverLeft;

    fn send(&mut self, _bytes: Vec<u8>) -> Result<(), ReceiverLeft> {
        Err(ReceiverLeft)
    }

    fn wait_until_left(&self) -> impl Future<Output = ReceiverLeft> {
        future::ready(ReceiverLeft)
    }
}

#[test]
fn a_piece_whose_files_a_source_fails_to_delete_is_passed_again_at_each_move_and_at_the_end() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let boot = compute_image_sha256(&test, "boot");
    pieces.fail_deletions(boot, 2);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    for image in [0, 2, 3] {
        let start = compute_image_start(&test, image);
        let _read = running.read(start..start + 10).unwrap();
    }
    running.close();

    let passes = pieces
        .log()
        .passed
        .iter()
        .filter(|passed| **passed == boot)
        .count();
    assert_eq!(passes, 3, "one failed pass at each move and one at the end");
}

#[test]
fn a_stream_that_waits_for_its_piece_ends_once_its_receiver_left() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let _boot_delay = pieces.hold_back_fetch(compute_image_sha256(&test, "boot"));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let ended = running
        .session
        .write_range(boot_start..boot_start + 10, &mut LeftReceiver);

    assert_eq!(ended, Err(StreamStop::Out(ReceiverLeft)));
    running.close();
}

fn with_more_system_files(
    test: &TestRelease,
    count: u8,
) -> (Release, BTreeMap<Sha256Digest, Vec<u8>>) {
    let mut files = test.files.clone();
    let added: Vec<_> = (0..count)
        .map(|number| {
            let bytes = vec![number; 100];
            let blob = SourceBlob {
                source: SourceIndex(0),
                path: format!("system/added-{number}").parse().unwrap(),
                sha256: Sha256Digest::of(&bytes),
                size: to_len(bytes.len()),
            };
            let _new_file = files.insert(blob.sha256, bytes);
            let path: ImagePath = format!("added-{number}").parse().unwrap();
            (path, Content::Fetched { blob, edit: None })
        })
        .collect();
    let release = test.build_changed_release(|parts| {
        let Some(Image::Built(system)) = parts.images.get_mut(&"system".parse().unwrap()) else {
            panic!("the system image of the test release is not a built image");
        };
        system.unfree_files.extend(added);
    });
    (release, files)
}

#[test]
fn the_window_starts_the_fetches_of_an_image_in_its_order_a_bounded_number_at_once() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let fetches_in_flight = u8::try_from(FETCHES_IN_FLIGHT).unwrap();
    let (release, files) = with_more_system_files(&test, fetches_in_flight);
    let plan = PayloadPlan::new(
        &build_offered_release(&release),
        &test.metadata_file,
        &|_| false,
    )
    .unwrap();
    let system = plan.images().last().unwrap();
    let system_pieces: Vec<_> = system
        .input
        .pieces()
        .iter()
        .map(|piece| piece.sha256)
        .collect();
    let pieces = Arc::new(MemoryPieces::new(files));
    let mut delays: BTreeMap<_, _> = system_pieces
        .iter()
        .map(|sha256| (*sha256, pieces.hold_back_fetch(*sha256)))
        .collect();
    let running = RunningSession::open(&release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let started_of_system = |log: &FetchLog| -> Vec<Sha256Digest> {
        log.started
            .iter()
            .copied()
            .filter(|sha256| system_pieces.contains(sha256))
            .collect()
    };

    let (first, next) = thread::scope(|scope| {
        let waiting = scope.spawn(|| running.read(system.start..system.start + 10));
        let first = pieces.wait_for(|log| started_of_system(log).len() >= FETCHES_IN_FLIGHT);
        drop(delays.remove(&system_pieces[0]));
        let next = pieces.wait_for(|log| started_of_system(log).len() > FETCHES_IN_FLIGHT);
        running.session.close();
        let _ended_by_the_close = waiting.join().unwrap();
        (started_of_system(&first), next)
    });

    let first_in_order: BTreeSet<_> = system_pieces[..FETCHES_IN_FLIGHT].iter().collect();
    assert_eq!(first.iter().collect::<BTreeSet<_>>(), first_in_order);
    assert!(next.written.contains(&system_pieces[0]));
    assert_eq!(
        started_of_system(&next)[FETCHES_IN_FLIGHT..],
        [system_pieces[FETCHES_IN_FLIGHT]]
    );
    drop(delays);
    running.close();
}
