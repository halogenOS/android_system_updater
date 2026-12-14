// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import custom.updater.check.CheckState
import custom.updater.daemon.CheckStage
import custom.updater.engine.EngineState
import custom.updater.engine.EngineStatus
import custom.updater.install.DownloadProgress
import custom.updater.install.InstallProgress
import custom.updater.install.InstallStop
import custom.updater.install.NetworkPause
import custom.updater.install.NetworkPauseReason
import custom.updater.install.PayloadSession
import custom.updater.install.SkipOptimizationState
import custom.updater.install.readInstallProgress
import custom.updater.outcome.AttemptOutcome
import custom.updater.outcome.judgeAttempt
import custom.updater.outcome.readRunningFacts
import custom.updater.problem.UpdateProblem
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallAttempt
import custom.updater.record.UpdaterRecord
import custom.updater.release.BuildKind
import custom.updater.release.InstallTarget
import custom.updater.release.OfferedRelease
import custom.updater.release.PublishedRelease
import custom.updater.release.RunningBuild
import custom.updater.release.SystemBuild
import custom.updater.release.UpdateChannel
import java.time.Instant

data class PageFacts(
    val running: RunningBuild,
    val runningKind: BuildKind?,
    val channel: UpdateChannel,
    val automaticUpdatesEnabled: Boolean,
    val checkSchedule: CheckSchedule,
    val supportsInAppUpdates: Boolean,
)

sealed interface MainScreen {
    val facts: PageFacts

    data class Available(
        override val facts: PageFacts,
        val release: OfferedRelease,
        val installsTonight: Boolean,
        val stop: InstallStop?,
        val networkPause: NetworkPauseReason?,
    ) : MainScreen

    data class Installing(
        override val facts: PageFacts,
        val target: InstallTarget,
        val progress: InstallProgress,
        val download: DownloadProgress?,
        val paused: Boolean,
        val pauseReason: NetworkPauseReason?,
        val retrying: Boolean,
        val canSkipOptimization: Boolean,
        val skipOptimization: SkipOptimizationState,
    ) : MainScreen

    data class Ready(
        override val facts: PageFacts,
        val attempt: InstallAttempt,
        val restartTonight: Boolean,
    ) : MainScreen

    data class RolledBack(override val facts: PageFacts, val attempt: InstallAttempt) : MainScreen

    data class UpToDate(
        override val facts: PageFacts,
        val checked: Boolean,
        val newestNotOffered: PublishedRelease?,
        val lastCheckedAt: Instant?,
        /** The stage of the check that runs, or null while none runs. */
        val stage: CheckStage?,
        val problem: UpdateProblem?,
        val stop: InstallStop?,
    ) : MainScreen {
        val checking: Boolean
            get() = stage != null
    }
}

data class InstallerView(
    val session: PayloadSession?,
    val lastStop: InstallStop?,
    val lastNetworkPause: NetworkPause?,
    val skipOptimization: SkipOptimizationState,
)

fun deriveMainScreen(
    record: UpdaterRecord,
    check: CheckState,
    installer: InstallerView,
    engine: EngineState?,
    system: SystemBuild,
): MainScreen {
    val report = check.report?.takeIf { it.channel == record.channel }
    val runningTag = report?.runningTag
    val facts = PageFacts(
        running = system.named(runningTag),
        runningKind = runningTag?.kind,
        channel = record.channel,
        automaticUpdatesEnabled = record.automaticUpdatesEnabled,
        checkSchedule = record.checkSchedule,
        supportsInAppUpdates = system.supportsInAppUpdates,
    )
    val session = installer.session
    val status = engine?.status
    val outcome = judgeAttempt(record.attempt, readRunningFacts(check, system), status)
    val attemptInEngine = (outcome as? AttemptOutcome.NotApplied)?.attempt?.takeIf { status?.runsPayload == true }
    val installingTarget = session?.target ?: attemptInEngine?.target
    val persistedPackageStop = record.attempt?.let { attempt ->
        val isDirectPackage = attempt.target is InstallTarget.LocalPackage || attempt.target is InstallTarget.RemotePackage
        if (!isDirectPackage || attempt.appliedAt != null) return@let null
        when {
            !attempt.suspendedInEngine && attempt.lastProblem != null ->
                InstallStop(attempt.target, attempt.lastProblem)
            attempt.suspendedInEngine && status?.holdsNoUpdate == true ->
                InstallStop(attempt.target, attempt.lastProblem ?: UpdateProblem.EngineStopped)
            else -> null
        }
    }
    val packageStop = installer.lastStop
        ?.takeIf { it.target is InstallTarget.LocalPackage || it.target is InstallTarget.RemotePackage }
        ?: persistedPackageStop
    return when {
        outcome is AttemptOutcome.ReadyToRestart -> MainScreen.Ready(facts, outcome.attempt, record.scheduledNightRestart != null)
        installingTarget != null -> {
            val paused = session == null && attemptInEngine?.suspendedInEngine == true
            val progress = readInstallProgress(installingTarget, session, engine)
            val canSkipOptimization = status == EngineStatus.FINALIZING && !paused && session?.writing != false
            val skipOptimization = when {
                canSkipOptimization -> installer.skipOptimization
                status == EngineStatus.UPDATED_NEED_REBOOT && !paused && installer.skipOptimization == SkipOptimizationState.SKIPPING ->
                    SkipOptimizationState.SKIPPING
                else -> SkipOptimizationState.IDLE
            }
            MainScreen.Installing(
                facts = facts,
                target = installingTarget,
                progress = progress,
                download = session?.download,
                paused = paused,
                pauseReason = installer.lastNetworkPause
                    ?.takeIf { paused && it.target == installingTarget }
                    ?.reason,
                retrying = session?.retrying == true,
                canSkipOptimization = canSkipOptimization,
                skipOptimization = skipOptimization,
            )
        }
        outcome is AttemptOutcome.RolledBack -> MainScreen.RolledBack(facts, outcome.attempt)
        report?.offered != null -> {
            val shownStop = installer.lastStop?.takeIf {
                it.target.matchesRelease(report.offered.tag) ||
                    it.target is InstallTarget.LocalPackage ||
                    it.target is InstallTarget.RemotePackage
            } ?: persistedPackageStop
            MainScreen.Available(
                facts = facts,
                release = report.offered,
                installsTonight = system.supportsInAppUpdates && record.scheduledNightInstall?.tag == report.offered.tag,
                stop = shownStop,
                networkPause = installer.lastNetworkPause
                    ?.takeIf { it.target.matchesRelease(report.offered.tag) }
                    ?.reason,
            )
        }
        else -> MainScreen.UpToDate(
            facts = facts,
            checked = report != null,
            newestNotOffered = report?.newest?.takeIf { it.tag != runningTag && it.offered == null },
            lastCheckedAt = record.lastCheckedAt,
            stage = check.stage,
            problem = check.failure?.takeIf { it.channel == record.channel }?.problem,
            stop = packageStop,
        )
    }
}
