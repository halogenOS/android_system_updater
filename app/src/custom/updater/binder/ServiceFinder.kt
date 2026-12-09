// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.binder

import android.os.IBinder
import android.os.IServiceCallback
import android.os.IServiceManager
import android.os.RemoteException
import android.os.Service
import android.util.Log
import com.android.internal.os.BinderInternal
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** What a lookup of a service in servicemanager found. */
sealed interface ServiceLookup {
    /** An outcome that a wait for a service started at boot can have too. */
    sealed interface OfWait : ServiceLookup

    /** servicemanager refused or failed the lookup. */
    sealed interface Refusal : OfWait

    data class Registered(val binder: IBinder) : OfWait

    /** servicemanager hands out the service through an accessor, which this app does not use. */
    data object ThroughAccessor : OfWait

    data class NotRegistered(val waited: Duration) : ServiceLookup

    /** servicemanager does not let this app find the service, as when the security policy denies it. */
    data class FindRefused(val refusal: SecurityException) : Refusal

    data class ManagerFailed(val failure: RemoteException) : Refusal
}

/**
 * Looks services up in servicemanager. Unlike ServiceManager.waitForService, a lookup can be cancelled, and a refusal
 * of the security policy reaches the caller instead of a wait without end.
 */
class ServiceFinder(private val io: CoroutineDispatcher) {
    private val manager: IServiceManager = IServiceManager.Stub.asInterface(BinderInternal.getContextObject())

    /**
     * The service [name], which servicemanager starts when a client asks for it, as libbinder waits for it: the
     * lookup waits for its registration as long as getService does and asks for the service again each second, so a
     * lazy service that ended while servicemanager asked init to start it is started again.
     */
    suspend fun findOnRequest(name: String): ServiceLookup = catchingManagerErrors(refused = { it }) {
        request(name, IServiceManager::checkService2)?.let { return@catchingManagerErrors it }
        watching(name, refused = { it }) { registered ->
            withTimeoutOrNull(REGISTRATION_WAIT) {
                var found: ServiceLookup.OfWait? = null
                while (found == null) {
                    found = request(name, IServiceManager::getService2)
                        ?: withTimeoutOrNull(REQUEST_INTERVAL) { registered.await() }?.let(ServiceLookup::Registered)
                }
                found
            } ?: ServiceLookup.NotRegistered(REGISTRATION_WAIT)
        }
    }

    /**
     * The service [name], which init starts at boot, once it is registered. When it is not registered yet,
     * [onNotYetRegistered] runs at once and the wait goes on until the service registers or the caller cancels it.
     */
    suspend fun awaitBootService(name: String, onNotYetRegistered: () -> Unit): ServiceLookup.OfWait =
        watching(name, refused = { it }) { registered ->
            request(name, IServiceManager::checkService2) ?: run {
                onNotYetRegistered()
                ServiceLookup.Registered(registered.await())
            }
        }

    /** Runs [lookUp] while servicemanager reports the registration of [name] to it, with the refusals as outcomes. */
    private suspend fun <T : ServiceLookup> watching(
        name: String,
        refused: (ServiceLookup.Refusal) -> T,
        lookUp: suspend (registered: Deferred<IBinder>) -> T,
    ): T {
        val registered = CompletableDeferred<IBinder>()
        val callback = object : IServiceCallback.Stub() {
            override fun onRegistration(registeredName: String, binder: IBinder) {
                if (!registered.complete(binder)) Log.i(TAG, "$registeredName registered again during its lookup")
            }
        }
        return catchingManagerErrors(refused) {
            withContext(io) { manager.registerForNotifications(name, callback) }
            try {
                lookUp(registered)
            } finally {
                withContext(NonCancellable + io) { unregister(name, callback) }
            }
        }
    }

    private suspend inline fun <T : ServiceLookup> catchingManagerErrors(
        refused: (ServiceLookup.Refusal) -> T,
        call: () -> T,
    ): T = try {
        call()
    } catch (refusal: SecurityException) {
        refused(ServiceLookup.FindRefused(refusal))
    } catch (failure: RemoteException) {
        refused(ServiceLookup.ManagerFailed(failure))
    }

    /** What servicemanager hands out for [name] through [ask], or null while the service is not registered. */
    private suspend fun request(name: String, ask: IServiceManager.(String) -> Service): ServiceLookup.OfWait? {
        val service = withContext(io) { manager.ask(name) }
        return when (service.tag) {
            Service.Tag.serviceWithMetadata -> service.serviceWithMetadata.service?.let(ServiceLookup::Registered)
            else -> ServiceLookup.ThroughAccessor
        }
    }

    private fun unregister(name: String, callback: IServiceCallback) {
        try {
            manager.unregisterForNotifications(name, callback)
        } catch (failure: RemoteException) {
            Log.w(TAG, "the lookup of $name stays registered until this app ends", failure)
        } catch (refusal: RuntimeException) {
            Log.w(TAG, "servicemanager refused to end the lookup of $name", refusal)
        }
    }

    private companion object {
        const val TAG = "ServiceFinder"

        /** How long libbinder's getService waits for a service, frameworks/native/libs/binder/IServiceManager.cpp:595, read 2026-12-08. */
        val REGISTRATION_WAIT = 5.seconds

        /** How often libbinder's waitForService asks for a lazy service again, frameworks/native/libs/binder/IServiceManager.cpp:722-747, read 2026-12-09. */
        val REQUEST_INTERVAL = 1.seconds
    }
}
