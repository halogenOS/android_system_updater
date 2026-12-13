// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::fs::File;
use std::future::{self, Future};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};

use release::{
    Base64Bytes, BuildFacts, BuildTime, ChunkOperation, ChunkOperationKind, FormatVersion, Image,
    Package, PackageFacts, PackageSignatures, PartitionBuild, PartitionName, ReleaseParts,
    Signature, Source, SourceIndex, StockPackage, UncompressedPayload, WrittenImage,
};
use release_sources::{HostRequest, HostResponse, RequestFailure};
use tempfile::TempDir;
use transfer_retry::TransferFailure;
use update_core::{
    CertificateDer, FeedBound, FeedFailure, PartitionBuildTimes, PartitionTimeError,
    PublishedRelease, ReleaseFeed, RunningBuild,
};

use super::*;
use crate::care_map_file::read_care_map_in;
use crate::reports::open_session_reports;

struct CountingHost(Arc<AtomicUsize>);

impl Host for CountingHost {
    fn get<'a>(
        &'a self,
        _request: HostRequest<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<HostResponse, RequestFailure>> + Send + 'a>> {
        let _previous = self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(future::ready(Err(RequestFailure::Transfer(
            TransferFailure::ClientRefused,
        ))))
    }
}

struct NoPartitionTimes;

impl PartitionBuildTimes for NoPartitionTimes {
    fn built_at(
        &self,
        _partition: &PartitionName,
    ) -> Result<Option<BuildTime>, PartitionTimeError> {
        Ok(None)
    }
}

struct FilePartitions(BTreeMap<PartitionName, PathBuf>);

impl PartitionOpener for FilePartitions {
    fn open(&self, partition: &PartitionName) -> io::Result<File> {
        let path = self
            .0
            .get(partition)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        File::open(path)
    }
}

struct SingleReleaseFeed {
    published: PublishedRelease,
    manifest: String,
}

impl ReleaseFeed<HostProblem, HostDifference, ()> for SingleReleaseFeed {
    fn read_published_since<'a>(
        &'a self,
        _bound: FeedBound,
        _on_part: Option<&'a (dyn Fn(()) + Sync)>,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<
                        Vec<PublishedRelease>,
                        FeedFailure<HostProblem, HostDifference>,
                    >,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(future::ready(Ok(vec![self.published.clone()])))
    }

    fn read_manifest<'a>(
        &'a self,
        _release: &'a PublishedRelease,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<String, FeedFailure<HostProblem, HostDifference>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(future::ready(Ok(self.manifest.clone())))
    }
}

fn build_stock_package_facts(
    modem: PartitionName,
    built_at: BuildTime,
    care_map: Option<Vec<u8>>,
) -> PackageFacts {
    PackageFacts {
        build: BuildFacts {
            device: "phone".parse().unwrap(),
            fingerprint: "brand/product/phone:17/build1/1:user/release-keys"
                .parse()
                .unwrap(),
            incremental: "1".parse().unwrap(),
            sdk_level: 37,
            security_patch_level: "2026-11-01".parse().unwrap(),
            timestamp: built_at,
        },
        partition_builds: BTreeMap::from([(
            modem,
            PartitionBuild {
                device: "phone".parse().unwrap(),
                fingerprint: "brand/modem".parse().unwrap(),
                timestamp: built_at,
            },
        )]),
        ota_certificate: "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n"
            .parse()
            .unwrap(),
        super_partition: None,
        apex_info: None,
        avb_public_key: None,
        postinstall: BTreeMap::new(),
        care_map: care_map.map(Base64Bytes::new),
    }
}

fn build_stock_release_feed(
    tag: ReleaseTag,
    modem_bytes: &[u8],
    care_map: Option<Vec<u8>>,
) -> SingleReleaseFeed {
    let modem: PartitionName = "modem".parse().unwrap();
    let modem_len = u64::try_from(modem_bytes.len()).unwrap();
    let modem_sha = Sha256Digest::of(modem_bytes);
    let signatures = vec![7; 16];
    let signatures_len = u64::try_from(signatures.len()).unwrap();
    let metadata_size = 32;
    let metadata_file_size = metadata_size + signatures_len;
    let payload_size = metadata_file_size + modem_len + signatures_len;
    let payload = UncompressedPayload {
        metadata_file: WrittenImage {
            sha256: Sha256Digest::of(b"metadata"),
            size: metadata_file_size,
        },
        metadata_size,
        signatures: Base64Bytes::new(signatures),
        sha256: Sha256Digest::of(b"payload"),
        size: payload_size,
    };
    let built_at = BuildTime::try_from(1_700_000_000).unwrap();
    let one_byte = || Signature::new(vec![1]).unwrap();
    let release = Release::new(ReleaseParts {
        format: FormatVersion::LATEST,
        device: "phone".parse().unwrap(),
        build: "build1".parse().unwrap(),
        requirements: Vec::new(),
        sources: vec![Source::ImageArchive {
            parts: vec![StockPackage {
                file_name: "firmware.7z".parse().unwrap(),
                address: "https://Firmware.Example/firmware.7z".parse().unwrap(),
                sha256: Sha256Digest::of(b"archive"),
                size: 7,
            }],
        }],
        images: BTreeMap::from([(
            modem.clone(),
            Image::Stock {
                source: SourceIndex(0),
                partition: modem.clone(),
                sha256: modem_sha,
                size: modem_len,
            },
        )]),
        install: Vec::new(),
        package: Package {
            size: 128,
            sha256: Sha256Digest::of(b"package"),
            payload_crc32: 0,
            facts: build_stock_package_facts(modem.clone(), built_at, care_map),
            partitions: BTreeMap::from([(
                modem,
                vec![ChunkOperation {
                    kind: ChunkOperationKind::Replace,
                    size: modem_len,
                    sha256: modem_sha,
                }],
            )]),
            signatures: PackageSignatures {
                metadata: one_byte(),
                payload: one_byte(),
                whole_file: one_byte(),
            },
            uncompressed_payload: Some(payload),
        },
    })
    .unwrap();
    let manifest = release.to_json().unwrap();
    SingleReleaseFeed {
        published: PublishedRelease {
            tag,
            device: "phone".parse().unwrap(),
            published_at: "2026-12-12T12:00:00Z".parse().unwrap(),
            notes: String::new(),
            manifest_sha256: Sha256Digest::of(manifest.as_bytes()),
        },
        manifest,
    }
}

async fn build_stock_offered_release(
    running: &RunningBuild,
    tag: ReleaseTag,
    modem_bytes: &[u8],
) -> OfferedRelease {
    let feed = build_stock_release_feed(tag, modem_bytes, None);
    read_offered_release(&feed, running, tag).await.unwrap()
}

fn build_published_releases(
    requests: Arc<AtomicUsize>,
    running_slot: Arc<dyn PartitionOpener>,
) -> PublishedReleases {
    let host: Arc<dyn Host> = Arc::new(CountingHost(requests));
    let feed =
        GithubReleases::new(Arc::clone(&host), &"org/releases".parse().unwrap(), None).unwrap();
    let running = RunningBuild {
        device: "phone".parse().unwrap(),
        built_at: BuildTime::try_from(1_699_999_999).unwrap(),
        security_patch: "2026-11-01".parse().unwrap(),
        partitions: Box::new(NoPartitionTimes),
        certificates: vec![CertificateDer(vec![1, 2, 3])],
    };
    PublishedReleases {
        host,
        feed,
        running,
        running_slot,
        indexed_slot: AsyncMutex::new(None),
        store_opening: Arc::default(),
    }
}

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

#[tokio::test]
async fn open_refuses_unconsented_stock_host_before_any_network_request() {
    let requests = Arc::new(AtomicUsize::new(0));
    let releases = build_published_releases(
        Arc::clone(&requests),
        Arc::new(FilePartitions(BTreeMap::new())),
    );
    let tag: ReleaseTag = "20261212.1200.1-tb".parse().unwrap();
    let offered = build_stock_offered_release(&releases.running, tag, b"modem image bytes").await;
    let pieces = TempDir::new().unwrap();
    let (reporter, _reports) = open_session_reports();

    let result = releases
        .open(tag, offered, BTreeSet::new(), pieces.path(), reporter)
        .await;

    assert!(matches!(
        result,
        Err(Problem::HostConsentRequired(ref host))
            if host == &StockHost::parse("firmware.example").unwrap()
    ));
    assert_eq!(requests.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn open_allows_consented_stock_host_case_insensitively() {
    let requests = Arc::new(AtomicUsize::new(0));
    let releases = build_published_releases(
        Arc::clone(&requests),
        Arc::new(FilePartitions(BTreeMap::new())),
    );
    let tag: ReleaseTag = "20261212.1200.1-tb".parse().unwrap();
    let offered = build_stock_offered_release(&releases.running, tag, b"modem image bytes").await;
    let pieces = TempDir::new().unwrap();
    let (reporter, _reports) = open_session_reports();

    let mut session = releases
        .open(
            tag,
            offered,
            StockHost::parse_set(["  FIRMWARE.EXAMPLE "]),
            pieces.path(),
            reporter,
        )
        .await
        .unwrap();
    session.end().await;
}

#[tokio::test]
async fn open_does_not_require_stock_host_consent_when_running_slot_holds_piece() {
    let modem_bytes = b"modem image bytes";
    let slot_dir = TempDir::new().unwrap();
    let modem_file = slot_dir.path().join("modem.img");
    std::fs::write(&modem_file, modem_bytes).unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let releases = build_published_releases(
        Arc::clone(&requests),
        Arc::new(FilePartitions(BTreeMap::from([(
            "modem".parse().unwrap(),
            modem_file,
        )]))),
    );
    let tag: ReleaseTag = "20261212.1200.1-tb".parse().unwrap();
    let offered = build_stock_offered_release(&releases.running, tag, modem_bytes).await;
    let pieces = TempDir::new().unwrap();
    let (reporter, _reports) = open_session_reports();

    let mut session = releases
        .open(tag, offered, BTreeSet::new(), pieces.path(), reporter)
        .await
        .unwrap();
    session.end().await;
}

#[tokio::test]
async fn open_does_not_require_stock_host_consent_when_piece_store_already_holds_piece() {
    let modem_bytes = b"modem image bytes";
    let requests = Arc::new(AtomicUsize::new(0));
    let releases = build_published_releases(
        Arc::clone(&requests),
        Arc::new(FilePartitions(BTreeMap::new())),
    );
    let tag: ReleaseTag = "20261212.1200.1-tb".parse().unwrap();
    let offered = build_stock_offered_release(&releases.running, tag, modem_bytes).await;
    let pieces = TempDir::new().unwrap();
    let payload_dir = pieces.path().join(offered.payload().sha256.to_string());
    std::fs::create_dir_all(&payload_dir).unwrap();
    std::fs::write(
        payload_dir.join(Sha256Digest::of(modem_bytes).to_string()),
        modem_bytes,
    )
    .unwrap();
    let (reporter, _reports) = open_session_reports();

    let mut session = releases
        .open(tag, offered, BTreeSet::new(), pieces.path(), reporter)
        .await
        .unwrap();
    session.end().await;
}

#[tokio::test]
async fn report_applied_writes_care_map_without_stock_host_consent_or_stored_pieces() {
    let requests = Arc::new(AtomicUsize::new(0));
    let releases = build_published_releases(
        Arc::clone(&requests),
        Arc::new(FilePartitions(BTreeMap::new())),
    );
    let tag: ReleaseTag = "20261212.1200.1-tb".parse().unwrap();
    let care_map_bytes = b"stock release care map".to_vec();
    let feed = build_stock_release_feed(tag, b"modem image bytes", Some(care_map_bytes.clone()));
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    let pieces = folder.path().join("pieces");
    std::fs::create_dir(&care_map_folder).unwrap();
    std::fs::create_dir(&pieces).unwrap();

    report_applied_from_feed(&feed, &releases.running, tag, &care_map_folder, &pieces)
        .await
        .unwrap();

    assert_eq!(read_care_map_in(&care_map_folder).unwrap(), care_map_bytes);
    assert!(!pieces.exists());
    assert_eq!(requests.load(Ordering::SeqCst), 0);
}
