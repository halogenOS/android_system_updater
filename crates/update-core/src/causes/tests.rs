// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use super::*;

#[derive(Debug)]
struct Outer(io::Error);

impl fmt::Display for Outer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("outer")
    }
}

impl Error for Outer {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

#[derive(Debug)]
struct Inner;

impl fmt::Display for Inner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("inner")
    }
}

impl Error for Inner {}

#[test]
fn an_io_error_that_wraps_an_error_gives_the_wrapped_error_in_its_place() {
    let error = Outer(io::Error::other(Inner));

    let causes: Vec<_> = walk_causes(&error).collect();

    assert_eq!(causes.len(), 2);
    assert!(causes[0].is::<Outer>());
    assert!(causes[1].is::<Inner>());
}
