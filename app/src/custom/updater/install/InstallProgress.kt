// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import custom.updater.engine.EngineState
import custom.updater.engine.EngineStatus
import custom.updater.release.InstallTarget

enum class InstallStep {
    CHECKING,
    WRITING,
    VERIFYING,
    FINISHING,
}

enum class InstallTransfer {
    STREAMED,
    LOCAL,
}

data class InstallProgress(
    val step: InstallStep,
    val level: Float,
    val transfer: InstallTransfer,
) {
    val percent: Int
        get() = (level * PERCENT_MAX).toInt()

    private companion object {
        const val PERCENT_MAX = 100
    }
}

fun readInstallProgress(target: InstallTarget, session: PayloadSession?, engine: EngineState?): InstallProgress {
    val transfer = when (target) {
        is InstallTarget.Published -> InstallTransfer.STREAMED
        is InstallTarget.LocalPackage -> InstallTransfer.LOCAL
    }
    if (session?.writing == false || engine == null) return InstallProgress(InstallStep.CHECKING, level = 0f, transfer = transfer)
    val step = engine.status.installStep
    val level = when (step) {
        InstallStep.CHECKING -> 0f
        InstallStep.WRITING -> if (engine.status == EngineStatus.DOWNLOADING) engine.progress.coerceIn(0f, 1f) else 0f
        InstallStep.VERIFYING, InstallStep.FINISHING -> 1f
    }
    return InstallProgress(step, level, transfer)
}

private val EngineStatus.installStep: InstallStep
    get() = when (this) {
        EngineStatus.IDLE,
        EngineStatus.CHECKING_FOR_UPDATE,
        EngineStatus.UPDATE_AVAILABLE,
        EngineStatus.DOWNLOADING,
        EngineStatus.DISABLED,
        EngineStatus.CLEANUP_PREVIOUS_UPDATE,
        -> InstallStep.WRITING
        EngineStatus.VERIFYING -> InstallStep.VERIFYING
        EngineStatus.FINALIZING,
        EngineStatus.UPDATED_NEED_REBOOT,
        EngineStatus.REPORTING_ERROR_EVENT,
        EngineStatus.ATTEMPTING_ROLLBACK,
        -> InstallStep.FINISHING
    }
