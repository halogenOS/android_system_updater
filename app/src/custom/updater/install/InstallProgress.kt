// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import custom.updater.engine.EngineState
import custom.updater.engine.EngineStatus
import custom.updater.release.InstallTarget

/**
 * Product choice: weights the overall 0–100% fill across writing (0–75%),
 * verification (75–88%), and finalization (88–100%).
 */
enum class InstallStep(
    private val sliceStart: Float,
    private val sliceEnd: Float,
) {
    CHECKING(0f, 0f),
    WRITING(0f, 0.75f),
    VERIFYING(0.75f, 0.88f),
    FINISHING(0.88f, 1f),
    ;

    fun overallLevel(stepProgress: Float): Float =
        sliceStart + (sliceEnd - sliceStart) * stepProgress
}

enum class InstallTransfer {
    STREAMED,
    LOCAL,
}

data class InstallProgress(
    val step: InstallStep,
    val level: Float,
    val transfer: InstallTransfer,
    val stepPercent: Int?,
) {
    val percent: Int
        get() = toPercent(level)
}

fun readInstallProgress(target: InstallTarget, session: PayloadSession?, engine: EngineState?): InstallProgress {
    val transfer = when (target) {
        is InstallTarget.Published, is InstallTarget.RemotePackage -> InstallTransfer.STREAMED
        is InstallTarget.LocalPackage -> InstallTransfer.LOCAL
    }
    if (session?.writing == false || engine == null) {
        return InstallProgress(InstallStep.CHECKING, level = 0f, transfer = transfer, stepPercent = null)
    }
    val step = engine.status.installStep
    val stepProgress: Float? = when (step) {
        InstallStep.CHECKING -> null
        InstallStep.WRITING -> if (engine.status == EngineStatus.DOWNLOADING) clampFraction(engine.progress) else null
        InstallStep.VERIFYING -> clampFraction(engine.progress)
        InstallStep.FINISHING -> when (engine.status) {
            EngineStatus.FINALIZING -> clampFraction(engine.progress)
            EngineStatus.UPDATED_NEED_REBOOT -> 1f
            else -> null
        }
    }
    val level = step.overallLevel(stepProgress ?: 0f)
    val stepPercent = stepProgress?.let(::toPercent)
    return InstallProgress(step, level, transfer, stepPercent)
}

private const val PERCENT_MAX = 100

private fun clampFraction(value: Float): Float =
    if (value.isNaN()) 0f else value.coerceIn(0f, 1f)

private fun toPercent(fraction: Float): Int =
    (fraction * PERCENT_MAX).toInt()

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
