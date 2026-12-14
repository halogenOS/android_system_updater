// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import android.os.Looper
import android.util.Log
import custom.updater.daemon.AppliedReport
import custom.updater.daemon.OpenedPayload
import custom.updater.daemon.PayloadEvent
import custom.updater.daemon.UpdaterDaemon
import custom.updater.engine.EngineCall
import custom.updater.engine.EngineErrorCode
import custom.updater.engine.EngineStatus
import custom.updater.engine.PayloadSource
import custom.updater.engine.UpdateEngineController
import custom.updater.local.LocalOtaInspector
import custom.updater.local.LocalOtaPackage
import custom.updater.local.OpenedLocalPayload
import custom.updater.problem.DaemonFault
import custom.updater.problem.DaemonUnreachable
import custom.updater.problem.UpdateProblem
import custom.updater.problem.technicalSummary
import custom.updater.problem.withOriginOnlyAddress
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.RecordStore
import custom.updater.record.UpdaterRecord
import custom.updater.release.InstallTarget
import custom.updater.release.OfferedRelease
import custom.updater.release.RunningBuild
import custom.updater.release.StockHost
import custom.updater.release.SystemBuild
import custom.updater.remote.RemoteOtaPackage
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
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
    IN_APP_UPDATES_UNAVAILABLE,
}

sealed interface InstallRequest {
    data object Started : InstallRequest

    data class NeedsStockHostConsent(val hosts: List<StockHost>) : InstallRequest

    data object NeedsMobileDataConsent : InstallRequest

    data object NeedsUnmeteredNetwork : InstallRequest

    data class Busy(val reason: InstallCannotStart) : InstallRequest
}

sealed interface LocalInstallRequest {
    data object Started : LocalInstallRequest

    data class Busy(val reason: InstallCannotStart) : LocalInstallRequest
}

sealed interface UrlInstallRequest {
    data object Started : UrlInstallRequest

    data object NeedsMobileDataConsent : UrlInstallRequest

    data object NeedsUnmeteredNetwork : UrlInstallRequest

    data class Busy(val reason: InstallCannotStart) : UrlInstallRequest
}

sealed interface LocalResumeRequest {
    data object Started : LocalResumeRequest

    data class Busy(val reason: InstallCannotStart) : LocalResumeRequest

    data object NotSuspended : LocalResumeRequest
}

enum class NetworkPauseReason {
    NEEDS_MOBILE_DATA_CONSENT,
    NEEDS_UNMETERED_NETWORK,
}

enum class SkipOptimizationState {
    IDLE,
    SKIPPING,
    UNAVAILABLE,
}

data class PayloadSession(
    val target: InstallTarget,
    val writing: Boolean = false,
    val retrying: Boolean = false,
    val download: DownloadProgress? = null,
)

data class InstallStop(val target: InstallTarget, val problem: UpdateProblem)

data class NetworkPause(val target: InstallTarget, val reason: NetworkPauseReason) {
    val publishedRelease: OfferedRelease?
        get() = (target as? InstallTarget.Published)?.release
}

interface InstallEvents {
    fun onSessionStarted()

    fun onApplied(target: InstallTarget, origin: InstallOrigin?)

    fun onStopped(target: InstallTarget, problem: UpdateProblem)

    fun onPausedForNetwork(pause: NetworkPause, origin: InstallOrigin?)
}

private sealed interface EnginePrepare {
    data object Ready : EnginePrepare

    data object AlreadyApplied : EnginePrepare

    data class Refused(val problem: UpdateProblem) : EnginePrepare
}

private sealed interface WriteStart {
    data class Applying(val runId: Long) : WriteStart

    data object AlreadyApplied : WriteStart

    data class Refused(val problem: UpdateProblem) : WriteStart
}

private sealed interface LocalApplyStart {
    data class Applying(val runId: Long) : LocalApplyStart

    data object AlreadyApplied : LocalApplyStart

    data class Stopped(val problem: UpdateProblem) : LocalApplyStart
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
    private val localInspector: LocalOtaInspector,
    private val network: MeteredNetworkWatch,
    private val runningBuild: () -> RunningBuild,
    private val system: SystemBuild,
    private val events: InstallEvents,
) {
    private val mutableSession = MutableStateFlow<PayloadSession?>(null)
    private val mutableLastStop = MutableStateFlow<InstallStop?>(null)
    private val mutableLastNetworkPause = MutableStateFlow<NetworkPause?>(null)
    private val mutableSkipOptimization = MutableStateFlow(SkipOptimizationState.IDLE)
    private var sessionJob: Job? = null
    private var skipJob: Job? = null
    private var skipAcceptedAtProgress: Float? = null
    private var pausing = false
    private var activeRemoteOta: RemoteOtaPackage? = null
    private val runs = EngineRuns(engine, ::recordCompletionOutsideSession)

    val session: StateFlow<PayloadSession?> = mutableSession.asStateFlow()

    val lastStop: StateFlow<InstallStop?> = mutableLastStop.asStateFlow()

    val lastNetworkPause: StateFlow<NetworkPause?> = mutableLastNetworkPause.asStateFlow()

    val skipOptimization: StateFlow<SkipOptimizationState> = mutableSkipOptimization.asStateFlow()

    val hasPausedLocalInstall: Boolean
        get() = records.record.value.attempt?.let {
            it.target is InstallTarget.LocalPackage && it.suspendedInEngine && it.appliedAt == null
        } == true && engine.state.value?.status?.runsPayload == true

    val canStartInstall: Boolean
        get() = findCannotStart() == null && !hasPausedLocalInstall

    fun start() {
        assertMainThread()
        runs.start()
        scope.launch { reportAppliedUpdatesWithoutSession() }
        scope.launch { watchSkipOptimization() }
    }

    fun unconsentedStockHosts(release: OfferedRelease): List<StockHost> {
        val consented = records.record.value.consentedStockHosts
        return release.stockFirmwareHosts.filterNot(consented::contains)
    }

    fun requestInstall(
        release: OfferedRelease,
        origin: InstallOrigin,
        mobileDataConsent: Boolean = false,
    ): InstallRequest {
        assertMainThread()
        findCannotStart()?.let { return InstallRequest.Busy(it) }
        if (hasPausedLocalInstall) return InstallRequest.Busy(InstallCannotStart.ANOTHER_INSTALL_RUNS)
        val unconsented = unconsentedStockHosts(release)
        if (unconsented.isNotEmpty()) return InstallRequest.NeedsStockHostConsent(unconsented)
        val verdict = records.record.value.mobileDataPolicy.judge(
            metered = network.isMetered,
            consentGiven = mobileDataConsent,
        )
        when (verdict) {
            NetworkVerdict.ALLOWED -> Unit
            NetworkVerdict.NEEDS_CONSENT -> return InstallRequest.NeedsMobileDataConsent
            NetworkVerdict.NEEDS_UNMETERED_NETWORK -> return InstallRequest.NeedsUnmeteredNetwork
        }
        activeRemoteOta = null
        startSession(release, origin, mobileDataConsent)
        return InstallRequest.Started
    }

    fun requestUrlInstall(ota: RemoteOtaPackage, mobileDataConsent: Boolean = false): UrlInstallRequest {
        assertMainThread()
        findCannotStart()?.let { return UrlInstallRequest.Busy(it) }
        if (hasPausedLocalInstall) return UrlInstallRequest.Busy(InstallCannotStart.ANOTHER_INSTALL_RUNS)
        val verdict = records.record.value.mobileDataPolicy.judge(
            metered = network.isMetered,
            consentGiven = mobileDataConsent,
        )
        when (verdict) {
            NetworkVerdict.ALLOWED -> Unit
            NetworkVerdict.NEEDS_CONSENT -> return UrlInstallRequest.NeedsMobileDataConsent
            NetworkVerdict.NEEDS_UNMETERED_NETWORK -> return UrlInstallRequest.NeedsUnmeteredNetwork
        }
        activeRemoteOta = ota
        startUrlSession(ota, mobileDataConsent)
        return UrlInstallRequest.Started
    }

    fun pausedRemotePackageFor(target: InstallTarget.RemotePackage): RemoteOtaPackage? {
        assertMainThread()
        return activeRemoteOta?.takeIf { it.target == target }
    }

    fun requestLocalInstall(ota: LocalOtaPackage): LocalInstallRequest {
        assertMainThread()
        findCannotStart()?.let { return LocalInstallRequest.Busy(it) }
        activeRemoteOta = null
        startLocalSession(ota)
        return LocalInstallRequest.Started
    }

    fun resumeLocalInstall(target: InstallTarget.LocalPackage): LocalResumeRequest {
        assertMainThread()
        findCannotStart()?.let { return LocalResumeRequest.Busy(it) }
        val attempt = records.record.value.attempt
        if (attempt?.target != target || !attempt.suspendedInEngine) {
            return LocalResumeRequest.NotSuspended
        }
        if (engine.state.value?.status?.runsPayload != true) {
            scope.launch { recordStop(target, UpdateProblem.EngineStopped) }
            return LocalResumeRequest.NotSuspended
        }
        resumeLocalSession(target)
        return LocalResumeRequest.Started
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
        resetSkipOptimization()
        val activeTarget = mutableSession.value?.target
        val paused = runs.stopForPause()
        val job = sessionJob
        job?.cancel()
        scope.launch {
            try {
                job?.join()
                if (activeTarget is InstallTarget.LocalPackage) {
                    when (paused) {
                        PausedRun.SUSPENDED -> records.update { it.withAttemptSuspended(true) }
                        PausedRun.CANCELLED -> recordStop(activeTarget, UpdateProblem.EngineStopped)
                        PausedRun.NOTHING_RAN -> records.update { record ->
                            if (record.attempt?.appliedAt == null && record.attempt?.suspendedInEngine == false) {
                                record.copy(attempt = null)
                            } else {
                                record
                            }
                        }
                    }
                } else {
                    records.update { it.withAttemptSuspended(paused == PausedRun.SUSPENDED) }
                }
            } finally {
                pausing = false
            }
        }
    }

    fun skipOptionalPostinstall() {
        assertMainThread()
        if (mutableSkipOptimization.value == SkipOptimizationState.SKIPPING || skipJob?.isActive == true || pausing) return
        val current = engine.state.value ?: return
        if (current.status != EngineStatus.FINALIZING) return
        val startingProgress = current.progress.takeUnless(Float::isNaN) ?: 0f
        skipAcceptedAtProgress = null
        mutableSkipOptimization.value = SkipOptimizationState.SKIPPING
        skipJob = scope.launch {
            try {
                when (val call = engine.skipOptionalPostinstall()) {
                    EngineCall.Accepted -> {
                        val latest = engine.state.value
                        when {
                            latest == null ||
                                (latest.status != EngineStatus.FINALIZING && latest.status != EngineStatus.UPDATED_NEED_REBOOT) ->
                                mutableSkipOptimization.value = SkipOptimizationState.IDLE
                            latest.status == EngineStatus.FINALIZING &&
                                latest.progress > startingProgress &&
                                latest.progress < 1f ->
                                mutableSkipOptimization.value = SkipOptimizationState.IDLE
                            latest.status == EngineStatus.FINALIZING ->
                                skipAcceptedAtProgress = startingProgress
                        }
                    }
                    is EngineCall.Refused -> {
                        Log.w(TAG, "update_engine refused to skip optional postinstall: ${call.cause}")
                        mutableSkipOptimization.value = if (engine.state.value?.status == EngineStatus.FINALIZING) {
                            SkipOptimizationState.UNAVAILABLE
                        } else {
                            SkipOptimizationState.IDLE
                        }
                    }
                }
            } finally {
                if (skipJob === coroutineContext[Job]) skipJob = null
            }
        }
    }

    private fun findCannotStart(): InstallCannotStart? {
        if (!system.supportsInAppUpdates) return InstallCannotStart.IN_APP_UPDATES_UNAVAILABLE
        if (sessionJob?.isActive == true || pausing) return InstallCannotStart.ANOTHER_INSTALL_RUNS
        return when (engine.state.value?.status) {
            null -> InstallCannotStart.ENGINE_NOT_CONNECTED
            EngineStatus.UPDATED_NEED_REBOOT -> InstallCannotStart.UPDATE_WAITS_FOR_RESTART
            EngineStatus.CLEANUP_PREVIOUS_UPDATE -> InstallCannotStart.PREVIOUS_UPDATE_FINISHING
            else -> null
        }
    }

    private fun launchSession(
        target: InstallTarget,
        initiallyWriting: Boolean = false,
        body: suspend (Channel<RunEnd>) -> Unit,
    ) {
        val inbox = Channel<RunEnd>(Channel.UNLIMITED)
        mutableLastStop.value = null
        mutableLastNetworkPause.value = null
        resetSkipOptimization()
        mutableSession.value = PayloadSession(target, writing = initiallyWriting)
        sessionJob = scope.launch {
            try {
                body(inbox)
            } finally {
                inbox.close()
                runs.detach(inbox)
                mutableSession.value = null
            }
        }
    }

    private fun startSession(release: OfferedRelease, origin: InstallOrigin?, mobileDataConsent: Boolean) {
        val target = InstallTarget.Published(release)
        val previousAttempt = records.record.value.attempt
        launchSession(target) { inbox ->
            records.update { it.withAttemptStarted(target, origin, runningBuild()) }
            events.onSessionStarted()
            coroutineScope {
                val networkWatch = launch { pauseWhenNetworkForbids(target, origin, mobileDataConsent) }
                try {
                    runSession(release, previousAttempt, inbox)
                } finally {
                    networkWatch.cancel()
                }
            }
        }
    }

    private fun startUrlSession(ota: RemoteOtaPackage, mobileDataConsent: Boolean) {
        val target = ota.target
        val previousAttempt = records.record.value.attempt
        launchSession(target) { inbox ->
            records.update {
                it.withAttemptStarted(
                    target = target,
                    origin = InstallOrigin.PERSON,
                    running = runningBuild(),
                    payloadFileHashBase64 = ota.fileHashBase64,
                )
            }
            events.onSessionStarted()
            coroutineScope {
                val networkWatch = launch { pauseWhenNetworkForbids(target, InstallOrigin.PERSON, mobileDataConsent) }
                try {
                    runUrlSession(ota, previousAttempt, inbox)
                } finally {
                    networkWatch.cancel()
                }
            }
        }
    }

    private fun startLocalSession(ota: LocalOtaPackage) {
        val previousAttempt = records.record.value.attempt
        launchSession(ota.target) { inbox ->
            records.update {
                it.withAttemptStarted(
                    target = ota.target,
                    origin = InstallOrigin.PERSON,
                    running = runningBuild(),
                    payloadFileHashBase64 = ota.fileHashBase64,
                )
            }
            events.onSessionStarted()
            var applyStarted = false
            val start = localInspector.withOpenedPayload(ota) { opened ->
                when (opened) {
                    is OpenedLocalPayload.Unusable ->
                        LocalApplyStart.Stopped(UpdateProblem.LocalPackageUnusable(opened.reason))
                    is OpenedLocalPayload.Ready -> when (val prep = prepareEngineForApply(ota.target, previousAttempt, ota.fileHashBase64)) {
                        EnginePrepare.AlreadyApplied -> LocalApplyStart.AlreadyApplied
                        is EnginePrepare.Refused -> LocalApplyStart.Stopped(prep.problem)
                        EnginePrepare.Ready -> when (val started = runs.applyLocal(opened.source, inbox)) {
                            is RunStart.Applying -> {
                                applyStarted = true
                                LocalApplyStart.Applying(started.runId)
                            }
                            is RunStart.Refused -> LocalApplyStart.Stopped(UpdateProblem.EngineRefused(started.cause))
                        }
                    }
                }
            }
            val end = when (start) {
                LocalApplyStart.AlreadyApplied -> SessionEnd.Applied(careMapProblem = null)
                is LocalApplyStart.Stopped -> SessionEnd.Stopped(start.problem)
                is LocalApplyStart.Applying -> {
                    updateSession { copy(writing = true) }
                    awaitLocalRunEnd(start.runId, inbox)
                }
            }
            concludeLocalSession(ota.target, end, applyStarted)
        }
    }

    private fun resumeLocalSession(target: InstallTarget.LocalPackage) {
        launchSession(target, initiallyWriting = true) { inbox ->
            records.update { record ->
                record.copy(attempt = record.attempt?.copy(lastProblem = null, suspendedInEngine = false))
            }
            events.onSessionStarted()
            val started = runs.resume(inbox)
            val end = when (started) {
                is RunStart.Applying -> awaitLocalRunEnd(started.runId, inbox)
                is RunStart.Refused -> SessionEnd.Stopped(UpdateProblem.EngineRefused(started.cause))
            }
            concludeLocalSession(target, end, applyStarted = started is RunStart.Applying)
        }
    }

    private suspend fun concludeLocalSession(
        target: InstallTarget.LocalPackage,
        end: SessionEnd,
        applyStarted: Boolean,
    ) {
        val settled = if (end is SessionEnd.Stopped && applyStarted && engine.state.value?.status == EngineStatus.UPDATED_NEED_REBOOT) {
            SessionEnd.Applied(careMapProblem = null)
        } else {
            end
        }
        when (settled) {
            is SessionEnd.Applied -> markApplied(target, careMapProblem = null)
            is SessionEnd.Stopped -> {
                if (applyStarted) runs.cancel()
                recordStop(target, settled.problem)
            }
        }
    }

    private suspend fun awaitLocalRunEnd(runId: Long, inbox: Channel<RunEnd>): SessionEnd {
        while (true) {
            val ended = inbox.receive()
            if (ended.runId != runId) {
                Log.i(TAG, "the superseded run ${ended.runId} of update_engine ended: $ended")
                continue
            }
            return when (ended) {
                is RunEnd.Completed -> finishEngineRun(ended.code) { SessionEnd.Applied(careMapProblem = null) }
                is RunEnd.EngineLost -> SessionEnd.Stopped(UpdateProblem.EngineStopped)
            }
        }
    }

    private fun resetSkipOptimization() {
        skipJob?.cancel()
        skipJob = null
        skipAcceptedAtProgress = null
        mutableSkipOptimization.value = SkipOptimizationState.IDLE
    }

    private suspend fun watchSkipOptimization() {
        engine.state.collect { state ->
            when {
                state == null -> resetSkipOptimization()
                state.status == EngineStatus.FINALIZING -> {
                    val anchor = skipAcceptedAtProgress
                    if (mutableSkipOptimization.value == SkipOptimizationState.SKIPPING &&
                        anchor != null &&
                        state.progress > anchor &&
                        state.progress < 1f
                    ) {
                        resetSkipOptimization()
                    }
                }
                state.status == EngineStatus.UPDATED_NEED_REBOOT -> {
                    if (mutableSkipOptimization.value == SkipOptimizationState.UNAVAILABLE) {
                        resetSkipOptimization()
                    }
                }
                else -> resetSkipOptimization()
            }
        }
    }

    private suspend fun reportAppliedUpdatesWithoutSession() {
        combine(engine.state, records.record, mutableSession) { state, record, session ->
            record.attempt.takeIf {
                session == null &&
                    state?.status == EngineStatus.UPDATED_NEED_REBOOT &&
                    it?.appliedAt == null &&
                    it?.lastProblem == null &&
                    it?.payloadFileHashBase64 != null
            }
        }
            .distinctUntilChanged()
            .collectLatest { attempt ->
                if (attempt == null || sessionJob?.isActive == true) return@collectLatest
                when (val target = attempt.target) {
                    is InstallTarget.Published -> {
                        Log.i(TAG, "update_engine applied ${target.release.tag} outside a session, updaterd hears of it now")
                        val report = daemon.reportApplied(target.release.tag)
                        markApplied(target, (report as? AppliedReport.Refused)?.problem)
                    }
                    is InstallTarget.LocalPackage -> {
                        Log.i(TAG, "update_engine applied local package ${target.displayName} outside a session")
                        markApplied(target, careMapProblem = null)
                    }
                    is InstallTarget.RemotePackage -> {
                        Log.i(TAG, "update_engine applied remote package ${target.displayName} outside a session")
                        markApplied(target, careMapProblem = null)
                    }
                }
            }
    }

    private suspend fun pauseWhenNetworkForbids(target: InstallTarget, origin: InstallOrigin?, mobileDataConsent: Boolean) {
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
        val networkPause = NetworkPause(target, reason)
        mutableLastNetworkPause.value = networkPause
        events.onPausedForNetwork(networkPause, origin)
        pause()
    }

    private suspend fun runSession(release: OfferedRelease, previousAttempt: InstallAttempt?, inbox: Channel<RunEnd>) {
        val target = InstallTarget.Published(release)
        var reopenAllowed = true
        while (true) {
            val eventsFlow = daemon.openPayload(
                release.tag,
                records.record.value.consentedStockHosts,
            )
            val (end, applyStarted) = streamPayload(target, previousAttempt, null, eventsFlow, inbox)
            val settled = if (end is SessionEnd.Stopped && applyStarted && engine.state.value?.status == EngineStatus.UPDATED_NEED_REBOOT) {
                SessionEnd.Applied(end.problem)
            } else {
                end
            }
            when (settled) {
                is SessionEnd.Applied -> {
                    markApplied(target, settled.careMapProblem)
                    return
                }
                is SessionEnd.Stopped -> {
                    val problem = settled.problem
                    runs.cancel()
                    if (reopenAllowed && problem == UpdateProblem.DaemonFailed(DaemonFault.LOCAL_COPY_UNREADABLE)) {
                        Log.i(TAG, "a copy on this phone cannot be read, the payload opens again without it")
                        reopenAllowed = false
                        updateSession { copy(writing = false, download = null) }
                        continue
                    }
                    recordStop(target, problem)
                    return
                }
            }
        }
    }

    private suspend fun runUrlSession(ota: RemoteOtaPackage, previousAttempt: InstallAttempt?, inbox: Channel<RunEnd>) {
        val target = ota.target
        val eventsFlow = daemon.openUrlPayload(ota.url, ota.acceptedCertDer, ota.fileHash)
        val (end, applyStarted) = streamPayload(target, previousAttempt, ota.fileHashBase64, eventsFlow, inbox)
        val settled = if (end is SessionEnd.Stopped && applyStarted && engine.state.value?.status == EngineStatus.UPDATED_NEED_REBOOT) {
            SessionEnd.Applied(end.problem)
        } else {
            end
        }
        when (settled) {
            is SessionEnd.Applied -> {
                activeRemoteOta = null
                markApplied(target, settled.careMapProblem)
            }
            is SessionEnd.Stopped -> {
                runs.cancel()
                recordStop(target, settled.problem)
            }
        }
    }

    private suspend fun streamPayload(
        target: InstallTarget,
        previousAttempt: InstallAttempt?,
        expectedFileHashBase64: String?,
        eventsFlow: Flow<PayloadEvent>,
        inbox: Channel<RunEnd>,
    ): Pair<SessionEnd, Boolean> = coroutineScope {
        val payloadEvents = eventsFlow.produceIn(this)
        val speed = DownloadSpeed()
        var payload: OpenedPayload? = null
        var runId: Long? = null
        var applyStarted = false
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
                            is PayloadEvent.Ready -> when (
                                val start = startWriting(event.source, target, previousAttempt, expectedFileHashBase64, inbox)
                            ) {
                                is WriteStart.Applying -> {
                                    runId = start.runId
                                    applyStarted = true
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
                                val reported = sanitizeProblemForTarget(target, event.problem)
                                Log.w(TAG, "updaterd fetches again after ${event.failedTries} tries: ${reported.technicalSummary}")
                                updateSession { copy(retrying = true) }
                                null
                            }
                            is PayloadEvent.Failed -> SessionEnd.Stopped(sanitizeProblemForTarget(target, event.problem))
                        }
                    }
                    inbox.onReceive { ended ->
                        if (ended.runId != runId) {
                            Log.i(TAG, "the superseded run ${ended.runId} of update_engine ended: $ended")
                            null
                        } else {
                            when (ended) {
                                is RunEnd.Completed -> finishEngineRun(ended.code) { reportApplied(payload) }
                                is RunEnd.EngineLost -> SessionEnd.Stopped(UpdateProblem.EngineStopped)
                            }
                        }
                    }
                }
            }
            end to applyStarted
        } finally {
            payloadEvents.cancel()
        }
    }

    private suspend fun startWriting(
        source: PayloadSource,
        target: InstallTarget,
        previousAttempt: InstallAttempt?,
        expectedFileHashBase64: String?,
        inbox: Channel<RunEnd>,
    ): WriteStart {
        when (val prep = prepareEngineForApply(target, previousAttempt, expectedFileHashBase64)) {
            EnginePrepare.AlreadyApplied -> return WriteStart.AlreadyApplied
            is EnginePrepare.Refused -> return WriteStart.Refused(prep.problem)
            EnginePrepare.Ready -> Unit
        }
        records.update { record ->
            record.copy(attempt = record.attempt?.copy(payloadFileHashBase64 = source.fileHashBase64))
        }
        return when (val started = runs.apply(source, inbox)) {
            is RunStart.Applying -> WriteStart.Applying(started.runId)
            is RunStart.Refused -> WriteStart.Refused(UpdateProblem.EngineRefused(started.cause))
        }
    }

    private suspend fun prepareEngineForApply(
        target: InstallTarget,
        previousAttempt: InstallAttempt?,
        payloadFileHashBase64: String? = null,
    ): EnginePrepare {
        val status = engine.awaitStatus { it != EngineStatus.CLEANUP_PREVIOUS_UPDATE }
            ?: return EnginePrepare.Refused(UpdateProblem.EngineStopped)
        if (status == EngineStatus.UPDATED_NEED_REBOOT) {
            return if (previousAttempt != null && attemptMatches(previousAttempt, target, payloadFileHashBase64)) {
                EnginePrepare.AlreadyApplied
            } else {
                EnginePrepare.Refused(UpdateProblem.EngineRefused("another update waits for the restart"))
            }
        }
        if (status.runsPayload) {
            runs.cancelForReapply()?.let { return EnginePrepare.Refused(it) }
        }
        return EnginePrepare.Ready
    }

    /**
     * update_engine reports the success of a run before it reports UPDATED_NEED_REBOOT
     * (aosp/update_attempter_android.cc TerminateUpdateAndNotify, read 2026-12-05), so the update counts as applied
     * only once that status follows.
     */
    private suspend fun finishEngineRun(
        code: EngineErrorCode,
        onApplied: suspend () -> SessionEnd.Applied,
    ): SessionEnd {
        if (!code.isSuccess) return SessionEnd.Stopped(UpdateProblem.EngineFailed(code))
        return when (engine.awaitStatus { !it.runsPayload }) {
            EngineStatus.UPDATED_NEED_REBOOT -> onApplied()
            else -> SessionEnd.Stopped(UpdateProblem.EngineStopped)
        }
    }

    private suspend fun markApplied(target: InstallTarget, careMapProblem: UpdateProblem?) {
        resetSkipOptimization()
        careMapProblem?.let { Log.e(TAG, "updaterd did not write the care map: ${it.technicalSummary}") }
        val record = records.update { it.withAttemptApplied(careMapProblem) }
        events.onApplied(target, record.attempt?.origin)
    }

    private suspend fun recordStop(target: InstallTarget, problem: UpdateProblem) {
        val sanitized = sanitizeProblemForTarget(target, problem)
        Log.e(TAG, "the install of ${target.displayName} stopped: ${sanitized.technicalSummary}")
        records.update { it.withAttemptProblem(sanitized) }
        mutableLastStop.value = InstallStop(target, sanitized)
        events.onStopped(target, sanitized)
    }

    private fun sanitizeProblemForTarget(target: InstallTarget, problem: UpdateProblem): UpdateProblem =
        if (target is InstallTarget.RemotePackage) problem.withOriginOnlyAddress() else problem

    private suspend fun reportApplied(payload: OpenedPayload?): SessionEnd.Applied {
        val report = payload?.reportApplied() ?: AppliedReport.Refused(
            UpdateProblem.DaemonUnavailable(DaemonUnreachable.PAYLOAD_NOT_OPEN).also {
                Log.e(TAG, "update_engine applied the update while no payload of updaterd was open")
            },
        )
        return SessionEnd.Applied((report as? AppliedReport.Refused)?.problem)
    }

    private fun attemptMatches(
        previous: InstallAttempt,
        next: InstallTarget,
        payloadFileHashBase64: String?,
    ): Boolean = when (next) {
        is InstallTarget.Published -> previous.target.matchesRelease(next.release.tag)
        is InstallTarget.LocalPackage ->
            previous.target is InstallTarget.LocalPackage &&
                payloadFileHashBase64 != null &&
                previous.payloadFileHashBase64 == payloadFileHashBase64
        is InstallTarget.RemotePackage ->
            previous.target is InstallTarget.RemotePackage &&
                payloadFileHashBase64 != null &&
                previous.payloadFileHashBase64 == payloadFileHashBase64
    }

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

private fun UpdaterRecord.withAttemptStarted(
    target: InstallTarget,
    origin: InstallOrigin?,
    running: RunningBuild,
    payloadFileHashBase64: String? = null,
): UpdaterRecord {
    val publishedTag = target.publishedTag
    val continued = when {
        publishedTag != null -> attempt?.takeIf { it.target.matchesRelease(publishedTag) && it.appliedAt == null }
        target is InstallTarget.RemotePackage && payloadFileHashBase64 != null ->
            attempt?.takeIf {
                it.target is InstallTarget.RemotePackage &&
                    it.appliedAt == null &&
                    it.payloadFileHashBase64 == payloadFileHashBase64
            }
        else -> null
    }
    val started = continued?.copy(
        origin = origin ?: continued.origin,
        lastProblem = null,
        suspendedInEngine = false,
    )
        ?: InstallAttempt(
            target = target,
            from = running,
            origin = origin,
            startedAt = Instant.now(),
            payloadFileHashBase64 = payloadFileHashBase64,
        )
    return copy(
        attempt = started,
        scheduledNightInstall = scheduledNightInstall.takeUnless { publishedTag != null && it?.tag == publishedTag },
    )
}

private fun UpdaterRecord.withAttemptSuspended(suspended: Boolean): UpdaterRecord =
    copy(attempt = attempt?.copy(suspendedInEngine = suspended))

private fun UpdaterRecord.withAttemptApplied(problem: UpdateProblem?): UpdaterRecord =
    copy(attempt = attempt?.copy(appliedAt = Instant.now(), lastProblem = problem))

private fun UpdaterRecord.withAttemptProblem(problem: UpdateProblem): UpdaterRecord =
    copy(attempt = attempt?.copy(lastProblem = problem, suspendedInEngine = false))
