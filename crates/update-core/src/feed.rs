// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use release::{BuildTime, ReleaseName, ReleaseTag};
use sha256::Sha256Digest;

/// A release as the feed publishes it, before the manifest is read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedRelease {
    /// The tag under which the release is published.
    pub tag: ReleaseTag,
    /// The device for which the feed publishes the release.
    pub device: ReleaseName,
    /// The time of publication.
    pub published_at: DateTime<Utc>,
    /// The release notes, as the feed publishes them.
    pub notes: String,
    /// The SHA-256 of the manifest listed by the feed beside the release.
    pub manifest_sha256: Sha256Digest,
}

/// The oldest releases still read by a walk of a feed. A feed lists releases newest first, so a
/// walk stops after the first part of the list that goes past the bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedBound {
    /// The releases published after this build time. A release published earlier is not newer
    /// than a build of this time, since a release is published after it is built.
    PublishedAfter(BuildTime),
    /// The releases published after the build of this tag, which is published after it is
    /// built.
    TagFrom(ReleaseTag),
}

impl FeedBound {
    /// Whether `release` lies past the bound, so that a walk does not need an older release.
    #[must_use]
    pub fn is_passed_by(self, release: &PublishedRelease) -> bool {
        match self {
            Self::PublishedAfter(time) => release.published_at.timestamp() <= time.seconds(),
            Self::TagFrom(tag) => release.published_at.naive_utc() <= tag.built_at,
        }
    }
}

/// The releases published by a feed. `P` is the description of a failed transfer given by the
/// feed, `D` the description of bytes from the feed that differ from the file listed by the
/// feed, and `L` what the feed tells of each part of its list of releases as it reads it.
pub trait ReleaseFeed<P, D, L>: Send + Sync {
    /// The releases published by the feed, newest first, at least back to `bound`. A walk that
    /// is watched passes `on_listing`, which the feed calls with each part of its list before it
    /// reads that part.
    fn read_published_since<'a>(
        &'a self,
        bound: FeedBound,
        on_listing: Option<&'a (dyn Fn(L) + Sync)>,
    ) -> BoxFuture<'a, Result<Vec<PublishedRelease>, FeedFailure<P, D>>>;

    /// Reads the manifest text of `release` and checks it against the SHA-256 listed by the feed.
    fn read_manifest<'a>(
        &'a self,
        release: &'a PublishedRelease,
    ) -> BoxFuture<'a, Result<String, FeedFailure<P, D>>>;
}

/// Why a feed could not list the published releases or send the manifest of one.
#[derive(Debug)]
pub enum FeedFailure<P, D> {
    /// The host is unreachable or rejects requests for a time; a later check may succeed.
    Temporary(P),
    /// The host failed, and a later request may fail too.
    Refused(P),
    /// The host sent other bytes than the feed lists.
    Differs(D),
    /// The feed failed to store what it read on the phone.
    Store(io::Error),
    /// The file is longer than the longest file of its kind read by updaterd.
    TooLarge {
        /// The bytes that arrived before the read stopped.
        size: u64,
        /// The longest file of its kind read by updaterd.
        limit: u64,
    },
}

impl<P, D> fmt::Display for FeedFailure<P, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Temporary(_) => f.write_str("the feed cannot be reached for a time"),
            Self::Refused(_) => f.write_str("the feed rejected the request"),
            Self::Differs(_) => f.write_str("the feed sent other bytes than it lists"),
            Self::Store(_) => f.write_str("the feed cannot store what it read on the phone"),
            Self::TooLarge { size, limit } => write!(
                f,
                "the file of the feed has at least {size} bytes, more than the {limit} bytes that \
                 are read"
            ),
        }
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for FeedFailure<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Temporary(problem) | Self::Refused(problem) => Some(problem),
            Self::Differs(difference) => Some(difference),
            Self::Store(source) => Some(source),
            Self::TooLarge { .. } => None,
        }
    }
}
