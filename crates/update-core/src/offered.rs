// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use release::{Release, UncompressedPayload};

/// A release offered to the running build, with the uncompressed payload listed by it.
#[derive(Clone, Debug)]
pub struct OfferedRelease {
    release: Arc<Release>,
    payload: UncompressedPayload,
}

impl OfferedRelease {
    pub(crate) fn new(release: Arc<Release>, payload: UncompressedPayload) -> Self {
        Self { release, payload }
    }

    /// The release, shared with every holder of it.
    #[must_use]
    pub fn release(&self) -> &Arc<Release> {
        &self.release
    }

    /// The uncompressed payload listed by the release.
    #[must_use]
    pub fn payload(&self) -> &UncompressedPayload {
        &self.payload
    }
}
