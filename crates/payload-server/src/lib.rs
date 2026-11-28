// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! An HTTP server on the loopback address that sends the payload of an update by range to the
//! requests with its token.

#![forbid(unsafe_code)]

mod body;
mod server;
mod token;

pub use body::{ClientLeft, PayloadBody, ResponseOut};
pub use server::{AcceptFailure, PayloadServer, ServedPayload, StartFailure};
pub use token::Token;
