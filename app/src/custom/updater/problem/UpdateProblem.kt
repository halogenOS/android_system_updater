// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.problem

import custom.updater.engine.EngineErrorCode
import custom.updater.release.ByteCount
import custom.updater.release.InvalidReason
import custom.updater.release.LocalPackageReason
import custom.updater.release.StockHost
import java.net.HttpURLConnection
import java.net.URI
import java.net.URISyntaxException
import java.time.Duration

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
            get() = code.isServerError
    }

    data class Failure(val failure: HostFailure?) : HostAnswer {
        override val isTemporary: Boolean
            get() = failure?.isTemporary == true
    }

    data class RetryLater(val status: Int, val retryAfterSeconds: Long) : HostAnswer {
        override val isTemporary: Boolean
            get() = true
    }

    /** The host refused the request over its rate limit, with the wait it sent, or null when it sent none. */
    data class RateLimited(val status: Int, val retryAfterSeconds: Long?) : HostAnswer {
        override val isTemporary: Boolean
            get() = true
    }
}

/** The wait before the next request that the host sent with its answer, or null when it sent none. */
val HostAnswer.waitSent: Duration?
    get() = when (this) {
        is HostAnswer.RetryLater -> Duration.ofSeconds(retryAfterSeconds)
        is HostAnswer.RateLimited -> retryAfterSeconds?.let(Duration::ofSeconds)
        is HostAnswer.Status, is HostAnswer.Failure -> null
    }

/** RFC 9110 section 15.6, read 2026-12-05: a 5xx status reports an error of the server, not of the request. */
private val SERVER_ERRORS = 500..599

/** RFC 6585 section 4, read 2026-12-08: 429 Too Many Requests, which HttpURLConnection does not name. */
private const val HTTP_TOO_MANY_REQUESTS = 429

private val Int.isServerError: Boolean
    get() = this in SERVER_ERRORS

/** What kept a host from sending what updaterd asked for, as the person reading the problem can act on it. */
sealed interface HostTrouble {
    data object RateLimited : HostTrouble

    data object NotFound : HostTrouble

    data object AccessDenied : HostTrouble

    data class ServerFailed(val status: Int) : HostTrouble

    data class OtherStatus(val status: Int) : HostTrouble

    data object NoConnection : HostTrouble

    data object ConnectionBroke : HostTrouble

    data object NotTrusted : HostTrouble

    data object OtherBytes : HostTrouble

    data object OtherRange : HostTrouble

    data object Unreadable : HostTrouble

    data object Unknown : HostTrouble
}

private val HostAnswer.trouble: HostTrouble
    get() = when (this) {
        is HostAnswer.Status -> troubleOfStatus(code)
        is HostAnswer.RetryLater -> troubleOfStatus(status)
        is HostAnswer.RateLimited -> HostTrouble.RateLimited
        is HostAnswer.Failure -> when (failure) {
            HostFailure.NO_CONNECTION -> HostTrouble.NoConnection
            HostFailure.CLIENT_REFUSED -> HostTrouble.NotTrusted
            HostFailure.ENDED_EARLY -> HostTrouble.ConnectionBroke
            HostFailure.OTHER_BYTES -> HostTrouble.OtherBytes
            HostFailure.OTHER_RANGE -> HostTrouble.OtherRange
            HostFailure.UNREADABLE -> HostTrouble.Unreadable
            null -> HostTrouble.Unknown
        }
    }

private fun troubleOfStatus(status: Int): HostTrouble = when {
    status == HTTP_TOO_MANY_REQUESTS -> HostTrouble.RateLimited
    status == HttpURLConnection.HTTP_FORBIDDEN || status == HttpURLConnection.HTTP_UNAUTHORIZED -> HostTrouble.AccessDenied
    status == HttpURLConnection.HTTP_NOT_FOUND || status == HttpURLConnection.HTTP_GONE -> HostTrouble.NotFound
    status.isServerError -> HostTrouble.ServerFailed(status)
    else -> HostTrouble.OtherStatus(status)
}

data class HostReport(val address: String, val answer: HostAnswer) {
    val host: String
        get() = try {
            URI(address).host
        } catch (malformed: URISyntaxException) {
            null
        } ?: address

    fun withOriginOnlyAddress(): HostReport = copy(address = redactToOrigin(address))
}

internal fun redactToOrigin(address: String): String = try {
    val uri = URI(address)
    val scheme = uri.scheme
    val host = uri.host
    if (scheme != null && host != null) {
        val port = uri.port
        val omitPort = port == -1 || (scheme.equals("https", ignoreCase = true) && port == 443)
        if (omitPort) "$scheme://$host" else "$scheme://$host:$port"
    } else {
        address
    }
} catch (_: URISyntaxException) {
    address
}

enum class DaemonFault(val isTemporary: Boolean) {
    NO_RELEASE_REPOSITORY(isTemporary = false),
    RUNNING_BUILD_UNREADABLE(isTemporary = false),
    STORAGE_FAILS(isTemporary = false),
    SERVING_FAILS(isTemporary = true),
    TLS_SETUP_FAILS(isTemporary = false),
    LOCAL_COPY_UNREADABLE(isTemporary = true),
    UPDATE_KEYS_UNREADABLE(isTemporary = false),
    TRUSTED_CERTIFICATES_UNREADABLE(isTemporary = false),
}

/** Why this app did not get an answer of updaterd. */
enum class DaemonUnreachable(val isTemporary: Boolean) {
    /** updaterd did not register with servicemanager in the wait for its start. */
    NOT_STARTED(isTemporary = true),

    /** servicemanager does not let this app find updaterd, as when the security policy denies it. */
    FIND_REFUSED(isTemporary = false),

    /** updaterd ended while it handled the call. */
    ENDED_DURING_CALL(isTemporary = true),

    /** The binder transaction of the call failed. */
    CALL_FAILED(isTemporary = true),

    /** updaterd refused the call with an exception. */
    CALL_REFUSED(isTemporary = false),

    /** updaterd, or servicemanager for it, sent an answer that this build of the app does not know. */
    ANSWER_UNKNOWN(isTemporary = false),

    /** No payload of the release that the call is about was open, or updaterd no longer served it. */
    PAYLOAD_NOT_OPEN(isTemporary = false),
}

sealed interface UpdateProblem {
    sealed interface OfHost : UpdateProblem {
        val report: HostReport
        val trouble: HostTrouble
            get() = report.answer.trouble
    }

    data class HostUnreachable(override val report: HostReport) : OfHost

    data class HostRefused(override val report: HostReport) : OfHost

    data class HostConsentRequired(val host: StockHost) : UpdateProblem

    data class HostSentOtherBytes(override val report: HostReport) : OfHost

    data class StoredPieceDiffers(val sha256Hex: String) : UpdateProblem

    data class StorageNeeded(val missing: ByteCount) : UpdateProblem

    data class ReleaseUnusable(val reason: InvalidReason?) : UpdateProblem

    data class LocalPackageUnusable(val reason: LocalPackageReason?) : UpdateProblem

    data class ReleaseNotPublished(val tag: String) : UpdateProblem

    data object ReleaseNotOffered : UpdateProblem

    data class DaemonFailed(val fault: DaemonFault?) : UpdateProblem

    data class DaemonUnavailable(val reason: DaemonUnreachable?) : UpdateProblem

    data class EngineFailed(val code: EngineErrorCode) : UpdateProblem

    data class EngineRefused(val cause: String) : UpdateProblem

    data object EngineStopped : UpdateProblem

    /** This app failed inside, and it logged the cause. */
    data object AppFailed : UpdateProblem
}

fun UpdateProblem.withOriginOnlyAddress(): UpdateProblem = when (this) {
    is UpdateProblem.HostUnreachable -> copy(report = report.withOriginOnlyAddress())
    is UpdateProblem.HostRefused -> copy(report = report.withOriginOnlyAddress())
    is UpdateProblem.HostSentOtherBytes -> copy(report = report.withOriginOnlyAddress())
    else -> this
}

val UpdateProblem.isTemporary: Boolean
    get() = when (this) {
        is UpdateProblem.HostUnreachable -> true
        is UpdateProblem.HostRefused -> report.answer.isTemporary
        is UpdateProblem.HostConsentRequired -> false
        is UpdateProblem.HostSentOtherBytes -> true
        is UpdateProblem.StoredPieceDiffers -> true
        is UpdateProblem.StorageNeeded -> false
        is UpdateProblem.ReleaseUnusable -> false
        is UpdateProblem.LocalPackageUnusable -> false
        is UpdateProblem.ReleaseNotPublished -> false
        UpdateProblem.ReleaseNotOffered -> false
        is UpdateProblem.DaemonFailed -> fault?.isTemporary == true
        is UpdateProblem.DaemonUnavailable -> reason?.isTemporary != false
        is UpdateProblem.EngineFailed -> true
        is UpdateProblem.EngineRefused -> true
        UpdateProblem.EngineStopped -> true
        UpdateProblem.AppFailed -> false
    }

val UpdateProblem.technicalSummary: String
    get() = when (this) {
        is UpdateProblem.HostUnreachable -> "host unreachable: ${report.technicalSummary}"
        is UpdateProblem.HostRefused -> "host refused: ${report.technicalSummary}"
        is UpdateProblem.HostConsentRequired -> "firmware host consent required: ${host.value}"
        is UpdateProblem.HostSentOtherBytes -> "host sent other bytes: ${report.technicalSummary}"
        is UpdateProblem.StoredPieceDiffers -> "stored piece differs: $sha256Hex"
        is UpdateProblem.StorageNeeded -> "storage full: ${missing.bytes} bytes missing"
        is UpdateProblem.ReleaseUnusable -> "release unusable: ${reason ?: "unknown reason"}"
        is UpdateProblem.LocalPackageUnusable -> "local package unusable: ${reason ?: "unknown reason"}"
        is UpdateProblem.ReleaseNotPublished -> "release not published: $tag"
        UpdateProblem.ReleaseNotOffered -> "release not offered"
        is UpdateProblem.DaemonFailed -> "updaterd fault: ${fault ?: "unknown fault"}"
        is UpdateProblem.DaemonUnavailable -> "updaterd unavailable: ${reason ?: "unknown reason"}"
        is UpdateProblem.EngineFailed -> "update_engine error ${code.value}"
        is UpdateProblem.EngineRefused -> "update_engine refused: $cause"
        UpdateProblem.EngineStopped -> "update_engine stopped during the run"
        UpdateProblem.AppFailed -> "this app failed, see its log"
    }

private val HostReport.technicalSummary: String
    get() = "$address (${
        when (answer) {
            is HostAnswer.Status -> "HTTP ${answer.code}"
            is HostAnswer.Failure -> answer.failure?.name ?: "unknown failure"
            is HostAnswer.RetryLater -> "HTTP ${answer.status}, retry after ${answer.retryAfterSeconds} s"
            is HostAnswer.RateLimited ->
                "HTTP ${answer.status}, rate limited${answer.retryAfterSeconds?.let { ", retry after $it s" }.orEmpty()}"
        }
    })"
