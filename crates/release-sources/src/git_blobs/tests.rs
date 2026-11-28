// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use update_core::test_pieces::build_piece;

use super::*;
use crate::testing::{GIT_COMMIT, HostedFile, MemoryHost, build_test_release, fetch_piece};

fn build_raw_address(path: &str) -> String {
    format!("https://raw.githubusercontent.com/maker/vendor/{GIT_COMMIT}/{path}")
}

fn build_lfs_address(path: &str) -> String {
    format!("https://media.githubusercontent.com/media/maker/vendor/{GIT_COMMIT}/{path}")
}

async fn fetch(blobs: &GitBlobs, file: &[u8]) -> Result<(), FetchFailure<HostProblem, Difference>> {
    let received = fetch_piece(blobs, file, 0).await?;
    assert!(received == file, "the fetched bytes differ");
    Ok(())
}

#[tokio::test]
async fn files_are_fetched_from_their_raw_address_or_from_git_lfs() {
    let test = build_test_release();
    let pointer = lfs_pointer(Sha256Digest::of(&test.lfs_file), 5000);
    let host = MemoryHost::with([
        (
            build_raw_address("images/dtbo.img"),
            HostedFile::of(&test.dtbo),
        ),
        (
            build_raw_address("lib/small.so"),
            HostedFile::of(&test.small_file),
        ),
        (
            build_raw_address("lib/large.so"),
            HostedFile::of(pointer.as_bytes()),
        ),
        (
            build_lfs_address("lib/large.so"),
            HostedFile::of(&test.lfs_file),
        ),
    ]);
    let blobs = GitBlobs::new(host.clone(), &test.release).unwrap();
    for file in [&test.dtbo, &test.small_file, &test.lfs_file] {
        fetch(&blobs, file).await.unwrap();
    }
    assert_eq!(
        host.requests(),
        [
            build_raw_address("images/dtbo.img"),
            build_raw_address("images/dtbo.img"),
            build_raw_address("lib/small.so"),
            build_raw_address("lib/large.so"),
            build_lfs_address("lib/large.so"),
        ]
    );
}

#[tokio::test]
async fn other_bytes_at_the_raw_address_differ() {
    let test = build_test_release();
    let host = MemoryHost::with([(
        build_raw_address("lib/small.so"),
        HostedFile::of(b"other bytes"),
    )]);
    let blobs = GitBlobs::new(host, &test.release).unwrap();
    assert!(matches!(
        fetch(&blobs, &test.small_file).await,
        Err(FetchFailure::Differs(Difference::Host(HostDifference {
            kind: HostDifferenceKind::OtherBytes,
            ..
        })))
    ));
}

#[tokio::test]
async fn files_of_other_sources_are_left_to_them() {
    let test = build_test_release();
    let blobs = GitBlobs::new(MemoryHost::with::<&str>([]), &test.release).unwrap();
    assert!(!blobs.holds(&build_piece(&test.boot)));
}
