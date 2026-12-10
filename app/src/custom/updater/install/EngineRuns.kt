// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import android.util.Log
import custom.updater.engine.EngineCall
import custom.updater.engine.EngineErrorCode
import custom.updater.engine.EngineEvent
import custom.updater.engine.EnginePause
import custom.updater.engine.LocalPayloadSource
import custom.updater.engine.PayloadSource
import custom.updater.engine.UpdateEngineController
import custom.updater.problem.UpdateProblem
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.SendChannel

internal sealed interface RunEnd {
    val runId: Long

    data class Completed(override val runId: Long, val code: EngineErrorCode) : RunEnd

    data class EngineLost(override val runId: Long) : RunEnd
}

internal enum class PausedRun {
    NOTHING_RAN,
    SUSPENDED,
    CANCELLED,
}

internal sealed interface RunStart {
    data class Applying(val runId: Long) : RunStart

    data class Refused(val cause: String) : RunStart
}

private sealed interface EngineRun {
    data object None : EngineRun

    data class Applying(val id: Long, val inbox: SendChannel<RunEnd>) : EngineRun

    /** The end code of the cancelled run, or null when update_engine went away before it ended the run. */
    data class Cancelling(val ended: CompletableDeferred<EngineErrorCode?>) : EngineRun
}

private sealed interface CancelStart {
    data class Cancelling(val run: EngineRun.Cancelling) : CancelStart

    data class Refused(val cause: String) : CancelStart
}

internal class EngineRuns(
    private val engine: UpdateEngineController,
    private val onCompletionOutsideSession: (EngineErrorCode) -> Unit,
) {
    private var run: EngineRun = EngineRun.None
    private var lastRunId = 0L

    fun start() = engine.listen(::route)

    fun apply(source: PayloadSource, inbox: SendChannel<RunEnd>): RunStart =
        startRun(inbox) { engine.apply(source) }

    fun applyLocal(source: LocalPayloadSource, inbox: SendChannel<RunEnd>): RunStart =
        startRun(inbox) { engine.applyLocal(source) }

    fun resume(inbox: SendChannel<RunEnd>): RunStart =
        startRun(inbox) { engine.resumeApplying() }

    private inline fun startRun(inbox: SendChannel<RunEnd>, invoke: () -> EngineCall): RunStart {
        val id = ++lastRunId
        run = EngineRun.Applying(id, inbox)
        return when (val call = invoke()) {
            EngineCall.Accepted -> RunStart.Applying(id)
            is EngineCall.Refused -> {
                run = EngineRun.None
                RunStart.Refused(call.cause)
            }
        }
    }

    suspend fun cancelForReapply(): UpdateProblem? = when (val start = startCancel()) {
        is CancelStart.Cancelling -> {
            val code = start.run.ended.await()
            if (code == null) {
                UpdateProblem.EngineStopped
            } else {
                Log.i(TAG, "the earlier run ended with ${code.value}, the payload is applied again")
                null
            }
        }
        is CancelStart.Refused ->
            if (engine.state.value?.status?.runsPayload == true) UpdateProblem.EngineRefused(start.cause) else null
    }

    fun stopForPause(): PausedRun = when (pauseNow()) {
        EnginePause.NOTHING_TO_STOP -> PausedRun.NOTHING_RAN
        EnginePause.SUSPEND -> when (val call = engine.suspendApplying()) {
            EngineCall.Accepted -> {
                run = run.detached()
                PausedRun.SUSPENDED
            }
            is EngineCall.Refused -> {
                Log.w(TAG, "update_engine refused to suspend (${call.cause}), the run is cancelled instead")
                cancel()
                PausedRun.CANCELLED
            }
        }
        EnginePause.CANCEL -> {
            cancel()
            PausedRun.CANCELLED
        }
    }

    fun cancel() {
        if (run !is EngineRun.Applying && engine.state.value?.status?.runsPayload != true) return
        val start = startCancel()
        if (start is CancelStart.Refused) Log.w(TAG, "update_engine refused to cancel: ${start.cause}")
    }

    /**
     * update_engine reports the status of a run it accepted only after apply() returns, so a run started here counts
     * even while the reported status still shows none. Suspending such a run falls back to cancelling it.
     */
    private fun pauseNow(): EnginePause {
        val reported = engine.state.value?.status?.pause ?: EnginePause.NOTHING_TO_STOP
        return if (run is EngineRun.Applying && reported == EnginePause.NOTHING_TO_STOP) EnginePause.SUSPEND else reported
    }

    /** Cancels the run of update_engine, or joins the cancel already under way so update_engine hears it once. */
    private fun startCancel(): CancelStart {
        (run as? EngineRun.Cancelling)?.let { return CancelStart.Cancelling(it) }
        val before = run
        val cancelling = EngineRun.Cancelling(CompletableDeferred())
        run = cancelling
        return when (val call = engine.cancelApplying()) {
            EngineCall.Accepted -> CancelStart.Cancelling(cancelling)
            is EngineCall.Refused -> {
                run = before.detached()
                CancelStart.Refused(call.cause)
            }
        }
    }

    fun detach(inbox: SendChannel<RunEnd>) {
        val current = run
        if (current is EngineRun.Applying && current.inbox === inbox) run = EngineRun.None
    }

    private fun route(event: EngineEvent) {
        val current = run
        if (current != EngineRun.None) run = EngineRun.None
        when (current) {
            EngineRun.None -> when (event) {
                is EngineEvent.PayloadCompleted -> onCompletionOutsideSession(event.code)
                is EngineEvent.CleanupCompleted -> Log.i(TAG, "update_engine cleaned up the previous update with code ${event.code.value}")
                EngineEvent.Disconnected -> Unit
            }
            is EngineRun.Applying -> {
                val ended = when (event) {
                    is EngineEvent.Completed -> RunEnd.Completed(current.id, event.code)
                    EngineEvent.Disconnected -> RunEnd.EngineLost(current.id)
                }
                val sent = current.inbox.trySend(ended)
                check(sent.isSuccess || sent.isClosed) { "the unbounded session inbox took the end of the run" }
            }
            is EngineRun.Cancelling -> current.ended.complete((event as? EngineEvent.Completed)?.code)
        }
    }

    private fun EngineRun.detached(): EngineRun = when (this) {
        is EngineRun.Applying -> EngineRun.None
        EngineRun.None, is EngineRun.Cancelling -> this
    }

    private companion object {
        const val TAG = "EngineRuns"
    }
}
