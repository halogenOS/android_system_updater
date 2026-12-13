// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Mutex;

use chrono::{DateTime, Datelike};
use futures::executor::block_on;
use futures::future::BoxFuture;
use release::{BuildKind, ReleaseTag};
use sha256::Sha256Digest;

use super::*;
use crate::fake_build::DEVICE;
use crate::testing::{BUILT_AT, build_running_build, build_test_release};
use crate::{StockHost, Verdict};

const OTHER_KEY: &str = "-----BEGIN CERTIFICATE-----\nCQkJ\n-----END CERTIFICATE-----\n";

enum Manifest {
    Text(String),
    TooLarge,
}

/// What the test feed and a check that it watches did, in order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    /// The check reported the page of the list.
    ReportedListing(u32),
    /// The feed read its list, in one page.
    Listed,
    /// The check reported the manifest of the release.
    ReportedReading(ReleaseTag),
    /// The feed read the manifest of the release.
    ReadManifest(ReleaseTag),
}

/// A feed that lists its releases in one page, numbered 1, and logs what it reads and what the
/// check that it watches reports.
struct TestFeed {
    releases: Vec<(PublishedRelease, Manifest)>,
    events: Mutex<Vec<Event>>,
}

impl TestFeed {
    fn log(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }

    fn read_events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
}

impl ReleaseFeed<(), (), u32> for TestFeed {
    fn read_published_since<'a>(
        &'a self,
        bound: FeedBound,
        on_listing: Option<&'a (dyn Fn(u32) + Sync)>,
    ) -> BoxFuture<'a, Result<Vec<PublishedRelease>, FeedFailure<(), ()>>> {
        Box::pin(async move {
            if let Some(on_listing) = on_listing {
                on_listing(1);
            }
            self.log(Event::Listed);
            Ok(self
                .releases
                .iter()
                .rev()
                .map(|(published, _)| published.clone())
                .filter(|published| !bound.is_passed_by(published))
                .collect())
        })
    }

    fn read_manifest<'a>(
        &'a self,
        release: &'a PublishedRelease,
    ) -> BoxFuture<'a, Result<String, FeedFailure<(), ()>>> {
        Box::pin(async move {
            self.log(Event::ReadManifest(release.tag));
            let (_, manifest) = self
                .releases
                .iter()
                .find(|(published, _)| published.tag == release.tag)
                .unwrap();
            match manifest {
                Manifest::Text(text) => Ok(text.clone()),
                Manifest::TooLarge => Err(FeedFailure::TooLarge { size: 9, limit: 8 }),
            }
        })
    }
}

fn build_published_release(day: u32, kind: BuildKind, device: &str) -> PublishedRelease {
    PublishedRelease {
        tag: format!("202701{day:02}.1200.1-{kind}").parse().unwrap(),
        device: device.parse().unwrap(),
        published_at: DateTime::from_timestamp(
            i64::try_from(BUILT_AT).unwrap() + i64::from(day) * 3600,
            0,
        )
        .unwrap(),
        notes: String::new(),
        manifest_sha256: Sha256Digest::of(b"the manifest"),
    }
}

impl CheckProgress<u32> for TestFeed {
    fn listing(&self, page: u32) {
        self.log(Event::ReportedListing(page));
    }

    fn reading(&self, tag: ReleaseTag) {
        self.log(Event::ReportedReading(tag));
    }
}

fn build_feed(releases: Vec<(PublishedRelease, Manifest)>) -> TestFeed {
    TestFeed {
        releases,
        events: Mutex::new(Vec::new()),
    }
}

struct Manifests {
    offered: String,
    other_key: String,
    not_newer: String,
}

fn build_manifests() -> Manifests {
    let test = build_test_release();
    Manifests {
        offered: test.build_json(),
        other_key: test
            .build_changed_release(|parts| {
                parts.package.facts.ota_certificate = OTHER_KEY.parse().unwrap();
            })
            .to_json()
            .unwrap(),
        not_newer: test
            .build_changed_release(|parts| {
                parts.package.facts.build.timestamp = (BUILT_AT - 1).try_into().unwrap();
            })
            .to_json()
            .unwrap(),
    }
}

fn read_days(outcome: &CheckOutcome) -> Vec<u32> {
    outcome
        .judged
        .iter()
        .map(|judged| judged.published.tag.built_at.day())
        .collect()
}

fn read_day(judged: Option<&JudgedRelease>) -> u32 {
    judged.unwrap().published.tag.built_at.day()
}

#[test]
fn the_walk_passes_a_newest_release_that_is_not_offered_and_offers_the_next() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.other_key),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(read_days(&outcome), [12, 10]);
    assert_eq!(read_day(outcome.newest()), 12);
    assert_eq!(read_day(outcome.offered()), 10);
}

#[test]
fn the_walk_ends_at_a_release_that_is_not_newer_than_the_running_build() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(8, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.not_newer),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.other_key),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(read_days(&outcome), [12, 10]);
    assert!(outcome.offered().is_none());
    assert_eq!(read_tags_read(&feed), [12, 10]);
}

#[test]
fn releases_of_other_channels_and_other_devices_are_not_read() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Release, DEVICE),
            Manifest::Text(manifests.offered.clone()),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered.clone()),
        ),
        (
            build_published_release(14, BuildKind::Release, "otherdevice"),
            Manifest::Text(manifests.offered),
        ),
    ]);
    let outcome = block_on(check(
        &feed,
        Channel::Release,
        &build_running_build(),
        &feed,
    ))
    .unwrap();
    assert_eq!(read_days(&outcome), [10]);
    assert_eq!(read_day(outcome.offered()), 10);
}

#[test]
fn a_manifest_too_large_to_read_makes_its_release_invalid_and_the_walk_goes_on() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::TooLarge,
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert!(matches!(
        outcome.newest().unwrap().reading,
        Reading::NotOffered(NotOffered::Invalid(InvalidRelease::TooLarge {
            size: 9,
            limit: 8
        }))
    ));
    assert_eq!(read_day(outcome.offered()), 10);
}

#[test]
fn a_channel_without_releases_for_the_device_has_no_newest_release() {
    let feed = build_feed(Vec::new());
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert!(outcome.newest().is_none());
}

#[test]
fn the_payload_of_an_offered_release_opens_and_of_another_is_refused() {
    let manifests = build_manifests();
    let offered = build_published_release(10, BuildKind::Test, DEVICE);
    let other_key = build_published_release(12, BuildKind::Test, DEVICE);
    let feed = build_feed(vec![
        (offered.clone(), Manifest::Text(manifests.offered)),
        (other_key.clone(), Manifest::Text(manifests.other_key)),
    ]);
    let running = build_running_build();
    assert!(block_on(read_offered_release(&feed, &running, offered.tag)).is_ok());
    assert!(matches!(
        block_on(read_offered_release(&feed, &running, other_key.tag)),
        Err(OpenRefusal::NotOffered(NotOffered::Read {
            verdict: Verdict::OtherKey,
            ..
        }))
    ));
    let unknown = build_published_release(20, BuildKind::Test, DEVICE).tag;
    assert!(matches!(
        block_on(read_offered_release(&feed, &running, unknown)),
        Err(OpenRefusal::NotPublished)
    ));
}

fn build_older_manifest() -> String {
    build_test_release()
        .build_changed_release(|parts| {
            parts.package.facts.build.timestamp = (BUILT_AT - 2).try_into().unwrap();
        })
        .to_json()
        .unwrap()
}

fn read_tags_read(feed: &TestFeed) -> Vec<u32> {
    feed.read_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::ReadManifest(tag) => Some(tag.built_at.day()),
            Event::ReportedListing(_) | Event::Listed | Event::ReportedReading(_) => None,
        })
        .collect()
}

#[test]
fn the_release_of_the_running_build_read_by_the_walk_is_the_running_release() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.not_newer),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.other_key),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(outcome.running.map(|tag| tag.built_at.day()), Some(10));
    assert_eq!(read_tags_read(&feed), [12, 10]);
}

#[test]
fn the_release_of_the_running_build_behind_the_offered_release_is_read_once_more() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.not_newer),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(read_day(outcome.offered()), 12);
    assert_eq!(outcome.running.map(|tag| tag.built_at.day()), Some(10));
    assert_eq!(read_tags_read(&feed), [12, 10]);
}

#[test]
fn the_release_of_the_running_build_is_found_in_another_channel() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Release, DEVICE),
            Manifest::Text(manifests.not_newer),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(outcome.running.map(|tag| tag.built_at.day()), Some(10));
}

#[test]
fn the_search_for_the_running_release_binary_searches_within_judged_bounds() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(9, BuildKind::Test, DEVICE),
            Manifest::Text(build_older_manifest()),
        ),
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.other_key),
        ),
        (
            build_published_release(11, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered.clone()),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(outcome.running, None);
    assert_eq!(read_tags_read(&feed), [12, 10, 9]);
}

#[test]
fn a_running_build_newer_than_every_published_release_reads_only_the_newest_manifest() {
    let older = build_older_manifest();
    let feed = build_feed(vec![
        (
            build_published_release(8, BuildKind::Release, DEVICE),
            Manifest::Text(older.clone()),
        ),
        (
            build_published_release(9, BuildKind::Test, DEVICE),
            Manifest::Text(older.clone()),
        ),
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(older),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(outcome.running, None);
    assert_eq!(read_tags_read(&feed), [10]);
}

#[test]
fn counting_held_pieces_changes_only_the_download_size_of_the_offered_release() {
    let manifests = build_manifests();
    let feed = build_feed(vec![
        (
            build_published_release(10, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.offered),
        ),
        (
            build_published_release(12, BuildKind::Test, DEVICE),
            Manifest::Text(manifests.other_key),
        ),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    let summary_of = |judged: &JudgedRelease| match &judged.reading {
        Reading::Offered { summary, .. }
        | Reading::NotOffered(NotOffered::Read { summary, .. }) => summary.clone(),
        Reading::NotOffered(_) => panic!("the manifest of the release was not read"),
    };
    let newest_before = summary_of(outcome.newest().unwrap());
    let offered_before = summary_of(outcome.offered().unwrap());
    let counted = outcome.with_offered_pieces_held(&|_| true);
    let offered_after = summary_of(counted.offered().unwrap());
    assert_eq!(summary_of(counted.newest().unwrap()), newest_before);
    assert_eq!(offered_after.full_size, offered_before.full_size);
    assert_eq!(offered_before.download_size, offered_before.full_size);
    assert_eq!(offered_after.download_size, 0);
    assert_eq!(
        offered_before.stock_firmware_hosts,
        vec![StockHost::parse("example.com").unwrap()]
    );
    assert_eq!(offered_after.stock_firmware_hosts, Vec::<StockHost>::new());
}

#[test]
fn the_check_reports_the_list_and_each_manifest_before_the_feed_reads_it() {
    let manifests = build_manifests();
    let older = build_published_release(10, BuildKind::Test, DEVICE);
    let newer = build_published_release(12, BuildKind::Test, DEVICE);
    let feed = build_feed(vec![
        (older.clone(), Manifest::Text(manifests.not_newer)),
        (newer.clone(), Manifest::Text(manifests.offered)),
    ]);
    let outcome = block_on(check(&feed, Channel::Test, &build_running_build(), &feed)).unwrap();
    assert_eq!(read_day(outcome.offered()), 12);
    assert_eq!(
        feed.read_events(),
        [
            Event::ReportedListing(1),
            Event::Listed,
            Event::ReportedReading(newer.tag),
            Event::ReadManifest(newer.tag),
            Event::ReportedReading(older.tag),
            Event::ReadManifest(older.tag),
        ]
    );
}
