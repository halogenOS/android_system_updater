// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use sha256::Sha256Digest;

use super::*;
use crate::fake_build::{DEVICE, PATCH_LEVEL};
use crate::testing::{BUILT_AT, TestRelease, build_running_build, build_test_release};

fn build_published_release(device: &str) -> PublishedRelease {
    PublishedRelease {
        tag: "20270115.1200.1-tb".parse().unwrap(),
        device: device.parse().unwrap(),
        published_at: "2027-01-15T12:00:00Z".parse().unwrap(),
        notes: String::new(),
        manifest_sha256: Sha256Digest::of(b"the manifest"),
    }
}

fn read_release_text(running: &RunningBuild, text: &str) -> Reading {
    read_release(running, &build_published_release(DEVICE), text).unwrap()
}

fn read_verdict(running: &RunningBuild, text: &str) -> Verdict {
    match read_release_text(running, text) {
        Reading::NotOffered(NotOffered::Read { verdict, .. }) => verdict,
        other => panic!("the release is read and not offered, but the result is {other:?}"),
    }
}

fn build_changed_json(test: &TestRelease, edit: impl FnOnce(&mut release::ReleaseParts)) -> String {
    test.build_changed_release(edit).to_json().unwrap()
}

#[test]
fn a_newer_release_of_the_device_signed_with_an_accepted_key_is_offered() {
    let test = build_test_release();
    assert!(read_release_text(&build_running_build(), &test.build_json()).is_offered());
}

#[test]
fn a_release_built_at_the_time_of_the_running_build_is_not_newer() {
    let test = build_test_release();
    let mut running = build_running_build();
    running.built_at = BUILT_AT.try_into().unwrap();
    assert_eq!(
        read_verdict(&running, &test.build_json()),
        Verdict::NotNewer {
            release: running.built_at,
            running: running.built_at,
        }
    );
}

#[test]
fn an_older_security_patch_level_is_not_offered() {
    let test = build_test_release();
    let mut running = build_running_build();
    running.security_patch = "2026-12-01".parse().unwrap();
    assert_eq!(
        read_verdict(&running, &test.build_json()),
        Verdict::OlderPatchLevel {
            release: PATCH_LEVEL.parse().unwrap(),
            running: "2026-12-01".parse().unwrap(),
        }
    );
}

#[test]
fn an_image_older_than_the_running_image_of_its_partition_is_not_offered() {
    let test = build_test_release();
    let mut running = build_running_build();
    let newer = BuildTime::try_from(BUILT_AT + 1).unwrap();
    running.partitions = Box::new(BTreeMap::from([("system".parse().unwrap(), newer)]));
    assert_eq!(
        read_verdict(&running, &test.build_json()),
        Verdict::OlderPartition {
            partition: "system".parse().unwrap(),
            release: BUILT_AT.try_into().unwrap(),
            running: newer,
        }
    );
}

#[test]
fn a_partition_that_the_running_build_does_not_time_is_no_obstacle() {
    let test = build_test_release();
    let mut running = build_running_build();
    let newer = BuildTime::try_from(BUILT_AT + 1).unwrap();
    running.partitions = Box::new(BTreeMap::from([("vendor".parse().unwrap(), newer)]));
    assert!(read_release_text(&running, &test.build_json()).is_offered());
}

#[test]
fn a_payload_signed_with_a_key_that_the_running_build_does_not_accept_is_not_offered() {
    let test = build_test_release();
    let mut running = build_running_build();
    running.certificates = vec![CertificateDer(vec![9, 9, 9])];
    assert_eq!(
        read_verdict(&running, &test.build_json()),
        Verdict::OtherKey
    );
}

#[test]
fn the_key_is_compared_by_its_der_bytes_whatever_the_lines_of_its_pem_text() {
    let test = build_test_release();
    let rewrapped = build_changed_json(&test, |parts| {
        parts.package.facts.ota_certificate =
            "-----BEGIN CERTIFICATE-----\r\nAQID\r\n-----END CERTIFICATE-----\r\n"
                .parse()
                .unwrap();
    });
    assert!(read_release_text(&build_running_build(), &rewrapped).is_offered());
}

#[test]
fn a_release_without_an_uncompressed_payload_is_of_an_older_format() {
    let test = build_test_release();
    let older = build_changed_json(&test, |parts| {
        parts.format = FormatVersion::V2;
        parts.package.uncompressed_payload = None;
    });
    assert_eq!(
        read_verdict(&build_running_build(), &older),
        Verdict::OlderFormat {
            format: FormatVersion::V2,
        }
    );
}

#[test]
fn a_manifest_of_a_format_newer_than_this_reader_reads_says_so() {
    let test = build_test_release();
    let listed = test.release.parts().format.number();
    let newer = FormatVersion::LATEST.number() + 1;
    let manifest = test.build_json().replacen(
        &format!("\"format\": {listed}"),
        &format!("\"format\": {newer}"),
        1,
    );
    assert!(matches!(
        read_release_text(&build_running_build(), &manifest),
        Reading::NotOffered(NotOffered::NewerFormat { format }) if format == newer
    ));
}

#[test]
fn a_manifest_of_another_device_than_its_publication_is_invalid() {
    let test = build_test_release();
    assert!(matches!(
        read_release(
            &build_running_build(),
            &build_published_release("otherdevice"),
            &test.build_json()
        )
        .unwrap(),
        Reading::NotOffered(NotOffered::Invalid(InvalidRelease::DeviceDiffers { .. }))
    ));
}

#[test]
fn a_manifest_that_is_not_a_release_is_invalid() {
    assert!(matches!(
        read_release_text(&build_running_build(), "{\"format\": 3}"),
        Reading::NotOffered(NotOffered::Invalid(InvalidRelease::Unreadable(_)))
    ));
}

#[test]
fn summary_lists_distinct_lowercased_sorted_stock_firmware_hosts_and_drops_held_pieces() {
    let test = build_test_release();
    let stock_file_sha = Sha256Digest::of(b"stock file");
    let installed_sha = Sha256Digest::of(b"installed stock file");
    let release = test.build_changed_release(|parts| {
        if let release::Source::ImageArchive {
            parts: archive_parts,
        } = &mut parts.sources[1]
        {
            archive_parts.push(release::StockPackage {
                file_name: "firmware.7z.002".parse().unwrap(),
                address: "https://EXAMPLE.COM/firmware.7z.002".parse().unwrap(),
                sha256: Sha256Digest::of(b"firmware part 2"),
                size: 15,
            });
        }
        parts
            .sources
            .push(release::Source::OtaPackage(release::StockPackage {
                file_name: "ota.zip".parse().unwrap(),
                address: "https://Alpha.Example/ota.zip".parse().unwrap(),
                sha256: Sha256Digest::of(b"ota"),
                size: 3,
            }));
        let system = parts.images.get_mut(&"system".parse().unwrap()).unwrap();
        let release::Image::Built(built) = system else {
            panic!("system is a built image");
        };
        let _replaced = built.unfree_files.insert(
            "stock.bin".parse().unwrap(),
            release::Content::Stock {
                source: release::SourceIndex(2),
                partition: "vendor".parse().unwrap(),
                path: "stock.bin".parse().unwrap(),
                stock_sha256: stock_file_sha,
                stock_size: 10,
                stock_span: None,
                edit: Some(release::Edit {
                    delta: release::Delta::File {
                        sha256: Sha256Digest::of(b"delta"),
                        size: 5,
                    },
                    sha256: installed_sha,
                    size: 20,
                }),
                fixups: Vec::new(),
                change: None,
                sha256: installed_sha,
                size: 20,
            },
        );
    });
    let Reading::Offered {
        release: offered,
        summary,
    } = read_release_text(&build_running_build(), &release.to_json().unwrap())
    else {
        panic!("the release is offered");
    };
    assert_eq!(
        summary.stock_firmware_hosts,
        vec![
            StockHost::parse("alpha.example").unwrap(),
            StockHost::parse("example.com").unwrap(),
        ]
    );

    let modem = &offered.release().parts().images[&"modem".parse().unwrap()];
    let modem_piece = Piece {
        sha256: modem.sha256(),
        size: modem.size(),
    };
    let installed_stock_piece = Piece {
        sha256: installed_sha,
        size: 20,
    };

    let with_modem_held = summary
        .clone()
        .with_pieces_held(offered.release(), &|piece| *piece == modem_piece);
    assert_eq!(
        with_modem_held.stock_firmware_hosts,
        vec![StockHost::parse("alpha.example").unwrap()]
    );

    let with_stock_file_held = summary
        .clone()
        .with_pieces_held(offered.release(), &|piece| *piece == installed_stock_piece);
    assert_eq!(
        with_stock_file_held.stock_firmware_hosts,
        vec![StockHost::parse("example.com").unwrap()]
    );

    let with_all_stock_held = summary.with_pieces_held(offered.release(), &|piece| {
        *piece == modem_piece || *piece == installed_stock_piece
    });
    assert_eq!(
        with_all_stock_held.stock_firmware_hosts,
        Vec::<StockHost>::new()
    );
}
