// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.app

import android.app.job.JobScheduler
import android.content.Context
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.os.SystemProperties
import android.util.AtomicFile
import custom.updater.R
import custom.updater.binder.ServiceFinder
import custom.updater.check.UpdateChecker
import custom.updater.daemon.UpdaterDaemon
import custom.updater.engine.UpdateEngineController
import custom.updater.install.InstallEvents
import custom.updater.install.Installer
import custom.updater.install.MeteredNetworkWatch
import custom.updater.install.NetworkPause
import custom.updater.local.LocalOtaInspection
import custom.updater.local.LocalOtaInspector
import custom.updater.notify.UpdateNotifications
import custom.updater.outcome.AttemptEvents
import custom.updater.outcome.AttemptReconciler
import custom.updater.problem.UpdateProblem
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.RecordStore
import custom.updater.release.InstallTarget
import custom.updater.release.ReleaseTag
import custom.updater.release.SystemBuild
import custom.updater.remote.UrlInspectOutcome
import custom.updater.remote.validateForSystem
import custom.updater.schedule.AutomaticUpdates
import custom.updater.schedule.SettingsEditor
import custom.updater.schedule.UpdateJobs
import custom.updater.service.UpdaterService
import java.io.File
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

class Updater(context: Context, val scope: CoroutineScope) {
    private val appContext = context.applicationContext
    val system = readSystemBuild(context)
    val records = RecordStore(
        file = AtomicFile(File(context.createDeviceProtectedStorageContext().filesDir, RECORD_FILE_NAME)),
        io = Dispatchers.IO,
    )
    private val finder = ServiceFinder(Dispatchers.IO)
    val engine = UpdateEngineController(scope, finder, Dispatchers.IO)
    val notifications = UpdateNotifications(context)
    val jobs = UpdateJobs(context, context.getSystemService(JobScheduler::class.java))
    private val daemon = UpdaterDaemon(Dispatchers.IO, finder)
    private val localInspector = LocalOtaInspector(context, system, Dispatchers.IO)
    val checker = UpdateChecker(records, daemon)
    val installer = Installer(
        scope = scope,
        records = records,
        daemon = daemon,
        engine = engine,
        localInspector = localInspector,
        network = MeteredNetworkWatch(context.getSystemService(ConnectivityManager::class.java)),
        runningBuild = { system.named(checker.state.value.report?.runningTag) },
        system = system,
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
        system = system,
    )
    val settings = SettingsEditor(records, checker, jobs, automatic, installer, engine)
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

    private val mutablePendingNotificationInstall = MutableStateFlow<ReleaseTag?>(null)
    val pendingNotificationInstall: StateFlow<ReleaseTag?> = mutablePendingNotificationInstall.asStateFlow()

    private val mutablePrivacyPolicy = MutableStateFlow<PrivacyPolicyState>(PrivacyPolicyState.Loading)
    val privacyPolicy: StateFlow<PrivacyPolicyState> = mutablePrivacyPolicy.asStateFlow()

    fun start() {
        engine.start()
        installer.start()
        reconciler.start()
        val record = records.record.value
        jobs.scheduleChecks(record.automaticUpdatesEnabled, record.checkSchedule)
        scope.launch { automatic.restoreInstallTonight() }
        scope.launch { mutablePrivacyPolicy.value = loadPrivacyPolicy(appContext, Dispatchers.IO) }
    }

    fun requestInstallFromNotification(tag: ReleaseTag) {
        notifications.clearStatus()
        mutablePendingNotificationInstall.value = tag
    }

    fun consumePendingNotificationInstall(tag: ReleaseTag): Boolean =
        mutablePendingNotificationInstall.compareAndSet(tag, null)

    suspend fun inspectLocalPackage(uri: Uri): LocalOtaInspection = localInspector.inspect(uri)

    suspend fun inspectUrl(url: String, acceptedCertDer: ByteArray? = null): UrlInspectOutcome =
        when (val outcome = daemon.inspectUrl(url, acceptedCertDer)) {
            is UrlInspectOutcome.Ready -> outcome.ota.validateForSystem(system)
                ?.let(UrlInspectOutcome::Invalid)
                ?: outcome
            is UrlInspectOutcome.UntrustedCertificate,
            is UrlInspectOutcome.Invalid,
            is UrlInspectOutcome.Failed,
            -> outcome
        }

    private inner class AppInstallEvents(private val context: Context) : InstallEvents {
        override fun onSessionStarted() {
            notifications.clearStatus()
            UpdaterService.start(context)
        }

        override fun onApplied(target: InstallTarget, origin: InstallOrigin?) {
            notifications.showReadyToRestart(target)
            val restartOrigin = origin?.nightScheduleOrigin ?: return
            if (restartOrigin.isPermitted(records.record.value.automaticUpdatesEnabled)) {
                scope.launch { automatic.restartTonight(restartOrigin) }
            }
        }

        override fun onStopped(target: InstallTarget, problem: UpdateProblem) = notifications.showStopped(target, problem)

        override fun onPausedForNetwork(pause: NetworkPause, origin: InstallOrigin?) {
            val retryOrigin = origin?.nightScheduleOrigin
            val publishedRelease = pause.publishedRelease
            if (retryOrigin != null && publishedRelease != null) {
                if (retryOrigin.isPermitted(records.record.value.automaticUpdatesEnabled)) {
                    scope.launch { automatic.installTonight(publishedRelease, retryOrigin) }
                }
            } else {
                notifications.showPausedForNetwork(pause.reason)
            }
        }
    }

    private inner class AppAttemptEvents : AttemptEvents {
        override fun onInstalled(target: InstallTarget) = notifications.showInstalled(target)

        override fun onRolledBack(attempt: InstallAttempt) = notifications.showRolledBack(attempt)
    }

    private companion object {
        const val RECORD_FILE_NAME = "updater_state.json"
        const val DISPLAY_VERSION_PROPERTY = "ro.custom.display.version"
        const val SLOT_SUFFIX_PROPERTY = "ro.boot.slot_suffix"
        const val VIRTUAL_AB_ENABLED_PROPERTY = "ro.virtual_ab.enabled"
        const val VIRTUAL_AB_USERSPACE_SNAPSHOTS_PROPERTY = "ro.virtual_ab.userspace.snapshots.enabled"
        const val VENDOR_RELEASE_PROPERTY = "ro.vendor.build.version.release_or_codename"
        val BUILD_TIMESTAMP_FORMAT: DateTimeFormatter =
            DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss", Locale.ROOT).withZone(ZoneOffset.UTC)

        fun readSystemBuild(context: Context): SystemBuild {
            val builtAt = Instant.ofEpochMilli(Build.TIME)
            val customVersion = SystemProperties.get(DISPLAY_VERSION_PROPERTY, "").takeIf { it.isNotEmpty() }
            val displayName = when {
                customVersion != null && Build.TIME > 0L ->
                    context.getString(R.string.running_build_version_timestamped, customVersion, BUILD_TIMESTAMP_FORMAT.format(builtAt))
                customVersion != null -> customVersion
                else -> Build.DISPLAY
            }
            val virtualAb = SystemProperties.getBoolean(VIRTUAL_AB_ENABLED_PROPERTY, false)
            val vendorRelease = SystemProperties.get(VENDOR_RELEASE_PROPERTY, "")
            val supportsInAppUpdates = !virtualAb ||
                vendorRelease.contains("12") ||
                SystemProperties.getBoolean(VIRTUAL_AB_USERSPACE_SNAPSHOTS_PROPERTY, false)
            return SystemBuild(
                displayName = displayName,
                builtAt = builtAt,
                device = Build.DEVICE,
                fingerprint = Build.FINGERPRINT,
                isUserBuild = Build.TYPE == "user",
                slotSuffix = SystemProperties.get(SLOT_SUFFIX_PROPERTY, "").takeIf { it.isNotEmpty() },
                supportsInAppUpdates = supportsInAppUpdates,
            )
        }
    }
}
