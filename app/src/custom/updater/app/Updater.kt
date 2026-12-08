// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.app

import android.app.job.JobScheduler
import android.content.Context
import android.net.ConnectivityManager
import android.os.Build
import android.os.PowerManager
import android.util.AtomicFile
import custom.updater.binder.ServiceFinder
import custom.updater.check.UpdateChecker
import custom.updater.daemon.UpdaterDaemon
import custom.updater.engine.UpdateEngineController
import custom.updater.install.InstallEvents
import custom.updater.install.Installer
import custom.updater.install.MeteredNetworkWatch
import custom.updater.install.NetworkPause
import custom.updater.notify.UpdateNotifications
import custom.updater.outcome.AttemptEvents
import custom.updater.outcome.AttemptReconciler
import custom.updater.problem.UpdateProblem
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.RecordStore
import custom.updater.release.OfferedRelease
import custom.updater.release.SystemBuild
import custom.updater.schedule.AutomaticUpdates
import custom.updater.schedule.SettingsEditor
import custom.updater.schedule.UpdateJobs
import custom.updater.service.UpdaterService
import java.io.File
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

class Updater(context: Context, val scope: CoroutineScope) {
    val system = SystemBuild(displayName = Build.DISPLAY, builtAt = Instant.ofEpochMilli(Build.TIME))
    val records = RecordStore(
        file = AtomicFile(File(context.createDeviceProtectedStorageContext().filesDir, RECORD_FILE_NAME)),
        io = Dispatchers.IO,
    )
    private val finder = ServiceFinder(Dispatchers.IO)
    val engine = UpdateEngineController(scope, finder)
    val notifications = UpdateNotifications(context)
    val jobs = UpdateJobs(context, context.getSystemService(JobScheduler::class.java))
    private val daemon = UpdaterDaemon(Dispatchers.IO, finder)
    val checker = UpdateChecker(records, daemon)
    val installer = Installer(
        scope = scope,
        records = records,
        daemon = daemon,
        engine = engine,
        network = MeteredNetworkWatch(context.getSystemService(ConnectivityManager::class.java)),
        runningBuild = { system.named(checker.state.value.report?.runningTag) },
        events = AppInstallEvents(context),
    )
    val automatic = AutomaticUpdates(
        records = records,
        checker = checker,
        installer = installer,
        engine = engine,
        jobs = jobs,
        offers = notifications::showAvailable,
        power = context.getSystemService(PowerManager::class.java),
    )
    val settings = SettingsEditor(records, checker, jobs, automatic)
    val reconciler = AttemptReconciler(
        scope = scope,
        records = records,
        engine = engine,
        checker = checker,
        jobs = jobs,
        automatic = automatic,
        system = system,
        events = AppAttemptEvents(),
    )

    fun start() {
        engine.start()
        installer.start()
        reconciler.start()
        jobs.scheduleChecks(records.record.value.checkSchedule)
        scope.launch { automatic.restoreInstallTonight() }
    }

    private inner class AppInstallEvents(private val context: Context) : InstallEvents {
        override fun onSessionStarted() {
            notifications.clearStatus()
            UpdaterService.start(context)
        }

        override fun onApplied(release: OfferedRelease, origin: InstallOrigin?) {
            notifications.showReadyToRestart(release)
            if (origin == InstallOrigin.NIGHT) scope.launch { automatic.restartTonight() }
        }

        override fun onStopped(problem: UpdateProblem) = notifications.showStopped(problem)

        override fun onPausedForNetwork(pause: NetworkPause, origin: InstallOrigin?) {
            if (origin == InstallOrigin.NIGHT) {
                scope.launch { automatic.installTonight(pause.release) }
            } else {
                notifications.showPausedForNetwork(pause.reason)
            }
        }
    }

    private inner class AppAttemptEvents : AttemptEvents {
        override fun onInstalled(release: OfferedRelease) = notifications.showInstalled(release)

        override fun onRolledBack(attempt: InstallAttempt) = notifications.showRolledBack(attempt)
    }

    private companion object {
        const val RECORD_FILE_NAME = "updater_state.json"
    }
}
