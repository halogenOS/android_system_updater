// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::testing::{MemoryPieces, RunningSession, build_test_release};
use crate::{PieceFailure, StreamStop};

#[test]
fn a_piece_that_no_source_holds_fails_the_session() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let mut files = test.files.clone();
    let _missing = files.remove(&compute_image_sha256(&test, "dtbo"));
    let pieces = Arc::new(MemoryPieces::new(files));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let size = running.listener.wait_for_outcome().unwrap().size;
    assert_eq!(running.read(0..size), Err(StreamStop::SessionFailed));
    let heard = running.listener.heard.lock().unwrap();
    assert!(
        matches!(
            heard.failures.as_slice(),
            [SessionFailure::Piece {
                piece,
                failure: PieceFailure::NoSource,
            }] if *piece == build_image_piece(&test, "dtbo")
        ),
        "{:?}",
        heard.failures
    );
    drop(heard);
    running.close();
}

#[test]
fn a_metadata_file_that_no_source_holds_fails_the_session_before_it_is_ready() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(BTreeMap::new()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    assert_eq!(running.listener.wait_for_outcome(), None);
    running.close();
}

#[test]
fn a_metadata_file_longer_than_the_limit_fails_the_session_before_any_fetch() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let too_long = test.build_changed_release(|parts| {
        let payload = parts.package.uncompressed_payload.as_mut().unwrap();
        let growth = METADATA_FILE_LIMIT + 1 - payload.metadata_file.size;
        payload.metadata_size += growth;
        payload.metadata_file.size += growth;
        payload.size += growth;
    });
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&too_long, root.path(), &pieces);

    assert_eq!(running.listener.wait_for_outcome(), None);
    let heard = running.listener.heard.lock().unwrap();
    assert!(
        matches!(
            heard.failures.as_slice(),
            [SessionFailure::MetadataTooLarge { size, limit }]
                if *size == METADATA_FILE_LIMIT + 1 && *limit == METADATA_FILE_LIMIT
        ),
        "{:?}",
        heard.failures
    );
    drop(heard);
    assert_eq!(pieces.log().started, Vec::<Sha256Digest>::new());
    running.close();
}
