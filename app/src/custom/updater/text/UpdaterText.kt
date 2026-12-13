// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.text

import android.content.Context
import android.icu.text.ListFormatter
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.text.format.Formatter
import custom.updater.R
import custom.updater.daemon.CheckStage
import custom.updater.install.InstallCannotStart
import custom.updater.install.InstallStep
import custom.updater.install.InstallTransfer
import custom.updater.install.NetworkPauseReason
import custom.updater.problem.DaemonFault
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.HostTrouble
import custom.updater.problem.NextStep
import custom.updater.problem.UpdateProblem
import custom.updater.problem.localNextStep
import custom.updater.problem.nextStep
import custom.updater.record.CheckSchedule
import custom.updater.release.BuildKind
import custom.updater.release.ByteCount
import custom.updater.release.InvalidReason
import custom.updater.release.LocalPackageReason
import custom.updater.release.StockHost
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

fun formatHostList(hosts: List<StockHost>): String {
    require(hosts.isNotEmpty()) { "host list must not be empty" }
    return ListFormatter.getInstance().format(hosts.map(StockHost::value))
}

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

fun Context.formatSettingsSummary(
    channel: UpdateChannel,
    automaticUpdatesEnabled: Boolean,
    schedule: CheckSchedule,
): String = getString(
    R.string.settings_summary,
    getString(
        when (channel) {
            UpdateChannel.TEST -> R.string.settings_summary_channel_test
            UpdateChannel.RELEASE_CANDIDATE -> R.string.settings_summary_channel_release_candidate
            UpdateChannel.RELEASE -> R.string.settings_summary_channel_release
        },
    ),
    getString(
        if (!automaticUpdatesEnabled) {
            R.string.settings_summary_automatic_off
        } else {
            when (schedule) {
                CheckSchedule.DAILY -> R.string.settings_summary_checks_daily
                CheckSchedule.WEEKLY -> R.string.settings_summary_checks_weekly
            }
        },
    ),
)

fun Context.formatProblem(problem: UpdateProblem): String =
    getString(R.string.problem_with_next_step, formatProblemCause(problem), formatNextStep(problem.nextStep))

fun Context.formatLocalProblem(problem: UpdateProblem): String =
    getString(R.string.problem_with_next_step, formatProblemCause(problem), formatNextStep(problem.localNextStep))

private fun Context.formatProblemCause(problem: UpdateProblem): String = when (problem) {
    is UpdateProblem.OfHost -> formatHostTrouble(problem.trouble, problem.report.host)
    is UpdateProblem.HostConsentRequired -> getString(R.string.problem_firmware_host_consent_required, problem.host.value)
    is UpdateProblem.StoredPieceDiffers -> getString(R.string.problem_stored_piece)
    is UpdateProblem.StorageNeeded -> getString(R.string.problem_storage_needed, formatBytes(problem.missing))
    is UpdateProblem.ReleaseUnusable -> getString(problem.reason.causeRes)
    is UpdateProblem.LocalPackageUnusable -> formatLocalPackageReason(problem.reason)
    is UpdateProblem.ReleaseNotPublished -> getString(R.string.problem_release_not_published)
    UpdateProblem.ReleaseNotOffered -> getString(R.string.problem_release_not_offered)
    is UpdateProblem.DaemonFailed -> getString(problem.fault.causeRes)
    is UpdateProblem.DaemonUnavailable -> getString(problem.reason.causeRes)
    is UpdateProblem.EngineFailed -> getString(R.string.problem_engine_failed, problem.code.value)
    is UpdateProblem.EngineRefused -> getString(R.string.problem_engine_refused)
    UpdateProblem.EngineStopped -> getString(R.string.problem_engine_stopped)
    UpdateProblem.AppFailed -> getString(R.string.problem_app_failed)
}

private fun Context.formatHostTrouble(trouble: HostTrouble, host: String): String = when (trouble) {
    HostTrouble.RateLimited -> getString(R.string.problem_host_rate_limited, host)
    HostTrouble.NotFound -> getString(R.string.problem_host_not_found, host)
    HostTrouble.AccessDenied -> getString(R.string.problem_host_access_denied, host)
    is HostTrouble.ServerFailed -> getString(R.string.problem_host_server_failed, host, trouble.status)
    is HostTrouble.OtherStatus -> getString(R.string.problem_host_other_status, host, trouble.status)
    HostTrouble.NoConnection -> getString(R.string.problem_host_no_connection, host)
    HostTrouble.ConnectionBroke -> getString(R.string.problem_host_connection_broke, host)
    HostTrouble.NotTrusted -> getString(R.string.problem_host_not_trusted, host)
    HostTrouble.OtherBytes -> getString(R.string.problem_host_other_bytes, host)
    HostTrouble.OtherRange -> getString(R.string.problem_host_other_range, host)
    HostTrouble.Unreadable -> getString(R.string.problem_host_unreadable, host)
    HostTrouble.Unknown -> getString(R.string.problem_host_unknown, host)
}

private val InvalidReason?.causeRes: Int
    get() = when (this) {
        InvalidReason.UNREADABLE -> R.string.problem_release_unreadable
        InvalidReason.DEVICE_DIFFERS -> R.string.problem_release_device_differs
        InvalidReason.PATCH_LEVEL_UNREADABLE -> R.string.problem_release_patch_level_unreadable
        InvalidReason.TOO_LARGE -> R.string.problem_release_too_large
        InvalidReason.METADATA_DIFFERS -> R.string.problem_release_metadata_differs
        InvalidReason.FILE_WITHOUT_SOURCE -> R.string.problem_release_file_without_source
        InvalidReason.OPERATION_DIFFERS -> R.string.problem_release_operation_differs
        InvalidReason.IMAGE_UNBUILDABLE -> R.string.problem_release_image_unbuildable
        InvalidReason.STOCK_FIRMWARE_UNREADABLE -> R.string.problem_release_stock_firmware_unreadable
        null -> R.string.problem_release_unusable
    }

fun Context.formatLocalPackageReason(reason: LocalPackageReason?): String = getString(
    when (reason) {
        LocalPackageReason.CANNOT_OPEN -> R.string.problem_local_cannot_open
        LocalPackageReason.NOT_SEEKABLE -> R.string.problem_local_not_seekable
        LocalPackageReason.INVALID_URL -> R.string.problem_url_invalid_url
        LocalPackageReason.RANGE_NOT_SUPPORTED -> R.string.problem_url_range_not_supported
        LocalPackageReason.INVALID_ARCHIVE -> R.string.problem_local_invalid_archive
        LocalPackageReason.MISSING_PAYLOAD -> R.string.problem_local_missing_payload
        LocalPackageReason.PAYLOAD_COMPRESSED -> R.string.problem_local_payload_compressed
        LocalPackageReason.MISSING_PROPERTIES -> R.string.problem_local_missing_properties
        LocalPackageReason.MISSING_METADATA -> R.string.problem_local_missing_metadata
        LocalPackageReason.INCOMPLETE_METADATA -> R.string.problem_local_incomplete_metadata
        LocalPackageReason.NOT_AB_PACKAGE -> R.string.problem_local_not_ab_package
        LocalPackageReason.DEVICE_DIFFERS -> R.string.problem_local_device_differs
        LocalPackageReason.BUILD_DIFFERS -> R.string.problem_local_build_differs
        LocalPackageReason.OLDER_THAN_RUNNING -> R.string.problem_local_older_than_running
        LocalPackageReason.PACKAGE_CHANGED -> R.string.problem_local_package_changed
        null -> R.string.problem_local_unusable
    },
)

private val DaemonFault?.causeRes: Int
    get() = when (this) {
        DaemonFault.NO_RELEASE_REPOSITORY -> R.string.problem_daemon_no_release_repository
        DaemonFault.RUNNING_BUILD_UNREADABLE -> R.string.problem_daemon_running_build_unreadable
        DaemonFault.STORAGE_FAILS -> R.string.problem_daemon_storage_fails
        DaemonFault.SERVING_FAILS -> R.string.problem_daemon_serving_fails
        DaemonFault.TLS_SETUP_FAILS -> R.string.problem_daemon_tls_setup_fails
        DaemonFault.LOCAL_COPY_UNREADABLE -> R.string.problem_daemon_local_copy_unreadable
        DaemonFault.UPDATE_KEYS_UNREADABLE -> R.string.problem_daemon_update_keys_unreadable
        DaemonFault.TRUSTED_CERTIFICATES_UNREADABLE -> R.string.problem_daemon_trusted_certificates_unreadable
        null -> R.string.problem_daemon_fault_unknown
    }

private val DaemonUnreachable?.causeRes: Int
    get() = when (this) {
        DaemonUnreachable.NOT_STARTED -> R.string.problem_daemon_not_started
        DaemonUnreachable.FIND_REFUSED -> R.string.problem_daemon_find_refused
        DaemonUnreachable.ENDED_DURING_CALL -> R.string.problem_daemon_ended_during_call
        DaemonUnreachable.CALL_FAILED -> R.string.problem_daemon_call_failed
        DaemonUnreachable.CALL_REFUSED -> R.string.problem_daemon_call_refused
        DaemonUnreachable.ANSWER_UNKNOWN -> R.string.problem_daemon_answer_unknown
        DaemonUnreachable.PAYLOAD_NOT_OPEN -> R.string.problem_daemon_payload_not_open
        null -> R.string.problem_daemon_unreachable
    }

private fun Context.formatNextStep(step: NextStep): String = when (step) {
    NextStep.TryAgain -> getString(R.string.next_step_try_again)
    NextStep.CheckConnection -> getString(R.string.next_step_check_connection)
    NextStep.TryAgainLater -> getString(R.string.next_step_try_again_later)
    is NextStep.TryAgainAfter ->
        resources.getQuantityString(R.plurals.next_step_try_again_after_minutes, step.minutes, step.minutes)
    NextStep.CheckDateAndNetwork -> getString(R.string.next_step_check_date_and_network)
    NextStep.ApproveFirmwareHost -> getString(R.string.next_step_approve_firmware_host)
    NextStep.FreeStorage -> getString(R.string.next_step_free_storage)
    NextStep.CheckAgain -> getString(R.string.next_step_check_again)
    NextStep.WaitForNextBuild -> getString(R.string.next_step_wait_for_next_build)
    NextStep.RestartPhone -> getString(R.string.next_step_restart_phone)
    NextStep.ReportProblem -> getString(R.string.next_step_report_problem)
    NextStep.ResumeInstall -> getString(R.string.next_step_resume_install)
    NextStep.ChooseAnotherFile -> getString(R.string.next_step_choose_another_file)
    NextStep.ReselectLocalFile -> getString(R.string.next_step_reselect_local_file)
}

fun Context.formatCheckStage(stage: CheckStage): String = when (stage) {
    CheckStage.Connecting -> getString(R.string.check_stage_connecting)
    is CheckStage.ListingReleases -> getString(R.string.check_stage_listing_releases, stage.page, stage.host)
    is CheckStage.ReadingRelease -> getString(R.string.check_stage_reading_release, stage.tag.text)
    is CheckStage.IndexingRunningSlot ->
        getString(R.string.check_stage_indexing_running_slot, stage.indexed, stage.total)
}

fun Context.formatCannotStart(reason: InstallCannotStart): String = getString(
    when (reason) {
        InstallCannotStart.ANOTHER_INSTALL_RUNS -> R.string.busy_another_install
        InstallCannotStart.UPDATE_WAITS_FOR_RESTART -> R.string.busy_waits_for_restart
        InstallCannotStart.PREVIOUS_UPDATE_FINISHING -> R.string.busy_previous_update_finishing
        InstallCannotStart.ENGINE_NOT_CONNECTED -> R.string.busy_engine_not_connected
        InstallCannotStart.IN_APP_UPDATES_UNAVAILABLE -> R.string.in_app_updates_unavailable_this_text
    },
)

fun Context.formatNetworkPause(reason: NetworkPauseReason): String = getString(
    when (reason) {
        NetworkPauseReason.NEEDS_MOBILE_DATA_CONSENT -> R.string.paused_mobile_data
        NetworkPauseReason.NEEDS_UNMETERED_NETWORK -> R.string.paused_wifi_needed
    },
)

fun InstallStep.labelRes(finished: Boolean, transfer: InstallTransfer): Int = when (this) {
    InstallStep.CHECKING -> if (finished) R.string.step_checked else R.string.step_checking
    InstallStep.WRITING -> when (transfer) {
        InstallTransfer.STREAMED -> R.string.step_writing
        InstallTransfer.LOCAL -> R.string.step_installing_local
    }
    InstallStep.VERIFYING -> R.string.step_verifying
    InstallStep.FINISHING -> R.string.step_finishing
}
