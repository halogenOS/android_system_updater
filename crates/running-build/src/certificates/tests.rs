// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use zip::CompressionMethod;

use super::*;
use crate::testing::{CERTIFICATE, CERTIFICATE_DER, build_archive};

#[test]
fn stored_and_deflated_certificates_are_read() {
    let otacerts = build_archive(&[
        (
            "releasekey.x509.pem",
            CompressionMethod::Stored,
            CERTIFICATE.as_bytes(),
        ),
        (
            "other.x509.pem",
            CompressionMethod::Deflated,
            CERTIFICATE.as_bytes(),
        ),
    ]);
    assert_eq!(
        read_certificates(&otacerts).unwrap(),
        vec![
            CertificateDer(CERTIFICATE_DER.to_vec()),
            CertificateDer(CERTIFICATE_DER.to_vec())
        ]
    );
}

#[test]
fn entries_without_the_certificate_suffix_are_left_out() {
    let otacerts = build_archive(&[("notes.txt", CompressionMethod::Stored, b"not a certificate")]);
    assert_eq!(read_certificates(&otacerts).unwrap(), Vec::new());
}

#[test]
fn a_certificate_entry_without_pem_fails() {
    let otacerts = build_archive(&[("broken.x509.pem", CompressionMethod::Stored, b"not pem")]);
    assert!(matches!(
        read_certificates(&otacerts),
        Err(CertificatesError::NotCertificate { name, .. }) if name == "broken.x509.pem"
    ));
}

#[test]
fn bytes_that_are_no_archive_fail() {
    assert!(matches!(
        read_certificates(b"no archive"),
        Err(CertificatesError::Archive(_))
    ));
}
