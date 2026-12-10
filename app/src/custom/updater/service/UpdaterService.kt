// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.service

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import custom.updater.app.Updater
import custom.updater.app.updater
import custom.updater.install.readInstallProgress
import custom.updater.notify.InstallProgressShown
import kotlin.time.Duration.Companion.hours
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

class UpdaterService : Service() {
    private var watch: Job? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var lastStartId = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        val updater = updater
        try {
            startForeground(
                updater.notifications.installProgressId,
                updater.notifications.buildInstallProgress(shown = null),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } catch (refusal: ForegroundServiceStartNotAllowedException) {
            Log.w(TAG, "the system keeps the install out of the foreground, it runs only while the app does", refusal)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (updater.installer.session.value == null) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        holdWakeLock()
        if (watch?.isActive != true) watch = updater.scope.launch { showSessionUntilItEnds(updater) }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        updater.installer.pause()
        stopSelf()
    }

    override fun onDestroy() {
        watch?.cancel()
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        super.onDestroy()
    }

    private suspend fun showSessionUntilItEnds(updater: Updater) {
        updater.installer.session
            .combine(updater.engine.state) { session, engine ->
                session?.let {
                    val progress = readInstallProgress(it.target, it, engine)
                    InstallProgressShown(
                        progress.step,
                        progress.percent,
                        retrying = it.retrying,
                        transfer = progress.transfer,
                    )
                }
            }
            .distinctUntilChanged()
            .collect { shown ->
                if (shown == null) stopSelf(lastStartId) else updater.notifications.showInstallProgress(shown)
            }
    }

    private fun holdWakeLock() {
        val lock = wakeLock
            ?: getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_LOCK_TAG)
                .apply { setReferenceCounted(false) }
                .also { wakeLock = it }
        lock.acquire(WAKE_LOCK_LIMIT.inWholeMilliseconds)
    }

    companion object {
        private const val TAG = "UpdaterService"
        private const val WAKE_LOCK_TAG = "custom.updater:install"

        /**
         * The time a dataSync foreground service may run per day (ServiceInfo FOREGROUND_SERVICE_TYPE_DATA_SYNC, read
         * 2026-12-05); onTimeout pauses the install when it runs out.
         */
        private val WAKE_LOCK_LIMIT = 6.hours

        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, UpdaterService::class.java))
            } catch (refusal: ForegroundServiceStartNotAllowedException) {
                Log.w(TAG, "the system keeps the install out of the foreground, it runs only while the app does", refusal)
            }
        }
    }
}
