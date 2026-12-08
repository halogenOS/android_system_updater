// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::ReleaseTag;

/// Where a check reports what it reads, each time before it reads it. `L` is what the feed tells
/// of each part of its list of published releases.
pub trait CheckProgress<L>: Sync {
    /// The feed reads `part` of its list of published releases.
    fn listing(&self, part: L);

    /// The manifest of the release `tag` is read.
    fn reading(&self, tag: ReleaseTag);
}
