// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io;
use std::ops::Range;
use std::sync::Arc;

use byte_io::to_len;
use futures::SinkExt;
use futures::channel::oneshot;
use futures::executor::block_on;

use super::*;
use crate::fetch::Restarts;
use crate::testing::{MemoryPieces, OPERATION_LEN, RunningSession, build_test_release};
use crate::window::{ImageRequest, RequestEnd, Through, UnusableRead, WindowMessage, WindowReply};
use crate::{PieceFailure, PieceMismatch, StreamStop};

fn ask_window(
    running: &RunningSession,
    message: impl FnOnce(WindowReply) -> WindowMessage<String, String>,
) -> oneshot::Receiver<Result<Option<Restarts>, RequestEnd>> {
    let (reply, answer) = oneshot::channel();
    block_on(running.session.shared.requests.clone().send(message(reply))).unwrap();
    answer
}

fn report_unusable(
    running: &RunningSession,
    piece: Piece,
    operation: Range<u64>,
    restarts: Option<Restarts>,
) -> oneshot::Receiver<Result<Option<Restarts>, RequestEnd>> {
    ask_window(running, |reply| {
        WindowMessage::Unusable(UnusableRead {
            image: 0,
            piece,
            operation,
            restarts,
            reply,
        })
    })
}

fn wait_for_boot(
    running: &RunningSession,
    through: Through,
) -> Result<Option<Restarts>, RequestEnd> {
    block_on(ask_window(running, |reply| {
        WindowMessage::Want(ImageRequest {
            image: 0,
            through,
            reply,
        })
    }))
    .unwrap()
}

fn wait_for_bytes(running: &RunningSession, through: u64) -> Result<Option<Restarts>, RequestEnd> {
    wait_for_boot(running, Through::Bytes(through))
}

#[test]
fn an_unusable_read_of_bytes_that_the_fetch_has_not_written_waits_for_them_without_a_new_fetch() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let first_operation_held = pieces.hold_back_fetch(boot.sha256);
    let rest_held = pieces.hold(boot.sha256, OPERATION_LEN);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let first_operation = 0..to_len(OPERATION_LEN);

    let unrestarted = Some(Restarts::default());
    let report_starting_the_fetch =
        report_unusable(&running, boot, first_operation.clone(), unrestarted);
    let report_before_any_readable_byte =
        report_unusable(&running, boot, first_operation, unrestarted);
    let superseded_report = block_on(report_starting_the_fetch);
    assert_eq!(superseded_report, Ok(Err(RequestEnd::Superseded)));
    drop(first_operation_held);

    assert!(matches!(
        block_on(report_before_any_readable_byte),
        Ok(Ok(_))
    ));
    let boot_start = compute_image_start(&test, 0);
    let streamed = running.read(boot_start..boot_start + 10).unwrap();
    assert_eq!(
        streamed,
        test.payload[usize::try_from(boot_start).unwrap()..][..10]
    );
    assert_eq!(pieces.log().started_of(boot.sha256), 1);
    drop(rest_held);
    running.close();
}

#[test]
fn an_unusable_read_from_before_the_fetch_started_over_waits_only_for_the_rewritten_bytes() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let first_operation = 0..to_len(OPERATION_LEN);
    leave_stored_bytes(&test, root.path(), boot, &vec![0; OPERATION_LEN]);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let resumed_held = pieces.hold_back_fetch(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    let read_of_the_differing_stored_bytes = wait_for_bytes(&running, first_operation.end).unwrap();
    let _resumed_started = pieces.wait_for(|log| log.started.contains(&boot.sha256));
    let rest_held = pieces.hold(boot.sha256, OPERATION_LEN);
    drop(resumed_held);
    let _restarted_at_the_differing_bytes = pieces.wait_for(|log| log.started_of(boot.sha256) == 2);
    let rewritten_past_the_operation = wait_for_bytes(&running, first_operation.end).unwrap();

    let report_after_restart = report_unusable(
        &running,
        boot,
        first_operation,
        read_of_the_differing_stored_bytes,
    );

    assert_eq!(
        block_on(report_after_restart),
        Ok(Ok(rewritten_past_the_operation))
    );
    assert_eq!(pieces.log().started_of(boot.sha256), 2);
    drop(rest_held);
    running.close();
}

#[test]
fn an_unusable_read_made_while_no_fetch_was_in_flight_waits_only_for_the_bytes_of_the_fetch() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let first_operation = 0..to_len(OPERATION_LEN);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let rest_held = pieces.hold(boot.sha256, OPERATION_LEN);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let in_flight = wait_for_bytes(&running, first_operation.end);
    assert!(matches!(in_flight, Ok(Some(_))));
    let read_without_a_fetch = None;

    let answer = report_unusable(&running, boot, first_operation, read_without_a_fetch);

    assert_eq!(block_on(answer), Ok(in_flight));
    assert_eq!(pieces.log().started_of(boot.sha256), 1);
    drop(rest_held);
    running.close();
}

#[test]
fn a_request_for_bytes_of_a_stored_piece_receives_no_count_of_restarts() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let _whole_boot = wait_for_boot(&running, Through::Whole).unwrap();

    let answer = wait_for_bytes(&running, to_len(OPERATION_LEN));

    assert_eq!(answer, Ok(None));
    running.close();
}

#[test]
fn a_pause_that_cannot_be_drawn_fails_the_session_and_keeps_the_stored_bytes() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let short_of_the_first_operation = OPERATION_LEN - 1;
    pieces.fail_draw(boot.sha256, short_of_the_first_operation);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let streamed = running.read(boot_start..boot_start + 10);

    assert_eq!(streamed, Err(StreamStop::SessionFailed));
    assert!(matches!(
        running.listener.heard.lock().unwrap().failures.as_slice(),
        [SessionFailure::Piece {
            piece,
            failure: PieceFailure::PauseNotDrawn { .. },
        }] if *piece == boot
    ));
    running.close();
    let store = PieceStore::open(
        root.path(),
        build_offered_release(&test.release).payload().sha256,
    )
    .unwrap();
    let writer = store
        .open_writer(boot, &block_on(store.acquire_writing_right(boot.sha256)))
        .unwrap();
    assert_eq!(writer.written(), to_len(short_of_the_first_operation));
}

#[test]
fn a_refused_range_fetches_the_stored_bytes_again_from_the_start() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let first_operation = &test.files[&boot.sha256][..OPERATION_LEN];
    leave_stored_bytes(&test, root.path(), boot, first_operation);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    pieces.refuse_range(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    let whole_boot = wait_for_boot(&running, Through::Whole);

    assert!(whole_boot.is_ok());
    assert_eq!(pieces.log().started_of(boot.sha256), 2);
    assert!(running.listener.heard.lock().unwrap().failures.is_empty());
    running.close();
}

#[test]
fn a_refused_range_fails_a_fetch_from_byte_0() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    pieces.refuse_range(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    let whole_boot = wait_for_boot(&running, Through::Whole);

    assert_eq!(whole_boot, Err(RequestEnd::SessionFailed));
    assert!(matches!(
        running.listener.heard.lock().unwrap().failures.as_slice(),
        [SessionFailure::Piece {
            piece,
            failure: PieceFailure::Refused(_),
        }] if *piece == boot
    ));
    running.close();
}

#[test]
fn bytes_fetched_from_byte_0_that_differ_fail_the_session() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    pieces.serve_other_bytes(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();

    let whole_boot = wait_for_boot(&running, Through::Whole);

    assert_eq!(whole_boot, Err(RequestEnd::SessionFailed));
    assert!(matches!(
        running.listener.heard.lock().unwrap().failures.as_slice(),
        [SessionFailure::Piece {
            piece,
            failure: PieceFailure::Mismatch(PieceMismatch::Differs { .. }),
        }] if *piece == boot
    ));
    assert_eq!(pieces.log().started_of(boot.sha256), 1);
    running.close();
}

#[test]
fn a_full_disk_reports_the_bytes_still_needed() {
    let failure = PieceFailure::<String, String>::Mismatch(PieceMismatch::Commit(io::Error::from(
        io::ErrorKind::StorageFull,
    )));
    assert!(matches!(
        with_storage_needed(failure, || 42),
        PieceFailure::StorageFull { needed: 42 }
    ));
}
