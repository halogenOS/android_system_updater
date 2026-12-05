// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use byte_io::to_len;
use futures::executor::block_on;

use super::*;
use crate::testing::{TestRelease, build_offered_release};

#[path = "tests/open_failures.rs"]
mod open_failures;
#[path = "tests/phone_pieces.rs"]
mod phone_pieces;
#[path = "tests/resume.rs"]
mod resume;
#[path = "tests/unusable_reads.rs"]
mod unusable_reads;
#[path = "tests/window.rs"]
mod window;

fn compute_image_sha256(test: &TestRelease, partition: &str) -> Sha256Digest {
    test.release.parts().images[&partition.parse().unwrap()].sha256()
}

fn compute_image_start(test: &TestRelease, index: usize) -> u64 {
    let plan = PayloadPlan::new(
        &build_offered_release(&test.release),
        &test.metadata_file,
        &|_| false,
    )
    .unwrap();
    plan.images()[index].start
}

fn build_image_piece(test: &TestRelease, partition: &str) -> Piece {
    let sha256 = compute_image_sha256(test, partition);
    Piece {
        sha256,
        size: to_len(test.files[&sha256].len()),
    }
}

/// Leaves `bytes` of `piece` in the store, as an earlier session that ended inside it does.
fn leave_stored_bytes(test: &TestRelease, root: &Path, piece: Piece, bytes: &[u8]) {
    let store =
        PieceStore::open(root, build_offered_release(&test.release).payload().sha256).unwrap();
    let mut writer = store
        .open_writer(piece, &block_on(store.acquire_writing_right(piece.sha256)))
        .unwrap();
    writer.write(bytes).unwrap();
}
