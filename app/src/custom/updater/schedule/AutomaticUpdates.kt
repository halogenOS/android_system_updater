// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import android.os.PowerManager
import android.util.Log
import custom.updater.check.CheckState
import custom.updater.check.UpdateChecker
import custom.updater.engine.EngineStatus
import custom.updater.engine.UpdateEngineController
import custom.updater.install.InstallCannotStart
import custom.updater.install.InstallRequest
import custom.updater.install.Installer
import custom.updater.problem.isTemporary
import custom.updater.problem.technicalSummary
import custom.updater.record.InstallOrigin
import custom.updater.record.InstallSchedule
import custom.updater.record.MobileDataPolicy
import custom.updater.record.RecordStore
import custom.updater.record.ScheduleOrigin
import custom.updater.record.ScheduledNightInstall
import custom.updater.release.OfferedRelease
import custom.updater.release.SystemBuild
import java.time.ZonedDateTime

enum class UpdateOfferNotice {
    READY_TO_INSTALL,
    INSTALLS_TONIGHT,
    SIDELOAD_TO_ACTIVATE,
    AVAILABLE_ONLY,
}

fun interface UpdateOfferListener {
    fun onUpdateOffered(release: OfferedRelease, notice: UpdateOfferNotice)
}

class AutomaticUpdates(
    private val records: RecordStore,
    private val checker: UpdateChecker,
    private val installer: Installer,
    private val engine: UpdateEngineController,
    private val jobs: UpdateJobs,
    private val offers: UpdateOfferListener,
    private val power: PowerManager,
    private val system: SystemBuild,
) {
    suspend fun runReconcileCheck(): Boolean = checker.check().shouldRetry

    suspend fun runScheduledCheck(): Boolean {
        if (!records.record.value.automaticUpdatesEnabled) return false
        val state = checker.check()
        if (state.failure != null) return state.shouldRetry
        val offered = state.report?.offered ?: return false
        val record = records.record.value
        if (!record.automaticUpdatesEnabled) return false
        val appliedBefore = record.attempt?.let { it.target.matchesRelease(offered.tag) && it.appliedAt != null } == true
        if (appliedBefore || installer.session.value != null || record.scheduledNightInstall?.tag == offered.tag) {
            return false
        }
        if (!system.supportsInAppUpdates) {
            offers.onUpdateOffered(offered, UpdateOfferNotice.SIDELOAD_TO_ACTIVATE)
            return false
        }
        if (installer.hasPausedLocalInstall) {
            offers.onUpdateOffered(offered, UpdateOfferNotice.AVAILABLE_ONLY)
            return false
        }
        when (record.installSchedule) {
            InstallSchedule.NOTIFY_ONLY ->
                offers.onUpdateOffered(
                    offered,
                    if (installer.canStartInstall) UpdateOfferNotice.READY_TO_INSTALL else UpdateOfferNotice.AVAILABLE_ONLY,
                )
            InstallSchedule.RIGHT_AWAY -> {
                val request = installer.requestInstall(offered, InstallOrigin.AUTOMATIC)
                if (request != InstallRequest.Started) {
                    offers.onUpdateOffered(
                        offered,
                        if (request is InstallRequest.Busy) UpdateOfferNotice.AVAILABLE_ONLY else UpdateOfferNotice.READY_TO_INSTALL,
                    )
                }
            }
            InstallSchedule.AT_NIGHT -> {
                val scheduled = if (installer.unconsentedStockHosts(offered).isEmpty()) {
                    installTonight(offered, ScheduleOrigin.AUTOMATIC)
                    records.record.value.scheduledNightInstall?.tag == offered.tag
                } else {
                    false
                }
                val notice = when {
                    scheduled -> UpdateOfferNotice.INSTALLS_TONIGHT
                    installer.canStartInstall -> UpdateOfferNotice.READY_TO_INSTALL
                    else -> UpdateOfferNotice.AVAILABLE_ONLY
                }
                offers.onUpdateOffered(offered, notice)
            }
        }
        return false
    }

    suspend fun installTonight(release: OfferedRelease, origin: ScheduleOrigin = ScheduleOrigin.PERSON) {
        if (!system.supportsInAppUpdates) return
        val record = records.update { current ->
            val effectiveOrigin = if (current.scheduledNightInstall?.origin == ScheduleOrigin.PERSON) {
                ScheduleOrigin.PERSON
            } else {
                origin
            }
            current.copy(scheduledNightInstall = ScheduledNightInstall(release.tag, effectiveOrigin))
        }
        scheduleNightInstallOrForget(record.mobileDataPolicy)
    }

    suspend fun rescheduleInstallTonight() {
        val record = records.record.value
        if (record.scheduledNightInstall != null && system.supportsInAppUpdates) {
            scheduleNightInstallOrForget(record.mobileDataPolicy)
        }
    }

    suspend fun restoreInstallTonight() {
        val record = records.record.value
        val scheduled = record.scheduledNightInstall ?: return
        if (!system.supportsInAppUpdates) {
            cancelInstallTonight()
            return
        }
        if (!scheduled.origin.isPermitted(record.automaticUpdatesEnabled)) {
            cancelAutomaticInstallTonight()
            return
        }
        if (!jobs.nightInstallPending) {
            Log.i(TAG, "the install tonight of ${scheduled.tag} had no job, it is scheduled again")
            scheduleNightInstallOrForget(record.mobileDataPolicy)
        }
    }

    suspend fun cancelInstallTonight() {
        records.update { it.copy(scheduledNightInstall = null) }
        jobs.cancelNightInstall()
    }

    suspend fun cancelAutomaticInstallTonight() {
        var cancelled = false
        records.update { record ->
            if (record.scheduledNightInstall?.origin == ScheduleOrigin.AUTOMATIC) {
                cancelled = true
                record.copy(scheduledNightInstall = null)
            } else {
                record
            }
        }
        if (cancelled) jobs.cancelNightInstall()
    }

    suspend fun runNightInstall(): Boolean {
        val record = records.record.value
        val scheduled = record.scheduledNightInstall ?: return false
        if (!system.supportsInAppUpdates) {
            cancelInstallTonight()
            return false
        }
        if (!scheduled.origin.isPermitted(record.automaticUpdatesEnabled)) {
            cancelAutomaticInstallTonight()
            return false
        }
        if (!NightSpan.INSTALL.contains(ZonedDateTime.now())) {
            scheduleNightInstallOrForget(record.mobileDataPolicy)
            return false
        }
        val state = checker.check()
        if (state.failure != null) {
            if (state.shouldRetry) return true
            Log.w(
                TAG,
                "the check before the install at night failed for good, so the install is dropped: ${state.failure.problem.technicalSummary}",
            )
            forgetInstallTonight()
            return false
        }
        val offered = state.report?.offered
        if (offered == null) {
            forgetInstallTonight()
            return false
        }
        val request = installer.requestInstall(offered, scheduled.origin.nightInstallOrigin)
        val retry = when (request) {
            InstallRequest.Started -> false
            is InstallRequest.NeedsStockHostConsent -> {
                offers.onUpdateOffered(offered, UpdateOfferNotice.READY_TO_INSTALL)
                false
            }
            InstallRequest.NeedsMobileDataConsent, InstallRequest.NeedsUnmeteredNetwork -> true
            is InstallRequest.Busy -> when (request.reason) {
                InstallCannotStart.ANOTHER_INSTALL_RUNS ->
                    installer.session.value?.target?.matchesRelease(offered.tag) != true
                InstallCannotStart.UPDATE_WAITS_FOR_RESTART,
                InstallCannotStart.IN_APP_UPDATES_UNAVAILABLE,
                -> false
                InstallCannotStart.PREVIOUS_UPDATE_FINISHING, InstallCannotStart.ENGINE_NOT_CONNECTED -> true
            }
        }
        if (retry) {
            Log.i(TAG, "the install at night did not start, the job tries again: $request")
        } else {
            forgetInstallTonight()
        }
        return retry
    }

    suspend fun restartTonight(origin: ScheduleOrigin = ScheduleOrigin.PERSON) {
        records.update { it.copy(scheduledNightRestart = origin) }
        if (!jobs.scheduleNightRestart()) records.update { it.copy(scheduledNightRestart = null) }
    }

    suspend fun cancelRestartTonight() {
        records.update { it.copy(scheduledNightRestart = null) }
        jobs.cancelNightRestart()
    }

    suspend fun cancelAutomaticRestartTonight() {
        var cancelled = false
        records.update { record ->
            if (record.scheduledNightRestart == ScheduleOrigin.AUTOMATIC) {
                cancelled = true
                record.copy(scheduledNightRestart = null)
            } else {
                record
            }
        }
        if (cancelled) jobs.cancelNightRestart()
    }

    suspend fun runNightRestart(): Boolean {
        val record = records.record.value
        val scheduled = record.scheduledNightRestart ?: return false
        if (!scheduled.isPermitted(record.automaticUpdatesEnabled)) {
            cancelAutomaticRestartTonight()
            return false
        }
        if (!NightSpan.RESTART.contains(ZonedDateTime.now())) {
            if (!jobs.scheduleNightRestart()) records.update { it.copy(scheduledNightRestart = null) }
            return false
        }
        when (engine.awaitStatus()) {
            EngineStatus.UPDATED_NEED_REBOOT -> restartNow()
            null -> return true
            else -> records.update { it.copy(scheduledNightRestart = null) }
        }
        return false
    }

    private suspend fun scheduleNightInstallOrForget(policy: MobileDataPolicy) {
        if (!jobs.scheduleNightInstall(policy)) forgetInstallTonight()
    }

    private suspend fun forgetInstallTonight() {
        records.update { it.copy(scheduledNightInstall = null) }
    }

    fun restartNow() = power.reboot(null)

    private val CheckState.shouldRetry: Boolean
        get() = failure?.problem?.isTemporary == true

    private companion object {
        const val TAG = "AutomaticUpdates"
    }
}
