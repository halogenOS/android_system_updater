// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.problem

import custom.updater.engine.EngineErrorCode
import custom.updater.release.ByteCount
import custom.updater.release.InvalidReason
import java.net.URI
import java.net.URISyntaxException

enum class HostFailure(val isTemporary: Boolean) {
    NO_CONNECTION(isTemporary = true),
    CLIENT_REFUSED(isTemporary = false),
    ENDED_EARLY(isTemporary = true),
    OTHER_BYTES(isTemporary = true),
    OTHER_RANGE(isTemporary = false),
    UNREADABLE(isTemporary = true),
}

sealed interface HostAnswer {
    val isTemporary: Boolean

    data class Status(val code: Int) : HostAnswer {
        override val isTemporary: Boolean
            get() = code >= FIRST_SERVER_ERROR

        private companion object {
            /** RFC 9110 section 15.6, read 2026-12-05: a 5xx status reports an error of the server, not of the request. */
            const val FIRST_SERVER_ERROR = 500
        }
    }

    data class Failure(val failure: HostFailure?) : HostAnswer {
        override val isTemporary: Boolean
            get() = failure?.isTemporary == true
    }

    data class RetryLater(val status: Int, val retryAfterSeconds: Long) : HostAnswer {
        override val isTemporary: Boolean
            get() = true
    }
}

data class HostReport(val address: String, val answer: HostAnswer) {
    val host: String
        get() = try {
            URI(address).host
        } catch (malformed: URISyntaxException) {
            null
        } ?: address
}

enum class DaemonFault(val isTemporary: Boolean) {
    NO_RELEASE_REPOSITORY(isTemporary = false),
    RUNNING_BUILD_UNREADABLE(isTemporary = false),
    STORAGE_FAILS(isTemporary = false),
    SERVING_FAILS(isTemporary = true),
    TLS_SETUP_FAILS(isTemporary = false),
    LOCAL_COPY_UNREADABLE(isTemporary = true),
}

sealed interface UpdateProblem {
    data class HostUnreachable(val report: HostReport) : UpdateProblem

    data class HostRefused(val report: HostReport) : UpdateProblem

    data class HostSentOtherBytes(val report: HostReport) : UpdateProblem

    data class StoredPieceDiffers(val sha256Hex: String) : UpdateProblem

    data class StorageNeeded(val missing: ByteCount) : UpdateProblem

    data class ReleaseUnusable(val reason: InvalidReason?) : UpdateProblem

    data class ReleaseNotPublished(val tag: String) : UpdateProblem

    data object ReleaseNotOffered : UpdateProblem

    data class DaemonFailed(val fault: DaemonFault?) : UpdateProblem

    data class DaemonUnavailable(val cause: String) : UpdateProblem

    data class EngineFailed(val code: EngineErrorCode) : UpdateProblem

    data class EngineRefused(val cause: String) : UpdateProblem

    data object EngineStopped : UpdateProblem
}

val UpdateProblem.isTemporary: Boolean
    get() = when (this) {
        is UpdateProblem.HostUnreachable -> true
        is UpdateProblem.HostRefused -> report.answer.isTemporary
        is UpdateProblem.HostSentOtherBytes -> true
        is UpdateProblem.StoredPieceDiffers -> true
        is UpdateProblem.StorageNeeded -> false
        is UpdateProblem.ReleaseUnusable -> false
        is UpdateProblem.ReleaseNotPublished -> false
        UpdateProblem.ReleaseNotOffered -> false
        is UpdateProblem.DaemonFailed -> fault?.isTemporary == true
        is UpdateProblem.DaemonUnavailable -> true
        is UpdateProblem.EngineFailed -> true
        is UpdateProblem.EngineRefused -> true
        UpdateProblem.EngineStopped -> true
    }

val UpdateProblem.technicalSummary: String
    get() = when (this) {
        is UpdateProblem.HostUnreachable -> "host unreachable: ${report.technicalSummary}"
        is UpdateProblem.HostRefused -> "host refused: ${report.technicalSummary}"
        is UpdateProblem.HostSentOtherBytes -> "host sent other bytes: ${report.technicalSummary}"
        is UpdateProblem.StoredPieceDiffers -> "stored piece differs: $sha256Hex"
        is UpdateProblem.StorageNeeded -> "storage full: ${missing.bytes} bytes missing"
        is UpdateProblem.ReleaseUnusable -> "release unusable: ${reason ?: "unknown reason"}"
        is UpdateProblem.ReleaseNotPublished -> "release not published: $tag"
        UpdateProblem.ReleaseNotOffered -> "release not offered"
        is UpdateProblem.DaemonFailed -> "updaterd fault: ${fault ?: "unknown fault"}"
        is UpdateProblem.DaemonUnavailable -> "updaterd unavailable: $cause"
        is UpdateProblem.EngineFailed -> "update_engine error ${code.value}"
        is UpdateProblem.EngineRefused -> "update_engine refused: $cause"
        UpdateProblem.EngineStopped -> "update_engine stopped during the run"
    }

private val HostReport.technicalSummary: String
    get() = "$address (${
        when (answer) {
            is HostAnswer.Status -> "HTTP ${answer.code}"
            is HostAnswer.Failure -> answer.failure?.name ?: "unknown failure"
            is HostAnswer.RetryLater -> "HTTP ${answer.status}, retry after ${answer.retryAfterSeconds} s"
        }
    })"
