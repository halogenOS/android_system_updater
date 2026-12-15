// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;

use url::Url;

/// Why the address of a file cannot be built.
#[derive(Debug)]
pub enum AddressError {
    /// The text is not a URL.
    Unparsable(url::ParseError),
    /// The URL does not have a path to which names can be added.
    NoPath(RedactedAddress),
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unparsable(_) => f.write_str("the address is not a URL"),
            Self::NoPath(address) => write!(
                f,
                "{address} does not have a path to which names can be added"
            ),
        }
    }
}

impl Error for AddressError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unparsable(source) => Some(source),
            Self::NoPath(_) => None,
        }
    }
}

pub(crate) fn parse_address(text: &str) -> Result<Url, AddressError> {
    Url::parse(text).map_err(AddressError::Unparsable)
}

#[derive(Clone, Debug)]
pub(crate) struct FolderAddress(Url);

impl FolderAddress {
    pub(crate) fn parse(text: &str) -> Result<Self, AddressError> {
        let url = parse_address(text)?;
        if url.cannot_be_a_base() {
            return Err(AddressError::NoPath(RedactedAddress::of(&url)));
        }
        Ok(Self(url))
    }

    pub(crate) fn build_address_under<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Url {
        let mut address = self.0.clone();
        let _segments_returned_for_chaining = address
            .path_segments_mut()
            .expect("a folder address can be a base")
            .pop_if_empty()
            .extend(names);
        address
    }

    pub(crate) fn build_folder_address<'a>(
        &self,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        Self(self.build_address_under(names))
    }
}

/// An address redacted for logs and reports, without user information, query, or fragment.
/// [`RedactedAddress::of`] keeps the path; [`RedactedAddress::origin_of`] keeps only the origin
/// (`scheme://host` or `scheme://host:port` when non-default) so query strings, fragments, and
/// path segments that may hold secret tokens are never logged or persisted (for remote OTA URLs,
/// only a sanitized final `.zip` filename segment may be used as `display_name`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedactedAddress(String);

impl RedactedAddress {
    /// Returns `address` with user information, query, and fragment stripped.
    #[must_use]
    pub fn of(address: &Url) -> Self {
        let mut redacted = address.clone();
        redacted.set_query(None);
        redacted.set_fragment(None);
        let _refused_only_by_an_address_that_cannot_hold_user_information = redacted
            .set_username("")
            .and_then(|()| redacted.set_password(None));
        Self(redacted.into())
    }

    /// Returns only the origin (`scheme://host`, or `scheme://host:port` when non-default) of
    /// `address`, stripping path, credentials, query, and fragment.
    #[must_use]
    pub fn origin_of(address: &Url) -> Self {
        let origin = address.origin();
        if origin.is_tuple() {
            return Self(origin.ascii_serialization());
        }
        Self(format!("{}://", address.scheme()))
    }
}

impl fmt::Display for RedactedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
#[path = "address/tests.rs"]
mod tests;
