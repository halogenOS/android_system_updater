// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.daemon

import android.os.IBinder
import android.os.RemoteException
import android.os.ServiceManager
import android.os.ServiceSpecificException
import android.util.Log
import custom.updater.IPayload
import custom.updater.IPayloadListener
import custom.updater.IUpdater
import custom.updater.PayloadLocation
import custom.updater.Problem
import custom.updater.engine.PayloadSource
import custom.updater.problem.UpdateProblem
import custom.updater.release.ByteCount
import custom.updater.release.ChannelReport
import custom.updater.release.ReleaseTag
import custom.updater.release.UpdateChannel
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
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
        try {
            payload.applied()
            AppliedReport.CareMapWritten
        } catch (refusal: ServiceSpecificException) {
            AppliedReport.Refused(
                refusal.errorCode.toByteOrNull()?.toDaemonFault()?.let(UpdateProblem::DaemonFailed)
                    ?: UpdateProblem.DaemonUnavailable(refusal.message ?: "applied refused"),
            )
        } catch (failure: RemoteException) {
            AppliedReport.Refused(UpdateProblem.DaemonUnavailable(failure.message ?: "updaterd died"))
        } catch (refusal: IllegalStateException) {
            AppliedReport.Refused(UpdateProblem.DaemonUnavailable(refusal.message ?: "payload not sent"))
        } catch (refusal: SecurityException) {
            AppliedReport.Refused(UpdateProblem.DaemonUnavailable(refusal.message ?: "updaterd refused this app"))
        }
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

class UpdaterDaemon(private val io: CoroutineDispatcher) {
    suspend fun check(channel: UpdateChannel): CheckOutcome = withContext(io) {
        callDaemon(onFailure = CheckOutcome::Failed) { updater -> updater.check(channel.aidl).toOutcome(channel) }
    }

    /** IPayload.applied takes the report only for a payload updaterd serves, so the payload opens until it is ready. */
    suspend fun reportApplied(tag: ReleaseTag): AppliedReport {
        var opened: OpenedPayload? = null
        return openPayload(tag).mapNotNull { event ->
            when (event) {
                is PayloadEvent.Opened -> {
                    opened = event.payload
                    null
                }
                is PayloadEvent.Ready -> opened?.reportApplied()
                    ?: AppliedReport.Refused(UpdateProblem.DaemonUnavailable("the payload was ready before it opened"))
                is PayloadEvent.Failed -> AppliedReport.Refused(event.problem)
                is PayloadEvent.Progress, is PayloadEvent.Retrying -> null
            }
        }.first()
    }

    fun openPayload(tag: ReleaseTag): Flow<PayloadEvent> = channelFlow {
        val reports = Channel<PayloadReport>(Channel.UNLIMITED)
        fun deliver(report: PayloadReport) {
            val delivery = reports.trySend(report)
            check(delivery.isSuccess || delivery.isClosed) { "the unbounded buffer took the payload report" }
        }
        fun deliver(event: PayloadEvent) = deliver(PayloadReport.Event(event))
        val listener = object : IPayloadListener.Stub() {
            override fun onReady(location: PayloadLocation) = deliver(PayloadEvent.Ready(location.toSource()))

            override fun onRetrying(problem: Problem, failedTries: Long) =
                deliver(PayloadEvent.Retrying(problem.toProblem(), failedTries))

            override fun onProgress(downloadedBytes: Long, totalDownloadBytes: Long) =
                deliver(PayloadEvent.Progress(ByteCount(downloadedBytes), ByteCount(totalDownloadBytes)))

            override fun onFailed(problem: Problem) = deliver(PayloadEvent.Failed(problem.toProblem()))
        }
        val death = IBinder.DeathRecipient { deliver(PayloadReport.DaemonDied) }
        val opened = CompletableDeferred<OpenedPayload>()
        try {
            val opening = withContext(io) {
                callDaemon(onFailure = PayloadOpening::Refused) { updater ->
                    val payload = OpenedPayload.watched(updater.openPayload(tag.text, listener), io, death)
                    opened.complete(payload)
                    PayloadOpening.Opened(payload)
                }
            }
            when (opening) {
                is PayloadOpening.Opened -> {
                    send(PayloadEvent.Opened(opening.payload))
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
                                    send(PayloadEvent.Failed(UpdateProblem.DaemonUnavailable("updaterd died before the payload was ready")))
                                }
                        }
                    }
                }
                is PayloadOpening.Refused -> {
                    send(PayloadEvent.Failed(opening.problem))
                    awaitCancellation()
                }
            }
        } finally {
            reports.close()
            if (opened.isCompleted) withContext(NonCancellable + io) { opened.await().close() }
        }
    }.buffer(Channel.UNLIMITED)

    private inline fun <T> callDaemon(onFailure: (UpdateProblem) -> T, call: (IUpdater) -> T): T {
        return try {
            val updater = IUpdater.Stub.asInterface(ServiceManager.waitForService(SERVICE_NAME))
                ?: return onFailure(UpdateProblem.DaemonUnavailable("$SERVICE_NAME is not registered"))
            call(updater)
        } catch (failure: RemoteException) {
            onFailure(UpdateProblem.DaemonUnavailable(failure.message ?: "updaterd died"))
        } catch (refusal: ServiceSpecificException) {
            onFailure(UpdateProblem.DaemonUnavailable(refusal.message ?: "updaterd refused the call"))
        } catch (refusal: IllegalArgumentException) {
            onFailure(UpdateProblem.DaemonUnavailable(refusal.message ?: "updaterd refused the argument"))
        } catch (refusal: SecurityException) {
            onFailure(UpdateProblem.DaemonUnavailable(refusal.message ?: "updaterd refused this app"))
        }
    }

    private companion object {
        const val SERVICE_NAME = "custom.updater.IUpdater"
    }
}

private sealed interface PayloadReport {
    data class Event(val event: PayloadEvent) : PayloadReport

    data object DaemonDied : PayloadReport
}

private sealed interface PayloadOpening {
    data class Opened(val payload: OpenedPayload) : PayloadOpening

    data class Refused(val problem: UpdateProblem) : PayloadOpening
}

private fun Int.toByteOrNull(): Byte? = takeIf { it in Byte.MIN_VALUE..Byte.MAX_VALUE }?.toByte()
