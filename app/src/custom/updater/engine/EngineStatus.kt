// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.engine

import android.os.UpdateEngine.ErrorCodeConstants
import android.os.UpdateEngine.UpdateStatusConstants

enum class EnginePause {
    NOTHING_TO_STOP,
    SUSPEND,
    CANCEL,
}

enum class EngineStatus(val code: Int, val runsPayload: Boolean, val pause: EnginePause) {
    IDLE(UpdateStatusConstants.IDLE, runsPayload = false, EnginePause.NOTHING_TO_STOP),
    CHECKING_FOR_UPDATE(UpdateStatusConstants.CHECKING_FOR_UPDATE, runsPayload = false, EnginePause.NOTHING_TO_STOP),
    UPDATE_AVAILABLE(UpdateStatusConstants.UPDATE_AVAILABLE, runsPayload = true, EnginePause.CANCEL),
    DOWNLOADING(UpdateStatusConstants.DOWNLOADING, runsPayload = true, EnginePause.SUSPEND),
    VERIFYING(UpdateStatusConstants.VERIFYING, runsPayload = true, EnginePause.SUSPEND),
    FINALIZING(UpdateStatusConstants.FINALIZING, runsPayload = true, EnginePause.SUSPEND),
    UPDATED_NEED_REBOOT(UpdateStatusConstants.UPDATED_NEED_REBOOT, runsPayload = false, EnginePause.NOTHING_TO_STOP),
    REPORTING_ERROR_EVENT(UpdateStatusConstants.REPORTING_ERROR_EVENT, runsPayload = true, EnginePause.CANCEL),
    ATTEMPTING_ROLLBACK(UpdateStatusConstants.ATTEMPTING_ROLLBACK, runsPayload = true, EnginePause.CANCEL),
    DISABLED(UpdateStatusConstants.DISABLED, runsPayload = false, EnginePause.NOTHING_TO_STOP),

    /**
     * Missing from UpdateStatusConstants; system/update_engine/client_library/include/update_engine/update_status.h,
     * read 2026-12-05. `update_engine` refuses `cancel` while it cleans up (aosp/update_attempter_android.cc
     * CancelUpdate), so a pause leaves it alone.
     */
    CLEANUP_PREVIOUS_UPDATE(11, runsPayload = false, EnginePause.NOTHING_TO_STOP),
    ;

    val isPastDownload: Boolean
        get() = this == VERIFYING || this == FINALIZING || this == UPDATED_NEED_REBOOT

    val holdsNoUpdate: Boolean
        get() = this == IDLE || this == CLEANUP_PREVIOUS_UPDATE || this == DISABLED

    companion object {
        private val byCode = entries.associateBy(EngineStatus::code)

        fun ofCode(code: Int): EngineStatus? = byCode[code]
    }
}

@JvmInline
value class EngineErrorCode(val value: Int) {
    val isSuccess: Boolean
        get() = value == ErrorCodeConstants.SUCCESS

    val isCancel: Boolean
        get() = value == USER_CANCELED

    private companion object {
        /** Missing from ErrorCodeConstants, system/update_engine/common/error_code.h kUserCanceled, read 2026-12-05. */
        const val USER_CANCELED = 48
    }
}

data class EngineState(val status: EngineStatus, val progress: Float)
