// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.outcome

import custom.updater.check.CheckState
import custom.updater.engine.EngineStatus
import custom.updater.record.InstallAttempt
import custom.updater.release.InstallTarget
import custom.updater.release.ReleaseTag
import custom.updater.release.SystemBuild
import java.time.Instant

sealed interface RunningRelease {
    data object NotCheckedYet : RunningRelease

    data object Unpublished : RunningRelease

    data class Published(val tag: ReleaseTag) : RunningRelease
}

data class RunningFacts(
    val builtAt: Instant,
    val fingerprint: String,
    val slotSuffix: String?,
    val release: RunningRelease,
)

fun readRunningFacts(check: CheckState, system: SystemBuild): RunningFacts = RunningFacts(
    builtAt = system.builtAt,
    fingerprint = system.fingerprint,
    slotSuffix = system.slotSuffix,
    release = check.report?.let { report -> report.runningTag?.let(RunningRelease::Published) ?: RunningRelease.Unpublished }
        ?: RunningRelease.NotCheckedYet,
)

sealed interface AttemptOutcome {
    data object NoAttempt : AttemptOutcome

    data class NotApplied(val attempt: InstallAttempt) : AttemptOutcome

    data class ReadyToRestart(val attempt: InstallAttempt) : AttemptOutcome

    data class Installed(val attempt: InstallAttempt) : AttemptOutcome

    data class RolledBack(val attempt: InstallAttempt) : AttemptOutcome

    data class OtherBuildRuns(val attempt: InstallAttempt) : AttemptOutcome

    data class Undetermined(val attempt: InstallAttempt, val missing: MissingFact) : AttemptOutcome
}

enum class MissingFact {
    ENGINE_STATUS,
    RUNNING_RELEASE,
}

fun judgeAttempt(attempt: InstallAttempt?, running: RunningFacts, engineStatus: EngineStatus?): AttemptOutcome = when {
    attempt == null -> AttemptOutcome.NoAttempt
    running.builtAt == attempt.from.builtAt -> when {
        attempt.appliedAt == null -> AttemptOutcome.NotApplied(attempt)
        engineStatus == EngineStatus.UPDATED_NEED_REBOOT -> AttemptOutcome.ReadyToRestart(attempt)
        engineStatus?.holdsNoUpdate == true ->
            if (sameBuildLocalReinstallSucceeded(attempt, running)) {
                AttemptOutcome.Installed(attempt)
            } else {
                AttemptOutcome.RolledBack(attempt)
            }
        else -> AttemptOutcome.Undetermined(attempt, MissingFact.ENGINE_STATUS)
    }
    else -> when (val target = attempt.target) {
        is InstallTarget.Published -> when (val release = running.release) {
            RunningRelease.NotCheckedYet -> AttemptOutcome.Undetermined(attempt, MissingFact.RUNNING_RELEASE)
            RunningRelease.Unpublished -> AttemptOutcome.OtherBuildRuns(attempt)
            is RunningRelease.Published ->
                if (release.tag == target.release.tag) AttemptOutcome.Installed(attempt) else AttemptOutcome.OtherBuildRuns(attempt)
        }
        is InstallTarget.LocalPackage -> judgePackageTarget(target.postBuild, target.builtAt, attempt, running)
        is InstallTarget.RemotePackage -> judgePackageTarget(target.postBuild, target.builtAt, attempt, running)
    }
}

private fun judgePackageTarget(
    postBuild: String?,
    builtAt: Instant?,
    attempt: InstallAttempt,
    running: RunningFacts,
): AttemptOutcome = when {
    postBuild != null ->
        if (running.fingerprint == postBuild) AttemptOutcome.Installed(attempt) else AttemptOutcome.OtherBuildRuns(attempt)
    builtAt != null ->
        if (running.builtAt.epochSecond == builtAt.epochSecond) AttemptOutcome.Installed(attempt) else AttemptOutcome.OtherBuildRuns(attempt)
    attempt.appliedAt != null -> AttemptOutcome.Installed(attempt)
    else -> AttemptOutcome.OtherBuildRuns(attempt)
}

private fun sameBuildLocalReinstallSucceeded(attempt: InstallAttempt, running: RunningFacts): Boolean {
    val targetBuiltAt = when (val target = attempt.target) {
        is InstallTarget.LocalPackage -> target.builtAt
        is InstallTarget.RemotePackage -> target.builtAt
        is InstallTarget.Published -> return false
    }
    val fromSlot = attempt.from.slotSuffix ?: return false
    val currentSlot = running.slotSuffix ?: return false
    if (fromSlot == currentSlot) return false
    return targetBuiltAt == null || targetBuiltAt.epochSecond == running.builtAt.epochSecond
}
