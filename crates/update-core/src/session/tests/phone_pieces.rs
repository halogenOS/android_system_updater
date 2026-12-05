// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Sessions with a source that reads pieces on the phone, as the running slot does, besides a
//! source that fetches them over the network.

use std::collections::BTreeMap;
use std::sync::Arc;

use release::Content;

use super::*;
use crate::testing::{MemoryPieces, RunningSession, build_test_release};
use crate::{DownloadProgress, PieceFailure, StreamStop, compute_needed_download_size};

fn find_edited_content(test: &TestRelease) -> &Content {
    test.release.parts().images[&"system".parse().unwrap()]
        .built()
        .unwrap()
        .unfree_files
        .values()
        .find(|content| content.edit().is_some())
        .unwrap()
}

fn open_with_phone_and_network(
    test: &TestRelease,
    root: &Path,
    on_phone: &Arc<MemoryPieces>,
    network: &Arc<MemoryPieces>,
) -> RunningSession {
    RunningSession::open_with_sources(
        &test.release,
        root,
        vec![
            Box::new(Arc::clone(on_phone)),
            Box::new(Arc::clone(network)),
        ],
    )
}

fn store_whole(test: &TestRelease, root: &Path, piece: Piece) {
    let store =
        PieceStore::open(root, build_offered_release(&test.release).payload().sha256).unwrap();
    let right = block_on(store.acquire_writing_right(piece.sha256));
    let mut writer = store.create_writer(piece, &right).unwrap();
    writer.write(&test.files[&piece.sha256]).unwrap();
    writer.finish().unwrap();
}

#[test]
fn a_built_image_streams_from_the_installed_files_that_a_source_on_the_phone_holds() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let on_phone = Arc::new(MemoryPieces::on_phone(test.installed.clone()));
    let network = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = open_with_phone_and_network(&test, root.path(), &on_phone, &network);
    let size = running.listener.wait_for_outcome().unwrap().size;
    assert!(
        running.read(0..size).unwrap() == test.payload,
        "the streamed payload differs"
    );
    let edited = find_edited_content(&test);
    let network_log = network.log();
    assert!(
        edited
            .fetched_files()
            .all(|file| network_log.started_of(file.sha256) == 0)
    );
    assert_eq!(on_phone.log().started_of(edited.sha256()), 1);
    running.close();
}

#[test]
fn a_piece_that_its_source_cannot_read_on_the_phone_fails_the_session_as_unreadable() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let on_phone = Arc::new(MemoryPieces::on_phone(test.installed.clone()));
    let network = Arc::new(MemoryPieces::new(test.files.clone()));
    let installed = Piece::installed(find_edited_content(&test));
    on_phone.fail_read(installed.sha256);
    let running = open_with_phone_and_network(&test, root.path(), &on_phone, &network);
    let size = running.listener.wait_for_outcome().unwrap().size;
    assert_eq!(running.read(0..size), Err(StreamStop::SessionFailed));
    let heard = running.listener.heard.lock().unwrap();
    assert!(
        matches!(
            heard.failures.as_slice(),
            [SessionFailure::Piece {
                piece,
                failure: PieceFailure::Unreadable(_),
            }] if *piece == installed
        ),
        "{:?}",
        heard.failures
    );
    drop(heard);
    running.close();
}

#[test]
fn the_download_size_counts_only_the_missing_bytes_of_pieces_fetched_over_the_network() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let boot = build_image_piece(&test, "boot");
    let dtbo = build_image_piece(&test, "dtbo");
    let modem = build_image_piece(&test, "modem");
    let modem_stored = modem.size / 2;
    store_whole(&test, root.path(), dtbo);
    leave_stored_bytes(
        &test,
        root.path(),
        modem,
        &test.files[&modem.sha256][..usize::try_from(modem_stored).unwrap()],
    );
    let on_phone = Arc::new(MemoryPieces::on_phone(BTreeMap::from([(
        boot.sha256,
        test.files[&boot.sha256].clone(),
    )])));
    let network = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = open_with_phone_and_network(&test, root.path(), &on_phone, &network);
    let facts = running.listener.wait_for_outcome().unwrap();
    let every_file: u64 = test.files.values().map(|file| to_len(file.len())).sum();
    assert_eq!(
        facts.download_size,
        every_file - boot.size - dtbo.size - modem_stored
    );
    running.close();
}

#[test]
fn the_download_progress_starts_at_the_metadata_file_and_ends_at_the_download_size() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let pieces = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = RunningSession::open(&test.release, root.path(), &pieces);
    let facts = running.listener.wait_for_outcome().unwrap();
    let first = running
        .listener
        .wait_for_progress(|reports| !reports.is_empty())[0];
    assert_eq!(
        first,
        DownloadProgress {
            downloaded: to_len(test.metadata_file.len()),
            total: facts.download_size,
        }
    );
    assert!(
        running.read(0..facts.size).unwrap() == test.payload,
        "the streamed payload differs"
    );
    let reports = running.listener.wait_for_progress(|reports| {
        reports
            .last()
            .is_some_and(|last| last.downloaded == last.total)
    });
    assert!(reports.windows(2).all(|pair| {
        pair[0].downloaded <= pair[1].downloaded && pair[0].total == pair[1].total
    }));
    assert_eq!(
        facts.download_size,
        compute_needed_download_size(&test.release, &|_| false)
    );
    assert_eq!(
        reports.last(),
        Some(&DownloadProgress {
            downloaded: facts.download_size,
            total: facts.download_size,
        })
    );
    running.close();
}

#[test]
fn bytes_read_on_the_phone_count_toward_neither_the_download_size_nor_the_progress() {
    let test = build_test_release();
    let root = tempfile::tempdir().unwrap();
    let on_phone = Arc::new(MemoryPieces::on_phone(test.installed.clone()));
    let network = Arc::new(MemoryPieces::new(test.files.clone()));
    let running = open_with_phone_and_network(&test, root.path(), &on_phone, &network);
    let facts = running.listener.wait_for_outcome().unwrap();
    let installed: Vec<Piece> = test
        .installed
        .values()
        .map(|bytes| crate::test_pieces::build_piece(bytes))
        .collect();
    let needed = compute_needed_download_size(&test.release, &|piece| installed.contains(piece));
    assert_eq!(facts.download_size, needed);
    assert!(
        running.read(0..facts.size).unwrap() == test.payload,
        "the streamed payload differs"
    );
    let reports = running.listener.wait_for_progress(|reports| {
        reports
            .last()
            .is_some_and(|last| last.downloaded == last.total)
    });
    assert_eq!(reports.last().unwrap().total, facts.download_size);
    running.close();
}
