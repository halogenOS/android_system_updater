// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;

use update_core::walk_causes;

/// `error` and every error that caused it, joined for a log line.
#[must_use]
pub fn join_causes(error: &(dyn Error + 'static)) -> String {
    walk_causes(error)
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}
