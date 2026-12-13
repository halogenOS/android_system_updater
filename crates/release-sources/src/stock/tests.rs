// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::future;
use std::io::Cursor;

use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
use stock_package::testing::{FILE_NAME, PARTITION, erofs_image, file_content, package};
use tempfile::TempDir;

use release::{BuiltImage, Content, Image, PartitionName, Source, SourceIndex, WrittenImage};
use sha256::Sha256Digest;
use update_core::test_pieces::build_piece;

use super::read::{FirmwareView, ReadFailure, store_extracted_image};
use super::*;
use crate::testing::{HostedFile, MemoryHost, build_bytes, build_release_with, fetch_piece};

fn build_stock_file(name: &str, bytes: &[u8]) -> StockPackage {
    StockPackage {
        file_name: name.parse().unwrap(),
        address: format!("https://firmware.example/{name}").parse().unwrap(),
        sha256: Sha256Digest::of(bytes),
        size: byte_io::to_len(bytes.len()),
    }
}

fn build_image_archive(images: &[(&str, &[u8])]) -> Vec<(StockPackage, Vec<u8>)> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    let _written = writer
        .push_archive_entries(
            images
                .iter()
                .map(|(name, _)| ArchiveEntry::new_file(name))
                .collect(),
            images
                .iter()
                .map(|(_, bytes)| SourceReader::new(*bytes))
                .collect(),
        )
        .unwrap();
    let archive = writer.finish().unwrap().into_inner();
    let (first, second) = archive.split_at(archive.len() / 2);
    [("firmware.7z.001", first), ("firmware.7z.002", second)]
        .into_iter()
        .map(|(name, part)| (build_stock_file(name, part), part.to_vec()))
        .collect()
}

fn build_firmware_host(files: &[(StockPackage, Vec<u8>)]) -> Arc<MemoryHost> {
    MemoryHost::with(
        files
            .iter()
            .map(|(file, bytes)| (file.address.as_str(), HostedFile::of(bytes))),
    )
}

fn build_image_built_from_stock() -> Image {
    let content = file_content();
    let sha256 = Sha256Digest::of(&content);
    let size = byte_io::to_len(content.len());
    Image::Built(BuiltImage {
        size: 4096,
        sha256: Sha256Digest::of(b"vendor"),
        free_bytes: WrittenImage {
            sha256: Sha256Digest::of(b"free bytes"),
            size: 10,
        },
        unfree_files: BTreeMap::from([(
            FILE_NAME.parse().unwrap(),
            Content::Stock {
                source: SourceIndex(0),
                partition: PARTITION.parse().unwrap(),
                path: FILE_NAME.parse().unwrap(),
                stock_sha256: sha256,
                stock_size: size,
                stock_span: None,
                edit: None,
                fixups: Vec::new(),
                change: None,
                sha256,
                size,
            },
        )]),
    })
}

fn build_images(partition: &str, image: Image) -> BTreeMap<PartitionName, Image> {
    BTreeMap::from([(partition.parse().unwrap(), image)])
}

fn build_stock_image(partition: &str, bytes: &[u8]) -> Image {
    Image::Stock {
        source: SourceIndex(0),
        partition: partition.parse().unwrap(),
        sha256: Sha256Digest::of(bytes),
        size: byte_io::to_len(bytes.len()),
    }
}

fn build_image_archive_source(parts: &[(StockPackage, Vec<u8>)]) -> Vec<Source> {
    vec![Source::ImageArchive {
        parts: parts.iter().map(|(file, _)| file.clone()).collect(),
    }]
}

fn build_archives(host: Arc<MemoryHost>, release: &Release, folder: &TempDir) -> StockArchives {
    StockArchives::new(host, folder.path().to_owned(), release).unwrap()
}

fn build_release_of_two_images(modem: &[u8]) -> (Vec<(StockPackage, Vec<u8>)>, Release) {
    let parts = build_image_archive(&[("system.img", &erofs_image()), ("modem.img", modem)]);
    let release = build_release_with(
        build_image_archive_source(&parts),
        BTreeMap::from([
            ("modem".parse().unwrap(), build_stock_image("modem", modem)),
            ("vendor".parse().unwrap(), build_image_built_from_stock()),
        ]),
    );
    (parts, release)
}

fn count_files_left(folder: &TempDir) -> usize {
    std::fs::read_dir(folder.path()).unwrap().count()
}

async fn fetch(host: Arc<MemoryHost>, release: Release, wanted: &[u8], received_before: usize) {
    let folder = TempDir::new().unwrap();
    let archives = build_archives(host, &release, &folder);
    assert!(archives.holds(&build_piece(wanted)));
    let received = fetch_piece(&archives, wanted, received_before)
        .await
        .unwrap();
    assert!(received == wanted, "the fetched bytes differ");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_an_ota_package_is_copied_from_its_fetched_ranges() {
    let package = package();
    let file = build_stock_file("ota.zip", &package);
    let host = build_firmware_host(&[(file.clone(), package)]);
    let release = build_release_with(
        vec![Source::OtaPackage(file)],
        build_images("vendor", build_image_built_from_stock()),
    );
    fetch(host, release, &file_content(), 100).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_image_of_an_image_archive_is_extracted() {
    let modem = build_bytes(300_000, 21);
    let parts = build_image_archive(&[("boot.img", &build_bytes(1000, 22)), ("modem.img", &modem)]);
    let release = build_release_with(
        build_image_archive_source(&parts),
        build_images("modem", build_stock_image("modem", &modem)),
    );
    fetch(build_firmware_host(&parts), release, &modem, 1234).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_an_image_in_an_image_archive_is_read_from_the_extracted_image() {
    let parts = build_image_archive(&[("system.img", &erofs_image())]);
    let release = build_release_with(
        build_image_archive_source(&parts),
        build_images("vendor", build_image_built_from_stock()),
    );
    let folder = TempDir::new().unwrap();
    let archives = build_archives(build_firmware_host(&parts), &release, &folder);
    let piece = build_piece(&file_content());
    assert!(
        fetch_piece(&archives, &file_content(), 0).await.unwrap() == file_content(),
        "the fetched bytes differ"
    );

    archives.delete_files_of_passed_piece(&piece).unwrap();

    assert_eq!(
        count_files_left(&folder),
        0,
        "the firmware is still stored after its last piece"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passed_piece_fetched_again_keeps_its_firmware_until_it_is_passed_again() {
    let modem = build_bytes(300_000, 23);
    let (parts, release) = build_release_of_two_images(&modem);
    let folder = TempDir::new().unwrap();
    let archives = build_archives(build_firmware_host(&parts), &release, &folder);
    let (file, image) = (build_piece(&file_content()), build_piece(&modem));
    assert!(
        fetch_piece(&archives, &file_content(), 0).await.unwrap() == file_content(),
        "the fetched bytes differ"
    );
    assert!(
        fetch_piece(&archives, &modem, 0).await.unwrap() == modem,
        "the fetched bytes differ"
    );

    archives.delete_files_of_passed_piece(&image).unwrap();
    assert!(archives.holds(&image));
    assert!(
        fetch_piece(&archives, &modem, 0).await.unwrap() == modem,
        "the fetched bytes differ"
    );
    archives.delete_files_of_passed_piece(&file).unwrap();

    assert_eq!(
        archives.compute_scratch_needed(&[image]),
        0,
        "the firmware of the piece fetched again is deleted"
    );
    archives.delete_files_of_passed_piece(&image).unwrap();
    assert_eq!(
        count_files_left(&folder),
        0,
        "the firmware is still stored after its last piece"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scratch_space_of_pieces_counts_each_firmware_file_and_extracted_image_once() {
    let modem = build_bytes(300_000, 24);
    let (parts, release) = build_release_of_two_images(&modem);
    let folder = TempDir::new().unwrap();
    let archives = build_archives(build_firmware_host(&parts), &release, &folder);
    let pieces = [build_piece(&file_content()), build_piece(&modem)];
    let firmware_len: u64 = parts.iter().map(|(file, _)| file.size).sum();
    assert_eq!(archives.compute_scratch_needed(&pieces), firmware_len);

    assert!(
        fetch_piece(&archives, &file_content(), 0).await.unwrap() == file_content(),
        "the fetched bytes differ"
    );
    let extracted = archives.pieces[&pieces[0]].extracted_image().unwrap();
    std::fs::remove_file(&extracted.path).unwrap();

    assert_eq!(
        archives.compute_scratch_needed(&pieces),
        byte_io::to_len(erofs_image().len())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn fetches_at_once_of_a_file_of_one_extracted_image_extract_it_one_after_the_other() {
    let parts = build_image_archive(&[("system.img", &erofs_image())]);
    let release = build_release_with(
        build_image_archive_source(&parts),
        build_images("vendor", build_image_built_from_stock()),
    );
    let folder = TempDir::new().unwrap();
    let archives = build_archives(build_firmware_host(&parts), &release, &folder);

    let wanted = file_content();
    let (first, second) = futures::join!(
        fetch_piece(&archives, &wanted, 0),
        fetch_piece(&archives, &wanted, 0)
    );

    assert!(first.unwrap() == wanted, "the fetched bytes differ");
    assert!(second.unwrap() == wanted, "the fetched bytes differ");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_ignores_ranges_has_each_file_fetched_once() {
    let package = package();
    let file = build_stock_file("ota.zip", &package);
    let host = MemoryHost::with([(
        file.address.as_str(),
        HostedFile {
            ignores_range: true,
            ..HostedFile::of(&package)
        },
    )]);
    let release = build_release_with(
        vec![Source::OtaPackage(file)],
        build_images("vendor", build_image_built_from_stock()),
    );
    fetch(host.clone(), release, &file_content(), 0).await;
    assert_eq!(host.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extraction_whose_fetch_is_dropped_stops_and_leaves_no_partial_image() {
    let parts = build_image_archive(&[("system.img", &erofs_image())]);
    let release = build_release_with(
        build_image_archive_source(&parts),
        build_images("vendor", build_image_built_from_stock()),
    );
    let folder = TempDir::new().unwrap();
    let archives = build_archives(build_firmware_host(&parts), &release, &folder);
    let wanted = file_content();
    assert!(
        fetch_piece(&archives, &wanted, 0).await.unwrap() == wanted,
        "the fetched bytes differ"
    );
    let stock = &archives.pieces[&build_piece(&wanted)];
    let image = stock.extracted_image().unwrap();
    std::fs::remove_file(&image.path).unwrap();
    let firmware_files = count_files_left(&folder);
    let (wanted_round, waiting_fetch) = oneshot::channel();
    drop(waiting_fetch);

    let view = FirmwareView::open(&archives.firmware, &stock.files).unwrap();
    let extracted = store_extracted_image(&view, image, &wanted_round);

    assert!(matches!(extracted, Err(ReadFailure::SinkRefused)));
    assert_eq!(
        count_files_left(&folder),
        firmware_files,
        "the partial image is still stored"
    );
}

#[tokio::test]
async fn a_round_that_misses_the_ranges_fetched_for_it_again_ends_the_reads_as_still_missing() {
    let missed = vec![MissingRange {
        file_index: 0,
        range: 100..200,
    }];
    let mut fetches = Vec::new();

    let read = read_rounds(
        (),
        |()| future::ready((Ok(Round::Missing(missed.clone())), ())),
        |ranges| {
            fetches.push(ranges);
            future::ready(Ok(()))
        },
    )
    .await;

    assert!(matches!(
        read,
        Err(FetchFailure::Differs(Difference::Stock(StockProblem::StillMissing { ranges })))
            if ranges == missed
    ));
    assert_eq!(fetches, [missed]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stock_archives_with_allowed_hosts_refuses_unconsented_host_before_any_request() {
    let package = package();
    let file = build_stock_file("ota.zip", &package);
    let inner = build_firmware_host(&[(file.clone(), package)]);
    let release = build_release_with(
        vec![Source::OtaPackage(file)],
        build_images("vendor", build_image_built_from_stock()),
    );
    let folder = TempDir::new().unwrap();
    let gated = Arc::new(crate::AllowedHosts::new(
        inner.clone(),
        update_core::StockHost::parse_set(["other.example"]),
    ));
    let archives = StockArchives::new(gated, folder.path().to_owned(), &release).unwrap();

    let fetched = fetch_piece(&archives, &file_content(), 0).await;

    assert!(matches!(
        fetched,
        Err(FetchFailure::HostConsentRequired(ref host))
            if host == &update_core::StockHost::parse("firmware.example").unwrap()
    ));
    assert_eq!(inner.requests(), Vec::<String>::new());
}
