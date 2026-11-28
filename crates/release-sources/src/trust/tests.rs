// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::testing::build_self_signed_certificate;

#[test]
fn a_folder_gives_its_certificates_and_leaves_out_other_files() {
    let folder = tempfile::tempdir().unwrap();
    let (_, certificate) = build_self_signed_certificate("localhost");
    fs::write(
        folder.path().join("root.pem"),
        certificate.to_pem().unwrap(),
    )
    .unwrap();
    fs::write(folder.path().join("notes.txt"), "not a certificate").unwrap();

    let roots = TrustRoots::of_folder(folder.path()).unwrap();

    assert_eq!(roots.0.all_certificates().len(), 1);
}

#[test]
fn an_empty_folder_has_no_certificate() {
    let folder = tempfile::tempdir().unwrap();
    assert!(matches!(
        TrustRoots::of_folder(folder.path()),
        Err(TrustRootsFailure::NoCertificate { folder: named }) if named == folder.path()
    ));
}
