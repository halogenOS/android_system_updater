// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import android.util.Log
import custom.updater.problem.withOriginOnlyAddress
import custom.updater.release.ByteCount
import custom.updater.release.InstallTarget
import custom.updater.release.OfferedRelease
import custom.updater.release.ReleaseTag
import custom.updater.release.RunningBuild
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import java.time.Instant
import java.time.LocalDate
import java.time.format.DateTimeParseException
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

private const val TAG = "RecordJson"
private const val LEGACY_CHECK_SCHEDULE_OFF = "OFF"

private object RecordKey {
    const val CHANNEL = "channel"
    const val AUTOMATIC_UPDATES_ENABLED = "automaticUpdatesEnabled"
    const val CHECK_SCHEDULE = "checkSchedule"
    const val MOBILE_DATA_POLICY = "mobileDataPolicy"
    const val INSTALL_SCHEDULE = "installSchedule"
    const val LAST_CHECKED_AT = "lastCheckedAtMillis"
    const val NIGHT_INSTALL_TAG = "scheduledNightInstallTag"
    const val NIGHT_INSTALL_ORIGIN = "scheduledNightInstallOrigin"
    const val NIGHT_RESTART = "scheduledNightRestart"
    const val NIGHT_RESTART_ORIGIN = "scheduledNightRestartOrigin"
    const val ATTEMPT = "attempt"
    const val CONSENTED_STOCK_HOSTS = "consentedStockHosts"
}

private object AttemptKey {
    const val TARGET = "target"
    const val FROM_BUILD = "fromBuild"
    const val FROM_BUILD_TIME = "fromBuildTimeMillis"
    const val FROM_SLOT_SUFFIX = "fromSlotSuffix"
    const val ORIGIN = "origin"
    const val STARTED_AT = "startedAtMillis"
    const val PAYLOAD_FILE_HASH = "payloadFileHashBase64"
    const val APPLIED_AT = "appliedAtMillis"
    const val LAST_PROBLEM = "lastProblem"
    const val ROLLED_BACK_NOTIFIED = "rolledBackNotified"
    const val SUSPENDED_IN_ENGINE = "suspendedInEngine"
}

private object TargetKey {
    const val TARGET_KIND = "targetKind"
    const val TAG = "tag"
    const val PUBLISHED_AT = "publishedAtMillis"
    const val NOTES = "notes"
    const val SECURITY_PATCH = "securityPatch"
    const val FULL_SIZE = "fullSize"
    const val DOWNLOAD_SIZE = "downloadSize"
    const val STOCK_FIRMWARE_HOSTS = "stockFirmwareHosts"
    const val DISPLAY_NAME = "displayName"
    const val HOST = "host"
    const val DEVICE = "device"
    const val POST_BUILD = "postBuild"
    const val BUILT_AT = "builtAtMillis"
    const val PAYLOAD_SIZE = "payloadSize"
}

private enum class TargetKind(val stored: String) {
    PUBLISHED("PUBLISHED"),
    LOCAL("LOCAL"),
    REMOTE("REMOTE"),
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
    }

private val MobileDataPolicy.stored: String
    get() = when (this) {
        MobileDataPolicy.ASK -> "ASK"
        MobileDataPolicy.ALWAYS -> "ALWAYS"
        MobileDataPolicy.NEVER -> "NEVER"
    }

private val InstallSchedule.stored: String
    get() = when (this) {
        InstallSchedule.NOTIFY_ONLY -> "NOTIFY_ONLY"
        InstallSchedule.AT_NIGHT -> "AT_NIGHT"
        InstallSchedule.RIGHT_AWAY -> "RIGHT_AWAY"
    }

private val InstallOrigin.stored: String
    get() = when (this) {
        InstallOrigin.PERSON -> "PERSON"
        InstallOrigin.AUTOMATIC -> "AUTOMATIC"
        InstallOrigin.NIGHT -> "NIGHT"
        InstallOrigin.AUTOMATIC_NIGHT -> "AUTOMATIC_NIGHT"
    }

private val ScheduleOrigin.stored: String
    get() = when (this) {
        ScheduleOrigin.PERSON -> "PERSON"
        ScheduleOrigin.AUTOMATIC -> "AUTOMATIC"
    }

internal fun encodeRecord(record: UpdaterRecord): String = JSONObject().apply {
    record.chosenChannel?.let { put(RecordKey.CHANNEL, it.stored) }
    put(RecordKey.AUTOMATIC_UPDATES_ENABLED, record.automaticUpdatesEnabled)
    put(RecordKey.CHECK_SCHEDULE, record.checkSchedule.stored)
    put(RecordKey.MOBILE_DATA_POLICY, record.mobileDataPolicy.stored)
    put(RecordKey.INSTALL_SCHEDULE, record.installSchedule.stored)
    record.lastCheckedAt?.let { put(RecordKey.LAST_CHECKED_AT, it.toEpochMilli()) }
    record.scheduledNightInstall?.let {
        put(RecordKey.NIGHT_INSTALL_TAG, it.tag.text)
        put(RecordKey.NIGHT_INSTALL_ORIGIN, it.origin.stored)
    }
    record.scheduledNightRestart?.let { put(RecordKey.NIGHT_RESTART_ORIGIN, it.stored) }
    record.attempt?.let { put(RecordKey.ATTEMPT, encodeAttempt(it)) }
    put(RecordKey.CONSENTED_STOCK_HOSTS, JSONArray(record.consentedStockHosts.sorted().map(StockHost::value)))
}.toString()

private fun encodeAttempt(attempt: InstallAttempt): JSONObject = JSONObject().apply {
    put(AttemptKey.TARGET, encodeTarget(attempt.target))
    put(AttemptKey.FROM_BUILD, attempt.from.name)
    put(AttemptKey.FROM_BUILD_TIME, attempt.from.builtAt.toEpochMilli())
    attempt.from.slotSuffix?.let { put(AttemptKey.FROM_SLOT_SUFFIX, it) }
    attempt.origin?.let { put(AttemptKey.ORIGIN, it.stored) }
    put(AttemptKey.STARTED_AT, attempt.startedAt.toEpochMilli())
    attempt.payloadFileHashBase64?.let { put(AttemptKey.PAYLOAD_FILE_HASH, it) }
    attempt.appliedAt?.let { put(AttemptKey.APPLIED_AT, it.toEpochMilli()) }
    attempt.lastProblem?.let { problem ->
        val sanitized = if (attempt.target is InstallTarget.RemotePackage) {
            problem.withOriginOnlyAddress()
        } else {
            problem
        }
        put(AttemptKey.LAST_PROBLEM, encodeProblem(sanitized))
    }
    put(AttemptKey.ROLLED_BACK_NOTIFIED, attempt.rolledBackNotified)
    put(AttemptKey.SUSPENDED_IN_ENGINE, attempt.suspendedInEngine)
}

private fun encodeTarget(target: InstallTarget): JSONObject = JSONObject().apply {
    when (target) {
        is InstallTarget.Published -> {
            val release = target.release
            put(TargetKey.TARGET_KIND, TargetKind.PUBLISHED.stored)
            put(TargetKey.TAG, release.tag.text)
            put(TargetKey.PUBLISHED_AT, release.publishedAt.toEpochMilli())
            put(TargetKey.NOTES, release.notes)
            release.securityPatch?.let { put(TargetKey.SECURITY_PATCH, it.toString()) }
            put(TargetKey.FULL_SIZE, release.fullSize.bytes)
            put(TargetKey.DOWNLOAD_SIZE, release.downloadSize.bytes)
            put(TargetKey.STOCK_FIRMWARE_HOSTS, JSONArray(release.stockFirmwareHosts.map(StockHost::value)))
        }
        is InstallTarget.LocalPackage -> {
            put(TargetKey.TARGET_KIND, TargetKind.LOCAL.stored)
            put(TargetKey.DISPLAY_NAME, target.displayName)
            target.device?.let { put(TargetKey.DEVICE, it) }
            target.postBuild?.let { put(TargetKey.POST_BUILD, it) }
            target.builtAt?.let { put(TargetKey.BUILT_AT, it.toEpochMilli()) }
            target.securityPatch?.let { put(TargetKey.SECURITY_PATCH, it.toString()) }
            put(TargetKey.PAYLOAD_SIZE, target.payloadSize.bytes)
        }
        is InstallTarget.RemotePackage -> {
            put(TargetKey.TARGET_KIND, TargetKind.REMOTE.stored)
            put(TargetKey.DISPLAY_NAME, target.displayName)
            put(TargetKey.HOST, target.host)
            target.device?.let { put(TargetKey.DEVICE, it) }
            target.postBuild?.let { put(TargetKey.POST_BUILD, it) }
            target.builtAt?.let { put(TargetKey.BUILT_AT, it.toEpochMilli()) }
            target.securityPatch?.let { put(TargetKey.SECURITY_PATCH, it.toString()) }
            put(TargetKey.PAYLOAD_SIZE, target.payloadSize.bytes)
        }
    }
}

internal fun decodeRecord(text: String): UpdaterRecord {
    val json = try {
        JSONObject(text)
    } catch (malformed: JSONException) {
        Log.e(TAG, "the record is not JSON, the defaults apply", malformed)
        return UpdaterRecord()
    }
    val defaults = UpdaterRecord()
    val legacyCheckOff = json.readString(RecordKey.CHECK_SCHEDULE) == LEGACY_CHECK_SCHEDULE_OFF
    val automaticUpdatesEnabled = json.readBoolean(RecordKey.AUTOMATIC_UPDATES_ENABLED)
        ?: if (legacyCheckOff) false else defaults.automaticUpdatesEnabled
    val scheduledNightInstall = json.readString(RecordKey.NIGHT_INSTALL_TAG)
        ?.let(ReleaseTag::parse)
        ?.let { tag ->
            val origin = json.readStored(RecordKey.NIGHT_INSTALL_ORIGIN, ScheduleOrigin.entries) { it.stored }
                ?: ScheduleOrigin.PERSON
            ScheduledNightInstall(tag, origin)
        }
    val scheduledNightRestart = json.readStored(RecordKey.NIGHT_RESTART_ORIGIN, ScheduleOrigin.entries) { it.stored }
        ?: if (json.optBoolean(RecordKey.NIGHT_RESTART, false)) ScheduleOrigin.PERSON else null
    return UpdaterRecord(
        chosenChannel = json.readStored(RecordKey.CHANNEL, UpdateChannel.entries) { it.stored },
        automaticUpdatesEnabled = automaticUpdatesEnabled,
        checkSchedule = json.readStored(RecordKey.CHECK_SCHEDULE, CheckSchedule.entries) { it.stored }
            ?: defaults.checkSchedule,
        mobileDataPolicy = json.readStored(RecordKey.MOBILE_DATA_POLICY, MobileDataPolicy.entries) { it.stored }
            ?: defaults.mobileDataPolicy,
        installSchedule = json.readStored(RecordKey.INSTALL_SCHEDULE, InstallSchedule.entries) { it.stored }
            ?: defaults.installSchedule,
        lastCheckedAt = json.readInstant(RecordKey.LAST_CHECKED_AT),
        scheduledNightInstall = scheduledNightInstall,
        scheduledNightRestart = scheduledNightRestart,
        attempt = json.optJSONObject(RecordKey.ATTEMPT)?.let(::decodeAttempt),
        consentedStockHosts = StockHost.parseList(json.readStrings(RecordKey.CONSENTED_STOCK_HOSTS)).toSet(),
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
        from = RunningBuild(
            name = fromName,
            builtAt = fromBuiltAt,
            slotSuffix = json.readString(AttemptKey.FROM_SLOT_SUFFIX),
        ),
        origin = json.readStored(AttemptKey.ORIGIN, InstallOrigin.entries) { it.stored },
        startedAt = startedAt,
        payloadFileHashBase64 = json.readString(AttemptKey.PAYLOAD_FILE_HASH),
        appliedAt = json.readInstant(AttemptKey.APPLIED_AT),
        lastProblem = json.optJSONObject(AttemptKey.LAST_PROBLEM)?.let(::decodeProblem),
        rolledBackNotified = json.readBoolean(AttemptKey.ROLLED_BACK_NOTIFIED) ?: false,
        suspendedInEngine = json.readBoolean(AttemptKey.SUSPENDED_IN_ENGINE) ?: false,
    )
}

private fun decodeTarget(json: JSONObject): InstallTarget? {
    val kindText = json.readString(TargetKey.TARGET_KIND) ?: return decodePublishedTarget(json)
    return when (TargetKind.entries.firstOrNull { it.stored == kindText }) {
        TargetKind.PUBLISHED -> decodePublishedTarget(json)
        TargetKind.LOCAL -> decodeLocalTarget(json)
        TargetKind.REMOTE -> decodeRemoteTarget(json)
        null -> null
    }
}

private fun decodePublishedTarget(json: JSONObject): InstallTarget.Published? {
    val tag = json.readString(TargetKey.TAG)?.let(ReleaseTag::parse)
    val publishedAt = json.readInstant(TargetKey.PUBLISHED_AT)
    val fullSize = json.readLong(TargetKey.FULL_SIZE)?.takeIf { it >= 0 }
    val downloadSize = json.readLong(TargetKey.DOWNLOAD_SIZE)?.takeIf { it >= 0 }
    if (tag == null || publishedAt == null || fullSize == null || downloadSize == null) return null
    return InstallTarget.Published(
        OfferedRelease(
            tag = tag,
            publishedAt = publishedAt,
            notes = json.readString(TargetKey.NOTES).orEmpty(),
            securityPatch = json.readString(TargetKey.SECURITY_PATCH)?.let(::parseDate),
            fullSize = ByteCount(fullSize),
            downloadSize = ByteCount(downloadSize),
            stockFirmwareHosts = StockHost.parseList(json.readStrings(TargetKey.STOCK_FIRMWARE_HOSTS)),
        ),
    )
}

private fun decodeLocalTarget(json: JSONObject): InstallTarget.LocalPackage? {
    val displayName = json.readString(TargetKey.DISPLAY_NAME)?.takeIf(String::isNotBlank)
    val payloadSize = json.readLong(TargetKey.PAYLOAD_SIZE)?.takeIf { it >= 0 }
    if (displayName == null || payloadSize == null) return null
    return InstallTarget.LocalPackage(
        displayName = displayName,
        device = json.readString(TargetKey.DEVICE),
        postBuild = json.readString(TargetKey.POST_BUILD),
        builtAt = json.readInstant(TargetKey.BUILT_AT),
        securityPatch = json.readString(TargetKey.SECURITY_PATCH)?.let(::parseDate),
        payloadSize = ByteCount(payloadSize),
    )
}

private fun decodeRemoteTarget(json: JSONObject): InstallTarget.RemotePackage? {
    val displayName = json.readString(TargetKey.DISPLAY_NAME)?.takeIf(String::isNotBlank)
    val host = json.readString(TargetKey.HOST)?.takeIf(String::isNotBlank)
    val payloadSize = json.readLong(TargetKey.PAYLOAD_SIZE)?.takeIf { it >= 0 }
    if (displayName == null || host == null || payloadSize == null) return null
    return InstallTarget.RemotePackage(
        displayName = displayName,
        host = host,
        device = json.readString(TargetKey.DEVICE),
        postBuild = json.readString(TargetKey.POST_BUILD),
        builtAt = json.readInstant(TargetKey.BUILT_AT),
        securityPatch = json.readString(TargetKey.SECURITY_PATCH)?.let(::parseDate),
        payloadSize = ByteCount(payloadSize),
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

private fun JSONObject.readStrings(key: String): List<String> {
    val array = optJSONArray(key) ?: return emptyList()
    return buildList(array.length()) {
        for (index in 0 until array.length()) {
            val item = array.opt(index)
            if (item is String) add(item)
        }
    }
}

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
