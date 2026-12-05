// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The pace of the download progress reported to the listener of a payload, which may be
//! another process.

use std::time::Duration;

use tokio::time::Instant;
use update_core::DownloadProgress;

/// The shortest time between two progress reports to the listener. A product choice: five reports
/// a second move a progress bar smoothly, while a report for every chunk of bytes that arrives
/// would flood the listener.
const REPORT_INTERVAL: Duration = Duration::from_millis(200);

/// The download progress of a session, passed on at most once per [`REPORT_INTERVAL`]. The first
/// report and the report of the whole download pass at once. A report held back passes once the
/// interval has passed, unless a newer report replaces it first.
#[derive(Debug, Default)]
pub(crate) struct ProgressThrottle {
    last_passed: Option<Instant>,
    held_back: Option<DownloadProgress>,
}

impl ProgressThrottle {
    /// `progress` when it passes at `now`; none when it is held back.
    pub(crate) fn offer(
        &mut self,
        progress: DownloadProgress,
        now: Instant,
    ) -> Option<DownloadProgress> {
        let interval_passed = self
            .last_passed
            .is_none_or(|last| now.duration_since(last) >= REPORT_INTERVAL);
        if interval_passed || progress.downloaded == progress.total {
            self.held_back = None;
            self.last_passed = Some(now);
            Some(progress)
        } else {
            self.held_back = Some(progress);
            None
        }
    }

    /// When the report held back passes; none without such a report.
    pub(crate) fn release_time(&self) -> Option<Instant> {
        self.held_back
            .and(self.last_passed)
            .map(|last| last + REPORT_INTERVAL)
    }

    /// The report held back, which passes at `now`; none without such a report.
    pub(crate) fn release(&mut self, now: Instant) -> Option<DownloadProgress> {
        let held_back = self.held_back.take()?;
        self.last_passed = Some(now);
        Some(held_back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(downloaded: u64) -> DownloadProgress {
        DownloadProgress {
            downloaded,
            total: 1000,
        }
    }

    #[test]
    fn the_first_report_passes_at_once() {
        let mut throttle = ProgressThrottle::default();
        assert_eq!(
            throttle.offer(progress(0), Instant::now()),
            Some(progress(0))
        );
        assert_eq!(throttle.release_time(), None);
    }

    #[test]
    fn a_report_within_the_interval_is_held_back_until_the_interval_has_passed() {
        let mut throttle = ProgressThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.offer(progress(0), start), Some(progress(0)));
        let soon = start + REPORT_INTERVAL / 2;
        assert_eq!(throttle.offer(progress(10), soon), None);
        assert_eq!(throttle.offer(progress(20), soon), None);
        assert_eq!(throttle.release_time(), Some(start + REPORT_INTERVAL));
        assert_eq!(
            throttle.release(start + REPORT_INTERVAL),
            Some(progress(20))
        );
        assert_eq!(throttle.release_time(), None);
    }

    #[test]
    fn a_report_after_the_interval_passes_at_once() {
        let mut throttle = ProgressThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.offer(progress(0), start), Some(progress(0)));
        assert_eq!(
            throttle.offer(progress(10), start + REPORT_INTERVAL),
            Some(progress(10))
        );
    }

    #[test]
    fn the_report_of_the_whole_download_passes_at_once_and_replaces_one_held_back() {
        let mut throttle = ProgressThrottle::default();
        let start = Instant::now();
        assert_eq!(throttle.offer(progress(0), start), Some(progress(0)));
        assert_eq!(throttle.offer(progress(10), start), None);
        assert_eq!(throttle.offer(progress(1000), start), Some(progress(1000)));
        assert_eq!(throttle.release_time(), None);
        assert_eq!(throttle.release(start + REPORT_INTERVAL), None);
    }
}
