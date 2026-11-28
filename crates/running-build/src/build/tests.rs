// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use release::BuildTime;
use update_core::{CertificateDer, PartitionTimeError};
use zip::CompressionMethod;

use super::*;
use crate::testing::{CERTIFICATE, CERTIFICATE_DER, build_archive};

struct MapProperties(BTreeMap<&'static str, &'static str>);

impl BuildProperties for MapProperties {
    fn read_property(&self, name: &str) -> io::Result<Option<String>> {
        Ok(self.0.get(name).map(|value| (*value).to_owned()))
    }
}

fn build_properties() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("ro.product.device", "testdevice"),
        ("ro.build.date.utc", "1800000000"),
        ("ro.build.version.security_patch", "2026-11-05"),
        ("ro.bootimage.build.date.utc", "1700000000"),
        ("ro.vendor.build.date.utc", "1600000000"),
    ])
}

fn build_otacerts() -> Vec<u8> {
    build_archive(&[(
        "releasekey.x509.pem",
        CompressionMethod::Deflated,
        CERTIFICATE.as_bytes(),
    )])
}

#[test]
fn the_running_build_is_read_from_its_properties_and_certificates() {
    let build = read_running_build(MapProperties(build_properties()), &build_otacerts()).unwrap();
    assert_eq!(build.device.as_str(), "testdevice");
    assert_eq!(build.built_at.seconds(), 1_800_000_000);
    assert_eq!(build.security_patch, "2026-11-05".parse().unwrap());
    assert_eq!(
        build.certificates,
        vec![CertificateDer(CERTIFICATE_DER.to_vec())]
    );
    let built_at = |partition: &str| {
        build
            .partitions
            .built_at(&partition.parse().unwrap())
            .unwrap()
            .map(BuildTime::seconds)
    };
    assert_eq!(built_at("boot"), Some(1_700_000_000));
    assert_eq!(built_at("vendor"), Some(1_600_000_000));
    assert_eq!(built_at("odm"), None);
}

#[test]
fn a_missing_property_is_named() {
    let mut properties = build_properties();
    let _removed = properties.remove("ro.build.version.security_patch");
    assert!(matches!(
        read_running_build(MapProperties(properties), &build_otacerts()),
        Err(RunningBuildError::PropertyMissing(
            "ro.build.version.security_patch"
        ))
    ));
}

#[test]
fn an_unreadable_patch_level_fails() {
    let mut properties = build_properties();
    let _replaced = properties.insert("ro.build.version.security_patch", "November");
    assert!(matches!(
        read_running_build(MapProperties(properties), &build_otacerts()),
        Err(RunningBuildError::PatchLevelUnreadable(_))
    ));
}

#[test]
fn a_malformed_partition_build_time_is_an_error() {
    let mut properties = build_properties();
    let _replaced = properties.insert("ro.vendor.build.date.utc", "yesterday");
    let build = read_running_build(MapProperties(properties), &build_otacerts()).unwrap();
    assert!(matches!(
        build.partitions.built_at(&"vendor".parse().unwrap()),
        Err(PartitionTimeError::Malformed { .. })
    ));
}
