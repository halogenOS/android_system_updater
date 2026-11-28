// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::HeaderValue;
use subtle::ConstantTimeEq;

/// The secret sent by a request in its `Authorization` header field to get the payload.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// Draws a token of 32 random bytes.
    ///
    /// # Errors
    ///
    /// Fails when the system cannot give random bytes.
    pub fn draw() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self(format!("Bearer {}", URL_SAFE_NO_PAD.encode(bytes))))
    }

    /// The value of the `Authorization` header field sent by a request to get the payload.
    #[must_use]
    pub fn authorization(&self) -> &str {
        &self.0
    }

    pub(crate) fn is_sent_in(&self, authorization: Option<&HeaderValue>) -> bool {
        authorization.is_some_and(|value| bool::from(value.as_bytes().ct_eq(self.0.as_bytes())))
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(redacted)")
    }
}
