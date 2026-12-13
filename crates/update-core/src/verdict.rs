// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use release::{
    BuildTime, FormatVersion, InvalidText, PartitionName, PatchLevel, Release, ReleaseError,
    ReleaseName, UncompressedPayload,
};

use crate::{
    CertificateDer, OfferedRelease, PartitionTimeError, Piece, PublishedRelease, RunningBuild,
    StockHost, compute_download_size, compute_needed_download_size, compute_stock_firmware_hosts,
    try_needed_stock_firmware_hosts,
};

/// Why the running build may not update to a release it can read, with the facts used for the
/// verdict.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verdict {
    /// The release was built at or before the running build. An older build is never offered.
    NotNewer {
        /// The build time of the release.
        release: BuildTime,
        /// The build time of the running build.
        running: BuildTime,
    },
    /// `update_engine` fails on an older security patch level, or it wipes the data to apply one.
    OlderPatchLevel {
        /// The security patch level of the release.
        release: PatchLevel,
        /// The security patch level of the running build.
        running: PatchLevel,
    },
    /// An image older than the image running in the same partition makes `update_engine` fail.
    OlderPartition {
        /// The partition of the older image.
        partition: PartitionName,
        /// The build time of the image of the release.
        release: BuildTime,
        /// The build time of the running image.
        running: BuildTime,
    },
    /// The running build does not have a certificate for the key that signs the payload.
    OtherKey,
    /// The release does not list a payload streamable by updaterd.
    OlderFormat {
        /// The format of the manifest.
        format: FormatVersion,
    },
}

/// What a person deciding on an update reads of a release.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseSummary {
    /// The security patch level of the release.
    pub security_patch_level: PatchLevel,
    /// The build time of the release, as its manifest lists it.
    pub built_at: BuildTime,
    /// The bytes fetched by updaterd for the payload when the phone has not stored any of its
    /// pieces and reads none of them on the phone.
    pub full_size: u64,
    /// The bytes downloaded by updaterd for the payload when the phone has not stored any of its
    /// pieces, without the pieces read on the phone. It is `full_size` until the pieces that the
    /// phone holds are counted with [`ReleaseSummary::with_pieces_held`].
    pub download_size: u64,
    /// The distinct, normalized, sorted host names of stock firmware packages referenced by
    /// payload pieces of the release. Until [`ReleaseSummary::with_pieces_held`] runs, this
    /// includes every stock firmware host referenced by the payload; afterwards it includes only
    /// hosts needed for pieces not held on the phone.
    pub stock_firmware_hosts: Vec<StockHost>,
}

impl ReleaseSummary {
    /// The summary of `release`, with `download_size` and `stock_firmware_hosts` counting the
    /// pieces for which `holds` is true as read on the phone.
    #[must_use]
    pub fn with_pieces_held(self, release: &Release, holds: &dyn Fn(&Piece) -> bool) -> Self {
        let stock_firmware_hosts =
            match try_needed_stock_firmware_hosts::<std::convert::Infallible>(release, |piece| {
                Ok(holds(piece))
            }) {
                Ok(hosts) => hosts,
                Err(never) => match never {},
            };
        Self {
            download_size: compute_needed_download_size(release, holds),
            stock_firmware_hosts,
            ..self
        }
    }
}

/// What updaterd reads of the manifest of a published release.
#[derive(Debug)]
pub enum Reading {
    /// The manifest was read, and the running build may update to the release.
    Offered {
        /// The release with the payload streamed by the running build.
        release: OfferedRelease,
        /// What a person reads of it.
        summary: ReleaseSummary,
    },
    /// The running build may not update to the release.
    NotOffered(NotOffered),
}

impl Reading {
    /// The build time listed by the manifest; none when the manifest was not read.
    pub(crate) fn built_at(&self) -> Option<BuildTime> {
        match self {
            Self::Offered { summary, .. } | Self::NotOffered(NotOffered::Read { summary, .. }) => {
                Some(summary.built_at)
            }
            Self::NotOffered(NotOffered::NewerFormat { .. } | NotOffered::Invalid(_)) => None,
        }
    }

    pub(crate) fn is_offered(&self) -> bool {
        matches!(self, Self::Offered { .. })
    }

    pub(crate) fn ends_check_walk(&self) -> bool {
        matches!(
            self,
            Self::Offered { .. }
                | Self::NotOffered(NotOffered::Read {
                    verdict: Verdict::NotNewer { .. },
                    ..
                })
        )
    }
}

/// What updaterd reads of the manifest of a release to which the running build may not update.
#[derive(Debug)]
pub enum NotOffered {
    /// The manifest was read and the release judged.
    Read {
        /// Why the running build may not update to it.
        verdict: Verdict,
        /// What a person reads of it.
        summary: ReleaseSummary,
    },
    /// The manifest is in a format newer than this updaterd reads.
    NewerFormat {
        /// The format number of the manifest.
        format: u32,
    },
    /// The manifest cannot be used.
    Invalid(InvalidRelease),
}

/// Why a published release cannot be used as it is published.
#[derive(Debug)]
pub enum InvalidRelease {
    /// The manifest is not a release readable by this updaterd.
    Unreadable(ReleaseError),
    /// The feed publishes the release for another device than the one listed by its manifest.
    DeviceDiffers {
        /// The device for which the feed publishes the release.
        published: ReleaseName,
        /// The device listed by the manifest.
        manifest: ReleaseName,
    },
    /// The security patch level of the release is not a date.
    PatchLevelUnreadable(InvalidText),
    /// The manifest is longer than the longest manifest read by updaterd.
    TooLarge {
        /// The bytes that arrived before the read stopped.
        size: u64,
        /// The longest manifest read by updaterd.
        limit: u64,
    },
}

impl fmt::Display for InvalidRelease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(_) => f.write_str("the manifest cannot be read"),
            Self::DeviceDiffers {
                published,
                manifest,
            } => write!(
                f,
                "the release is published for {published}, but its manifest is for {manifest}"
            ),
            Self::PatchLevelUnreadable(_) => {
                f.write_str("the security patch level of the release cannot be read")
            }
            Self::TooLarge { size, limit } => write!(
                f,
                "the manifest has at least {size} bytes, more than the {limit} bytes that are read"
            ),
        }
    }
}

impl Error for InvalidRelease {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unreadable(source) => Some(source),
            Self::PatchLevelUnreadable(source) => Some(source),
            Self::DeviceDiffers { .. } | Self::TooLarge { .. } => None,
        }
    }
}

pub(crate) fn read_release(
    running: &RunningBuild,
    published: &PublishedRelease,
    text: &str,
) -> Result<Reading, PartitionTimeError> {
    let release = match Release::from_json(text) {
        Ok(release) => release,
        Err(ReleaseError::UnsupportedFormat { found })
            if found > FormatVersion::LATEST.number() =>
        {
            return Ok(Reading::NotOffered(NotOffered::NewerFormat {
                format: found,
            }));
        }
        Err(error) => {
            return Ok(Reading::NotOffered(NotOffered::Invalid(
                InvalidRelease::Unreadable(error),
            )));
        }
    };
    let manifest_device = &release.parts().device;
    if *manifest_device != published.device {
        return Ok(Reading::NotOffered(NotOffered::Invalid(
            InvalidRelease::DeviceDiffers {
                published: published.device.clone(),
                manifest: manifest_device.clone(),
            },
        )));
    }
    let security_patch_level = match release
        .parts()
        .package
        .facts
        .build
        .security_patch_level
        .as_str()
        .parse()
    {
        Ok(level) => level,
        Err(error) => {
            return Ok(Reading::NotOffered(NotOffered::Invalid(
                InvalidRelease::PatchLevelUnreadable(error),
            )));
        }
    };
    let full_size = compute_download_size(&release);
    let stock_firmware_hosts = compute_stock_firmware_hosts(&release);
    let summary = ReleaseSummary {
        security_patch_level,
        built_at: release.parts().package.facts.build.timestamp,
        full_size,
        download_size: full_size,
        stock_firmware_hosts,
    };
    Ok(match judge(running, &release, security_patch_level)? {
        Judgment::MayUpdate(payload) => Reading::Offered {
            release: OfferedRelease::new(Arc::new(release), payload),
            summary,
        },
        Judgment::MayNotUpdate(verdict) => {
            Reading::NotOffered(NotOffered::Read { verdict, summary })
        }
    })
}

enum Judgment {
    MayUpdate(UncompressedPayload),
    MayNotUpdate(Verdict),
}

fn judge(
    running: &RunningBuild,
    release: &Release,
    patch_level: PatchLevel,
) -> Result<Judgment, PartitionTimeError> {
    let parts = release.parts();
    let facts = &parts.package.facts;
    let Some(payload) = &parts.package.uncompressed_payload else {
        return Ok(Judgment::MayNotUpdate(Verdict::OlderFormat {
            format: parts.format,
        }));
    };
    if facts.build.timestamp.seconds() <= running.built_at.seconds() {
        return Ok(Judgment::MayNotUpdate(Verdict::NotNewer {
            release: facts.build.timestamp,
            running: running.built_at,
        }));
    }
    if patch_level < running.security_patch {
        return Ok(Judgment::MayNotUpdate(Verdict::OlderPatchLevel {
            release: patch_level,
            running: running.security_patch,
        }));
    }
    for (partition, build) in &facts.partition_builds {
        if let Some(running) = running.partitions.built_at(partition)?
            && build.timestamp.seconds() < running.seconds()
        {
            return Ok(Judgment::MayNotUpdate(Verdict::OlderPartition {
                partition: partition.clone(),
                release: build.timestamp,
                running,
            }));
        }
    }
    let signer = CertificateDer(facts.ota_certificate.der().to_vec());
    Ok(if running.certificates.contains(&signer) {
        Judgment::MayUpdate(payload.clone())
    } else {
        Judgment::MayNotUpdate(Verdict::OtherKey)
    })
}

#[cfg(test)]
#[path = "verdict/tests.rs"]
mod tests;
