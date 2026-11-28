// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{Base64Bytes, Release};

/// The care map of the release, which `update_verifier` reads on the first boot of the new
/// slot, none when the release does not have one.
#[must_use]
pub fn care_map(release: &Release) -> Option<&[u8]> {
    release
        .parts()
        .package
        .facts
        .care_map
        .as_ref()
        .map(Base64Bytes::as_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::build_test_release;

    #[test]
    fn the_care_map_of_the_release_is_handed_out_as_it_is() {
        let test = build_test_release();
        assert_eq!(care_map(&test.release), Some(&b"the care map"[..]));
        let without = test.build_changed_release(|parts| parts.package.facts.care_map = None);
        assert_eq!(care_map(&without), None);
    }
}
