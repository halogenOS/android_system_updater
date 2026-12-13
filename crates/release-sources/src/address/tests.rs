// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_redacted_address_leaves_out_credentials_query_and_fragment() {
    let address =
        Url::parse("https://user:secret@files.example:8443/a/file?signature=secret#part").unwrap();
    assert_eq!(
        RedactedAddress::of(&address).to_string(),
        "https://files.example:8443/a/file"
    );
}

#[test]
fn an_origin_redacted_address_strips_path_credentials_query_and_default_port() {
    let default_port =
        Url::parse("https://user:secret@builds.example:443/d/secret-token/ota.zip?k=v#frag")
            .unwrap();
    assert_eq!(
        RedactedAddress::origin_of(&default_port).to_string(),
        "https://builds.example"
    );

    let custom_port = Url::parse("https://builds.example:8443/d/secret-token/ota.zip?k=v").unwrap();
    assert_eq!(
        RedactedAddress::origin_of(&custom_port).to_string(),
        "https://builds.example:8443"
    );

    let ipv6 = Url::parse("https://[::1]:8443/d/secret-token").unwrap();
    assert_eq!(
        RedactedAddress::origin_of(&ipv6).to_string(),
        "https://[::1]:8443"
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
