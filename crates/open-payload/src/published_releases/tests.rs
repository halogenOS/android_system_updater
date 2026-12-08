// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn unreadable_certificate_authorities_are_their_own_fault() {
    let failure = StartFailure::TrustRoots(TrustRootsFailure::NoCertificate {
        folder: PathBuf::from("/system/etc/security/cacerts"),
    });
    assert_eq!(failure.fault(), LocalFault::TrustedCertificatesUnreadable);
}

#[test]
fn a_repository_without_an_address_has_no_release_repository() {
    let failure = StartFailure::Address(AddressError::Unparsable(url::ParseError::EmptyHost));
    assert_eq!(failure.fault(), LocalFault::NoReleaseRepository);
}
