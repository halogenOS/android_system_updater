// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Mutex;

use http::StatusCode;
use release::BuildTime;
use tempfile::TempDir;
use update_core::fake_build::DEVICE;

use super::*;
use crate::HostResponse;
use crate::testing::{HostedFile, MemoryHost, build_empty_response};

const MANIFEST: &[u8] = b"{}";

const MANIFEST_ADDRESS: &str =
    "https://github.com/maker/releases/releases/download/20270101.1200.1-rb/manifest.json";

fn from_the_start() -> FeedBound {
    FeedBound::PublishedAfter(BuildTime::try_from(1_u64).unwrap())
}

const PAGE_1: &str = "https://api.github.com/repos/maker/releases/releases?per_page=100&page=1";
const PAGE_2: &str = "https://api.github.com/repos/maker/releases/releases?per_page=100&page=2";

fn build_title(device: &str) -> String {
    format!("Build for {device}")
}

fn build_listed_release(day: u64, title: &str) -> GithubRelease {
    GithubRelease {
        tag_name: format!("202701{day:02}.1200.1-rb"),
        name: Some(title.to_owned()),
        published_at: Some(format!("2027-01-{day:02}T12:00:00Z")),
        body: Some("notes".to_owned()),
        assets: vec![GithubAsset {
            name: ReleaseFile::Manifest.name(),
            digest: Some(format!(
                "{SHA256_DIGEST_PREFIX}{}",
                Sha256Digest::of(MANIFEST)
            )),
        }],
    }
}

fn build_page(releases: &[GithubRelease]) -> HostedFile {
    HostedFile {
        entity_tag: Some("\"page\""),
        ..HostedFile::of(serde_json::to_string(releases).unwrap().as_bytes())
    }
}

fn build_feed(host: Arc<dyn Host>, pages: &TempDir) -> GithubReleases {
    GithubReleases::new(
        host,
        &"maker/releases".parse().unwrap(),
        Some(PageCache::new(pages.path().to_owned())),
    )
    .unwrap()
}

#[tokio::test]
async fn releases_are_read_from_every_page() {
    let first: Vec<_> = (0..100)
        .map(|_| build_listed_release(1, &build_title(DEVICE)))
        .collect();
    let second = [
        build_listed_release(2, &build_title("otherdevice")),
        build_listed_release(3, "A release without a device"),
        GithubRelease {
            tag_name: "nightly".to_owned(),
            ..build_listed_release(4, &build_title(DEVICE))
        },
    ];
    let host = MemoryHost::with([(PAGE_1, build_page(&first)), (PAGE_2, build_page(&second))]);
    let pages = TempDir::new().unwrap();
    let published = build_feed(host, &pages)
        .read_published_since(from_the_start(), None)
        .await
        .unwrap();
    assert_eq!(published.len(), 101);
    assert_eq!(published[100].device.as_str(), "otherdevice");
    assert_eq!(published[100].tag.to_string(), "20270102.1200.1-rb");
}

#[tokio::test]
async fn the_walk_reports_each_page_with_the_host_before_it_reads_it() {
    let first: Vec<_> = (0..100)
        .map(|_| build_listed_release(1, &build_title(DEVICE)))
        .collect();
    let host = MemoryHost::with([(PAGE_1, build_page(&first)), (PAGE_2, build_page(&[]))]);
    let pages = TempDir::new().unwrap();
    let reported = Mutex::new(Vec::new());
    let on_listing = |page| {
        reported.lock().unwrap().push((page, host.requests().len()));
    };
    let published = build_feed(host.clone(), &pages)
        .read_published_since(from_the_start(), Some(&on_listing))
        .await
        .unwrap();
    assert_eq!(published.len(), 100);
    let reported_after_requests = |number, requests| {
        let page = ListedPage {
            host: "api.github.com".to_owned(),
            number: NonZeroUsize::new(number).unwrap(),
        };
        (page, requests)
    };
    assert_eq!(
        reported.into_inner().unwrap(),
        [reported_after_requests(1, 0), reported_after_requests(2, 1)]
    );
    assert_eq!(host.requests(), [PAGE_1, PAGE_2]);
}

#[tokio::test]
async fn the_walk_stops_after_the_page_that_reaches_its_bound() {
    let first: Vec<_> = (0..100)
        .map(|_| build_listed_release(1, &build_title(DEVICE)))
        .collect();
    let host = MemoryHost::with([(PAGE_1, build_page(&first)), (PAGE_2, build_page(&[]))]);
    let pages = TempDir::new().unwrap();
    let after_the_first_day =
        FeedBound::PublishedAfter(BuildTime::try_from(1_798_804_800_u64).unwrap());
    let published = build_feed(host.clone(), &pages)
        .read_published_since(after_the_first_day, None)
        .await
        .unwrap();
    assert_eq!(published.len(), 100);
    assert_eq!(host.requests(), [PAGE_1]);
}

#[tokio::test]
async fn a_walk_to_a_tag_passes_releases_built_earlier_and_published_later() {
    let published_later = GithubRelease {
        published_at: Some("2027-01-10T12:00:00Z".to_owned()),
        ..build_listed_release(1, &build_title("otherdevice"))
    };
    let first: Vec<_> = (0..100).map(|_| published_later.clone()).collect();
    let asked = build_listed_release(5, &build_title(DEVICE));
    let tag: ReleaseTag = asked.tag_name.parse().unwrap();
    let host = MemoryHost::with([(PAGE_1, build_page(&first)), (PAGE_2, build_page(&[asked]))]);
    let pages = TempDir::new().unwrap();
    let published = build_feed(host.clone(), &pages)
        .read_published_since(FeedBound::TagFrom(tag), None)
        .await
        .unwrap();
    assert!(published.iter().any(|release| release.tag == tag));
    assert_eq!(host.requests(), [PAGE_1, PAGE_2]);
}

#[tokio::test]
async fn a_release_without_the_digest_of_its_manifest_is_not_listed() {
    let release = GithubRelease {
        assets: Vec::new(),
        ..build_listed_release(1, &build_title(DEVICE))
    };
    assert!(parse_published_release(release).is_none());
}

#[tokio::test]
async fn a_page_reported_unchanged_is_read_from_its_stored_copy() {
    let title = build_title(DEVICE);
    let pages = TempDir::new().unwrap();
    let first_day = MemoryHost::with([(PAGE_1, build_page(&[build_listed_release(1, &title)]))]);
    let first = build_feed(first_day, &pages)
        .read_published_since(from_the_start(), None)
        .await
        .unwrap();

    let second_day = MemoryHost::with([(PAGE_1, build_page(&[build_listed_release(2, &title)]))]);
    let again = build_feed(second_day, &pages)
        .read_published_since(from_the_start(), None)
        .await
        .unwrap();

    assert_eq!(again, first);
}

struct NotModifiedHost;

impl Host for NotModifiedHost {
    fn get<'a>(
        &'a self,
        _request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        async { Ok(build_empty_response(StatusCode::NOT_MODIFIED)) }.boxed()
    }
}

#[tokio::test]
async fn a_page_reported_unchanged_without_a_stored_copy_differs() {
    let pages = TempDir::new().unwrap();

    let walked = build_feed(Arc::new(NotModifiedHost), &pages)
        .read_published_since(from_the_start(), None)
        .await;

    assert!(matches!(
        walked,
        Err(FeedFailure::Differs(HostDifference {
            kind: HostDifferenceKind::OtherBytes,
            ..
        }))
    ));
}

#[tokio::test]
async fn a_page_that_cannot_be_read_is_not_stored() {
    let unreadable = HostedFile {
        entity_tag: Some("\"page\""),
        ..HostedFile::of(b"not a list")
    };
    let host = MemoryHost::with([(PAGE_1, unreadable)]);
    let pages = TempDir::new().unwrap();

    let walked = build_feed(host, &pages)
        .read_published_since(from_the_start(), None)
        .await;

    assert!(matches!(
        walked,
        Err(FeedFailure::Differs(HostDifference {
            kind: HostDifferenceKind::UnreadableDocument,
            ..
        }))
    ));
    assert!(
        PageCache::new(pages.path().to_owned())
            .read_stored_page(NonZeroUsize::MIN)
            .is_none()
    );
}

#[tokio::test]
async fn a_stored_page_whose_releases_cannot_be_read_is_fetched_again_whole() {
    let host = MemoryHost::with([(
        PAGE_1,
        build_page(&[build_listed_release(1, &build_title(DEVICE))]),
    )]);
    let pages = TempDir::new().unwrap();
    let cache = PageCache::new(pages.path().to_owned());
    let stored = StoredPage {
        entity_tag: "\"page\"".to_owned(),
        body: "not a list".to_owned(),
    };
    cache.store_page(NonZeroUsize::MIN, &stored).unwrap();

    let published = build_feed(host, &pages)
        .read_published_since(from_the_start(), None)
        .await
        .unwrap();

    assert_eq!(published.len(), 1);
}

#[tokio::test]
async fn a_page_longer_than_its_limit_is_too_large() {
    let long = build_listed_release(1, &"x".repeat(5 * 1024 * 1024));
    let host = MemoryHost::with([(PAGE_1, build_page(&[long]))]);
    let pages = TempDir::new().unwrap();
    assert!(matches!(
        build_feed(host, &pages)
            .read_published_since(from_the_start(), None)
            .await,
        Err(FeedFailure::TooLarge {
            limit: PAGE_LIMIT,
            ..
        })
    ));
}

#[tokio::test]
async fn an_unavailable_feed_is_temporary_and_a_missing_one_refused() {
    let unavailable = HostedFile {
        unavailable: 1,
        ..build_page(&[])
    };
    let pages = TempDir::new().unwrap();
    let host = MemoryHost::with([(PAGE_1, unavailable)]);
    assert!(matches!(
        build_feed(host, &pages)
            .read_published_since(from_the_start(), None)
            .await,
        Err(FeedFailure::Temporary(_))
    ));
    assert!(matches!(
        build_feed(MemoryHost::with::<&str>([]), &pages)
            .read_published_since(from_the_start(), None)
            .await,
        Err(FeedFailure::Refused(_))
    ));
}

#[tokio::test]
async fn the_manifest_is_read_from_the_files_of_its_release() {
    let host = MemoryHost::with([(MANIFEST_ADDRESS, HostedFile::of(MANIFEST))]);
    let pages = TempDir::new().unwrap();
    let release = parse_published_release(build_listed_release(1, &build_title(DEVICE))).unwrap();
    assert_eq!(
        build_feed(host, &pages)
            .read_manifest(&release)
            .await
            .unwrap(),
        "{}"
    );
}

#[tokio::test]
async fn a_stored_manifest_is_reused_without_contacting_the_host() {
    let host = MemoryHost::with([(MANIFEST_ADDRESS, HostedFile::of(MANIFEST))]);
    let pages = TempDir::new().unwrap();
    let release = parse_published_release(build_listed_release(1, &build_title(DEVICE))).unwrap();
    assert_eq!(
        build_feed(host.clone(), &pages)
            .read_manifest(&release)
            .await
            .unwrap(),
        "{}"
    );
    assert_eq!(host.requests(), [MANIFEST_ADDRESS]);

    let offline = MemoryHost::with::<&str>([]);
    assert_eq!(
        build_feed(offline.clone(), &pages)
            .read_manifest(&release)
            .await
            .unwrap(),
        "{}"
    );
    assert_eq!(offline.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn a_corrupted_stored_manifest_is_fetched_again() {
    let host = MemoryHost::with([(MANIFEST_ADDRESS, HostedFile::of(MANIFEST))]);
    let pages = TempDir::new().unwrap();
    let release = parse_published_release(build_listed_release(1, &build_title(DEVICE))).unwrap();
    PageCache::new(pages.path().to_owned())
        .store_manifest(release.manifest_sha256, b"corrupt")
        .unwrap();

    assert_eq!(
        build_feed(host.clone(), &pages)
            .read_manifest(&release)
            .await
            .unwrap(),
        "{}"
    );
    assert_eq!(host.requests(), [MANIFEST_ADDRESS]);
}

#[tokio::test]
async fn a_manifest_of_another_digest_than_listed_differs() {
    let host = MemoryHost::with([(MANIFEST_ADDRESS, HostedFile::of(b"[]"))]);
    let pages = TempDir::new().unwrap();
    let release = parse_published_release(build_listed_release(1, &build_title(DEVICE))).unwrap();
    assert!(matches!(
        build_feed(host, &pages).read_manifest(&release).await,
        Err(FeedFailure::Differs(HostDifference {
            kind: HostDifferenceKind::OtherBytes,
            ..
        }))
    ));
}

#[tokio::test]
async fn a_manifest_longer_than_its_limit_is_too_large() {
    let long = vec![b' '; 9 * 1024 * 1024];
    let host = MemoryHost::with([(MANIFEST_ADDRESS, HostedFile::of(&long))]);
    let pages = TempDir::new().unwrap();
    let release = parse_published_release(build_listed_release(1, &build_title(DEVICE))).unwrap();
    assert!(matches!(
        build_feed(host, &pages).read_manifest(&release).await,
        Err(FeedFailure::TooLarge {
            limit: MANIFEST_LIMIT,
            ..
        })
    ));
}
