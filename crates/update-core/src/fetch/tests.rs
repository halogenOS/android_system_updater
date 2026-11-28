// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_failed_write_wins_over_the_failure_that_the_source_reports() {
    let stored = settle::<String, String>(
        Err(FetchFailure::Refused("timed out".to_owned())),
        Err(WriteFailure::Store(io::ErrorKind::StorageFull.into())),
    );
    let past_size =
        settle::<String, String>(Err(FetchFailure::WriteRefused), Err(WriteFailure::PastSize));

    assert!(matches!(stored, FetchEnd::Failed(PieceFailure::Store(_))));
    assert!(matches!(
        past_size,
        FetchEnd::Failed(PieceFailure::Mismatch(PieceMismatch::PastSize))
    ));
}
