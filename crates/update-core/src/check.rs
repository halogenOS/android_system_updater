// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cmp::{Ordering, Reverse};
use std::error::Error;
use std::fmt;

use release::ReleaseTag;

use crate::offered::OfferedRelease;
use crate::verdict::read_release;
use crate::{
    Channel, CheckProgress, FeedBound, FeedFailure, InvalidRelease, NotOffered, PartitionTimeError,
    Piece, PublishedRelease, Reading, ReleaseFeed, RunningBuild,
};

/// A published release with what updaterd read of its manifest.
#[derive(Debug)]
pub struct JudgedRelease {
    /// The release as the feed publishes it.
    pub published: PublishedRelease,
    /// What updaterd read of its manifest.
    pub reading: Reading,
}

/// The releases in a channel for the running device, newest first, as a check reads them. The
/// walk stops at the first release that is offered or not newer than the running build.
#[derive(Debug)]
pub struct CheckOutcome {
    /// The releases read, newest first.
    pub judged: Vec<JudgedRelease>,
    /// The tag of the release of the running build, in any channel; none when the feed does not
    /// publish it for the device or when it cannot be read.
    pub running: Option<ReleaseTag>,
}

impl CheckOutcome {
    /// The newest release in the channel for the device, offered or not.
    #[must_use]
    pub fn newest(&self) -> Option<&JudgedRelease> {
        self.judged.first()
    }

    /// The release offered to the running build, none when the walk did not find one.
    #[must_use]
    pub fn offered(&self) -> Option<&JudgedRelease> {
        self.judged
            .iter()
            .find(|judged| judged.reading.is_offered())
    }

    /// The outcome with the download size of the offered release counting the pieces for which
    /// `holds` is true as read on the phone.
    #[must_use]
    pub fn with_offered_pieces_held(self, holds: &dyn Fn(&Piece) -> bool) -> Self {
        let judged = self
            .judged
            .into_iter()
            .map(|judged| match judged.reading {
                Reading::Offered { release, summary } => JudgedRelease {
                    reading: Reading::Offered {
                        summary: summary.with_pieces_held(release.release(), holds),
                        release,
                    },
                    published: judged.published,
                },
                reading @ Reading::NotOffered(_) => JudgedRelease {
                    reading,
                    published: judged.published,
                },
            })
            .collect();
        Self { judged, ..self }
    }
}

/// Why a check could not read and judge the releases in a feed.
#[derive(Debug)]
pub enum ReadFailure<P, D> {
    /// The feed could not list the published releases or send a manifest.
    Feed(FeedFailure<P, D>),
    /// The build time of a running partition cannot be read, so releases cannot be judged.
    RunningPartition(PartitionTimeError),
}

impl<P, D> fmt::Display for ReadFailure<P, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Feed(_) => "the releases in the feed cannot be read",
            Self::RunningPartition(_) => "the running build cannot be compared with a release",
        })
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for ReadFailure<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Feed(source) => Some(source),
            Self::RunningPartition(source) => Some(source),
        }
    }
}

/// Walks the releases in `channel` for the device of `running`, newest first, and reads each
/// manifest until one is offered or one is not newer than `running`. Then it finds the release of
/// the running build among the releases for the device in every channel, which reads one more
/// manifest when the walk did not read it. It reports each part of the list of the feed and
/// each manifest to `progress` before it reads it.
///
/// # Errors
///
/// Fails when the feed cannot list the published releases or send a manifest, and when the
/// running build cannot be compared with a release. A manifest longer than the feed reads is not
/// a failure of the check: that release is invalid.
pub async fn check<P, D, L>(
    feed: &dyn ReleaseFeed<P, D, L>,
    channel: Channel,
    running: &RunningBuild,
    progress: &dyn CheckProgress<L>,
) -> Result<CheckOutcome, ReadFailure<P, D>> {
    let on_listing = |part| progress.listing(part);
    let published: Vec<_> = feed
        .read_published_since(
            FeedBound::PublishedAfter(running.built_at),
            Some(&on_listing),
        )
        .await
        .map_err(ReadFailure::Feed)?
        .into_iter()
        .filter(|release| release.device == running.device)
        .collect();
    let mut candidates: Vec<_> = published
        .iter()
        .filter(|release| channel.accepts(release.tag.kind))
        .cloned()
        .collect();
    candidates.sort_by_key(|release| Reverse(release.tag));
    let mut judged = Vec::new();
    for published in candidates {
        let reading = judge_published_release(feed, running, &published, Some(progress)).await?;
        let ends_walk = reading.ends_check_walk();
        judged.push(JudgedRelease { published, reading });
        if ends_walk {
            break;
        }
    }
    let running_tag = find_running_release(feed, running, published, &judged, progress).await;
    Ok(CheckOutcome {
        judged,
        running: running_tag,
    })
}

/// The tag of the release whose manifest lists the build time of `running`, among `published`,
/// the releases for its device in every channel. A release read by the walk, in `judged`, is not
/// read again, and its build time narrows the searched minute range because a tag's minute orders
/// builds across minutes. Remaining candidates are binary-searched by tag minute, checking any
/// same-minute cluster in ascending tag order so the smallest matching tag wins deterministically
/// even when multiple releases share a minute or timestamp. A manifest that cannot be read ends
/// the search without a tag, logged, so that the outcome of the walk stays usable.
async fn find_running_release<P, D, L>(
    feed: &dyn ReleaseFeed<P, D, L>,
    running: &RunningBuild,
    mut published: Vec<PublishedRelease>,
    judged: &[JudgedRelease],
    progress: &dyn CheckProgress<L>,
) -> Option<ReleaseTag> {
    let mut lower_minute: Option<chrono::NaiveDateTime> = None;
    let mut upper_minute: Option<chrono::NaiveDateTime> = None;
    let mut judged_match: Option<ReleaseTag> = None;
    for entry in judged {
        let Some(built_at) = entry.reading.built_at() else {
            continue;
        };
        let minute = entry.published.tag.built_at;
        match built_at.seconds().cmp(&running.built_at.seconds()) {
            Ordering::Equal => {
                judged_match = Some(
                    judged_match
                        .map_or(entry.published.tag, |found| found.min(entry.published.tag)),
                );
            }
            Ordering::Less => {
                lower_minute = Some(lower_minute.map_or(minute, |bound| bound.max(minute)));
            }
            Ordering::Greater => {
                upper_minute = Some(upper_minute.map_or(minute, |bound| bound.min(minute)));
            }
        }
    }
    if let Some(found) = judged_match {
        return Some(found);
    }
    published.retain(|release| {
        let minute = release.tag.built_at;
        lower_minute.is_none_or(|bound| minute >= bound)
            && upper_minute.is_none_or(|bound| minute <= bound)
            && judged
                .iter()
                .all(|judged| judged.published.tag != release.tag)
    });
    published.sort_by_key(|release| release.tag);
    let mut low = 0;
    let mut high = published.len();
    while low < high {
        let mid = low + (high - low) / 2;
        let minute = published[mid].tag.built_at;
        let mut cluster_start = mid;
        while cluster_start > low && published[cluster_start - 1].tag.built_at == minute {
            cluster_start -= 1;
        }
        let mut cluster_end = mid + 1;
        while cluster_end < high && published[cluster_end].tag.built_at == minute {
            cluster_end += 1;
        }
        let mut saw_less = false;
        let mut saw_greater = false;
        for release in &published[cluster_start..cluster_end] {
            let judged = judge_published_release(feed, running, release, Some(progress)).await;
            let built_at = match judged {
                Ok(reading) => reading.built_at(),
                Err(failure) => {
                    log::warn!(
                        "the release {} cannot be compared with the running build: {failure}",
                        release.tag
                    );
                    return None;
                }
            };
            match built_at.map(|time| time.seconds().cmp(&running.built_at.seconds())) {
                Some(Ordering::Equal) => return Some(release.tag),
                Some(Ordering::Less) => saw_less = true,
                Some(Ordering::Greater) => saw_greater = true,
                None => {}
            }
        }
        match (saw_less, saw_greater) {
            (true, false) => low = cluster_end,
            (false, true) => high = cluster_start,
            (true, true) => return None,
            (false, false) => {
                drop(published.drain(cluster_start..cluster_end));
                high -= cluster_end - cluster_start;
            }
        }
    }
    None
}

/// What `running` reads of the manifest of `published`. A check that is watched passes
/// `progress`, which hears of the manifest before it is read.
async fn judge_published_release<P, D, L>(
    feed: &dyn ReleaseFeed<P, D, L>,
    running: &RunningBuild,
    published: &PublishedRelease,
    progress: Option<&dyn CheckProgress<L>>,
) -> Result<Reading, ReadFailure<P, D>> {
    if let Some(progress) = progress {
        progress.reading(published.tag);
    }
    match feed.read_manifest(published).await {
        Ok(text) => read_release(running, published, &text).map_err(ReadFailure::RunningPartition),
        Err(FeedFailure::TooLarge { size, limit }) => Ok(Reading::NotOffered(NotOffered::Invalid(
            InvalidRelease::TooLarge { size, limit },
        ))),
        Err(failure) => Err(ReadFailure::Feed(failure)),
    }
}

/// Why the payload of the requested release is not opened.
#[derive(Debug)]
pub enum OpenRefusal<P, D> {
    /// The release cannot be read and judged.
    Read(ReadFailure<P, D>),
    /// The feed does not publish a release with that tag for the running device.
    NotPublished,
    /// The release is read, but it is not offered to the running build.
    NotOffered(NotOffered),
}

impl<P, D> fmt::Display for OpenRefusal<P, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Read(_) => "the release cannot be read",
            Self::NotPublished => "the feed does not publish such a release for the device",
            Self::NotOffered(_) => "the release is not offered to the running build",
        })
    }
}

impl<P: Error + 'static, D: Error + 'static> Error for OpenRefusal<P, D> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read(source) => Some(source),
            Self::NotOffered(NotOffered::Invalid(source)) => Some(source),
            Self::NotPublished
            | Self::NotOffered(NotOffered::Read { .. } | NotOffered::NewerFormat { .. }) => None,
        }
    }
}

/// The release `tag` for the device of `running`, read again and judged, when it is offered.
///
/// # Errors
///
/// Fails when the release cannot be read and judged, when the feed does not publish such a release,
/// or when the release is not offered.
pub async fn read_offered_release<P, D, L>(
    feed: &dyn ReleaseFeed<P, D, L>,
    running: &RunningBuild,
    tag: ReleaseTag,
) -> Result<OfferedRelease, OpenRefusal<P, D>> {
    let published = feed
        .read_published_since(FeedBound::TagFrom(tag), None)
        .await
        .map_err(|failure| OpenRefusal::Read(ReadFailure::Feed(failure)))?
        .into_iter()
        .find(|release| release.tag == tag && release.device == running.device)
        .ok_or(OpenRefusal::NotPublished)?;
    match judge_published_release(feed, running, &published, None)
        .await
        .map_err(OpenRefusal::Read)?
    {
        Reading::Offered { release, .. } => Ok(release),
        Reading::NotOffered(not_offered) => Err(OpenRefusal::NotOffered(not_offered)),
    }
}

#[cfg(test)]
#[path = "check/tests.rs"]
mod tests;
