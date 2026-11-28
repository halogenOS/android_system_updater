// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::sync::Arc;

use byte_io::to_len;
use sha256::Sha256Digest;

use super::*;
use crate::testing::{MemoryPieces, OPERATION_LEN, RunningSession, build_test_release};

fn read_payload_sha256(test: &crate::testing::TestRelease) -> Sha256Digest {
    test.release
        .parts()
        .package
        .uncompressed_payload
        .as_ref()
        .unwrap()
        .sha256
}

#[test]
fn the_whole_payload_streams_byte_for_byte_as_the_signing_run_wrote_it() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let facts = running.listener.wait_for_outcome().unwrap();
    assert_eq!(facts.size, to_len(test.payload.len()));
    assert_eq!(facts.sha256, read_payload_sha256(&test));

    let streamed = running.read(0..facts.size).unwrap();

    assert!(streamed == test.payload, "the streamed payload differs");
    assert_eq!(Sha256Digest::of(&streamed), facts.sha256);
    running.close();
}

#[test]
fn every_range_streams_exactly_its_slice_of_the_payload() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let size = running.listener.wait_for_outcome().unwrap().size;
    let metadata_len = to_len(test.metadata_file.len());
    let second_boot_operation = metadata_len + to_len(OPERATION_LEN);
    let system_start = size - 300_000;
    let ranges = [
        3..40,
        10..metadata_len + 100,
        second_boot_operation..second_boot_operation + 5000,
        second_boot_operation - 7..second_boot_operation + 9,
        system_start..system_start + 70_000,
        size - 200..size - 100,
        size - 10..size,
    ];
    for range in ranges {
        let streamed = running.read(range.clone()).unwrap();
        let expected = &test.payload
            [usize::try_from(range.start).unwrap()..usize::try_from(range.end).unwrap()];
        assert!(streamed == expected, "the range {range:?} differs");
    }
    running.close();
}

#[test]
fn a_new_session_resumes_from_an_offset_with_the_pieces_that_an_earlier_one_stored() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let first_pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let first = RunningSession::open(&test.release, root.path(), &first_pieces);
    let size = first.listener.wait_for_outcome().unwrap().size;
    let dtbo_start = to_len(test.metadata_file.len() + OPERATION_LEN + 2 * 4096);
    let _boot_and_dtbo = first.read(0..dtbo_start + 10).unwrap();
    let modem = test.release.parts().images[&"modem".parse().unwrap()].sha256();
    let _modem_stored = first_pieces.wait_for(|log| log.written.contains(&modem));
    first.close();

    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let resumed = RunningSession::open(&test.release, root.path(), &pieces);
    let _ready = resumed.listener.wait_for_outcome().unwrap();
    let start = dtbo_start + 2 * 4096 + 100;
    let streamed = resumed.read(start..size).unwrap();

    assert!(
        streamed == test.payload[usize::try_from(start).unwrap()..],
        "the rest differs"
    );
    let fetched = pieces.log().started;
    assert!(
        !fetched.contains(&modem),
        "the stored image is fetched again"
    );
    assert!(
        !fetched.contains(&Sha256Digest::of(&test.metadata_file)),
        "the stored metadata is fetched again"
    );
    resumed.close();
}

#[test]
fn a_stored_piece_whose_operation_differs_from_the_signed_hash_fails_the_session() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = test.release.parts().images[&"boot".parse().unwrap()].sha256();
    let store_dir = root.path().join(read_payload_sha256(&test).to_string());
    fs::create_dir_all(&store_dir).unwrap();
    let mut changed = test.files[&boot].clone();
    changed[OPERATION_LEN + 1] ^= 1;
    fs::write(store_dir.join(boot.to_string()), changed).unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let size = running.listener.wait_for_outcome().unwrap().size;

    assert_eq!(running.read(0..size), Err(StreamStop::SessionFailed));
    assert_eq!(running.read(0..10), Err(StreamStop::SessionFailed));
    let heard = running.listener.heard.lock().unwrap();
    assert!(
        matches!(
            heard.failures.as_slice(),
            [SessionFailure::OperationDiffers { partition, operation: 1 }]
                if *partition == "boot".parse().unwrap()
        ),
        "{:?}",
        heard.failures
    );
    drop(heard);
    running.close();
}

#[test]
fn a_session_streams_nothing_before_its_payload_is_planned() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let _held_back = pieces.hold_back_fetch(Sha256Digest::of(&test.metadata_file));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    assert_eq!(running.read(0..10), Err(StreamStop::NotReady));
    running.close();
}
