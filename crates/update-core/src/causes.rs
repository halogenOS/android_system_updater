// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::io;
use std::iter;

/// `error` and every error that caused it. An `io::Error` that wraps an error gives the wrapped
/// error in its place: it shows the text of the wrapped error, and its `source` skips it.
pub fn walk_causes<'e>(
    error: &'e (dyn Error + 'static),
) -> impl Iterator<Item = &'e (dyn Error + 'static)> {
    iter::successors(
        Some(skip_io_wrappers(error)),
        |&cause: &&'e (dyn Error + 'static)| cause.source().map(skip_io_wrappers),
    )
}

/// `error` and every error that caused it, joined for a log line.
#[must_use]
pub fn join_causes(error: &(dyn Error + 'static)) -> String {
    walk_causes(error)
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

fn skip_io_wrappers<'e>(mut error: &'e (dyn Error + 'static)) -> &'e (dyn Error + 'static) {
    while let Some(inner) = error
        .downcast_ref::<io::Error>()
        .and_then(io::Error::get_ref)
    {
        error = inner;
    }
    error
}

#[cfg(test)]
#[path = "causes/tests.rs"]
mod tests;
