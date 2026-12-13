// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.daemon

import android.util.Base64
import android.util.Log
import custom.updater.Channel
import custom.updater.ChannelRelease
import custom.updater.ChannelReleases
import custom.updater.CheckResult
import custom.updater.HostProblem
import custom.updater.InvalidRelease
import custom.updater.LocalFault
import custom.updater.PayloadLocation
import custom.updater.Problem
import custom.updater.RateLimit
import custom.updater.Reading
import custom.updater.RemotePackageFacts
import custom.updater.UntrustedCertificate
import custom.updater.UrlInspectResult
import custom.updater.UrlPackageInvalidReason
import custom.updater.engine.PayloadSource
import custom.updater.problem.DaemonFault
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.HostAnswer
import custom.updater.problem.HostFailure
import custom.updater.problem.HostReport
import custom.updater.problem.UpdateProblem
import custom.updater.problem.withOriginOnlyAddress
import custom.updater.release.ByteCount
import custom.updater.release.ChannelReport
import custom.updater.release.InstallTarget
import custom.updater.release.InvalidReason
import custom.updater.release.LocalPackageReason
import custom.updater.release.PublishedRelease
import custom.updater.release.ReleaseFacts
import custom.updater.release.ReleaseReading
import custom.updater.release.ReleaseTag
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import custom.updater.release.Verdict
import custom.updater.remote.RemoteOtaPackage
import custom.updater.remote.UntrustedCertificateInfo
import custom.updater.remote.UrlInspectOutcome
import java.time.DateTimeException
import java.time.Instant
import java.time.LocalDate
import java.time.format.DateTimeParseException

private const val TAG = "AidlConversions"

internal val UpdateChannel.aidl: Byte
    get() = when (this) {
        UpdateChannel.TEST -> Channel.TEST
        UpdateChannel.RELEASE_CANDIDATE -> Channel.RELEASE_CANDIDATE
        UpdateChannel.RELEASE -> Channel.RELEASE
    }

internal fun CheckResult.toOutcome(channel: UpdateChannel): CheckOutcome = readAnswer {
    when (tag) {
        CheckResult.Tag.releases -> CheckOutcome.Found(releases.toReport(channel))
        CheckResult.Tag.problem -> CheckOutcome.Failed(problem.toProblem())
        else -> CheckOutcome.Failed(answerUnknown("the check result $tag"))
    }
} ?: CheckOutcome.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN))

/**
 * What [read] reads of an answer of updaterd, or null, logged, when a field of the answer lies outside what its type
 * in this app allows, as a negative byte count or a time beyond the range of Instant.
 */
internal inline fun <T : Any> readAnswer(read: () -> T): T? = try {
    read()
} catch (outside: IllegalArgumentException) {
    logOutsideField(outside)
} catch (outside: DateTimeException) {
    logOutsideField(outside)
}

internal fun logOutsideField(outside: RuntimeException): Nothing? {
    Log.e(TAG, "updaterd sent a field outside what its type allows", outside)
    return null
}

private fun ChannelReleases.toReport(channel: UpdateChannel): ChannelReport {
    val newestRelease = newest?.toPublishedRelease()
    return ChannelReport(
        channel = channel,
        newest = newestRelease,
        offered = offered?.toPublishedRelease()?.offered,
        runningTag = runningTag?.let(::parseTag),
    )
}

private fun ChannelRelease.toPublishedRelease(): PublishedRelease? = parseTag(tag)?.let { parsedTag ->
    PublishedRelease(
        tag = parsedTag,
        publishedAt = Instant.ofEpochMilli(publishedAtMillis),
        notes = notes.orEmpty(),
        reading = reading.toReading(),
    )
}

internal fun parseTag(text: String): ReleaseTag? =
    ReleaseTag.parse(text).also { if (it == null) Log.w(TAG, "updaterd sent the tag $text that names no build kind") }

private fun Reading.toReading(): ReleaseReading = when (tag) {
    Reading.Tag.read -> ReleaseReading.Read(
        ReleaseFacts(
            securityPatch = parsePatchLevel(read.securityPatchLevel),
            fullSize = ByteCount(read.fullSize),
            downloadSize = ByteCount(read.downloadSize),
            verdict = read.verdict.toVerdict(),
            stockFirmwareHosts = StockHost.parseList(read.stockFirmwareHosts?.filterNotNull().orEmpty()),
        ),
    )
    Reading.Tag.newerFormat -> ReleaseReading.NewerFormat
    else -> ReleaseReading.Invalid
}

private fun parsePatchLevel(text: String?): LocalDate? =
    text?.let {
        try {
            LocalDate.parse(it)
        } catch (malformed: DateTimeParseException) {
            Log.w(TAG, "updaterd sent the security patch level $it that is not a date", malformed)
            null
        }
    }

private fun Byte.toVerdict(): Verdict? = when (this) {
    custom.updater.Verdict.OFFERED -> Verdict.OFFERED
    custom.updater.Verdict.NOT_NEWER -> Verdict.NOT_NEWER
    custom.updater.Verdict.OLDER_PATCH_LEVEL -> Verdict.OLDER_PATCH_LEVEL
    custom.updater.Verdict.OLDER_PARTITION -> Verdict.OLDER_PARTITION
    custom.updater.Verdict.OTHER_KEY -> Verdict.OTHER_KEY
    custom.updater.Verdict.OLDER_FORMAT -> Verdict.OLDER_FORMAT
    else -> null
}

private fun Byte.toInvalidReason(): InvalidReason? = when (this) {
    InvalidRelease.UNREADABLE -> InvalidReason.UNREADABLE
    InvalidRelease.DEVICE_DIFFERS -> InvalidReason.DEVICE_DIFFERS
    InvalidRelease.PATCH_LEVEL_UNREADABLE -> InvalidReason.PATCH_LEVEL_UNREADABLE
    InvalidRelease.TOO_LARGE -> InvalidReason.TOO_LARGE
    InvalidRelease.METADATA_DIFFERS -> InvalidReason.METADATA_DIFFERS
    InvalidRelease.FILE_WITHOUT_SOURCE -> InvalidReason.FILE_WITHOUT_SOURCE
    InvalidRelease.OPERATION_DIFFERS -> InvalidReason.OPERATION_DIFFERS
    InvalidRelease.IMAGE_UNBUILDABLE -> InvalidReason.IMAGE_UNBUILDABLE
    InvalidRelease.STOCK_FIRMWARE_UNREADABLE -> InvalidReason.STOCK_FIRMWARE_UNREADABLE
    else -> null
}

internal fun Byte.toDaemonFault(): DaemonFault? = when (this) {
    LocalFault.NO_RELEASE_REPOSITORY -> DaemonFault.NO_RELEASE_REPOSITORY
    LocalFault.RUNNING_BUILD_UNREADABLE -> DaemonFault.RUNNING_BUILD_UNREADABLE
    LocalFault.STORAGE_FAILS -> DaemonFault.STORAGE_FAILS
    LocalFault.SERVING_FAILS -> DaemonFault.SERVING_FAILS
    LocalFault.TLS_SETUP_FAILS -> DaemonFault.TLS_SETUP_FAILS
    LocalFault.LOCAL_COPY_UNREADABLE -> DaemonFault.LOCAL_COPY_UNREADABLE
    LocalFault.UPDATE_KEYS_UNREADABLE -> DaemonFault.UPDATE_KEYS_UNREADABLE
    LocalFault.TRUSTED_CERTIFICATES_UNREADABLE -> DaemonFault.TRUSTED_CERTIFICATES_UNREADABLE
    else -> null
}

private fun Byte.toHostFailure(): HostFailure? = when (this) {
    custom.updater.HostFailure.NO_CONNECTION -> HostFailure.NO_CONNECTION
    custom.updater.HostFailure.CLIENT_REFUSED -> HostFailure.CLIENT_REFUSED
    custom.updater.HostFailure.ENDED_EARLY -> HostFailure.ENDED_EARLY
    custom.updater.HostFailure.OTHER_BYTES -> HostFailure.OTHER_BYTES
    custom.updater.HostFailure.OTHER_RANGE -> HostFailure.OTHER_RANGE
    custom.updater.HostFailure.UNREADABLE -> HostFailure.UNREADABLE
    else -> null
}

private fun HostProblem.toReport(): HostReport = HostReport(
    address = address.orEmpty(),
    answer = when (answer.tag) {
        custom.updater.HostAnswer.Tag.status -> HostAnswer.Status(answer.status)
        custom.updater.HostAnswer.Tag.failure -> HostAnswer.Failure(answer.failure.toHostFailure())
        custom.updater.HostAnswer.Tag.retryLater ->
            HostAnswer.RetryLater(answer.retryLater.status, answer.retryLater.retryAfterSeconds)
        custom.updater.HostAnswer.Tag.rateLimited -> answer.rateLimited.toAnswer()
        else -> HostAnswer.Failure(null)
    },
)

private fun RateLimit.toAnswer(): HostAnswer = when (tag) {
    RateLimit.Tag.status -> HostAnswer.RateLimited(status, retryAfterSeconds = null)
    RateLimit.Tag.retryLater -> HostAnswer.RateLimited(retryLater.status, retryLater.retryAfterSeconds)
    else -> HostAnswer.Failure(null)
}

internal fun Problem.toProblem(): UpdateProblem = when (tag) {
    Problem.Tag.unreachable -> UpdateProblem.HostUnreachable(unreachable.toReport())
    Problem.Tag.refused -> UpdateProblem.HostRefused(refused.toReport())
    Problem.Tag.hostConsentRequired ->
        hostConsentRequired?.let(StockHost::parse)?.let(UpdateProblem::HostConsentRequired)
            ?: answerUnknown("an invalid stock firmware host '$hostConsentRequired'")
    Problem.Tag.differs -> UpdateProblem.HostSentOtherBytes(differs.toReport())
    Problem.Tag.pieceDiffers -> UpdateProblem.StoredPieceDiffers(pieceDiffers.toHex())
    Problem.Tag.storageNeeded -> UpdateProblem.StorageNeeded(ByteCount(storageNeeded))
    Problem.Tag.releaseInvalid -> UpdateProblem.ReleaseUnusable(releaseInvalid.toInvalidReason())
    Problem.Tag.notPublished -> UpdateProblem.ReleaseNotPublished(notPublished.orEmpty())
    Problem.Tag.notOffered -> UpdateProblem.ReleaseNotOffered
    Problem.Tag.localFault -> UpdateProblem.DaemonFailed(localFault.toDaemonFault())
    else -> answerUnknown("the problem $tag")
}

private fun answerUnknown(answer: String): UpdateProblem.DaemonUnavailable {
    Log.e(TAG, "updaterd sent $answer that this build does not know")
    return UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN)
}

private fun ByteArray.toHex(): String = joinToString(separator = "") { "%02x".format(it) }

internal fun PayloadLocation.toSource(): PayloadSource = PayloadSource(
    url = url,
    size = ByteCount(size),
    fileHashBase64 = Base64.encodeToString(fileHash, Base64.NO_WRAP),
    metadataSize = ByteCount(metadataSize),
    authorization = authorization,
    downloadRetries = downloadRetries,
    metadataHashBase64 = metadataHash?.takeIf { it.isNotEmpty() }?.let { Base64.encodeToString(it, Base64.NO_WRAP) },
)

internal fun UrlInspectResult.toOutcome(url: String, acceptedCertDer: ByteArray?): UrlInspectOutcome = readAnswer {
    when (tag) {
        UrlInspectResult.Tag.facts -> facts.toRemoteOtaPackage(url, acceptedCertDer)?.let(UrlInspectOutcome::Ready)
            ?: UrlInspectOutcome.Failed(answerUnknown("malformed remote package facts"))
        UrlInspectResult.Tag.untrustedCertificate ->
            UrlInspectOutcome.UntrustedCertificate(url, untrustedCertificate.toInfo())
        UrlInspectResult.Tag.invalid -> invalid.toPackageReason()?.let(UrlInspectOutcome::Invalid)
            ?: UrlInspectOutcome.Failed(answerUnknown("the url invalid reason $invalid"))
        UrlInspectResult.Tag.problem -> UrlInspectOutcome.Failed(problem.toProblem().withOriginOnlyAddress())
        else -> UrlInspectOutcome.Failed(answerUnknown("the url inspect result $tag"))
    }
} ?: UrlInspectOutcome.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN))

private fun RemotePackageFacts.toRemoteOtaPackage(url: String, acceptedCertDer: ByteArray?): RemoteOtaPackage? {
    val fileHashBytes = fileHash ?: return null
    val metadataHashBytes = metadataHash ?: return null
    if (fileHashBytes.size != SHA256_BYTES || metadataHashBytes.size != SHA256_BYTES) return null
    if (payloadSize <= 0L || metadataSize <= 0L) return null
    val target = InstallTarget.RemotePackage(
        displayName = displayName.orEmpty().ifBlank { host.orEmpty() },
        host = host.orEmpty(),
        device = device?.takeIf(String::isNotBlank),
        postBuild = postBuild?.takeIf(String::isNotBlank),
        builtAt = if (hasBuiltAt) Instant.ofEpochSecond(builtAtSeconds) else null,
        securityPatch = parsePatchLevel(securityPatchLevel),
        payloadSize = ByteCount(payloadSize),
    )
    return RemoteOtaPackage(
        url = url,
        acceptedCertDer = acceptedCertDer?.takeIf { it.isNotEmpty() }?.copyOf(),
        target = target,
        fileHash = fileHashBytes.copyOf(),
        fileHashBase64 = Base64.encodeToString(fileHashBytes, Base64.NO_WRAP),
        metadataHashBase64 = Base64.encodeToString(metadataHashBytes, Base64.NO_WRAP),
        metadataSize = ByteCount(metadataSize),
        preBuild = preBuild?.takeIf(String::isNotBlank),
    )
}

private fun UntrustedCertificate.toInfo(): UntrustedCertificateInfo = UntrustedCertificateInfo(
    host = host.orEmpty(),
    port = port,
    der = (der ?: ByteArray(0)).copyOf(),
    sha256 = (sha256 ?: ByteArray(0)).copyOf(),
    subject = subject.orEmpty(),
    issuer = issuer.orEmpty(),
    sans = sans?.filterNotNull().orEmpty(),
    notBefore = notBefore.orEmpty(),
    notAfter = notAfter.orEmpty(),
    isSelfSigned = isSelfSigned,
    verifyError = verifyError.orEmpty(),
)

private fun Byte.toPackageReason(): LocalPackageReason? = when (this) {
    UrlPackageInvalidReason.INVALID_URL -> LocalPackageReason.INVALID_URL
    UrlPackageInvalidReason.RANGE_NOT_SUPPORTED -> LocalPackageReason.RANGE_NOT_SUPPORTED
    UrlPackageInvalidReason.INVALID_ARCHIVE -> LocalPackageReason.INVALID_ARCHIVE
    UrlPackageInvalidReason.MISSING_PAYLOAD -> LocalPackageReason.MISSING_PAYLOAD
    UrlPackageInvalidReason.PAYLOAD_COMPRESSED -> LocalPackageReason.PAYLOAD_COMPRESSED
    UrlPackageInvalidReason.MISSING_PROPERTIES -> LocalPackageReason.MISSING_PROPERTIES
    UrlPackageInvalidReason.MISSING_METADATA -> LocalPackageReason.MISSING_METADATA
    UrlPackageInvalidReason.INCOMPLETE_METADATA -> LocalPackageReason.INCOMPLETE_METADATA
    UrlPackageInvalidReason.NOT_AB_PACKAGE -> LocalPackageReason.NOT_AB_PACKAGE
    UrlPackageInvalidReason.DEVICE_DIFFERS -> LocalPackageReason.DEVICE_DIFFERS
    UrlPackageInvalidReason.PACKAGE_CHANGED -> LocalPackageReason.PACKAGE_CHANGED
    else -> null
}

private const val SHA256_BYTES = 32
