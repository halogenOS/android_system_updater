// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::num::NonZeroUsize;

use release::ReleaseTag;
use release_sources::ListedPage;
use running_slot::IndexProgress;
use update_core::CheckProgress;

/// A stage that a check reaches, reported when the check reaches it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckStage {
    /// A page of the list of published releases is read from `host`.
    ListingReleases {
        /// The host that lists the releases.
        host: String,
        /// The number of the page, from 1.
        page: NonZeroUsize,
    },
    /// The manifest of the release with this tag is read.
    ReadingRelease(ReleaseTag),
    /// The partitions of the running slot are read and hashed for the pieces of the offered
    /// release that they hold.
    IndexingRunningSlot {
        /// The partitions read so far.
        indexed: usize,
        /// The partitions to read.
        total: usize,
    },
}

/// Where a check reports the stages it reaches.
pub trait CheckReport: Send + Sync {
    /// The check reached `stage`.
    fn report_stage(&self, stage: CheckStage);
}

impl From<ListedPage> for CheckStage {
    fn from(page: ListedPage) -> Self {
        Self::ListingReleases {
            host: page.host,
            page: page.number,
        }
    }
}

impl From<IndexProgress> for CheckStage {
    fn from(progress: IndexProgress) -> Self {
        Self::IndexingRunningSlot {
            indexed: progress.indexed,
            total: progress.total,
        }
    }
}

/// The progress of the walk of a check, reported as the stages that it reaches.
pub(crate) struct WalkStages<'a>(pub(crate) &'a dyn CheckReport);

impl CheckProgress<ListedPage> for WalkStages<'_> {
    fn listing(&self, page: ListedPage) {
        self.0.report_stage(page.into());
    }

    fn reading(&self, tag: ReleaseTag) {
        self.0.report_stage(CheckStage::ReadingRelease(tag));
    }
}
