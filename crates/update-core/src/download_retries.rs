// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

/// The lowest rate at which the input of an image is to arrive while `update_engine` waits for
/// the first byte of the image. A product choice of the updater: below it, the update fails.
const LOWEST_INPUT_RATE: u64 = 256 * 1024;

/// One stall of `update_engine`: it aborts a transfer that receives less than 1 byte/s for 30 s
/// (`system/update_engine/common/constants.h:282`, `:292`, `libcurl_http_fetcher.cc:231-238`) and
/// tries again 20 s later (`libcurl_http_fetcher.h:292`). The line numbers refer to the files
/// at the tag `android-17.0.0_r1`, checked 2026-11-29.
const STALL: Duration = Duration::from_secs(30 + 20);

const STALL_INPUT: u64 = LOWEST_INPUT_RATE * STALL.as_secs();

/// The retries of `update_engine` when `DOWNLOAD_RETRY` does not set them
/// (`libcurl_http_fetcher.h:289`, `common/constants.h:300`). The line numbers refer to the files
/// at the tag `android-17.0.0_r1`, checked 2026-11-29.
pub const DEFAULT_DOWNLOAD_RETRIES: i32 = 20;

/// The `DOWNLOAD_RETRY` for a payload whose images make `update_engine` wait for inputs of
/// `waited_inputs` bytes each. `update_engine` counts retries across the whole transfer
/// (`libcurl_http_fetcher.cc:332`, `:541-547`), so the value is the sum of the stalls during
/// each wait at the lowest input rate plus the retries available to `update_engine` for other
/// interruptions. Returns `None` when the value exceeds an `int`, because `update_engine`
/// reads it with `atoi` (`system/update_engine/aosp/update_attempter_android.cc:379-382`).
/// The line numbers refer to the files at the tag `android-17.0.0_r1`, checked 2026-11-29.
#[must_use]
pub(crate) fn compute_download_retries(
    waited_inputs: impl IntoIterator<Item = u64>,
) -> Option<i32> {
    let stalls = waited_inputs
        .into_iter()
        .map(|input| input.div_ceil(STALL_INPUT))
        .try_fold(0_u64, u64::checked_add)?;
    i32::try_from(stalls)
        .ok()?
        .checked_add(DEFAULT_DOWNLOAD_RETRIES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_stalls(stalls: i32) -> Option<i32> {
        DEFAULT_DOWNLOAD_RETRIES.checked_add(stalls)
    }

    #[test]
    fn a_payload_without_a_wait_keeps_the_retries_of_update_engine() {
        assert_eq!(compute_download_retries([]), with_stalls(0));
        assert_eq!(compute_download_retries([0]), with_stalls(0));
    }

    #[test]
    fn each_started_stall_of_a_wait_adds_one_retry() {
        assert_eq!(compute_download_retries([1]), with_stalls(1));
        assert_eq!(compute_download_retries([STALL_INPUT]), with_stalls(1));
        assert_eq!(compute_download_retries([STALL_INPUT + 1]), with_stalls(2));
        assert_eq!(
            compute_download_retries([7 * STALL_INPUT - 1]),
            with_stalls(7)
        );
    }

    #[test]
    fn the_stalls_of_every_wait_add_up() {
        assert_eq!(
            compute_download_retries([1, STALL_INPUT + 1]),
            with_stalls(3)
        );
    }

    #[test]
    fn a_count_beyond_any_int_is_none() {
        let most_stalls = i32::MAX - DEFAULT_DOWNLOAD_RETRIES;
        let longest_wait = u64::try_from(most_stalls).unwrap() * STALL_INPUT;
        assert_eq!(compute_download_retries([longest_wait]), Some(i32::MAX));
        assert_eq!(compute_download_retries([longest_wait + 1]), None);
        assert_eq!(compute_download_retries([u64::MAX, u64::MAX]), None);
    }
}
