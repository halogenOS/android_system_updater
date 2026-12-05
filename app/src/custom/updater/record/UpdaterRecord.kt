// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import custom.updater.problem.UpdateProblem
import custom.updater.release.OfferedRelease
import custom.updater.release.ReleaseTag
import custom.updater.release.RunningBuild
import custom.updater.release.UpdateChannel
import java.time.Duration
import java.time.Instant

enum class CheckSchedule(val interval: Duration?) {
    DAILY(Duration.ofDays(1)),
    WEEKLY(Duration.ofDays(7)),
    OFF(null),
}

enum class MobileDataPolicy {
    ASK,
    ALWAYS,
    NEVER,
}

enum class InstallSchedule {
    RIGHT_AWAY,
    AT_NIGHT,
}

enum class InstallOrigin {
    PERSON,
    AUTOMATIC,
    NIGHT,
}

data class InstallAttempt(
    val target: OfferedRelease,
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
    val checkSchedule: CheckSchedule = CheckSchedule.DAILY,
    val mobileDataPolicy: MobileDataPolicy = MobileDataPolicy.ASK,
    val installSchedule: InstallSchedule = InstallSchedule.AT_NIGHT,
    val lastCheckedAt: Instant? = null,
    val scheduledNightInstallTag: ReleaseTag? = null,
    val scheduledNightRestart: Boolean = false,
    val attempt: InstallAttempt? = null,
) {
    val channel: UpdateChannel
        get() = chosenChannel ?: UpdateChannel.RELEASE
}
