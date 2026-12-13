// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::num::NonZeroUsize;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use futures::FutureExt;
use futures::future::BoxFuture;
use http::header::ACCEPT;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use release::{Release, ReleaseFile, ReleaseTag, RepositoryName, title_device};
use serde::Deserialize;
use sha256::Sha256Digest;
use transfer_retry::TransferFailure;
use update_core::{FeedBound, FeedFailure, PublishedRelease, ReleaseFeed, run_blocking};
use url::Url;

use crate::address::{AddressError, FolderAddress};
use crate::transfer::{Document, read_body, read_document};
use crate::{
    Host, HostDifference, HostDifferenceKind, HostProblem, HostRequest, ReleaseAssets,
    RequestFailure,
};

#[path = "github/page_cache.rs"]
mod page_cache;

pub use page_cache::PageCache;
use page_cache::StoredPage;

/// The most releases listed by GitHub on one page
/// (<https://docs.github.com/en/rest/releases/releases#list-releases>, checked 2026-11-29).
const RELEASES_PER_PAGE: usize = 100;

/// The repositories of the REST API of GitHub, under which it lists the releases of each
/// (<https://docs.github.com/en/rest/releases/releases#list-releases>, checked 2026-11-29).
const GITHUB_API_REPOSITORIES: &str = "https://api.github.com/repos";

const GITHUB: &str = "https://github.com";

/// The media type of the documents of the REST API of GitHub
/// (<https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api#accept>,
/// checked 2026-11-29).
const GITHUB_MEDIA_TYPE: HeaderValue = HeaderValue::from_static("application/vnd.github+json");

/// The header field that sets the version of the REST API of GitHub.
const GITHUB_API_VERSION_FIELD: HeaderName = HeaderName::from_static("x-github-api-version");

/// The version of the REST API read by the feed. GitHub supports it until 2028-03-10
/// (<https://docs.github.com/en/rest/about-the-rest-api/api-versions#supported-api-versions>,
/// checked 2026-11-29).
const GITHUB_API_VERSION: HeaderValue = HeaderValue::from_static("2022-11-28");

/// The start of the `digest` of a release asset computed by GitHub with SHA-256
/// (<https://docs.github.com/en/rest/releases/assets#get-a-release-asset>, checked 2026-11-29).
const SHA256_DIGEST_PREFIX: &str = "sha256:";

/// The longest page of releases read by the feed, longer than a page of 100 releases with
/// their notes.
const PAGE_LIMIT: u64 = 4 * 1024 * 1024;

/// The longest manifest read by the feed, longer than the manifest of a release with every
/// file of its images listed.
const MANIFEST_LIMIT: u64 = 8 * 1024 * 1024;

/// The releases of a GitHub repository.
pub struct GithubReleases {
    host: Arc<dyn Host>,
    releases: Url,
    downloads: FolderAddress,
    pages: Option<Arc<PageCache>>,
    walking: tokio::sync::Mutex<BTreeMap<NonZeroUsize, ParsedPage>>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Clone))]
#[cfg_attr(test, derive(serde::Serialize))]
struct GithubRelease {
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Clone))]
#[cfg_attr(test, derive(serde::Serialize))]
struct GithubAsset {
    name: String,
    digest: Option<String>,
}

impl GithubReleases {
    /// The releases of `repository`. The walk stores each page of the list in `pages` when it is
    /// given.
    ///
    /// # Errors
    ///
    /// Fails when the name of the repository does not make an address.
    pub fn new(
        host: Arc<dyn Host>,
        repository: &RepositoryName,
        pages: Option<PageCache>,
    ) -> Result<Self, AddressError> {
        let repository = repository.as_str().split('/');
        Ok(Self {
            host,
            releases: FolderAddress::parse(GITHUB_API_REPOSITORIES)?
                .build_address_under(repository.clone().chain(["releases"])),
            downloads: FolderAddress::parse(GITHUB)?
                .build_folder_address(repository.chain(["releases", "download"])),
            pages: pages.map(Arc::new),
            walking: tokio::sync::Mutex::new(BTreeMap::new()),
        })
    }

    /// The files published by the release `tag` beside `release`, its manifest.
    #[must_use]
    pub fn build_assets(&self, tag: &ReleaseTag, release: &Release) -> ReleaseAssets {
        ReleaseAssets::new(Arc::clone(&self.host), release, |name| {
            self.build_asset_address(tag, name)
        })
    }

    fn build_asset_address(&self, tag: &ReleaseTag, name: &str) -> Url {
        self.downloads
            .build_address_under([tag.to_string().as_str(), name])
    }

    async fn read_page(
        &self,
        cached_pages: &mut BTreeMap<NonZeroUsize, ParsedPage>,
        number: NonZeroUsize,
        on_listing: Option<&(dyn Fn(ListedPage) + Sync)>,
    ) -> Result<ParsedPage, FeedFailure<HostProblem, HostDifference>> {
        if let (Some(on_listing), Some(host)) = (on_listing, self.releases.host_str()) {
            on_listing(ListedPage {
                host: host.to_owned(),
                number,
            });
        }
        let mut address = self.releases.clone();
        {
            let mut query = address.query_pairs_mut();
            let _serializer_returned_for_chaining = query
                .append_pair("per_page", &RELEASES_PER_PAGE.to_string())
                .append_pair("page", &number.to_string());
        }
        let (stored, from_memory) = match cached_pages.get(&number) {
            Some(cached) => (Some(cached.clone()), true),
            None => (self.read_stored_releases(number).await, false),
        };
        let request = HostRequest {
            fields: build_api_fields(),
            entity_tag: stored
                .as_ref()
                .and_then(|stored| stored.entity_tag.as_deref()),
            ..HostRequest::file(&address)
        };
        let read = read_changed_page(&*self.host, request).await;
        let Some(read) = read.transpose() else {
            let stored = stored.ok_or_else(|| build_other_bytes_failure(&address))?;
            if !from_memory {
                drop(cached_pages.insert(number, stored.clone()));
            }
            return Ok(stored);
        };
        let page = read_text(&address, read, PAGE_LIMIT)?;
        let releases: Vec<GithubRelease> = serde_json::from_str(&page.text).map_err(|error| {
            let difference = HostDifference::new(&address, HostDifferenceKind::UnreadableDocument);
            log::warn!("{difference}: {error}");
            FeedFailure::Differs(difference)
        })?;
        let parsed = ParsedPage::from_releases(releases, page.entity_tag.clone());
        if let (Some(pages), Some(entity_tag)) = (&self.pages, page.entity_tag) {
            let pages = Arc::clone(pages);
            let body = page.text;
            run_blocking(move || pages.store_page(number, &StoredPage { entity_tag, body }))
                .await
                .map_err(FeedFailure::Store)?;
            drop(cached_pages.insert(number, parsed.clone()));
        } else {
            drop(cached_pages.remove(&number));
        }
        Ok(parsed)
    }

    async fn read_stored_releases(&self, number: NonZeroUsize) -> Option<ParsedPage> {
        let pages = Arc::clone(self.pages.as_ref()?);
        let page = run_blocking(move || pages.read_stored_page(number)).await?;
        let releases: Vec<GithubRelease> = serde_json::from_str(&page.body).ok()?;
        Some(ParsedPage::from_releases(releases, Some(page.entity_tag)))
    }
}

/// A page of the list of releases that the feed reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedPage {
    /// The host that lists the releases.
    pub host: String,
    /// The number of the page, from 1.
    pub number: NonZeroUsize,
}

#[derive(Clone)]
struct ParsedPage {
    entity_tag: Option<String>,
    raw_count: usize,
    published: Arc<[PublishedRelease]>,
}

impl ParsedPage {
    fn from_releases(releases: Vec<GithubRelease>, entity_tag: Option<String>) -> Self {
        let raw_count = releases.len();
        let published: Arc<[PublishedRelease]> = releases
            .into_iter()
            .filter_map(parse_published_release)
            .collect();
        Self {
            entity_tag,
            raw_count,
            published,
        }
    }
}

fn build_api_fields() -> HeaderMap {
    HeaderMap::from_iter([
        (ACCEPT, GITHUB_MEDIA_TYPE),
        (GITHUB_API_VERSION_FIELD, GITHUB_API_VERSION),
    ])
}

async fn read_changed_page(
    host: &dyn Host,
    request: HostRequest<'_>,
) -> Result<Option<Document>, RequestFailure> {
    let response = host.get(request).await?;
    if response.status == StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    read_body(
        response,
        PAGE_LIMIT,
        TransferFailure::of_github_api_response,
    )
    .await
    .map(Some)
    .map_err(RequestFailure::Transfer)
}

fn convert_to_feed_failure(
    address: &Url,
    failure: RequestFailure,
) -> FeedFailure<HostProblem, HostDifference> {
    let transfer = match failure {
        RequestFailure::Transfer(transfer) => transfer,
        RequestFailure::HostNotAllowed(_) => TransferFailure::ClientRefused,
    };
    let temporary = transfer.is_temporary();
    let problem = HostProblem::new(address, transfer);
    if temporary {
        FeedFailure::Temporary(problem)
    } else {
        FeedFailure::Refused(problem)
    }
}

struct TextDocument {
    text: String,
    entity_tag: Option<String>,
}

fn read_text(
    address: &Url,
    read: Result<Document, RequestFailure>,
    limit: u64,
) -> Result<TextDocument, FeedFailure<HostProblem, HostDifference>> {
    match read.map_err(|failure| convert_to_feed_failure(address, failure))? {
        Document::Longer { received } => Err(FeedFailure::TooLarge {
            size: received,
            limit,
        }),
        Document::Received { bytes, entity_tag } => {
            let text =
                String::from_utf8(bytes).map_err(|_not_text| build_other_bytes_failure(address))?;
            Ok(TextDocument { text, entity_tag })
        }
    }
}

fn build_other_bytes_failure(address: &Url) -> FeedFailure<HostProblem, HostDifference> {
    FeedFailure::Differs(HostDifference::new(address, HostDifferenceKind::OtherBytes))
}

/// The release published by `listed`, none when its tag, the device in its title, its time of
/// publication or the SHA-256 of its manifest cannot be read, as for releases of other kinds.
fn parse_published_release(listed: GithubRelease) -> Option<PublishedRelease> {
    let manifest_name = ReleaseFile::Manifest.name();
    let manifest_sha256 = listed
        .assets
        .iter()
        .find(|asset| asset.name == manifest_name)?
        .digest
        .as_deref()?
        .strip_prefix(SHA256_DIGEST_PREFIX)?
        .parse()
        .ok()?;
    Some(PublishedRelease {
        tag: listed.tag_name.parse().ok()?,
        device: title_device(listed.name.as_deref()?)?,
        published_at: DateTime::parse_from_rfc3339(listed.published_at.as_deref()?)
            .ok()?
            .with_timezone(&Utc),
        notes: listed.body.unwrap_or_default(),
        manifest_sha256,
    })
}

impl ReleaseFeed<HostProblem, HostDifference, ListedPage> for GithubReleases {
    fn read_published_since<'a>(
        &'a self,
        bound: FeedBound,
        on_listing: Option<&'a (dyn Fn(ListedPage) + Sync)>,
    ) -> BoxFuture<'a, Result<Vec<PublishedRelease>, FeedFailure<HostProblem, HostDifference>>>
    {
        async move {
            let mut cached_pages = self.walking.lock().await;
            let mut releases = Vec::new();
            for number in iter::successors(Some(NonZeroUsize::MIN), |page| page.checked_add(1)) {
                let page = self
                    .read_page(&mut cached_pages, number, on_listing)
                    .await?;
                let last = page.raw_count < RELEASES_PER_PAGE;
                let reaches_bound = page
                    .published
                    .iter()
                    .any(|release| bound.is_passed_by(release));
                releases.extend(page.published.iter().cloned());
                if last || reaches_bound {
                    break;
                }
            }
            if matches!(bound, FeedBound::PublishedAfter(_))
                && let Some(pages) = &self.pages
            {
                let keep: BTreeSet<Sha256Digest> = releases
                    .iter()
                    .map(|release| release.manifest_sha256)
                    .collect();
                let pages = Arc::clone(pages);
                run_blocking(move || pages.prune_manifests(&keep)).await;
            }
            Ok(releases)
        }
        .boxed()
    }

    fn read_manifest<'a>(
        &'a self,
        release: &'a PublishedRelease,
    ) -> BoxFuture<'a, Result<String, FeedFailure<HostProblem, HostDifference>>> {
        async move {
            if let Some(pages) = &self.pages {
                let pages = Arc::clone(pages);
                let digest = release.manifest_sha256;
                if let Some(text) =
                    run_blocking(move || pages.read_stored_manifest(digest, MANIFEST_LIMIT)).await
                {
                    return Ok(text);
                }
            }
            let address = self.build_asset_address(&release.tag, &ReleaseFile::Manifest.name());
            let request = HostRequest::file(&address);
            let read = read_document(&*self.host, request, MANIFEST_LIMIT).await;
            let text = read_text(&address, read, MANIFEST_LIMIT)?.text;
            if Sha256Digest::of(text.as_bytes()) != release.manifest_sha256 {
                return Err(build_other_bytes_failure(&address));
            }
            if let Some(pages) = &self.pages {
                let pages = Arc::clone(pages);
                let digest = release.manifest_sha256;
                let bytes = text.as_bytes().to_vec();
                if let Err(error) = run_blocking(move || pages.store_manifest(digest, &bytes)).await
                {
                    log::warn!("manifest {digest} could not be cached on disk: {error}");
                }
            }
            Ok(text)
        }
        .boxed()
    }
}

#[cfg(test)]
#[path = "github/tests.rs"]
mod tests;
