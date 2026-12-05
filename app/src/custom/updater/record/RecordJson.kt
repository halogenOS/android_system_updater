// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import android.util.Log
import custom.updater.release.ByteCount
import custom.updater.release.OfferedRelease
import custom.updater.release.ReleaseTag
import custom.updater.release.RunningBuild
import custom.updater.release.UpdateChannel
import java.time.Instant
import java.time.LocalDate
import java.time.format.DateTimeParseException
import org.json.JSONException
import org.json.JSONObject

private const val TAG = "RecordJson"

private object RecordKey {
    const val CHANNEL = "channel"
    const val CHECK_SCHEDULE = "checkSchedule"
    const val MOBILE_DATA_POLICY = "mobileDataPolicy"
    const val INSTALL_SCHEDULE = "installSchedule"
    const val LAST_CHECKED_AT = "lastCheckedAtMillis"
    const val NIGHT_INSTALL_TAG = "scheduledNightInstallTag"
    const val NIGHT_RESTART = "scheduledNightRestart"
    const val ATTEMPT = "attempt"
}

private object AttemptKey {
    const val TARGET = "target"
    const val FROM_BUILD = "fromBuild"
    const val FROM_BUILD_TIME = "fromBuildTimeMillis"
    const val ORIGIN = "origin"
    const val STARTED_AT = "startedAtMillis"
    const val PAYLOAD_FILE_HASH = "payloadFileHashBase64"
    const val APPLIED_AT = "appliedAtMillis"
    const val LAST_PROBLEM = "lastProblem"
    const val ROLLED_BACK_NOTIFIED = "rolledBackNotified"
    const val SUSPENDED_IN_ENGINE = "suspendedInEngine"
}

private object TargetKey {
    const val TAG = "tag"
    const val PUBLISHED_AT = "publishedAtMillis"
    const val NOTES = "notes"
    const val SECURITY_PATCH = "securityPatch"
    const val FULL_SIZE = "fullSize"
    const val DOWNLOAD_SIZE = "downloadSize"
}

private val UpdateChannel.stored: String
    get() = when (this) {
        UpdateChannel.TEST -> "TEST"
        UpdateChannel.RELEASE_CANDIDATE -> "RELEASE_CANDIDATE"
        UpdateChannel.RELEASE -> "RELEASE"
    }

private val CheckSchedule.stored: String
    get() = when (this) {
        CheckSchedule.DAILY -> "DAILY"
        CheckSchedule.WEEKLY -> "WEEKLY"
        CheckSchedule.OFF -> "OFF"
    }

private val MobileDataPolicy.stored: String
    get() = when (this) {
        MobileDataPolicy.ASK -> "ASK"
        MobileDataPolicy.ALWAYS -> "ALWAYS"
        MobileDataPolicy.NEVER -> "NEVER"
    }

private val InstallSchedule.stored: String
    get() = when (this) {
        InstallSchedule.RIGHT_AWAY -> "RIGHT_AWAY"
        InstallSchedule.AT_NIGHT -> "AT_NIGHT"
    }

private val InstallOrigin.stored: String
    get() = when (this) {
        InstallOrigin.PERSON -> "PERSON"
        InstallOrigin.AUTOMATIC -> "AUTOMATIC"
        InstallOrigin.NIGHT -> "NIGHT"
    }

internal fun encodeRecord(record: UpdaterRecord): String = JSONObject().apply {
    record.chosenChannel?.let { put(RecordKey.CHANNEL, it.stored) }
    put(RecordKey.CHECK_SCHEDULE, record.checkSchedule.stored)
    put(RecordKey.MOBILE_DATA_POLICY, record.mobileDataPolicy.stored)
    put(RecordKey.INSTALL_SCHEDULE, record.installSchedule.stored)
    record.lastCheckedAt?.let { put(RecordKey.LAST_CHECKED_AT, it.toEpochMilli()) }
    record.scheduledNightInstallTag?.let { put(RecordKey.NIGHT_INSTALL_TAG, it.text) }
    put(RecordKey.NIGHT_RESTART, record.scheduledNightRestart)
    record.attempt?.let { put(RecordKey.ATTEMPT, encodeAttempt(it)) }
}.toString()

private fun encodeAttempt(attempt: InstallAttempt): JSONObject = JSONObject().apply {
    put(AttemptKey.TARGET, encodeTarget(attempt.target))
    put(AttemptKey.FROM_BUILD, attempt.from.name)
    put(AttemptKey.FROM_BUILD_TIME, attempt.from.builtAt.toEpochMilli())
    attempt.origin?.let { put(AttemptKey.ORIGIN, it.stored) }
    put(AttemptKey.STARTED_AT, attempt.startedAt.toEpochMilli())
    attempt.payloadFileHashBase64?.let { put(AttemptKey.PAYLOAD_FILE_HASH, it) }
    attempt.appliedAt?.let { put(AttemptKey.APPLIED_AT, it.toEpochMilli()) }
    attempt.lastProblem?.let { put(AttemptKey.LAST_PROBLEM, encodeProblem(it)) }
    put(AttemptKey.ROLLED_BACK_NOTIFIED, attempt.rolledBackNotified)
    put(AttemptKey.SUSPENDED_IN_ENGINE, attempt.suspendedInEngine)
}

private fun encodeTarget(target: OfferedRelease): JSONObject = JSONObject().apply {
    put(TargetKey.TAG, target.tag.text)
    put(TargetKey.PUBLISHED_AT, target.publishedAt.toEpochMilli())
    put(TargetKey.NOTES, target.notes)
    target.securityPatch?.let { put(TargetKey.SECURITY_PATCH, it.toString()) }
    put(TargetKey.FULL_SIZE, target.fullSize.bytes)
    put(TargetKey.DOWNLOAD_SIZE, target.downloadSize.bytes)
}

internal fun decodeRecord(text: String): UpdaterRecord {
    val json = try {
        JSONObject(text)
    } catch (malformed: JSONException) {
        Log.e(TAG, "the record is not JSON, the defaults apply", malformed)
        return UpdaterRecord()
    }
    val defaults = UpdaterRecord()
    return UpdaterRecord(
        chosenChannel = json.readStored(RecordKey.CHANNEL, UpdateChannel.entries) { it.stored },
        checkSchedule = json.readStored(RecordKey.CHECK_SCHEDULE, CheckSchedule.entries) { it.stored }
            ?: defaults.checkSchedule,
        mobileDataPolicy = json.readStored(RecordKey.MOBILE_DATA_POLICY, MobileDataPolicy.entries) { it.stored }
            ?: defaults.mobileDataPolicy,
        installSchedule = json.readStored(RecordKey.INSTALL_SCHEDULE, InstallSchedule.entries) { it.stored }
            ?: defaults.installSchedule,
        lastCheckedAt = json.readInstant(RecordKey.LAST_CHECKED_AT),
        scheduledNightInstallTag = json.readString(RecordKey.NIGHT_INSTALL_TAG)?.let(ReleaseTag::parse),
        scheduledNightRestart = json.optBoolean(RecordKey.NIGHT_RESTART, defaults.scheduledNightRestart),
        attempt = json.optJSONObject(RecordKey.ATTEMPT)?.let(::decodeAttempt),
    )
}

private fun decodeAttempt(json: JSONObject): InstallAttempt? {
    val target = json.optJSONObject(AttemptKey.TARGET)?.let(::decodeTarget)
    val fromName = json.readString(AttemptKey.FROM_BUILD)
    val fromBuiltAt = json.readInstant(AttemptKey.FROM_BUILD_TIME)
    val startedAt = json.readInstant(AttemptKey.STARTED_AT)
    if (target == null || fromName == null || fromBuiltAt == null || startedAt == null) {
        Log.w(TAG, "the stored install attempt lacks its target, its start or the build it started from")
        return null
    }
    return InstallAttempt(
        target = target,
        from = RunningBuild(name = fromName, builtAt = fromBuiltAt),
        origin = json.readStored(AttemptKey.ORIGIN, InstallOrigin.entries) { it.stored },
        startedAt = startedAt,
        payloadFileHashBase64 = json.readString(AttemptKey.PAYLOAD_FILE_HASH),
        appliedAt = json.readInstant(AttemptKey.APPLIED_AT),
        lastProblem = json.optJSONObject(AttemptKey.LAST_PROBLEM)?.let(::decodeProblem),
        rolledBackNotified = json.readBoolean(AttemptKey.ROLLED_BACK_NOTIFIED) ?: false,
        suspendedInEngine = json.readBoolean(AttemptKey.SUSPENDED_IN_ENGINE) ?: false,
    )
}

private fun decodeTarget(json: JSONObject): OfferedRelease? {
    val tag = json.readString(TargetKey.TAG)?.let(ReleaseTag::parse)
    val publishedAt = json.readInstant(TargetKey.PUBLISHED_AT)
    val fullSize = json.readLong(TargetKey.FULL_SIZE)?.takeIf { it >= 0 }
    val downloadSize = json.readLong(TargetKey.DOWNLOAD_SIZE)?.takeIf { it >= 0 }
    if (tag == null || publishedAt == null || fullSize == null || downloadSize == null) return null
    return OfferedRelease(
        tag = tag,
        publishedAt = publishedAt,
        notes = json.readString(TargetKey.NOTES).orEmpty(),
        securityPatch = json.readString(TargetKey.SECURITY_PATCH)?.let(::parseDate),
        fullSize = ByteCount(fullSize),
        downloadSize = ByteCount(downloadSize),
    )
}

private fun parseDate(text: String): LocalDate? =
    try {
        LocalDate.parse(text)
    } catch (malformed: DateTimeParseException) {
        Log.w(TAG, "the stored date $text is not a date", malformed)
        null
    }

internal fun JSONObject.readString(key: String): String? = if (has(key) && !isNull(key)) optString(key) else null

internal fun JSONObject.readLong(key: String): Long? =
    when (val value = opt(key)) {
        is Long -> value
        is Int -> value.toLong()
        else -> null
    }

private fun JSONObject.readBoolean(key: String): Boolean? = opt(key) as? Boolean

private fun JSONObject.readInstant(key: String): Instant? = readLong(key)?.let(Instant::ofEpochMilli)

internal fun <E> JSONObject.readStored(key: String, entries: List<E>, stored: (E) -> String): E? =
    readString(key)?.let { text -> entries.firstOrNull { stored(it) == text } }
