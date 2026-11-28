// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Pieces built from bytes. Tests in this crate and tests for sources in other crates use them.

use byte_io::to_len;
use sha256::Sha256Digest;

use crate::Piece;

/// Builds the piece made of `bytes`.
#[must_use]
pub fn build_piece(bytes: &[u8]) -> Piece {
    Piece {
        sha256: Sha256Digest::of(bytes),
        size: to_len(bytes.len()),
    }
}
