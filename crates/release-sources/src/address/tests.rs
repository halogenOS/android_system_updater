// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_redacted_address_leaves_out_credentials_query_and_fragment() {
    let address =
        Url::parse("https://user:secret@files.example:8443/a/file?signature=secret#part").unwrap();
    assert_eq!(
        RedactedAddress::of(&address),
        RedactedAddress(Box::new(
            Url::parse("https://files.example:8443/a/file").unwrap()
        ))
    );
}

#[test]
fn an_unparsable_address_leaves_out_its_text() {
    let failure =
        parse_address("https://user:secret@[files.example/a?signature=secret").unwrap_err();
    assert!(matches!(failure, AddressError::Unparsable(_)));
    assert!(!failure.to_string().contains("secret"));
}

#[test]
fn an_address_without_a_path_leaves_out_its_query() {
    let failure = FolderAddress::parse("mailto:files@example.org?signature=secret").unwrap_err();
    assert!(matches!(failure, AddressError::NoPath(_)));
    assert!(!failure.to_string().contains("secret"));
}
