// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.daemon

import android.os.DeadObjectException
import android.os.IBinder
import android.os.RemoteException
import android.os.ServiceSpecificException
import android.util.Log
import custom.updater.IPayload
import custom.updater.IPayloadListener
import custom.updater.IUpdater
import custom.updater.IUrlInspectListener
import custom.updater.IUrlInspection
import custom.updater.PayloadLocation
import custom.updater.Problem
import custom.updater.UrlInspectResult
import custom.updater.binder.ServiceFinder
import custom.updater.binder.ServiceLookup
import custom.updater.engine.PayloadSource
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.UpdateProblem
import custom.updater.release.ByteCount
import custom.updater.release.ChannelReport
import custom.updater.release.ReleaseTag
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import custom.updater.remote.UrlInspectOutcome
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val TAG = "UpdaterDaemon"

sealed interface CheckOutcome {
    data class Found(val report: ChannelReport) : CheckOutcome

    data class Failed(val problem: UpdateProblem) : CheckOutcome
}

sealed interface PayloadEvent {
    data class Opened(val payload: OpenedPayload) : PayloadEvent

    data class Ready(val source: PayloadSource) : PayloadEvent

    data class Retrying(val problem: UpdateProblem, val failedTries: Long) : PayloadEvent

    data class Progress(val downloaded: ByteCount, val total: ByteCount) : PayloadEvent

    data class Failed(val problem: UpdateProblem) : PayloadEvent
}

sealed interface AppliedReport {
    data object CareMapWritten : AppliedReport

    data class Refused(val problem: UpdateProblem) : AppliedReport
}

class OpenedPayload private constructor(
    private val payload: IPayload,
    private val io: CoroutineDispatcher,
    private val death: IBinder.DeathRecipient,
) {
    suspend fun reportApplied(): AppliedReport = withContext(io) {
        when (val answer = callDaemon(::reportAppliedToDaemon)) {
            is DaemonAnswer.Answered -> answer.value
            is DaemonAnswer.Failed -> AppliedReport.Refused(answer.problem)
        }
    }

    /** updaterd refuses the report with IllegalStateException when it does not serve the payload, IPayload.aidl. */
    private fun reportAppliedToDaemon(): AppliedReport = try {
        payload.applied()
        AppliedReport.CareMapWritten
    } catch (notServed: IllegalStateException) {
        Log.e(TAG, "updaterd does not serve the payload that this app reports applied", notServed)
        AppliedReport.Refused(UpdateProblem.DaemonUnavailable(DaemonUnreachable.PAYLOAD_NOT_OPEN))
    }

    internal fun close() {
        payload.asBinder().unlinkToDeath(death, 0)
        try {
            payload.close()
        } catch (failure: RemoteException) {
            Log.w(TAG, "the payload cannot be closed, updaterd closes it when this process ends", failure)
        }
    }

    internal companion object {
        fun watched(payload: IPayload, io: CoroutineDispatcher, death: IBinder.DeathRecipient): OpenedPayload {
            payload.asBinder().linkToDeath(death, 0)
            return OpenedPayload(payload, io, death)
        }
    }
}

class UpdaterDaemon(private val io: CoroutineDispatcher, private val finder: ServiceFinder) {
    /**
     * Reports each stage that updaterd reaches in the check to [onStage], on the caller's context, before the outcome
     * returns.
     */
    suspend fun check(channel: UpdateChannel, onStage: (CheckStage) -> Unit): CheckOutcome = coroutineScope {
        val stages = Channel<CheckStage>(Channel.UNLIMITED)
        launch { for (stage in stages) onStage(stage) }
        try {
            val listener = CheckStageListener(stages::deliver)
            when (val answer = askDaemon { updater -> updater.check(channel.aidl, listener) }) {
                is DaemonAnswer.Answered -> answer.value.toOutcome(channel)
                is DaemonAnswer.Failed -> CheckOutcome.Failed(answer.problem)
            }
        } finally {
            stages.close()
        }
    }

    suspend fun reportApplied(tag: ReleaseTag): AppliedReport =
        when (val answer = askDaemon { updater -> reportAppliedToDaemon(updater, tag) }) {
            is DaemonAnswer.Answered -> answer.value
            is DaemonAnswer.Failed -> AppliedReport.Refused(answer.problem)
        }

    /** updaterd refuses the report with IllegalStateException when the release manifest cannot be read, IUpdater.aidl. */
    private fun reportAppliedToDaemon(updater: IUpdater, tag: ReleaseTag): AppliedReport = try {
        updater.reportApplied(tag.text)
        AppliedReport.CareMapWritten
    } catch (unreadable: IllegalStateException) {
        Log.e(TAG, "updaterd could not report $tag applied", unreadable)
        AppliedReport.Refused(UpdateProblem.DaemonUnavailable(DaemonUnreachable.CALL_REFUSED))
    }

    suspend fun inspectUrl(url: String, acceptedCertDer: ByteArray? = null): UrlInspectOutcome {
        val cert = acceptedCertDer ?: ByteArray(0)
        val outcome = CompletableDeferred<UrlInspectOutcome>()
        val listener = object : IUrlInspectListener.Stub() {
            override fun onResult(result: UrlInspectResult) {
                outcome.complete(result.toOutcome(url, acceptedCertDer))
            }

            override fun onCancelled() {
                outcome.cancel()
            }
        }
        val death = IBinder.DeathRecipient {
            outcome.complete(
                UrlInspectOutcome.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ENDED_DURING_CALL)),
            )
        }
        val inspection = AtomicReference<IUrlInspection?>(null)
        try {
            val started = askDaemon { updater ->
                updater.inspectUrl(url, cert, listener).also { handle ->
                    handle.asBinder().linkToDeath(death, 0)
                    inspection.set(handle)
                }
            }
            return when (started) {
                is DaemonAnswer.Answered -> outcome.await()
                is DaemonAnswer.Failed -> UrlInspectOutcome.Failed(started.problem)
            }
        } finally {
            inspection.getAndSet(null)?.let { handle ->
                handle.asBinder().unlinkToDeath(death, 0)
                if (!outcome.isCompleted) {
                    withContext(NonCancellable + io) {
                        try {
                            handle.cancel()
                        } catch (failure: RemoteException) {
                            Log.w(TAG, "could not cancel URL inspection in updaterd", failure)
                        }
                    }
                }
            }
        }
    }

    fun openPayload(tag: ReleaseTag, allowedStockHosts: Set<StockHost>): Flow<PayloadEvent> {
        val allowed = allowedStockHosts.sorted().map(StockHost::value).toTypedArray()
        return openPayloadFlow(label = tag.text) { updater, listener ->
            updater.openPayload(tag.text, allowed, listener)
        }
    }

    fun openUrlPayload(
        url: String,
        acceptedCertDer: ByteArray?,
        expectedFileHash: ByteArray,
    ): Flow<PayloadEvent> {
        val cert = acceptedCertDer ?: ByteArray(0)
        val hash = expectedFileHash.copyOf()
        return openPayloadFlow(label = "remote package") { updater, listener ->
            updater.openUrlPayload(url, cert, hash, listener)
        }
    }

    private fun openPayloadFlow(
        label: String,
        open: (IUpdater, IPayloadListener) -> IPayload,
    ): Flow<PayloadEvent> = channelFlow {
        val reports = Channel<PayloadReport>(Channel.UNLIMITED)
        fun deliver(read: () -> PayloadEvent) {
            val event = readAnswer(read) ?: PayloadEvent.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN))
            reports.deliver(PayloadReport.Event(event))
        }
        val listener = object : IPayloadListener.Stub() {
            override fun onReady(location: PayloadLocation) = deliver { PayloadEvent.Ready(location.toSource()) }

            override fun onRetrying(problem: Problem, failedTries: Long) =
                deliver { PayloadEvent.Retrying(problem.toProblem(), failedTries) }

            override fun onProgress(downloadedBytes: Long, totalDownloadBytes: Long) =
                deliver { PayloadEvent.Progress(ByteCount(downloadedBytes), ByteCount(totalDownloadBytes)) }

            override fun onFailed(problem: Problem) = deliver { PayloadEvent.Failed(problem.toProblem()) }
        }
        val death = IBinder.DeathRecipient { reports.deliver(PayloadReport.DaemonDied) }
        val opened = CompletableDeferred<OpenedPayload>()
        try {
            val opening = askDaemon { updater ->
                OpenedPayload.watched(open(updater, listener), io, death).also(opened::complete)
            }
            when (opening) {
                is DaemonAnswer.Answered -> {
                    send(PayloadEvent.Opened(opening.value))
                    var ready = false
                    for (report in reports) {
                        when (report) {
                            is PayloadReport.Event -> {
                                ready = ready || report.event is PayloadEvent.Ready
                                send(report.event)
                            }
                            PayloadReport.DaemonDied ->
                                if (ready) {
                                    Log.w(TAG, "updaterd died after the payload was ready, update_engine reports how its run ends")
                                } else {
                                    Log.e(TAG, "updaterd died before the payload of $label was ready")
                                    send(PayloadEvent.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ENDED_DURING_CALL)))
                                }
                        }
                    }
                }
                is DaemonAnswer.Failed -> {
                    send(PayloadEvent.Failed(opening.problem))
                    awaitCancellation()
                }
            }
        } finally {
            reports.close()
            if (opened.isCompleted) withContext(NonCancellable + io) { opened.await().close() }
        }
    }.buffer(Channel.UNLIMITED)

    private suspend fun <R> askDaemon(call: (IUpdater) -> R): DaemonAnswer<R> =
        when (val lookup = finder.findOnRequest(SERVICE_NAME)) {
            is ServiceLookup.Registered ->
                withContext(io) { callDaemon { call(IUpdater.Stub.asInterface(lookup.binder)) } }
            is ServiceLookup.NotRegistered -> {
                Log.e(TAG, "$SERVICE_NAME did not register in ${lookup.waited} after servicemanager was asked to start it")
                DaemonAnswer.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.NOT_STARTED))
            }
            ServiceLookup.ThroughAccessor -> {
                Log.e(TAG, "servicemanager hands out $SERVICE_NAME through an accessor, which this app does not use")
                DaemonAnswer.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN))
            }
            is ServiceLookup.FindRefused -> {
                Log.e(TAG, "servicemanager does not let this app find $SERVICE_NAME", lookup.refusal)
                DaemonAnswer.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.FIND_REFUSED))
            }
            is ServiceLookup.ManagerFailed -> {
                Log.e(TAG, "servicemanager failed to look up $SERVICE_NAME", lookup.failure)
                DaemonAnswer.Failed(UpdateProblem.DaemonUnavailable(DaemonUnreachable.CALL_FAILED))
            }
        }

    private companion object {
        const val SERVICE_NAME = "custom.updater.IUpdater"
    }
}

/** What updaterd answered to a binder call, or the problem that kept the call from an answer. */
private sealed interface DaemonAnswer<out R> {
    data class Answered<out R>(val value: R) : DaemonAnswer<R>

    data class Failed(val problem: UpdateProblem) : DaemonAnswer<Nothing>
}

/** Runs a binder call to updaterd and turns the failures that a binder call raises into the problem they report. */
private inline fun <R> callDaemon(call: () -> R): DaemonAnswer<R> = try {
    DaemonAnswer.Answered(call())
} catch (failure: RemoteException) {
    DaemonAnswer.Failed(failure.toDaemonProblem())
} catch (refusal: RuntimeException) {
    DaemonAnswer.Failed(refusal.toDaemonProblem() ?: throw refusal)
}

private fun RemoteException.toDaemonProblem(): UpdateProblem {
    val reason = if (this is DeadObjectException) DaemonUnreachable.ENDED_DURING_CALL else DaemonUnreachable.CALL_FAILED
    Log.e(TAG, "the binder call to updaterd failed", this)
    return UpdateProblem.DaemonUnavailable(reason)
}

/** The problem of an exception that updaterd sent back, or null for an exception that no binder call raises. */
private fun RuntimeException.toDaemonProblem(): UpdateProblem? {
    val problem = when (this) {
        is ServiceSpecificException -> errorCode.toByteOrNull()?.toDaemonFault()?.let(UpdateProblem::DaemonFailed)
            ?: UpdateProblem.DaemonUnavailable(DaemonUnreachable.ANSWER_UNKNOWN)
        is SecurityException, is IllegalArgumentException, is UnsupportedOperationException ->
            UpdateProblem.DaemonUnavailable(DaemonUnreachable.CALL_REFUSED)
        else -> null
    }
    problem?.let { Log.e(TAG, "updaterd refused the call", this) }
    return problem
}

private fun <E> Channel<E>.deliver(element: E) {
    val delivery = trySend(element)
    if (delivery.isClosed) Log.i(TAG, "updaterd reported $element after the call ended")
    check(delivery.isSuccess || delivery.isClosed) { "the unbounded buffer took the report" }
}

private sealed interface PayloadReport {
    data class Event(val event: PayloadEvent) : PayloadReport

    data object DaemonDied : PayloadReport
}

private fun Int.toByteOrNull(): Byte? = takeIf { it in Byte.MIN_VALUE..Byte.MAX_VALUE }?.toByte()
