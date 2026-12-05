// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use futures::executor::block_on;

use super::*;
use crate::testing::{MemoryPieces, OPERATION_LEN, RunningSession, build_test_release};

#[test]
fn stored_bytes_that_cannot_be_continued_are_fetched_again_from_the_start() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let store = PieceStore::open(
        root.path(),
        build_offered_release(&test.release).payload().sha256,
    )
    .unwrap();
    let mut writer = store
        .open_writer(boot, &block_on(store.acquire_writing_right(boot.sha256)))
        .unwrap();
    writer
        .write(b"bytes that boot does not start with")
        .unwrap();
    drop(writer);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let streamed = running.read(boot_start..boot_start + 10).unwrap();

    assert_eq!(
        streamed,
        test.payload[usize::try_from(boot_start).unwrap()..][..10]
    );
    assert_eq!(pieces.log().started_of(boot.sha256), 2);
    running.close();
}

#[test]
fn bytes_left_by_an_earlier_session_are_sent_before_their_piece_is_whole() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let first_operation = &test.files[&boot.sha256][..OPERATION_LEN];
    leave_stored_bytes(&test, root.path(), boot, first_operation);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let boot_delay = pieces.hold_back_fetch(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let streamed = running.read(boot_start..boot_start + 10).unwrap();

    assert_eq!(
        streamed,
        test.payload[usize::try_from(boot_start).unwrap()..][..10]
    );
    assert!(!pieces.log().written.contains(&boot.sha256));
    drop(boot_delay);
    running.close();
}

#[test]
fn an_operation_that_differs_in_bytes_of_an_earlier_session_fetches_its_piece_from_the_start() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    leave_stored_bytes(&test, root.path(), boot, &vec![0; OPERATION_LEN]);
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let _first_fetch_delay = pieces.hold_back_fetch(boot.sha256);
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = running.listener.wait_for_outcome().unwrap();
    let boot_start = compute_image_start(&test, 0);

    let streamed = running.read(boot_start..boot_start + 10).unwrap();

    assert_eq!(
        streamed,
        test.payload[usize::try_from(boot_start).unwrap()..][..10]
    );
    assert_eq!(pieces.log().started_of(boot.sha256), 2);
    assert!(running.listener.heard.lock().unwrap().failures.is_empty());
    running.close();
}
