// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The facts of the checks and payloads of updaterd, in the types of its binder interface.

use std::time::{Duration, SystemTime};

use binder::{ExceptionCode, Status};
use custom_updater::aidl::custom::updater::{
    BuildKind::BuildKind, Channel::Channel, ChannelRelease::ChannelRelease,
    ChannelReleases::ChannelReleases, HostAnswer::HostAnswer, HostFailure::HostFailure,
    HostProblem::HostProblem, InvalidRelease::InvalidRelease, LocalFault::LocalFault,
    PayloadLocation::PayloadLocation, Problem::Problem, RateLimit::RateLimit, Reading::Reading,
    ReleaseFacts::ReleaseFacts, RemotePackageFacts::RemotePackageFacts, RetryLater::RetryLater,
    UntrustedCertificate::UntrustedCertificate, UrlInspectResult::UrlInspectResult,
    UrlPackageInvalidReason::UrlPackageInvalidReason, Verdict::Verdict,
};
use open_payload::{
    EndFailure, HostFault, RemoteOtaInspection, RemoteOtaInvalid, RemoteOtaPackage,
    convert_to_signed_count,
};
use release::ReleaseTag;
use update_core::{CheckOutcome, DownloadProgress, JudgedRelease};

pub(crate) fn read_channel(channel: Channel) -> binder::Result<update_core::Channel> {
    match channel {
        Channel::TEST => Ok(update_core::Channel::Test),
        Channel::RELEASE_CANDIDATE => Ok(update_core::Channel::ReleaseCandidate),
        Channel::RELEASE => Ok(update_core::Channel::Release),
        _ => Err(Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None)),
    }
}

pub(crate) fn convert_channel_releases(outcome: &CheckOutcome) -> ChannelReleases {
    ChannelReleases {
        newest: outcome.newest().map(convert_channel_release),
        offered: outcome.offered().map(convert_channel_release),
        runningTag: outcome.running.as_ref().map(ReleaseTag::to_string),
    }
}

fn convert_channel_release(judged: &JudgedRelease) -> ChannelRelease {
    ChannelRelease {
        tag: judged.published.tag.to_string(),
        kind: convert_build_kind(judged.published.tag.kind),
        publishedAtMillis: judged.published.published_at.timestamp_millis(),
        notes: judged.published.notes.clone(),
        reading: convert_reading(&judged.reading),
    }
}

fn convert_build_kind(kind: release::BuildKind) -> BuildKind {
    match kind {
        release::BuildKind::Test => BuildKind::TEST,
        release::BuildKind::ReleaseCandidate => BuildKind::RELEASE_CANDIDATE,
        release::BuildKind::Release => BuildKind::RELEASE,
    }
}

fn convert_reading(reading: &update_core::Reading) -> Reading {
    match reading {
        update_core::Reading::Offered { summary, .. } => {
            convert_read_summary(summary, Verdict::OFFERED)
        }
        update_core::Reading::NotOffered(not_offered) => convert_not_offered(not_offered),
    }
}

fn convert_not_offered(not_offered: &update_core::NotOffered) -> Reading {
    match not_offered {
        update_core::NotOffered::Read {
            verdict, summary, ..
        } => convert_read_summary(summary, convert_verdict(verdict)),
        update_core::NotOffered::NewerFormat { format } => Reading::NewerFormat(i64::from(*format)),
        update_core::NotOffered::Invalid(invalid) => {
            Reading::Invalid(convert_invalid_release(invalid.into()))
        }
    }
}

fn convert_read_summary(summary: &update_core::ReleaseSummary, verdict: Verdict) -> Reading {
    let sizes = convert_to_signed_count(summary.full_size)
        .and_then(|full_size| Ok((full_size, convert_to_signed_count(summary.download_size)?)));
    match sizes {
        Ok((full_size, download_size)) => Reading::Read(ReleaseFacts {
            securityPatchLevel: summary.security_patch_level.to_string(),
            fullSize: full_size,
            downloadSize: download_size,
            verdict,
            stockFirmwareHosts: summary
                .stock_firmware_hosts
                .iter()
                .map(|host| host.as_str().to_owned())
                .collect(),
        }),
        Err(invalid) => Reading::Invalid(convert_invalid_release(invalid)),
    }
}

fn convert_verdict(verdict: &update_core::Verdict) -> Verdict {
    match verdict {
        update_core::Verdict::NotNewer { .. } => Verdict::NOT_NEWER,
        update_core::Verdict::OlderPatchLevel { .. } => Verdict::OLDER_PATCH_LEVEL,
        update_core::Verdict::OlderPartition { .. } => Verdict::OLDER_PARTITION,
        update_core::Verdict::OtherKey => Verdict::OTHER_KEY,
        update_core::Verdict::OlderFormat { .. } => Verdict::OLDER_FORMAT,
    }
}

pub(crate) fn convert_problem(problem: &open_payload::Problem) -> Problem {
    match problem {
        open_payload::Problem::Unreachable(fault) => {
            Problem::Unreachable(convert_host_fault(fault))
        }
        open_payload::Problem::Refused(fault) => Problem::Refused(convert_host_fault(fault)),
        open_payload::Problem::HostConsentRequired(host) => {
            Problem::HostConsentRequired(host.as_str().to_owned())
        }
        open_payload::Problem::HostDiffers(fault) => Problem::Differs(convert_host_fault(fault)),
        open_payload::Problem::PieceDiffers { sha256 } => {
            Problem::PieceDiffers(sha256.as_bytes().to_vec())
        }
        open_payload::Problem::StorageNeeded { bytes } => convert_to_signed_count(*bytes)
            .map_err(convert_invalid_release)
            .map_or_else(Problem::ReleaseInvalid, Problem::StorageNeeded),
        open_payload::Problem::ReleaseInvalid(invalid) => {
            Problem::ReleaseInvalid(convert_invalid_release(*invalid))
        }
        open_payload::Problem::NotPublished(tag) => Problem::NotPublished(tag.to_string()),
        open_payload::Problem::NotOffered(not_offered) => {
            Problem::NotOffered(convert_not_offered(not_offered))
        }
        open_payload::Problem::LocalFault(fault) => {
            Problem::LocalFault(convert_local_fault(*fault))
        }
    }
}

fn convert_host_fault(fault: &HostFault) -> HostProblem {
    HostProblem {
        address: fault.address.to_string(),
        answer: convert_host_answer(fault.answer),
    }
}

/// `answer` in the interface. A wait beyond a `long` of seconds is an answer unreadable by
/// updaterd.
fn convert_host_answer(answer: open_payload::HostAnswer) -> HostAnswer {
    match answer {
        open_payload::HostAnswer::NoConnection => HostAnswer::Failure(HostFailure::NO_CONNECTION),
        open_payload::HostAnswer::ClientRefused => HostAnswer::Failure(HostFailure::CLIENT_REFUSED),
        open_payload::HostAnswer::Status(status) => HostAnswer::Status(i32::from(status)),
        open_payload::HostAnswer::RetryLater { status, wait } => {
            match convert_retry_later(status, wait) {
                Some(retry_later) => HostAnswer::RetryLater(retry_later),
                None => HostAnswer::Failure(HostFailure::UNREADABLE),
            }
        }
        open_payload::HostAnswer::RateLimited { status, wait: None } => {
            HostAnswer::RateLimited(RateLimit::Status(i32::from(status)))
        }
        open_payload::HostAnswer::RateLimited {
            status,
            wait: Some(wait),
        } => match convert_retry_later(status, wait) {
            Some(retry_later) => HostAnswer::RateLimited(RateLimit::RetryLater(retry_later)),
            None => HostAnswer::Failure(HostFailure::UNREADABLE),
        },
        open_payload::HostAnswer::EndedEarly => HostAnswer::Failure(HostFailure::ENDED_EARLY),
        open_payload::HostAnswer::OtherBytes => HostAnswer::Failure(HostFailure::OTHER_BYTES),
        open_payload::HostAnswer::OtherRange => HostAnswer::Failure(HostFailure::OTHER_RANGE),
        open_payload::HostAnswer::Unreadable => HostAnswer::Failure(HostFailure::UNREADABLE),
    }
}

/// The answer with `status` and `wait`; none when the wait is beyond a `long` of seconds.
fn convert_retry_later(status: u16, wait: Duration) -> Option<RetryLater> {
    convert_to_whole_seconds(wait).map(|seconds| RetryLater {
        status: i32::from(status),
        retryAfterSeconds: seconds,
    })
}

/// `wait` in whole seconds, rounded up so that a wait sent by the host never becomes zero
/// seconds; none when it is beyond a `long` of seconds.
fn convert_to_whole_seconds(wait: Duration) -> Option<i64> {
    let rounded_up = wait
        .as_secs()
        .checked_add(u64::from(wait.subsec_nanos() > 0))?;
    i64::try_from(rounded_up).ok()
}

fn convert_invalid_release(invalid: open_payload::InvalidRelease) -> InvalidRelease {
    match invalid {
        open_payload::InvalidRelease::Unreadable => InvalidRelease::UNREADABLE,
        open_payload::InvalidRelease::DeviceDiffers => InvalidRelease::DEVICE_DIFFERS,
        open_payload::InvalidRelease::PatchLevelUnreadable => {
            InvalidRelease::PATCH_LEVEL_UNREADABLE
        }
        open_payload::InvalidRelease::TooLarge => InvalidRelease::TOO_LARGE,
        open_payload::InvalidRelease::MetadataDiffers => InvalidRelease::METADATA_DIFFERS,
        open_payload::InvalidRelease::FileWithoutSource => InvalidRelease::FILE_WITHOUT_SOURCE,
        open_payload::InvalidRelease::OperationDiffers => InvalidRelease::OPERATION_DIFFERS,
        open_payload::InvalidRelease::ImageUnbuildable => InvalidRelease::IMAGE_UNBUILDABLE,
        open_payload::InvalidRelease::StockFirmwareUnreadable => {
            InvalidRelease::STOCK_FIRMWARE_UNREADABLE
        }
    }
}

pub(crate) fn convert_local_fault(fault: open_payload::LocalFault) -> LocalFault {
    match fault {
        open_payload::LocalFault::NoReleaseRepository => LocalFault::NO_RELEASE_REPOSITORY,
        open_payload::LocalFault::RunningBuildUnreadable => LocalFault::RUNNING_BUILD_UNREADABLE,
        open_payload::LocalFault::StorageFails => LocalFault::STORAGE_FAILS,
        open_payload::LocalFault::ServingFails => LocalFault::SERVING_FAILS,
        open_payload::LocalFault::TlsSetupFails => LocalFault::TLS_SETUP_FAILS,
        open_payload::LocalFault::LocalCopyUnreadable => LocalFault::LOCAL_COPY_UNREADABLE,
        open_payload::LocalFault::UpdateKeysUnreadable => LocalFault::UPDATE_KEYS_UNREADABLE,
        open_payload::LocalFault::TrustedCertificatesUnreadable => {
            LocalFault::TRUSTED_CERTIFICATES_UNREADABLE
        }
    }
}

/// `count` as the `int` of a report to `ICheckListener`; none, logged, beyond an `int`.
pub(crate) fn convert_to_listener_count(count: usize) -> Option<i32> {
    i32::try_from(count)
        .inspect_err(|_beyond_int| {
            log::warn!("the count {count} of a stage of the check is beyond the interface");
        })
        .ok()
}

pub(crate) fn convert_end_failure_to_status(failure: EndFailure) -> Status {
    match failure {
        EndFailure::NotServing => Status::new_exception(ExceptionCode::ILLEGAL_STATE, None),
        EndFailure::LocalFault(fault) => {
            Status::new_service_specific_error(i32::from(convert_local_fault(fault).0), None)
        }
    }
}

/// `progress` as the downloaded and the total bytes of `IPayloadListener.onProgress`.
pub(crate) fn convert_download_progress(
    progress: DownloadProgress,
) -> Result<(i64, i64), open_payload::InvalidRelease> {
    Ok((
        convert_to_signed_count(progress.downloaded)?,
        convert_to_signed_count(progress.total)?,
    ))
}

pub(crate) fn convert_payload_location(
    location: &open_payload::PayloadLocation,
) -> PayloadLocation {
    PayloadLocation {
        url: location.url.clone(),
        size: location.size,
        fileHash: location.sha256.as_bytes().to_vec(),
        metadataSize: location.metadata_size,
        authorization: location.token.authorization().to_owned(),
        downloadRetries: location.download_retries,
        downloadBytes: location.download_bytes,
        metadataHash: location
            .metadata_hash
            .map(|hash| hash.as_bytes().to_vec())
            .unwrap_or_default(),
    }
}

pub(crate) fn convert_url_inspect_result(result: RemoteOtaInspection) -> UrlInspectResult {
    match result {
        RemoteOtaInspection::Ready(package) => match convert_remote_package_facts(&package) {
            Ok(facts) => UrlInspectResult::Facts(facts),
            Err(invalid) => {
                UrlInspectResult::Problem(Problem::ReleaseInvalid(convert_invalid_release(invalid)))
            }
        },
        RemoteOtaInspection::UntrustedCertificate {
            host,
            port,
            certificate,
        } => UrlInspectResult::UntrustedCertificate(UntrustedCertificate {
            host,
            port: i32::from(port),
            der: certificate.der,
            sha256: certificate.sha256.as_bytes().to_vec(),
            subject: certificate.subject,
            issuer: certificate.issuer,
            sans: certificate.sans,
            notBefore: certificate.not_before,
            notAfter: certificate.not_after,
            isSelfSigned: certificate.is_self_signed,
            verifyError: certificate.verify_error,
        }),
        RemoteOtaInspection::Invalid(reason) => {
            UrlInspectResult::Invalid(convert_url_invalid_reason(reason))
        }
        RemoteOtaInspection::Problem(problem) => {
            let converted = open_payload::Problem::of_host_transfer(&problem, SystemTime::now());
            UrlInspectResult::Problem(convert_problem(&converted))
        }
    }
}

fn convert_remote_package_facts(
    package: &RemoteOtaPackage,
) -> Result<RemotePackageFacts, open_payload::InvalidRelease> {
    Ok(RemotePackageFacts {
        displayName: package.display_name.clone(),
        host: package.host.clone(),
        device: package.device.clone(),
        preBuild: package.pre_build.clone(),
        postBuild: package.post_build.clone(),
        builtAtSeconds: package.built_at_seconds.unwrap_or(0),
        hasBuiltAt: package.built_at_seconds.is_some(),
        securityPatchLevel: package.security_patch.clone(),
        payloadSize: convert_to_signed_count(package.payload_size)?,
        fileHash: package.file_hash.as_bytes().to_vec(),
        metadataHash: package.metadata_hash.as_bytes().to_vec(),
        metadataSize: convert_to_signed_count(package.metadata_size)?,
    })
}

fn convert_url_invalid_reason(reason: RemoteOtaInvalid) -> UrlPackageInvalidReason {
    match reason {
        RemoteOtaInvalid::InvalidUrl => UrlPackageInvalidReason::INVALID_URL,
        RemoteOtaInvalid::RangeNotSupported => UrlPackageInvalidReason::RANGE_NOT_SUPPORTED,
        RemoteOtaInvalid::InvalidArchive => UrlPackageInvalidReason::INVALID_ARCHIVE,
        RemoteOtaInvalid::MissingPayload => UrlPackageInvalidReason::MISSING_PAYLOAD,
        RemoteOtaInvalid::PayloadCompressed => UrlPackageInvalidReason::PAYLOAD_COMPRESSED,
        RemoteOtaInvalid::MissingProperties => UrlPackageInvalidReason::MISSING_PROPERTIES,
        RemoteOtaInvalid::MissingMetadata => UrlPackageInvalidReason::MISSING_METADATA,
        RemoteOtaInvalid::IncompleteMetadata => UrlPackageInvalidReason::INCOMPLETE_METADATA,
        RemoteOtaInvalid::NotAbPackage => UrlPackageInvalidReason::NOT_AB_PACKAGE,
        RemoteOtaInvalid::DeviceDiffers => UrlPackageInvalidReason::DEVICE_DIFFERS,
        RemoteOtaInvalid::PackageChanged => UrlPackageInvalidReason::PACKAGE_CHANGED,
    }
}
