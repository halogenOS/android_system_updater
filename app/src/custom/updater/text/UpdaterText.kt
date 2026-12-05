// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.text

import android.content.Context
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.text.format.Formatter
import custom.updater.R
import custom.updater.install.InstallCannotStart
import custom.updater.install.InstallStep
import custom.updater.install.NetworkPauseReason
import custom.updater.problem.UpdateProblem
import custom.updater.record.CheckSchedule
import custom.updater.release.BuildKind
import custom.updater.release.ByteCount
import custom.updater.release.UpdateChannel
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

fun Context.formatBytes(count: ByteCount): String = Formatter.formatFileSize(this, count.bytes)

fun Context.formatAmount(done: ByteCount, total: ByteCount): String =
    getString(R.string.amount_of, formatBytes(done), formatBytes(total))

fun formatDate(date: LocalDate): String = date.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))

fun formatDate(instant: Instant): String = formatDate(instant.atZone(ZoneId.systemDefault()).toLocalDate())

fun Context.formatTimeOfDay(time: LocalTime): String =
    DateFormat.getTimeFormat(this).format(
        java.util.Date.from(ZonedDateTime.now().with(time).toInstant()),
    )

fun Context.formatMoment(instant: Instant): String {
    val moment = instant.atZone(ZoneId.systemDefault())
    val today = LocalDate.now(moment.zone)
    val time = formatTimeOfDay(moment.toLocalTime())
    return when (moment.toLocalDate()) {
        today -> getString(R.string.last_checked_today, time)
        today.minusDays(1) -> getString(R.string.last_checked_yesterday, time)
        else -> DateUtils.formatDateTime(
            this,
            instant.toEpochMilli(),
            DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH,
        )
    }
}

fun Context.formatTimeLeft(left: Duration): String {
    val minutes = left.toMinutes()
    return when {
        minutes < 1 -> getString(R.string.time_left_under_minute)
        minutes < 60 -> getString(R.string.time_left_minutes, minutes.toInt())
        left.toMinutesPart() == 0 -> getString(R.string.time_left_hours_only, left.toHours().toInt())
        else -> getString(R.string.time_left_hours, left.toHours().toInt(), left.toMinutesPart())
    }
}

fun Context.formatKindTag(kind: BuildKind): String = getString(
    when (kind) {
        BuildKind.TEST -> R.string.tag_test
        BuildKind.RELEASE_CANDIDATE -> R.string.tag_release_candidate
        BuildKind.RELEASE -> R.string.tag_release
    },
)

fun Context.formatSettingsSummary(channel: UpdateChannel, schedule: CheckSchedule): String = getString(
    R.string.settings_summary,
    getString(
        when (channel) {
            UpdateChannel.TEST -> R.string.settings_summary_channel_test
            UpdateChannel.RELEASE_CANDIDATE -> R.string.settings_summary_channel_release_candidate
            UpdateChannel.RELEASE -> R.string.settings_summary_channel_release
        },
    ),
    getString(
        when (schedule) {
            CheckSchedule.DAILY -> R.string.settings_summary_checks_daily
            CheckSchedule.WEEKLY -> R.string.settings_summary_checks_weekly
            CheckSchedule.OFF -> R.string.settings_summary_checks_off
        },
    ),
)

fun Context.formatProblem(problem: UpdateProblem): String = when (problem) {
    is UpdateProblem.HostUnreachable -> getString(R.string.problem_host_unreachable, problem.report.host)
    is UpdateProblem.HostRefused -> getString(R.string.problem_host_refused, problem.report.host)
    is UpdateProblem.HostSentOtherBytes -> getString(R.string.problem_host_other_bytes, problem.report.host)
    is UpdateProblem.StoredPieceDiffers -> getString(R.string.problem_stored_piece)
    is UpdateProblem.StorageNeeded -> getString(R.string.problem_storage_needed, formatBytes(problem.missing))
    is UpdateProblem.ReleaseUnusable -> getString(R.string.problem_release_unusable)
    is UpdateProblem.ReleaseNotPublished -> getString(R.string.problem_release_not_published)
    UpdateProblem.ReleaseNotOffered -> getString(R.string.problem_release_not_offered)
    is UpdateProblem.DaemonFailed -> getString(R.string.problem_daemon_failed)
    is UpdateProblem.DaemonUnavailable -> getString(R.string.problem_daemon_unavailable)
    is UpdateProblem.EngineFailed -> getString(R.string.problem_engine_failed, problem.code.value)
    is UpdateProblem.EngineRefused -> getString(R.string.problem_engine_refused)
    UpdateProblem.EngineStopped -> getString(R.string.problem_engine_stopped)
}

fun Context.formatCannotStart(reason: InstallCannotStart): String = getString(
    when (reason) {
        InstallCannotStart.ANOTHER_INSTALL_RUNS -> R.string.busy_another_install
        InstallCannotStart.UPDATE_WAITS_FOR_RESTART -> R.string.busy_waits_for_restart
        InstallCannotStart.PREVIOUS_UPDATE_FINISHING -> R.string.busy_previous_update_finishing
        InstallCannotStart.ENGINE_NOT_CONNECTED -> R.string.busy_engine_not_connected
    },
)

fun Context.formatNetworkPause(reason: NetworkPauseReason): String = getString(
    when (reason) {
        NetworkPauseReason.NEEDS_MOBILE_DATA_CONSENT -> R.string.paused_mobile_data
        NetworkPauseReason.NEEDS_UNMETERED_NETWORK -> R.string.paused_wifi_needed
    },
)

fun InstallStep.labelRes(finished: Boolean): Int = when (this) {
    InstallStep.CHECKING -> if (finished) R.string.step_checked else R.string.step_checking
    InstallStep.WRITING -> R.string.step_writing
    InstallStep.VERIFYING -> R.string.step_verifying
    InstallStep.FINISHING -> R.string.step_finishing
}
