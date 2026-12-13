// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::time::{Duration, SystemTime};

use http::StatusCode;
use release::ReleaseTag;
use release_sources::{
    Difference, HostDifference, HostDifferenceKind, HostProblem, RedactedAddress, RemoteOtaInvalid,
};
use sha256::Sha256Digest;
use transfer_retry::TransferFailure;
use update_core::{
    FeedFailure, NotOffered, OpenRefusal, Piece, PieceFailure, PieceMismatch, PlanFault,
    ReadFailure, SessionFailure, StockHost,
};

/// Why a check or a payload cannot go on.
#[derive(Debug)]
pub enum Problem {
    /// A host is unreachable or sent a wait before the next request.
    Unreachable(HostFault),
    /// A host failed, and a later request may fail too.
    Refused(HostFault),
    /// Contacting a third-party stock firmware host requires user approval.
    HostConsentRequired(StockHost),
    /// A host sent other bytes than the release lists.
    HostDiffers(HostFault),
    /// The stored bytes of a file differ from the file listed by the release.
    PieceDiffers {
        /// The SHA-256 of the file.
        sha256: Sha256Digest,
    },
    /// The storage of the phone is full.
    StorageNeeded {
        /// The bytes still to be stored by the update.
        bytes: u64,
    },
    /// The release cannot be used as it is published.
    ReleaseInvalid(InvalidRelease),
    /// The release of this tag is not published for the device.
    NotPublished(ReleaseTag),
    /// The release is not offered to the running build.
    NotOffered(NotOffered),
    /// updaterd cannot do its work on this phone.
    LocalFault(LocalFault),
}

/// A host that did not send the expected bytes, with the answer returned by the host.
#[derive(Debug)]
pub struct HostFault {
    /// The requested address, with its scheme, host, port and path only. `RedactedAddress`
    /// leaves out the user information, query and fragment because they can contain a secret.
    pub address: RedactedAddress,
    /// What the host returned.
    pub answer: HostAnswer,
}

/// What a host returned for a request that did not receive the requested bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostAnswer {
    /// The connection to the host failed, or broke before the response ended.
    NoConnection,
    /// updaterd rejected the response, as for a certificate of the host that it does not trust.
    ClientRefused,
    /// The host sent an HTTP status other than the expected status.
    Status(u16),
    /// The host sent a status other than the expected status, with a wait before the next request.
    RetryLater {
        /// The HTTP status of the answer.
        status: u16,
        /// The wait sent by the host.
        wait: Duration,
    },
    /// The host refused the request over its rate limit.
    RateLimited {
        /// The HTTP status of the answer.
        status: u16,
        /// The wait before the next request sent by the host, none when it sent none.
        wait: Option<Duration>,
    },
    /// The host sent fewer bytes than the file contains.
    EndedEarly,
    /// The host sent other bytes than the release lists.
    OtherBytes,
    /// The host sent a range that does not start where the request expected, or ends after it.
    OtherRange,
    /// The host sent a document that does not parse.
    Unreadable,
}

/// Why a published release cannot be used as it is published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidRelease {
    /// The manifest cannot be read, or an address in it is not a URL.
    Unreadable,
    /// The release is published for another device than its manifest lists.
    DeviceDiffers,
    /// The security patch level of the release cannot be read.
    PatchLevelUnreadable,
    /// A file of the release is longer than updaterd reads.
    TooLarge,
    /// The signed metadata of the payload does not describe the release.
    MetadataDiffers,
    /// The release does not list a place that has a file of the payload.
    FileWithoutSource,
    /// An image of the payload differs from the hash in the signed metadata.
    OperationDiffers,
    /// updaterd cannot build an image of the payload from the files listed for it.
    ImageUnbuildable,
    /// The stock firmware with files of the release cannot be read.
    StockFirmwareUnreadable,
}

impl From<&update_core::InvalidRelease> for InvalidRelease {
    fn from(invalid: &update_core::InvalidRelease) -> Self {
        match invalid {
            update_core::InvalidRelease::Unreadable(_) => Self::Unreadable,
            update_core::InvalidRelease::DeviceDiffers { .. } => Self::DeviceDiffers,
            update_core::InvalidRelease::PatchLevelUnreadable(_) => Self::PatchLevelUnreadable,
            update_core::InvalidRelease::TooLarge { .. } => Self::TooLarge,
        }
    }
}

impl From<&PlanFault> for InvalidRelease {
    fn from(fault: &PlanFault) -> Self {
        match fault {
            PlanFault::RetriesBeyondInt => Self::TooLarge,
            PlanFault::MetadataFileDiffers
            | PlanFault::Header(_)
            | PlanFault::MetadataLayout
            | PlanFault::Manifest(_)
            | PlanFault::TimestampDiffers { .. }
            | PlanFault::PartitionNotListed { .. }
            | PlanFault::PartitionUpdatedTwice { .. }
            | PlanFault::PartitionTimeDiffers { .. }
            | PlanFault::PartitionInfoDiffers { .. }
            | PlanFault::Operation { .. }
            | PlanFault::ImageNotCovered { .. }
            | PlanFault::ImageWithoutFile { .. }
            | PlanFault::PartitionNotSigned { .. }
            | PlanFault::SignaturesPlace { .. }
            | PlanFault::SizeDiffers { .. } => Self::MetadataDiffers,
        }
    }
}

/// `count` as the signed 64-bit count with which apps read it.
///
/// # Errors
///
/// Fails with [`InvalidRelease::TooLarge`] when `count` is beyond that count.
pub fn convert_to_signed_count(count: u64) -> Result<i64, InvalidRelease> {
    i64::try_from(count).map_err(|_beyond_signed| InvalidRelease::TooLarge)
}

/// Why updaterd cannot do its work on this phone. updaterd logs the cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalFault {
    /// The running build does not set a repository for published releases.
    NoReleaseRepository,
    /// The build properties of the running build cannot be read.
    RunningBuildUnreadable,
    /// The storage of updaterd cannot be read or written.
    StorageFails,
    /// The payload cannot be sent to `update_engine`.
    ServingFails,
    /// The TLS library cannot be set up.
    TlsSetupFails,
    /// A copy of a release file on this phone, as in the running slot, cannot be read.
    LocalCopyUnreadable,
    /// The keys with which the running build checks the signature of an update cannot be read.
    UpdateKeysUnreadable,
    /// The certificate authorities trusted by the platform cannot be read.
    TrustedCertificatesUnreadable,
}

impl Problem {
    pub(crate) fn of_read(
        failure: &ReadFailure<HostProblem, HostDifference>,
        now: SystemTime,
    ) -> Self {
        match failure {
            ReadFailure::Feed(FeedFailure::Temporary(problem)) => {
                Self::of_host(Self::Unreachable, problem, now)
            }
            ReadFailure::Feed(FeedFailure::Refused(problem)) => {
                Self::of_host(Self::Refused, problem, now)
            }
            ReadFailure::Feed(FeedFailure::Differs(difference)) => Self::of_difference(difference),
            ReadFailure::Feed(FeedFailure::Store(_)) => Self::LocalFault(LocalFault::StorageFails),
            ReadFailure::Feed(FeedFailure::TooLarge { .. }) => {
                Self::ReleaseInvalid(InvalidRelease::TooLarge)
            }
            ReadFailure::RunningPartition(_) => {
                Self::LocalFault(LocalFault::RunningBuildUnreadable)
            }
        }
    }

    pub(crate) fn of_open(
        tag: ReleaseTag,
        refusal: OpenRefusal<HostProblem, HostDifference>,
        now: SystemTime,
    ) -> Self {
        match refusal {
            OpenRefusal::Read(failure) => Self::of_read(&failure, now),
            OpenRefusal::NotPublished => Self::NotPublished(tag),
            OpenRefusal::NotOffered(reading) => Self::NotOffered(reading),
        }
    }

    pub(crate) fn of_session(
        failure: &SessionFailure<HostProblem, Difference>,
        now: SystemTime,
    ) -> Self {
        match failure {
            SessionFailure::MetadataTooLarge { .. } => {
                Self::ReleaseInvalid(InvalidRelease::TooLarge)
            }
            SessionFailure::Plan(fault) => Self::ReleaseInvalid(InvalidRelease::from(fault)),
            SessionFailure::Piece { piece, failure } => Self::of_piece(*piece, failure, now),
            SessionFailure::PieceUnreadable { .. } | SessionFailure::Store(_) => {
                Self::LocalFault(LocalFault::StorageFails)
            }
            SessionFailure::OperationDiffers { .. } => {
                Self::ReleaseInvalid(InvalidRelease::OperationDiffers)
            }
            SessionFailure::Build { .. } => Self::ReleaseInvalid(InvalidRelease::ImageUnbuildable),
        }
    }

    fn of_piece(
        piece: Piece,
        failure: &PieceFailure<HostProblem, Difference>,
        now: SystemTime,
    ) -> Self {
        match failure {
            PieceFailure::NoSource => Self::ReleaseInvalid(InvalidRelease::FileWithoutSource),
            PieceFailure::Refused(problem) => Self::of_host(Self::Refused, problem, now),
            PieceFailure::HostConsentRequired(host) => Self::HostConsentRequired(host.clone()),
            PieceFailure::Differs(Difference::Host(difference)) => Self::of_difference(difference),
            PieceFailure::Differs(Difference::Stock(_)) => {
                Self::ReleaseInvalid(InvalidRelease::StockFirmwareUnreadable)
            }
            PieceFailure::Mismatch(PieceMismatch::Differs { .. } | PieceMismatch::PastSize) => {
                Self::PieceDiffers {
                    sha256: piece.sha256,
                }
            }
            PieceFailure::Mismatch(PieceMismatch::Commit(_)) | PieceFailure::Store(_) => {
                Self::LocalFault(LocalFault::StorageFails)
            }
            PieceFailure::StorageFull { needed } => Self::StorageNeeded { bytes: *needed },
            PieceFailure::PauseNotDrawn { .. } => Self::LocalFault(LocalFault::ServingFails),
            PieceFailure::Unreadable(_) => Self::LocalFault(LocalFault::LocalCopyUnreadable),
        }
    }

    pub(crate) fn of_retried(problem: &HostProblem, now: SystemTime) -> Self {
        Self::of_host(Self::Unreachable, problem, now)
    }

    pub(crate) fn of_refused(problem: &HostProblem, now: SystemTime) -> Self {
        Self::of_host(Self::Refused, problem, now)
    }

    /// Converts a host transfer `problem` into [`Problem::Unreachable`] when temporary or
    /// [`Problem::Refused`] otherwise.
    #[must_use]
    pub fn of_host_transfer(problem: &HostProblem, now: SystemTime) -> Self {
        if problem.failure.is_temporary() {
            Self::of_host(Self::Unreachable, problem, now)
        } else {
            Self::of_host(Self::Refused, problem, now)
        }
    }

    pub(crate) fn of_remote_invalid(invalid: RemoteOtaInvalid) -> Self {
        match invalid {
            RemoteOtaInvalid::DeviceDiffers => Self::ReleaseInvalid(InvalidRelease::DeviceDiffers),
            RemoteOtaInvalid::PackageChanged => {
                Self::ReleaseInvalid(InvalidRelease::MetadataDiffers)
            }
            RemoteOtaInvalid::InvalidUrl
            | RemoteOtaInvalid::RangeNotSupported
            | RemoteOtaInvalid::InvalidArchive
            | RemoteOtaInvalid::MissingPayload
            | RemoteOtaInvalid::PayloadCompressed
            | RemoteOtaInvalid::MissingProperties
            | RemoteOtaInvalid::MissingMetadata
            | RemoteOtaInvalid::IncompleteMetadata
            | RemoteOtaInvalid::NotAbPackage => Self::ReleaseInvalid(InvalidRelease::Unreadable),
        }
    }

    fn of_host(wrap: fn(HostFault) -> Self, problem: &HostProblem, now: SystemTime) -> Self {
        wrap(HostFault {
            address: problem.address.clone(),
            answer: convert_to_host_answer(&problem.failure, now),
        })
    }

    fn of_difference(difference: &HostDifference) -> Self {
        let answer = match difference.kind {
            HostDifferenceKind::EndedEarly { .. } => HostAnswer::EndedEarly,
            HostDifferenceKind::OtherBytes => HostAnswer::OtherBytes,
            HostDifferenceKind::OtherRange => HostAnswer::OtherRange,
            HostDifferenceKind::UnreadableDocument => HostAnswer::Unreadable,
        };
        Self::HostDiffers(HostFault {
            address: difference.address.clone(),
            answer,
        })
    }
}

fn convert_to_host_answer(failure: &TransferFailure, now: SystemTime) -> HostAnswer {
    match (failure.status(), failure.wait_asked(now)) {
        (Some(status), wait) if is_rate_limited(failure, status) => HostAnswer::RateLimited {
            status: status.as_u16(),
            wait,
        },
        (Some(status), Some(wait)) => HostAnswer::RetryLater {
            status: status.as_u16(),
            wait,
        },
        (Some(status), None) => HostAnswer::Status(status.as_u16()),
        (None, _) => match failure {
            TransferFailure::Connection => HostAnswer::NoConnection,
            TransferFailure::CrossOriginRefused
            | TransferFailure::ClientRefused
            | TransferFailure::Status(_) => HostAnswer::ClientRefused,
        },
    }
}

/// Whether `failure`, a refusal with `status`, is over a rate limit of the host. transfer-retry
/// keeps that fact inside [`TransferFailure`] and counts it as temporary: it counts 429 as over a
/// rate limit, and 403 only when the host sent a time to try again or the GitHub REST API sent it.
/// 403 is not temporary otherwise, so a temporary 403 is a refusal over a rate limit.
fn is_rate_limited(failure: &TransferFailure, status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN && failure.is_temporary())
}

#[cfg(test)]
#[path = "problem/tests.rs"]
mod tests;
