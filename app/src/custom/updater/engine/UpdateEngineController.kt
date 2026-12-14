// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.engine

import android.os.Handler
import android.os.IBinder
import android.os.IUpdateEngine
import android.os.Looper
import android.os.RemoteException
import android.os.UpdateEngine
import android.os.UpdateEngineCallback
import android.util.Log
import custom.updater.binder.ServiceFinder
import custom.updater.binder.ServiceLookup
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

sealed interface EngineCall {
    data object Accepted : EngineCall

    data class Refused(val cause: String) : EngineCall
}

enum class EngineReach {
    CONNECTING,
    CONNECTED,
    UNREACHABLE,
}

sealed interface EngineEvent {
    sealed interface Completed : EngineEvent {
        val code: EngineErrorCode
    }

    data class PayloadCompleted(override val code: EngineErrorCode) : Completed

    data class CleanupCompleted(override val code: EngineErrorCode) : Completed

    data object Disconnected : EngineEvent
}

fun interface EngineEventListener {
    fun onEngineEvent(event: EngineEvent)
}

class UpdateEngineController(
    private val scope: CoroutineScope,
    private val finder: ServiceFinder,
    private val io: CoroutineDispatcher,
) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val mutableState = MutableStateFlow<EngineState?>(null)
    private val mutableReach = MutableStateFlow(EngineReach.CONNECTING)
    private val listeners = mutableListOf<EngineEventListener>()
    private var engine: UpdateEngine? = null
    private var binder: IUpdateEngine? = null
    private var binding = 0L
    private var cleanup: CleanupProgress = CleanupProgress.NotRunning

    val state: StateFlow<EngineState?> = mutableState.asStateFlow()

    val reach: StateFlow<EngineReach> = mutableReach.asStateFlow()

    fun start() {
        scope.launch { keepBound() }
    }

    fun listen(listener: EngineEventListener) {
        assertMainThread()
        listeners += listener
    }

    suspend fun awaitStatus(settled: (EngineStatus) -> Boolean = { true }): EngineStatus? =
        state.combine(reach) { state, reach -> state?.status to reach }
            .first { (status, reach) -> status?.let(settled) == true || reach == EngineReach.UNREACHABLE }
            .let { (status, _) -> status?.takeIf(settled) }

    fun apply(source: PayloadSource): EngineCall = call("applyPayload") {
        applyPayload(source.url, 0L, source.size.bytes, source.engineHeaders)
    }

    fun applyLocal(source: LocalPayloadSource): EngineCall = call("applyPayloadFd") {
        applyPayload(source.assetFd, source.engineHeaders)
    }

    fun suspendApplying(): EngineCall = call("suspend") { suspend() }

    fun resumeApplying(): EngineCall = call("resume") { resume() }

    fun cancelApplying(): EngineCall = call("cancel") { cancel() }

    suspend fun skipOptionalPostinstall(): EngineCall {
        assertMainThread()
        val bound = binder ?: return EngineCall.Refused("update_engine is not bound")
        return withContext(io) {
            runEngineCall("skipOptionalPostinstall") { bound.skipOptionalPostinstall() }
        }
    }

    private suspend fun keepBound() {
        try {
            bindWhileReachable()
        } finally {
            unbind()
        }
    }

    private suspend fun bindWhileReachable() {
        var rebindDelay = FIRST_REBIND_DELAY
        while (true) {
            val service = findService() ?: return
            mutableReach.value = EngineReach.CONNECTING
            when (bindTo(service)) {
                Binding.BOUND -> {
                    rebindDelay = FIRST_REBIND_DELAY
                    mutableReach.value = EngineReach.CONNECTED
                    awaitDeath(service)
                    Log.w(TAG, "update_engine died, binding again once it is back")
                    dropBinding()
                }
                Binding.SERVICE_GONE -> {
                    dropBinding()
                    delay(rebindDelay)
                    rebindDelay = (rebindDelay * 2).coerceAtMost(LAST_REBIND_DELAY)
                }
                Binding.REFUSED -> {
                    dropBinding()
                    mutableReach.value = EngineReach.UNREACHABLE
                    return
                }
            }
        }
    }

    /**
     * update_engine once it is registered, reported unreachable while it is not, or null once servicemanager refuses
     * or fails the lookup.
     */
    private suspend fun findService(): IBinder? {
        val lookup = finder.awaitBootService(SERVICE_NAME) {
            Log.w(TAG, "$SERVICE_NAME is not registered, this app waits for it")
            mutableReach.value = EngineReach.UNREACHABLE
        }
        return when (lookup) {
            is ServiceLookup.Registered -> lookup.binder
            ServiceLookup.ThroughAccessor -> {
                Log.e(TAG, "servicemanager hands out $SERVICE_NAME through an accessor, which this app does not use")
                markUnreachable()
            }
            is ServiceLookup.FindRefused -> {
                Log.e(TAG, "servicemanager does not let this app find $SERVICE_NAME", lookup.refusal)
                markUnreachable()
            }
            is ServiceLookup.ManagerFailed -> {
                Log.e(TAG, "servicemanager failed to look up $SERVICE_NAME", lookup.failure)
                markUnreachable()
            }
        }
    }

    private fun markUnreachable(): Nothing? {
        mutableReach.value = EngineReach.UNREACHABLE
        return null
    }

    private fun bindTo(service: IBinder): Binding {
        val created = try {
            UpdateEngine()
        } catch (refusal: SecurityException) {
            Log.e(TAG, "this app may not use update_engine", refusal)
            return Binding.REFUSED
        } catch (missing: IllegalStateException) {
            Log.w(TAG, "update_engine left before the binding", missing)
            return Binding.SERVICE_GONE
        }
        val current = ++binding
        engine = created
        binder = IUpdateEngine.Stub.asInterface(service)
        val bound = try {
            created.bind(callbackFor(current), mainHandler)
        } catch (refusal: SecurityException) {
            Log.e(TAG, "update_engine refused this app", refusal)
            return Binding.REFUSED
        } catch (failure: RuntimeException) {
            Log.w(TAG, "update_engine left during the binding", failure)
            return Binding.SERVICE_GONE
        }
        if (!bound) Log.e(TAG, "update_engine refused the callback")
        return if (bound) Binding.BOUND else Binding.REFUSED
    }

    private fun callbackFor(current: Long) = object : UpdateEngineCallback() {
        override fun onStatusUpdate(status: Int, percent: Float) {
            if (current != binding) return
            val known = EngineStatus.ofCode(status)
            if (known == null) {
                Log.w(TAG, "update_engine reported the unknown status $status")
                return
            }
            val reported = EngineState(known, percent)
            cleanup = cleanup.after(reported)
            if (cleanup !is CleanupProgress.Ending) mutableState.value = reported
        }

        override fun onPayloadApplicationComplete(errorCode: Int) {
            if (current != binding) return
            val code = EngineErrorCode(errorCode)
            when (val ended = cleanup) {
                CleanupProgress.NotRunning -> deliver(EngineEvent.PayloadCompleted(code))
                CleanupProgress.Running, is CleanupProgress.Ending -> {
                    cleanup = CleanupProgress.NotRunning
                    deliver(EngineEvent.CleanupCompleted(code))
                    if (ended is CleanupProgress.Ending) mutableState.value = ended.idle
                }
            }
        }
    }

    private fun dropBinding() {
        binding++
        cleanup = CleanupProgress.NotRunning
        unbind()
        mutableReach.value = EngineReach.CONNECTING
        mutableState.value = null
        deliver(EngineEvent.Disconnected)
    }

    private fun unbind() {
        binder = null
        val bound = engine ?: return
        engine = null
        try {
            bound.unbind()
        } catch (gone: RuntimeException) {
            Log.w(TAG, "update_engine is gone, so the callback is dropped with it", gone)
        }
    }

    private fun deliver(event: EngineEvent) {
        assertMainThread()
        listeners.forEach { it.onEngineEvent(event) }
    }

    private suspend fun awaitDeath(service: IBinder) = suspendCancellableCoroutine { died ->
        val recipient = IBinder.DeathRecipient { died.resume(Unit) }
        try {
            service.linkToDeath(recipient, 0)
        } catch (gone: RemoteException) {
            Log.w(TAG, "update_engine died before its death could be watched", gone)
            died.resume(Unit)
            return@suspendCancellableCoroutine
        }
        died.invokeOnCancellation { service.unlinkToDeath(recipient, 0) }
    }

    private inline fun call(name: String, block: UpdateEngine.() -> Unit): EngineCall {
        assertMainThread()
        val bound = engine ?: return EngineCall.Refused("update_engine is not bound")
        return runEngineCall(name) { bound.block() }
    }

    private inline fun runEngineCall(name: String, block: () -> Unit): EngineCall = try {
        block()
        EngineCall.Accepted
    } catch (refusal: Exception) {
        if (refusal !is RemoteException && refusal !is RuntimeException) throw refusal
        Log.w(TAG, "update_engine refused $name", refusal)
        EngineCall.Refused(refusal.message ?: refusal.javaClass.simpleName)
    }

    private fun assertMainThread() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "the update_engine binding is used on the main thread" }
    }

    /**
     * After cleaning up a previous update, update_engine reports IDLE before the completion of the cleanup, while a
     * payload run reports its completion before IDLE (aosp/update_attempter_android.cc TerminateUpdateAndNotify, read
     * 2026-12-05). The IDLE of a cleanup is held back until its completion, so no payload starts in between and the
     * completion is not taken for the end of a payload run.
     */
    private sealed interface CleanupProgress {
        data object NotRunning : CleanupProgress

        data object Running : CleanupProgress

        data class Ending(val idle: EngineState) : CleanupProgress

        fun after(reported: EngineState): CleanupProgress = when {
            reported.status == EngineStatus.CLEANUP_PREVIOUS_UPDATE -> Running
            reported.status == EngineStatus.IDLE && this != NotRunning -> Ending(reported)
            else -> NotRunning
        }
    }

    private enum class Binding {
        BOUND,
        SERVICE_GONE,
        REFUSED,
    }

    private companion object {
        const val TAG = "UpdateEngineController"

        /** The name UpdateEngine looks up, frameworks/base/core/java/android/os/UpdateEngine.java, read 2026-12-05. */
        const val SERVICE_NAME = "android.os.UpdateEngineService"

        /** Product choice: the service manager clears a dead update_engine within moments, so binding again backs off from a quarter second up to two seconds. */
        val FIRST_REBIND_DELAY = 250.milliseconds
        val LAST_REBIND_DELAY = 2.seconds
    }
}
