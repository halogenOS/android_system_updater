// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The fake build in the test releases. Tests in this crate and tests for sources in other crates
//! use it.

use std::collections::BTreeMap;

use release::{
    Base64Bytes, BuildFacts, ChunkOperation, Package, PackageFacts, PackageSignatures,
    PartitionBuild, PartitionName, Signature, UncompressedPayload,
};
use sha256::Sha256Digest;

/// The device targeted by the fake build.
pub const DEVICE: &str = "testdevice";

pub(crate) const BUILT_AT: u64 = 1_800_000_000;

pub(crate) const PATCH_LEVEL: &str = "2026-11-05";

const CERTIFICATE: &str = "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n";

/// Builds the package facts of the fake build, with a care map and the build for its `system`
/// partition.
///
/// # Panics
///
/// Panics when a constant does not parse.
#[must_use]
pub fn build_package_facts() -> PackageFacts {
    let built_at = BUILT_AT.try_into().unwrap();
    PackageFacts {
        build: BuildFacts {
            device: DEVICE.parse().unwrap(),
            fingerprint: format!("maker/{DEVICE}/{DEVICE}:17/CP2A/1:user/release-keys")
                .parse()
                .unwrap(),
            incremental: "1".parse().unwrap(),
            sdk_level: 37,
            security_patch_level: PATCH_LEVEL.parse().unwrap(),
            timestamp: built_at,
        },
        super_partition: None,
        ota_certificate: CERTIFICATE.parse().unwrap(),
        apex_info: None,
        care_map: Some(Base64Bytes::new(b"the care map".to_vec())),
        avb_public_key: None,
        partition_builds: [(
            "system".parse().unwrap(),
            PartitionBuild {
                device: DEVICE.parse().unwrap(),
                fingerprint: "maker/system".parse().unwrap(),
                timestamp: built_at,
            },
        )]
        .into(),
        postinstall: BTreeMap::new(),
    }
}

/// Builds the package of the fake build from `facts`, `partitions` and `uncompressed_payload`,
/// signed with one-byte signatures.
///
/// # Panics
///
/// Panics when a signature of one byte does not parse.
#[must_use]
pub fn build_package(
    facts: PackageFacts,
    partitions: BTreeMap<PartitionName, Vec<ChunkOperation>>,
    uncompressed_payload: Option<UncompressedPayload>,
) -> Package {
    let one_byte = || Signature::new(vec![1]).unwrap();
    Package {
        facts,
        partitions,
        payload_crc32: 0,
        signatures: PackageSignatures {
            metadata: one_byte(),
            payload: one_byte(),
            whole_file: one_byte(),
        },
        sha256: Sha256Digest::of(b"the OTA package"),
        size: 1,
        uncompressed_payload,
    }
}
