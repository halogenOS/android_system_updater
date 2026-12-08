// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import android.os.Looper
import android.util.Log
import custom.updater.daemon.AppliedReport
import custom.updater.daemon.OpenedPayload
import custom.updater.daemon.PayloadEvent
import custom.updater.daemon.UpdaterDaemon
import custom.updater.engine.EngineErrorCode
import custom.updater.engine.EngineStatus
import custom.updater.engine.PayloadSource
import custom.updater.engine.UpdateEngineController
import custom.updater.problem.DaemonFault
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.UpdateProblem
import custom.updater.problem.technicalSummary
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.RecordStore
import custom.updater.record.UpdaterRecord
import custom.updater.release.OfferedRelease
import custom.updater.release.RunningBuild
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.produceIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select

enum class InstallCannotStart {
    ANOTHER_INSTALL_RUNS,
    UPDATE_WAITS_FOR_RESTART,
    PREVIOUS_UPDATE_FINISHING,
    ENGINE_NOT_CONNECTED,
}

sealed interface InstallRequest {
    data object Started : InstallRequest

    data object NeedsMobileDataConsent : InstallRequest

    data object NeedsUnmeteredNetwork : InstallRequest

    data class Busy(val reason: InstallCannotStart) : InstallRequest
}

enum class NetworkPauseReason {
    NEEDS_MOBILE_DATA_CONSENT,
    NEEDS_UNMETERED_NETWORK,
}

data class PayloadSession(
    val release: OfferedRelease,
    val writing: Boolean = false,
    val retrying: Boolean = false,
    val download: DownloadProgress? = null,
)

data class InstallStop(val release: OfferedRelease, val problem: UpdateProblem)

data class NetworkPause(val release: OfferedRelease, val reason: NetworkPauseReason)

interface InstallEvents {
    fun onSessionStarted()

    fun onApplied(release: OfferedRelease, origin: InstallOrigin?)

    fun onStopped(problem: UpdateProblem)

    fun onPausedForNetwork(pause: NetworkPause, origin: InstallOrigin?)
}

private sealed interface WriteStart {
    data class Applying(val runId: Long) : WriteStart

    data object AlreadyApplied : WriteStart

    data class Refused(val problem: UpdateProblem) : WriteStart
}

private sealed interface SessionEnd {
    data class Applied(val careMapProblem: UpdateProblem?) : SessionEnd

    data class Stopped(val problem: UpdateProblem) : SessionEnd
}

class Installer(
    private val scope: CoroutineScope,
    private val records: RecordStore,
    private val daemon: UpdaterDaemon,
    private val engine: UpdateEngineController,
    private val network: MeteredNetworkWatch,
    private val runningBuild: () -> RunningBuild,
    private val events: InstallEvents,
) {
    private val mutableSession = MutableStateFlow<PayloadSession?>(null)
    private val mutableLastStop = MutableStateFlow<InstallStop?>(null)
    private val mutableLastNetworkPause = MutableStateFlow<NetworkPause?>(null)
    private var sessionJob: Job? = null
    private var pausing = false
    private val runs = EngineRuns(engine, ::recordCompletionOutsideSession)

    val session: StateFlow<PayloadSession?> = mutableSession.asStateFlow()

    val lastStop: StateFlow<InstallStop?> = mutableLastStop.asStateFlow()

    val lastNetworkPause: StateFlow<NetworkPause?> = mutableLastNetworkPause.asStateFlow()

    fun start() {
        assertMainThread()
        runs.start()
        scope.launch { reportAppliedUpdatesWithoutSession() }
    }

    fun requestInstall(
        release: OfferedRelease,
        origin: InstallOrigin,
        mobileDataConsent: Boolean = false,
    ): InstallRequest {
        assertMainThread()
        findCannotStart()?.let { return InstallRequest.Busy(it) }
        val verdict = records.record.value.mobileDataPolicy.judge(
            metered = network.isMetered,
            consentGiven = mobileDataConsent,
        )
        when (verdict) {
            NetworkVerdict.ALLOWED -> Unit
            NetworkVerdict.NEEDS_CONSENT -> return InstallRequest.NeedsMobileDataConsent
            NetworkVerdict.NEEDS_UNMETERED_NETWORK -> return InstallRequest.NeedsUnmeteredNetwork
        }
        startSession(release, origin, mobileDataConsent)
        return InstallRequest.Started
    }

    fun pause() {
        assertMainThread()
        val sessionRuns = sessionJob?.isActive == true
        when {
            pausing -> return
            engine.state.value?.status == EngineStatus.UPDATED_NEED_REBOOT -> {
                Log.i(TAG, "the update is applied and waits for the restart, so nothing pauses")
                return
            }
            !sessionRuns && records.record.value.attempt?.suspendedInEngine == true -> return
        }
        pausing = true
        val paused = runs.stopForPause()
        val job = sessionJob
        job?.cancel()
        scope.launch {
            try {
                job?.join()
                records.update { it.withAttemptSuspended(paused == PausedRun.SUSPENDED) }
            } finally {
                pausing = false
            }
        }
    }

    private fun findCannotStart(): InstallCannotStart? {
        if (sessionJob?.isActive == true || pausing) return InstallCannotStart.ANOTHER_INSTALL_RUNS
        return when (engine.state.value?.status) {
            null -> InstallCannotStart.ENGINE_NOT_CONNECTED
            EngineStatus.UPDATED_NEED_REBOOT -> InstallCannotStart.UPDATE_WAITS_FOR_RESTART
            EngineStatus.CLEANUP_PREVIOUS_UPDATE -> InstallCannotStart.PREVIOUS_UPDATE_FINISHING
            else -> null
        }
    }

    private fun startSession(release: OfferedRelease, origin: InstallOrigin?, mobileDataConsent: Boolean) {
        val inbox = Channel<RunEnd>(Channel.UNLIMITED)
        mutableLastStop.value = null
        mutableLastNetworkPause.value = null
        mutableSession.value = PayloadSession(release)
        sessionJob = scope.launch {
            try {
                records.update { it.withAttemptStarted(release, origin, runningBuild()) }
                events.onSessionStarted()
                coroutineScope {
                    val networkWatch = launch { pauseWhenNetworkForbids(release, origin, mobileDataConsent) }
                    try {
                        runSession(release, inbox)
                    } finally {
                        networkWatch.cancel()
                    }
                }
            } finally {
                inbox.close()
                runs.detach(inbox)
                mutableSession.value = null
            }
        }
    }

    private suspend fun reportAppliedUpdatesWithoutSession() {
        combine(engine.state, records.record, mutableSession) { state, record, session ->
            record.attempt.takeIf {
                session == null && state?.status == EngineStatus.UPDATED_NEED_REBOOT && it?.appliedAt == null
            }
        }
            .distinctUntilChanged()
            .collectLatest { attempt ->
                if (attempt == null || sessionJob?.isActive == true) return@collectLatest
                Log.i(TAG, "update_engine applied ${attempt.target.tag} outside a session, updaterd hears of it now")
                val report = daemon.reportApplied(attempt.target.tag)
                markApplied(attempt.target, (report as? AppliedReport.Refused)?.problem)
            }
    }

    private suspend fun pauseWhenNetworkForbids(release: OfferedRelease, origin: InstallOrigin?, mobileDataConsent: Boolean) {
        val forbidding = combine(network.meteredChanges, records.record, engine.state) { metered, record, state ->
            record.mobileDataPolicy.judge(metered, mobileDataConsent).takeUnless { state?.status?.isPastDownload == true }
        }
            .filterNotNull()
            .first { it != NetworkVerdict.ALLOWED }
        val reason = when (forbidding) {
            NetworkVerdict.NEEDS_CONSENT -> NetworkPauseReason.NEEDS_MOBILE_DATA_CONSENT
            NetworkVerdict.NEEDS_UNMETERED_NETWORK -> NetworkPauseReason.NEEDS_UNMETERED_NETWORK
            NetworkVerdict.ALLOWED -> error("the network watch waits for a verdict other than allowed")
        }
        Log.i(TAG, "the network is metered and the settings forbid it, the install pauses: $reason")
        val networkPause = NetworkPause(release, reason)
        mutableLastNetworkPause.value = networkPause
        events.onPausedForNetwork(networkPause, origin)
        pause()
    }

    private suspend fun runSession(release: OfferedRelease, inbox: Channel<RunEnd>) {
        var reopenAllowed = true
        while (true) {
            val end = streamPayload(release, inbox).let { end ->
                if (end is SessionEnd.Stopped && engineHoldsAppliedAttemptOf(release)) SessionEnd.Applied(end.problem) else end
            }
            when (end) {
                is SessionEnd.Applied -> {
                    markApplied(release, end.careMapProblem)
                    return
                }
                is SessionEnd.Stopped -> {
                    val problem = end.problem
                    runs.cancel()
                    if (reopenAllowed && problem == UpdateProblem.DaemonFailed(DaemonFault.LOCAL_COPY_UNREADABLE)) {
                        Log.i(TAG, "a copy on this phone cannot be read, the payload opens again without it")
                        reopenAllowed = false
                        updateSession { copy(writing = false, download = null) }
                        continue
                    }
                    Log.e(TAG, "the install of ${release.tag} stopped: ${problem.technicalSummary}")
                    records.update { it.withAttemptProblem(problem) }
                    mutableLastStop.value = InstallStop(release, problem)
                    events.onStopped(problem)
                    return
                }
            }
        }
    }

    private suspend fun streamPayload(release: OfferedRelease, inbox: Channel<RunEnd>): SessionEnd = coroutineScope {
        val payloadEvents = daemon.openPayload(release.tag).produceIn(this)
        val speed = DownloadSpeed()
        var payload: OpenedPayload? = null
        var runId: Long? = null
        try {
            var end: SessionEnd? = null
            while (end == null) {
                end = select {
                    payloadEvents.onReceive { event ->
                        when (event) {
                            is PayloadEvent.Opened -> {
                                payload = event.payload
                                null
                            }
                            is PayloadEvent.Ready -> when (val start = startWriting(event.source, release, inbox)) {
                                is WriteStart.Applying -> {
                                    runId = start.runId
                                    updateSession { copy(writing = true) }
                                    null
                                }
                                WriteStart.AlreadyApplied -> reportApplied(payload)
                                is WriteStart.Refused -> SessionEnd.Stopped(start.problem)
                            }
                            is PayloadEvent.Progress -> {
                                val download = speed.progressAt(event.downloaded, event.total)
                                updateSession { copy(retrying = false, download = download) }
                                null
                            }
                            is PayloadEvent.Retrying -> {
                                Log.w(TAG, "updaterd fetches again after ${event.failedTries} tries: ${event.problem.technicalSummary}")
                                updateSession { copy(retrying = true) }
                                null
                            }
                            is PayloadEvent.Failed -> SessionEnd.Stopped(event.problem)
                        }
                    }
                    inbox.onReceive { ended ->
                        if (ended.runId != runId) {
                            Log.i(TAG, "the superseded run ${ended.runId} of update_engine ended: $ended")
                            null
                        } else {
                            when (ended) {
                                is RunEnd.Completed -> finishWriting(ended.code, payload)
                                is RunEnd.EngineLost -> SessionEnd.Stopped(UpdateProblem.EngineStopped)
                            }
                        }
                    }
                }
            }
            end
        } finally {
            payloadEvents.cancel()
        }
    }

    private suspend fun startWriting(source: PayloadSource, release: OfferedRelease, inbox: Channel<RunEnd>): WriteStart {
        val status = engine.awaitStatus { it != EngineStatus.CLEANUP_PREVIOUS_UPDATE }
            ?: return WriteStart.Refused(UpdateProblem.EngineStopped)
        if (status == EngineStatus.UPDATED_NEED_REBOOT) {
            return if (engineHoldsAppliedAttemptOf(release)) {
                WriteStart.AlreadyApplied
            } else {
                WriteStart.Refused(UpdateProblem.EngineRefused("another update waits for the restart"))
            }
        }
        if (status.runsPayload) {
            runs.cancelForReapply()?.let { return WriteStart.Refused(it) }
        }
        records.update { record ->
            record.copy(attempt = record.attempt?.copy(payloadFileHashBase64 = source.fileHashBase64))
        }
        return when (val started = runs.apply(source, inbox)) {
            is RunStart.Applying -> WriteStart.Applying(started.runId)
            is RunStart.Refused -> WriteStart.Refused(UpdateProblem.EngineRefused(started.cause))
        }
    }

    /**
     * update_engine reports the success of a run before it reports UPDATED_NEED_REBOOT
     * (aosp/update_attempter_android.cc TerminateUpdateAndNotify, read 2026-12-05), so the update counts as applied
     * only once that status follows.
     */
    private suspend fun finishWriting(code: EngineErrorCode, payload: OpenedPayload?): SessionEnd {
        if (!code.isSuccess) return SessionEnd.Stopped(UpdateProblem.EngineFailed(code))
        return when (engine.awaitStatus { !it.runsPayload }) {
            EngineStatus.UPDATED_NEED_REBOOT -> reportApplied(payload)
            else -> SessionEnd.Stopped(UpdateProblem.EngineStopped)
        }
    }

    private suspend fun markApplied(release: OfferedRelease, careMapProblem: UpdateProblem?) {
        careMapProblem?.let { Log.e(TAG, "updaterd did not write the care map: ${it.technicalSummary}") }
        val record = records.update { it.withAttemptApplied(careMapProblem) }
        events.onApplied(release, record.attempt?.origin)
    }

    private suspend fun reportApplied(payload: OpenedPayload?): SessionEnd.Applied {
        val report = payload?.reportApplied() ?: AppliedReport.Refused(
            UpdateProblem.DaemonUnavailable(DaemonUnreachable.PAYLOAD_NOT_OPEN).also {
                Log.e(TAG, "update_engine applied the update while no payload of updaterd was open")
            },
        )
        return SessionEnd.Applied((report as? AppliedReport.Refused)?.problem)
    }

    private fun engineHoldsAppliedAttemptOf(release: OfferedRelease): Boolean =
        engine.state.value?.status == EngineStatus.UPDATED_NEED_REBOOT &&
            records.record.value.attempt?.target?.tag == release.tag

    private fun recordCompletionOutsideSession(code: EngineErrorCode) {
        Log.i(TAG, "update_engine ended a payload of no open session with code ${code.value}")
        if (code.isSuccess || code.isCancel) return
        scope.launch {
            records.update { record ->
                if (record.attempt?.appliedAt == null) record.withAttemptProblem(UpdateProblem.EngineFailed(code)) else record
            }
        }
    }

    private inline fun updateSession(change: PayloadSession.() -> PayloadSession) {
        mutableSession.value = mutableSession.value?.change()
    }

    private fun assertMainThread() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "the installer runs on the main thread" }
    }

    private companion object {
        const val TAG = "Installer"
    }
}

private fun UpdaterRecord.withAttemptStarted(release: OfferedRelease, origin: InstallOrigin?, running: RunningBuild): UpdaterRecord {
    val continued = attempt?.takeIf { it.target.tag == release.tag && it.appliedAt == null }
    val started = continued?.copy(
        origin = origin ?: continued.origin,
        lastProblem = null,
        suspendedInEngine = false,
    )
        ?: InstallAttempt(target = release, from = running, origin = origin, startedAt = Instant.now())
    return copy(
        attempt = started,
        scheduledNightInstallTag = scheduledNightInstallTag.takeUnless { it == release.tag },
    )
}

private fun UpdaterRecord.withAttemptSuspended(suspended: Boolean): UpdaterRecord =
    copy(attempt = attempt?.copy(suspendedInEngine = suspended))

private fun UpdaterRecord.withAttemptApplied(problem: UpdateProblem?): UpdaterRecord =
    copy(attempt = attempt?.copy(appliedAt = Instant.now(), lastProblem = problem))

private fun UpdaterRecord.withAttemptProblem(problem: UpdateProblem): UpdaterRecord =
    copy(attempt = attempt?.copy(lastProblem = problem))
