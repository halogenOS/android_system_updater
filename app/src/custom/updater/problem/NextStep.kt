// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.problem

import custom.updater.release.InvalidReason
import java.time.Duration

/** What the person who reads a problem can do next. Every shown problem names one. */
sealed interface NextStep {
    data object TryAgain : NextStep

    data object CheckConnection : NextStep

    data object TryAgainLater : NextStep

    /** The host asked for a wait of [minutes], rounded up to whole minutes. */
    data class TryAgainAfter private constructor(val minutes: Int) : NextStep {
        init {
            require(minutes >= 1) { "a wait of $minutes minutes is no wait" }
        }

        companion object {
            /** The step after [wait], or TryAgainLater for a wait that is none or longer than the minutes of an Int. */
            fun of(wait: Duration): NextStep {
                if (wait <= Duration.ZERO) return TryAgainLater
                val wholeMinutes = wait.toMinutes()
                val minutes = if (Duration.ofMinutes(wholeMinutes) == wait) wholeMinutes else wholeMinutes + 1
                return if (minutes <= Int.MAX_VALUE) TryAgainAfter(minutes.toInt()) else TryAgainLater
            }
        }
    }

    data object CheckDateAndNetwork : NextStep

    data object ApproveFirmwareHost : NextStep

    data object FreeStorage : NextStep

    data object CheckAgain : NextStep

    data object WaitForNextBuild : NextStep

    data object RestartPhone : NextStep

    /** The failure is internal: the app logged it, and a bug report carries the log to the developers. */
    data object ReportProblem : NextStep

    data object ResumeInstall : NextStep

    data object ChooseAnotherFile : NextStep

    data object ReselectLocalFile : NextStep
}

val UpdateProblem.nextStep: NextStep
    get() = when (this) {
        is UpdateProblem.OfHost -> nextStepOf(trouble, report.answer, isTemporary)
        is UpdateProblem.HostConsentRequired -> NextStep.ApproveFirmwareHost
        is UpdateProblem.StoredPieceDiffers -> NextStep.TryAgain
        is UpdateProblem.StorageNeeded -> NextStep.FreeStorage
        is UpdateProblem.ReleaseUnusable -> reason.nextStep
        is UpdateProblem.LocalPackageUnusable -> NextStep.ChooseAnotherFile
        is UpdateProblem.ReleaseNotPublished -> NextStep.CheckAgain
        UpdateProblem.ReleaseNotOffered -> NextStep.CheckAgain
        is UpdateProblem.DaemonFailed -> fault?.nextStep ?: NextStep.ReportProblem
        is UpdateProblem.DaemonUnavailable -> reason?.nextStep ?: NextStep.TryAgain
        is UpdateProblem.EngineFailed -> NextStep.TryAgainLater
        is UpdateProblem.EngineRefused -> NextStep.TryAgain
        UpdateProblem.EngineStopped -> NextStep.ResumeInstall
        UpdateProblem.AppFailed -> NextStep.ReportProblem
    }

val UpdateProblem.localNextStep: NextStep
    get() = when (this) {
        is UpdateProblem.LocalPackageUnusable, is UpdateProblem.EngineFailed -> NextStep.ChooseAnotherFile
        UpdateProblem.EngineStopped, is UpdateProblem.EngineRefused -> NextStep.ReselectLocalFile
        else -> nextStep
    }

/** The step for [trouble] of a host. A problem that is [temporary] never asks for a report, so it fits a retry. */
private fun nextStepOf(trouble: HostTrouble, answer: HostAnswer, temporary: Boolean): NextStep = when (trouble) {
    HostTrouble.RateLimited, is HostTrouble.ServerFailed -> answer.waitStep
    HostTrouble.NoConnection, HostTrouble.ConnectionBroke -> NextStep.CheckConnection
    HostTrouble.NotTrusted -> NextStep.CheckDateAndNetwork
    HostTrouble.OtherBytes -> NextStep.TryAgain
    is HostTrouble.OtherStatus -> if (temporary) answer.waitStep else NextStep.ReportProblem
    HostTrouble.NotFound,
    HostTrouble.AccessDenied,
    HostTrouble.OtherRange,
    HostTrouble.Unreadable,
    HostTrouble.Unknown,
    -> NextStep.TryAgainLater
}

/** A retry after the wait that the host sent, or later when it sent none. */
private val HostAnswer.waitStep: NextStep
    get() = waitSent?.let(NextStep.TryAgainAfter::of) ?: NextStep.TryAgainLater

private val InvalidReason?.nextStep: NextStep
    get() = when (this) {
        InvalidReason.STOCK_FIRMWARE_UNREADABLE -> NextStep.TryAgainLater
        InvalidReason.UNREADABLE,
        InvalidReason.DEVICE_DIFFERS,
        InvalidReason.PATCH_LEVEL_UNREADABLE,
        InvalidReason.TOO_LARGE,
        InvalidReason.METADATA_DIFFERS,
        InvalidReason.FILE_WITHOUT_SOURCE,
        InvalidReason.OPERATION_DIFFERS,
        InvalidReason.IMAGE_UNBUILDABLE,
        null,
        -> NextStep.WaitForNextBuild
    }

private val DaemonFault.nextStep: NextStep
    get() = when (this) {
        DaemonFault.SERVING_FAILS, DaemonFault.LOCAL_COPY_UNREADABLE -> NextStep.TryAgain
        DaemonFault.STORAGE_FAILS -> NextStep.RestartPhone
        DaemonFault.NO_RELEASE_REPOSITORY,
        DaemonFault.RUNNING_BUILD_UNREADABLE,
        DaemonFault.TLS_SETUP_FAILS,
        DaemonFault.UPDATE_KEYS_UNREADABLE,
        DaemonFault.TRUSTED_CERTIFICATES_UNREADABLE,
        -> NextStep.ReportProblem
    }

private val DaemonUnreachable.nextStep: NextStep
    get() = when (this) {
        DaemonUnreachable.NOT_STARTED -> NextStep.RestartPhone
        DaemonUnreachable.ENDED_DURING_CALL, DaemonUnreachable.CALL_FAILED -> NextStep.TryAgain
        DaemonUnreachable.FIND_REFUSED,
        DaemonUnreachable.CALL_REFUSED,
        DaemonUnreachable.ANSWER_UNKNOWN,
        DaemonUnreachable.PAYLOAD_NOT_OPEN,
        -> NextStep.ReportProblem
    }
