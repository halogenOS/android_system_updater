// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import custom.updater.check.CheckState
import custom.updater.daemon.CheckStage
import custom.updater.engine.EngineState
import custom.updater.install.DownloadProgress
import custom.updater.install.InstallProgress
import custom.updater.install.InstallStop
import custom.updater.install.NetworkPause
import custom.updater.install.NetworkPauseReason
import custom.updater.install.PayloadSession
import custom.updater.install.readInstallProgress
import custom.updater.outcome.AttemptOutcome
import custom.updater.outcome.judgeAttempt
import custom.updater.outcome.readRunningFacts
import custom.updater.problem.UpdateProblem
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallAttempt
import custom.updater.record.UpdaterRecord
import custom.updater.release.BuildKind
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
    val checkSchedule: CheckSchedule,
)

sealed interface MainScreen {
    val facts: PageFacts

    data class Available(
        override val facts: PageFacts,
        val release: OfferedRelease,
        val installsTonight: Boolean,
        val stop: UpdateProblem?,
        val networkPause: NetworkPauseReason?,
    ) : MainScreen

    data class Installing(
        override val facts: PageFacts,
        val release: OfferedRelease,
        val progress: InstallProgress,
        val download: DownloadProgress?,
        val paused: Boolean,
        val pauseReason: NetworkPauseReason?,
        val retrying: Boolean,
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
    ) : MainScreen {
        val checking: Boolean
            get() = stage != null
    }
}

data class InstallerView(
    val session: PayloadSession?,
    val lastStop: InstallStop?,
    val lastNetworkPause: NetworkPause?,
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
        checkSchedule = record.checkSchedule,
    )
    val session = installer.session
    val status = engine?.status
    val outcome = judgeAttempt(record.attempt, readRunningFacts(check, system), status)
    val attemptInEngine = (outcome as? AttemptOutcome.NotApplied)?.attempt?.takeIf { status?.runsPayload == true }
    val installingRelease = session?.release ?: attemptInEngine?.target
    return when {
        outcome is AttemptOutcome.ReadyToRestart -> MainScreen.Ready(facts, outcome.attempt, record.scheduledNightRestart)
        installingRelease != null -> {
            val paused = session == null && attemptInEngine?.suspendedInEngine == true
            MainScreen.Installing(
                facts = facts,
                release = installingRelease,
                progress = readInstallProgress(session, engine),
                download = session?.download,
                paused = paused,
                pauseReason = installer.lastNetworkPause
                    ?.takeIf { paused && it.release.tag == installingRelease.tag }
                    ?.reason,
                retrying = session?.retrying == true,
            )
        }
        outcome is AttemptOutcome.RolledBack -> MainScreen.RolledBack(facts, outcome.attempt)
        report?.offered != null -> MainScreen.Available(
            facts = facts,
            release = report.offered,
            installsTonight = record.scheduledNightInstallTag == report.offered.tag,
            stop = installer.lastStop?.takeIf { it.release.tag == report.offered.tag }?.problem,
            networkPause = installer.lastNetworkPause?.takeIf { it.release.tag == report.offered.tag }?.reason,
        )
        else -> MainScreen.UpToDate(
            facts = facts,
            checked = report != null,
            newestNotOffered = report?.newest?.takeIf { it.tag != runningTag && it.offered == null },
            lastCheckedAt = record.lastCheckedAt,
            stage = check.stage,
            problem = check.failure?.takeIf { it.channel == record.channel }?.problem,
        )
    }
}
