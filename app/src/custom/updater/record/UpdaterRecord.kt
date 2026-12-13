// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import custom.updater.problem.UpdateProblem
import custom.updater.release.InstallTarget
import custom.updater.release.ReleaseTag
import custom.updater.release.RunningBuild
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import java.time.Duration
import java.time.Instant

enum class CheckSchedule(val interval: Duration) {
    DAILY(Duration.ofDays(1)),
    WEEKLY(Duration.ofDays(7)),
}

enum class MobileDataPolicy {
    ASK,
    ALWAYS,
    NEVER,
}

enum class InstallSchedule {
    NOTIFY_ONLY,
    AT_NIGHT,
    RIGHT_AWAY,
}

enum class InstallOrigin {
    PERSON,
    AUTOMATIC,
    NIGHT,
    AUTOMATIC_NIGHT,
    ;

    val nightScheduleOrigin: ScheduleOrigin?
        get() = when (this) {
            NIGHT -> ScheduleOrigin.PERSON
            AUTOMATIC_NIGHT -> ScheduleOrigin.AUTOMATIC
            PERSON, AUTOMATIC -> null
        }
}

enum class ScheduleOrigin {
    PERSON,
    AUTOMATIC,
    ;

    val nightInstallOrigin: InstallOrigin
        get() = when (this) {
            PERSON -> InstallOrigin.NIGHT
            AUTOMATIC -> InstallOrigin.AUTOMATIC_NIGHT
        }

    fun isPermitted(automaticUpdatesEnabled: Boolean): Boolean =
        this == PERSON || automaticUpdatesEnabled
}

data class ScheduledNightInstall(
    val tag: ReleaseTag,
    val origin: ScheduleOrigin,
)

data class InstallAttempt(
    val target: InstallTarget,
    val from: RunningBuild,
    val origin: InstallOrigin?,
    val startedAt: Instant,
    val payloadFileHashBase64: String? = null,
    val appliedAt: Instant? = null,
    val lastProblem: UpdateProblem? = null,
    val rolledBackNotified: Boolean = false,
    val suspendedInEngine: Boolean = false,
)

data class UpdaterRecord(
    val chosenChannel: UpdateChannel? = null,
    val automaticUpdatesEnabled: Boolean = true,
    val checkSchedule: CheckSchedule = CheckSchedule.DAILY,
    val mobileDataPolicy: MobileDataPolicy = MobileDataPolicy.ASK,
    val installSchedule: InstallSchedule = InstallSchedule.NOTIFY_ONLY,
    val lastCheckedAt: Instant? = null,
    val scheduledNightInstall: ScheduledNightInstall? = null,
    val scheduledNightRestart: ScheduleOrigin? = null,
    val attempt: InstallAttempt? = null,
    val consentedStockHosts: Set<StockHost> = emptySet(),
) {
    val channel: UpdateChannel
        get() = chosenChannel ?: UpdateChannel.RELEASE
}
