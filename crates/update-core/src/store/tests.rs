// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use futures::executor::block_on;

use super::*;
use crate::test_pieces::build_piece;

fn acquire_right_to_write(store: &PieceStore, piece: Piece) -> WritingRight {
    block_on(store.acquire_writing_right(piece.sha256))
}

fn open_store_in(root: &Path) -> PieceStore {
    PieceStore::open(root, Sha256Digest::of(b"a payload")).unwrap()
}

#[test]
fn a_piece_is_stored_only_once_its_bytes_are_whole_and_listed() {
    let root = tempfile::tempdir().unwrap();
    let store = open_store_in(root.path());
    let piece = build_piece(b"the bytes of a piece");
    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    writer.write(b"the bytes ").unwrap();
    assert!(!store.holds(&piece).unwrap());
    writer.write(b"of a piece").unwrap();
    writer.finish().unwrap();
    assert!(store.holds(&piece).unwrap());
    assert_eq!(
        fs::read(store.build_stored_path(&piece.sha256)).unwrap(),
        b"the bytes of a piece"
    );
}

#[test]
fn bytes_of_another_hash_are_refused_and_deleted() {
    let root = tempfile::tempdir().unwrap();
    let store = open_store_in(root.path());
    let piece = build_piece(b"the listed bytes");
    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    writer.write(b"the others bytes").unwrap();
    assert!(matches!(
        writer.finish(),
        Err(PieceMismatch::Differs { size: 16, .. })
    ));
    assert!(!store.holds(&piece).unwrap());
    assert_eq!(
        store
            .open_writer(piece, &acquire_right_to_write(&store, piece))
            .unwrap()
            .written(),
        0
    );
}

#[test]
fn bytes_past_the_listed_size_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let store = open_store_in(root.path());
    let piece = build_piece(b"short");
    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    assert!(matches!(
        writer.write(b"longer than listed"),
        Err(WriteFailure::PastSize)
    ));
    assert_eq!(writer.written(), 0);
}

#[test]
fn a_dropped_writer_leaves_its_bytes_for_the_next_one_to_continue() {
    let root = tempfile::tempdir().unwrap();
    let store = open_store_in(root.path());
    let piece = build_piece(b"first half, second half");
    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    writer.write(b"first half, ").unwrap();
    drop(writer);

    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    assert_eq!(writer.written(), 12);
    writer.write(b"second half").unwrap();
    writer.finish().unwrap();
    assert!(store.holds(&piece).unwrap());
}

#[test]
fn bytes_arriving_are_readable_before_the_piece_is_stored() {
    let root = tempfile::tempdir().unwrap();
    let store = open_store_in(root.path());
    let piece = build_piece(b"arriving bytes");
    let mut writer = store
        .open_writer(piece, &acquire_right_to_write(&store, piece))
        .unwrap();
    writer.write(b"arriving").unwrap();
    writer.flush().unwrap();
    let mut read = [0; 8];
    byte_io::ByteSource::read_at(&store.open_piece(&piece.sha256).unwrap(), 0, &mut read).unwrap();
    assert_eq!(&read, b"arriving");
}

#[test]
fn opening_the_store_of_a_payload_deletes_the_stores_of_the_others() {
    let root = tempfile::tempdir().unwrap();
    let piece = build_piece(b"kept");
    let other = PieceStore::open(root.path(), Sha256Digest::of(b"an other payload")).unwrap();
    let mut writer = other
        .open_writer(piece, &acquire_right_to_write(&other, piece))
        .unwrap();
    writer.write(b"kept").unwrap();
    writer.finish().unwrap();

    let reopened = PieceStore::open(root.path(), Sha256Digest::of(b"an other payload")).unwrap();
    assert!(reopened.holds(&piece).unwrap());
    let _store = open_store_in(root.path());
    assert!(!reopened.holds(&piece).unwrap());
}
