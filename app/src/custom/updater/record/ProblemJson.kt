// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import custom.updater.engine.EngineErrorCode
import custom.updater.problem.DaemonFault
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.HostAnswer
import custom.updater.problem.HostFailure
import custom.updater.problem.HostReport
import custom.updater.problem.UpdateProblem
import custom.updater.release.ByteCount
import custom.updater.release.InvalidReason
import custom.updater.release.LocalPackageReason
import custom.updater.release.StockHost
import org.json.JSONObject

private object ProblemKey {
    const val KIND = "kind"
    const val ADDRESS = "address"
    const val HOST = "host"
    const val ANSWER = "answer"
    const val STATUS = "status"
    const val FAILURE = "failure"
    const val RETRY_AFTER = "retryAfterSeconds"
    const val SHA256 = "sha256Hex"
    const val MISSING = "missingBytes"
    const val REASON = "reason"
    const val TAG = "tag"
    const val FAULT = "fault"
    const val CAUSE = "cause"
    const val CODE = "code"
}

private enum class ProblemKind(val stored: String) {
    HOST_UNREACHABLE("HOST_UNREACHABLE"),
    HOST_REFUSED("HOST_REFUSED"),
    HOST_CONSENT_REQUIRED("HOST_CONSENT_REQUIRED"),
    HOST_SENT_OTHER_BYTES("HOST_SENT_OTHER_BYTES"),
    STORED_PIECE_DIFFERS("STORED_PIECE_DIFFERS"),
    STORAGE_NEEDED("STORAGE_NEEDED"),
    RELEASE_UNUSABLE("RELEASE_UNUSABLE"),
    LOCAL_PACKAGE_UNUSABLE("LOCAL_PACKAGE_UNUSABLE"),
    RELEASE_NOT_PUBLISHED("RELEASE_NOT_PUBLISHED"),
    RELEASE_NOT_OFFERED("RELEASE_NOT_OFFERED"),
    DAEMON_FAILED("DAEMON_FAILED"),
    DAEMON_UNAVAILABLE("DAEMON_UNAVAILABLE"),
    ENGINE_FAILED("ENGINE_FAILED"),
    ENGINE_REFUSED("ENGINE_REFUSED"),
    ENGINE_STOPPED("ENGINE_STOPPED"),
    APP_FAILED("APP_FAILED"),
}

private enum class AnswerKind(val stored: String) {
    STATUS("STATUS"),
    FAILURE("FAILURE"),
    RETRY_LATER("RETRY_LATER"),
    RATE_LIMITED("RATE_LIMITED"),
}

private val HostFailure.stored: String
    get() = when (this) {
        HostFailure.NO_CONNECTION -> "NO_CONNECTION"
        HostFailure.CLIENT_REFUSED -> "CLIENT_REFUSED"
        HostFailure.ENDED_EARLY -> "ENDED_EARLY"
        HostFailure.OTHER_BYTES -> "OTHER_BYTES"
        HostFailure.OTHER_RANGE -> "OTHER_RANGE"
        HostFailure.UNREADABLE -> "UNREADABLE"
    }

private val InvalidReason.stored: String
    get() = when (this) {
        InvalidReason.UNREADABLE -> "UNREADABLE"
        InvalidReason.DEVICE_DIFFERS -> "DEVICE_DIFFERS"
        InvalidReason.PATCH_LEVEL_UNREADABLE -> "PATCH_LEVEL_UNREADABLE"
        InvalidReason.TOO_LARGE -> "TOO_LARGE"
        InvalidReason.METADATA_DIFFERS -> "METADATA_DIFFERS"
        InvalidReason.FILE_WITHOUT_SOURCE -> "FILE_WITHOUT_SOURCE"
        InvalidReason.OPERATION_DIFFERS -> "OPERATION_DIFFERS"
        InvalidReason.IMAGE_UNBUILDABLE -> "IMAGE_UNBUILDABLE"
        InvalidReason.STOCK_FIRMWARE_UNREADABLE -> "STOCK_FIRMWARE_UNREADABLE"
    }

private val LocalPackageReason.stored: String
    get() = when (this) {
        LocalPackageReason.CANNOT_OPEN -> "CANNOT_OPEN"
        LocalPackageReason.NOT_SEEKABLE -> "NOT_SEEKABLE"
        LocalPackageReason.INVALID_URL -> "INVALID_URL"
        LocalPackageReason.RANGE_NOT_SUPPORTED -> "RANGE_NOT_SUPPORTED"
        LocalPackageReason.INVALID_ARCHIVE -> "INVALID_ARCHIVE"
        LocalPackageReason.MISSING_PAYLOAD -> "MISSING_PAYLOAD"
        LocalPackageReason.PAYLOAD_COMPRESSED -> "PAYLOAD_COMPRESSED"
        LocalPackageReason.MISSING_PROPERTIES -> "MISSING_PROPERTIES"
        LocalPackageReason.MISSING_METADATA -> "MISSING_METADATA"
        LocalPackageReason.INCOMPLETE_METADATA -> "INCOMPLETE_METADATA"
        LocalPackageReason.NOT_AB_PACKAGE -> "NOT_AB_PACKAGE"
        LocalPackageReason.DEVICE_DIFFERS -> "DEVICE_DIFFERS"
        LocalPackageReason.BUILD_DIFFERS -> "BUILD_DIFFERS"
        LocalPackageReason.OLDER_THAN_RUNNING -> "OLDER_THAN_RUNNING"
        LocalPackageReason.PACKAGE_CHANGED -> "PACKAGE_CHANGED"
    }

private val DaemonFault.stored: String
    get() = when (this) {
        DaemonFault.NO_RELEASE_REPOSITORY -> "NO_RELEASE_REPOSITORY"
        DaemonFault.RUNNING_BUILD_UNREADABLE -> "RUNNING_BUILD_UNREADABLE"
        DaemonFault.STORAGE_FAILS -> "STORAGE_FAILS"
        DaemonFault.SERVING_FAILS -> "SERVING_FAILS"
        DaemonFault.TLS_SETUP_FAILS -> "TLS_SETUP_FAILS"
        DaemonFault.LOCAL_COPY_UNREADABLE -> "LOCAL_COPY_UNREADABLE"
        DaemonFault.UPDATE_KEYS_UNREADABLE -> "UPDATE_KEYS_UNREADABLE"
        DaemonFault.TRUSTED_CERTIFICATES_UNREADABLE -> "TRUSTED_CERTIFICATES_UNREADABLE"
    }

private val DaemonUnreachable.stored: String
    get() = when (this) {
        DaemonUnreachable.NOT_STARTED -> "NOT_STARTED"
        DaemonUnreachable.FIND_REFUSED -> "FIND_REFUSED"
        DaemonUnreachable.ENDED_DURING_CALL -> "ENDED_DURING_CALL"
        DaemonUnreachable.CALL_FAILED -> "CALL_FAILED"
        DaemonUnreachable.CALL_REFUSED -> "CALL_REFUSED"
        DaemonUnreachable.ANSWER_UNKNOWN -> "ANSWER_UNKNOWN"
        DaemonUnreachable.PAYLOAD_NOT_OPEN -> "PAYLOAD_NOT_OPEN"
    }

internal fun encodeProblem(problem: UpdateProblem): JSONObject = JSONObject().apply {
    fun kind(kind: ProblemKind) = put(ProblemKey.KIND, kind.stored)
    when (problem) {
        is UpdateProblem.HostUnreachable -> kind(ProblemKind.HOST_UNREACHABLE).putReport(problem.report)
        is UpdateProblem.HostRefused -> kind(ProblemKind.HOST_REFUSED).putReport(problem.report)
        is UpdateProblem.HostConsentRequired -> kind(ProblemKind.HOST_CONSENT_REQUIRED).put(ProblemKey.HOST, problem.host.value)
        is UpdateProblem.HostSentOtherBytes -> kind(ProblemKind.HOST_SENT_OTHER_BYTES).putReport(problem.report)
        is UpdateProblem.StoredPieceDiffers -> kind(ProblemKind.STORED_PIECE_DIFFERS).put(ProblemKey.SHA256, problem.sha256Hex)
        is UpdateProblem.StorageNeeded -> kind(ProblemKind.STORAGE_NEEDED).put(ProblemKey.MISSING, problem.missing.bytes)
        is UpdateProblem.ReleaseUnusable -> kind(ProblemKind.RELEASE_UNUSABLE).putOpt(ProblemKey.REASON, problem.reason?.stored)
        is UpdateProblem.LocalPackageUnusable ->
            kind(ProblemKind.LOCAL_PACKAGE_UNUSABLE).putOpt(ProblemKey.REASON, problem.reason?.stored)
        is UpdateProblem.ReleaseNotPublished -> kind(ProblemKind.RELEASE_NOT_PUBLISHED).put(ProblemKey.TAG, problem.tag)
        UpdateProblem.ReleaseNotOffered -> kind(ProblemKind.RELEASE_NOT_OFFERED)
        is UpdateProblem.DaemonFailed -> kind(ProblemKind.DAEMON_FAILED).putOpt(ProblemKey.FAULT, problem.fault?.stored)
        is UpdateProblem.DaemonUnavailable -> kind(ProblemKind.DAEMON_UNAVAILABLE).putOpt(ProblemKey.REASON, problem.reason?.stored)
        is UpdateProblem.EngineFailed -> kind(ProblemKind.ENGINE_FAILED).put(ProblemKey.CODE, problem.code.value)
        is UpdateProblem.EngineRefused -> kind(ProblemKind.ENGINE_REFUSED).put(ProblemKey.CAUSE, problem.cause)
        UpdateProblem.EngineStopped -> kind(ProblemKind.ENGINE_STOPPED)
        UpdateProblem.AppFailed -> kind(ProblemKind.APP_FAILED)
    }
}

private fun JSONObject.putReport(report: HostReport): JSONObject = apply {
    put(ProblemKey.ADDRESS, report.address)
    put(
        ProblemKey.ANSWER,
        JSONObject().apply {
            when (val answer = report.answer) {
                is HostAnswer.Status -> put(ProblemKey.KIND, AnswerKind.STATUS.stored).put(ProblemKey.STATUS, answer.code)
                is HostAnswer.Failure ->
                    put(ProblemKey.KIND, AnswerKind.FAILURE.stored).putOpt(ProblemKey.FAILURE, answer.failure?.stored)
                is HostAnswer.RetryLater ->
                    put(ProblemKey.KIND, AnswerKind.RETRY_LATER.stored)
                        .put(ProblemKey.STATUS, answer.status)
                        .put(ProblemKey.RETRY_AFTER, answer.retryAfterSeconds)
                is HostAnswer.RateLimited ->
                    put(ProblemKey.KIND, AnswerKind.RATE_LIMITED.stored)
                        .put(ProblemKey.STATUS, answer.status)
                        .putOpt(ProblemKey.RETRY_AFTER, answer.retryAfterSeconds)
            }
        },
    )
}

/** The stored problem, or null when it is missing a field or names a kind this build does not know. */
internal fun decodeProblem(json: JSONObject): UpdateProblem? =
    when (json.readStored(ProblemKey.KIND, ProblemKind.entries) { it.stored }) {
        ProblemKind.HOST_UNREACHABLE -> json.readReport()?.let(UpdateProblem::HostUnreachable)
        ProblemKind.HOST_REFUSED -> json.readReport()?.let(UpdateProblem::HostRefused)
        ProblemKind.HOST_CONSENT_REQUIRED ->
            json.readString(ProblemKey.HOST)?.let(StockHost::parse)?.let(UpdateProblem::HostConsentRequired)
        ProblemKind.HOST_SENT_OTHER_BYTES -> json.readReport()?.let(UpdateProblem::HostSentOtherBytes)
        ProblemKind.STORED_PIECE_DIFFERS -> json.readString(ProblemKey.SHA256)?.let(UpdateProblem::StoredPieceDiffers)
        ProblemKind.STORAGE_NEEDED ->
            json.readLong(ProblemKey.MISSING)?.takeIf { it >= 0 }?.let { UpdateProblem.StorageNeeded(ByteCount(it)) }
        ProblemKind.RELEASE_UNUSABLE ->
            UpdateProblem.ReleaseUnusable(json.readStored(ProblemKey.REASON, InvalidReason.entries) { it.stored })
        ProblemKind.LOCAL_PACKAGE_UNUSABLE ->
            UpdateProblem.LocalPackageUnusable(json.readStored(ProblemKey.REASON, LocalPackageReason.entries) { it.stored })
        ProblemKind.RELEASE_NOT_PUBLISHED -> json.readString(ProblemKey.TAG)?.let(UpdateProblem::ReleaseNotPublished)
        ProblemKind.RELEASE_NOT_OFFERED -> UpdateProblem.ReleaseNotOffered
        ProblemKind.DAEMON_FAILED ->
            UpdateProblem.DaemonFailed(json.readStored(ProblemKey.FAULT, DaemonFault.entries) { it.stored })
        ProblemKind.DAEMON_UNAVAILABLE ->
            UpdateProblem.DaemonUnavailable(json.readStored(ProblemKey.REASON, DaemonUnreachable.entries) { it.stored })
        ProblemKind.ENGINE_FAILED ->
            json.readLong(ProblemKey.CODE)?.let { UpdateProblem.EngineFailed(EngineErrorCode(it.toInt())) }
        ProblemKind.ENGINE_REFUSED -> json.readString(ProblemKey.CAUSE)?.let(UpdateProblem::EngineRefused)
        ProblemKind.ENGINE_STOPPED -> UpdateProblem.EngineStopped
        ProblemKind.APP_FAILED -> UpdateProblem.AppFailed
        null -> null
    }

private fun JSONObject.readReport(): HostReport? {
    val address = readString(ProblemKey.ADDRESS) ?: return null
    val answer = optJSONObject(ProblemKey.ANSWER) ?: return null
    val status = answer.readLong(ProblemKey.STATUS)?.toInt()
    val read = when (answer.readStored(ProblemKey.KIND, AnswerKind.entries) { it.stored }) {
        AnswerKind.STATUS -> status?.let(HostAnswer::Status)
        AnswerKind.FAILURE -> HostAnswer.Failure(answer.readStored(ProblemKey.FAILURE, HostFailure.entries) { it.stored })
        AnswerKind.RETRY_LATER -> answer.readLong(ProblemKey.RETRY_AFTER)?.let { retryAfter ->
            status?.let { HostAnswer.RetryLater(it, retryAfter) }
        }
        AnswerKind.RATE_LIMITED -> status?.let { HostAnswer.RateLimited(it, answer.readLong(ProblemKey.RETRY_AFTER)) }
        null -> null
    }
    return read?.let { HostReport(address, it) }
}
