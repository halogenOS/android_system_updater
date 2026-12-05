// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The bytes that a session downloads over the network, and how far it got with them.

use std::collections::BTreeMap;

use crate::Piece;

/// How far a session got with the bytes it downloads over the network.
///
/// `total` is [`PayloadFacts::download_size`](crate::PayloadFacts::download_size): the bytes of
/// the pieces that the session fetches from a source over the network, the metadata file of the
/// payload included, without the bytes stored before the session. `downloaded` is the part of
/// them stored by the session so far, so it starts at the bytes of the metadata file that the
/// session downloaded before it planned the payload. A byte
/// counts once: when a piece is fetched again, from its start or after the window deleted it, its
/// bytes count only past the furthest point that the piece reached before. So `downloaded` never
/// exceeds `total`, never goes back, and equals `total` once every such piece was stored whole.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DownloadProgress {
    /// The bytes downloaded by the session so far.
    pub downloaded: u64,
    /// The bytes that the session downloads.
    pub total: u64,
}

/// The pieces that a session fetches over the network, each with the furthest length that the
/// store reached for it, and the progress counted from them.
#[derive(Debug, Default)]
pub(crate) struct DownloadTally {
    reached: BTreeMap<Piece, u64>,
    progress: DownloadProgress,
}

impl DownloadTally {
    /// The tally of `stored`: each piece fetched over the network with the length of it stored
    /// before the session.
    pub(crate) fn new(stored: BTreeMap<Piece, u64>) -> Self {
        let total = stored
            .iter()
            .map(|(piece, len)| piece.size.saturating_sub(*len))
            .sum();
        Self {
            reached: stored,
            progress: DownloadProgress {
                downloaded: 0,
                total,
            },
        }
    }

    /// The tally with `piece`, one of the pieces it counts, stored whole by the session.
    pub(crate) fn with_stored_whole(mut self, piece: &Piece) -> Self {
        self.count_stored(piece, piece.size);
        self
    }

    pub(crate) fn progress(&self) -> DownloadProgress {
        self.progress
    }

    /// Counts the bytes of `piece` past the furthest length reached before, now that the store
    /// has `stored_len` bytes of it. Returns whether the progress changed: a piece not fetched
    /// over the network or a length not past the furthest one leaves it as it is.
    pub(crate) fn record_stored(&mut self, piece: &Piece, stored_len: u64) -> bool {
        let before = self.progress.downloaded;
        self.count_stored(piece, stored_len);
        self.progress.downloaded != before
    }

    fn count_stored(&mut self, piece: &Piece, stored_len: u64) {
        if let Some(reached) = self.reached.get_mut(piece) {
            let grown = stored_len.min(piece.size).saturating_sub(*reached);
            *reached += grown;
            self.progress.downloaded += grown;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_pieces::build_piece;

    fn build_tally() -> (DownloadTally, Piece, Piece) {
        let fresh = build_piece(&[1; 100]);
        let partial = build_piece(&[2; 50]);
        let tally = DownloadTally::new([(fresh, 0), (partial, 20)].into());
        (tally, fresh, partial)
    }

    #[test]
    fn the_total_counts_the_bytes_not_stored_before_the_session() {
        let (tally, ..) = build_tally();
        assert_eq!(
            tally.progress(),
            DownloadProgress {
                downloaded: 0,
                total: 130
            }
        );
    }

    #[test]
    fn stored_bytes_count_from_the_length_stored_before_the_session() {
        let (mut tally, fresh, partial) = build_tally();
        assert!(tally.record_stored(&fresh, 40));
        assert!(tally.record_stored(&partial, 50));
        assert_eq!(tally.progress().downloaded, 70);
    }

    #[test]
    fn bytes_fetched_again_from_the_start_count_once() {
        let (mut tally, fresh, _) = build_tally();
        assert!(tally.record_stored(&fresh, 60));
        assert!(!tally.record_stored(&fresh, 10));
        assert!(!tally.record_stored(&fresh, 60));
        assert!(tally.record_stored(&fresh, 100));
        assert_eq!(tally.progress().downloaded, 100);
    }

    #[test]
    fn a_piece_not_fetched_over_the_network_leaves_the_progress_as_it_is() {
        let (mut tally, ..) = build_tally();
        assert!(!tally.record_stored(&build_piece(&[3; 10]), 10));
        assert_eq!(tally.progress().downloaded, 0);
    }

    #[test]
    fn a_piece_stored_whole_before_the_tally_counts_its_bytes_not_stored_before_the_session() {
        let (tally, _, partial) = build_tally();
        assert_eq!(
            tally.with_stored_whole(&partial).progress(),
            DownloadProgress {
                downloaded: 30,
                total: 130
            }
        );
    }

    #[test]
    fn every_piece_stored_whole_reaches_the_total() {
        let (mut tally, fresh, partial) = build_tally();
        assert!(tally.record_stored(&fresh, 100));
        assert!(tally.record_stored(&partial, 50));
        let progress = tally.progress();
        assert_eq!(progress.downloaded, progress.total);
    }
}
