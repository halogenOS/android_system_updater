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

/// An address with its scheme, host, port and path only, as logs and reports show it. A host
/// can sign an address with a secret in the query, and an address can contain a user name and
/// password, so `RedactedAddress` leaves out the query, the user name, the password and the
/// fragment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedactedAddress(Box<Url>);

impl RedactedAddress {
    pub(crate) fn of(address: &Url) -> Self {
        let mut redacted = address.clone();
        redacted.set_query(None);
        redacted.set_fragment(None);
        let _refused_only_by_an_address_that_cannot_hold_user_information = redacted
            .set_username("")
            .and_then(|()| redacted.set_password(None));
        Self(Box::new(redacted))
    }
}

impl fmt::Display for RedactedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
#[path = "address/tests.rs"]
mod tests;
