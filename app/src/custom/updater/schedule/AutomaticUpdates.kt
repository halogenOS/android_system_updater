// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import android.os.PowerManager
import android.util.Log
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
import custom.updater.release.OfferedRelease
import java.time.ZonedDateTime

fun interface UpdateOfferListener {
    fun onUpdateOffered(release: OfferedRelease, installsTonight: Boolean)
}

class AutomaticUpdates(
    private val records: RecordStore,
    private val checker: UpdateChecker,
    private val installer: Installer,
    private val engine: UpdateEngineController,
    private val jobs: UpdateJobs,
    private val offers: UpdateOfferListener,
    private val power: PowerManager,
) {
    suspend fun runScheduledCheck(): Boolean {
        val state = checker.check()
        if (state.failure != null) return state.failure.problem.isTemporary
        val offered = state.report?.offered ?: return false
        val record = records.record.value
        val appliedBefore = record.attempt?.let { it.target.matchesRelease(offered.tag) && it.appliedAt != null } == true
        if (appliedBefore || installer.session.value != null || record.scheduledNightInstallTag == offered.tag) {
            return false
        }
        if (installer.hasPausedLocalInstall) {
            offers.onUpdateOffered(offered, installsTonight = false)
            return false
        }
        when (record.installSchedule) {
            InstallSchedule.RIGHT_AWAY ->
                if (installer.requestInstall(offered, InstallOrigin.AUTOMATIC) != InstallRequest.Started) {
                    offers.onUpdateOffered(offered, installsTonight = false)
                }
            InstallSchedule.AT_NIGHT -> {
                installTonight(offered)
                offers.onUpdateOffered(offered, installsTonight = records.record.value.scheduledNightInstallTag == offered.tag)
            }
        }
        return false
    }

    suspend fun installTonight(release: OfferedRelease) {
        val record = records.update { it.copy(scheduledNightInstallTag = release.tag) }
        scheduleNightInstallOrForget(record.mobileDataPolicy)
    }

    suspend fun rescheduleInstallTonight() {
        val record = records.record.value
        if (record.scheduledNightInstallTag != null) scheduleNightInstallOrForget(record.mobileDataPolicy)
    }

    suspend fun restoreInstallTonight() {
        val record = records.record.value
        if (record.scheduledNightInstallTag != null && !jobs.nightInstallPending) {
            Log.i(TAG, "the install tonight of ${record.scheduledNightInstallTag} had no job, it is scheduled again")
            scheduleNightInstallOrForget(record.mobileDataPolicy)
        }
    }

    suspend fun cancelInstallTonight() {
        records.update { it.copy(scheduledNightInstallTag = null) }
        jobs.cancelNightInstall()
    }

    suspend fun runNightInstall(): Boolean {
        val record = records.record.value
        if (record.scheduledNightInstallTag == null) return false
        if (!NightSpan.INSTALL.contains(ZonedDateTime.now())) {
            scheduleNightInstallOrForget(record.mobileDataPolicy)
            return false
        }
        val state = checker.check()
        if (state.failure != null) {
            val problem = state.failure.problem
            if (problem.isTemporary) return true
            Log.w(TAG, "the check before the install at night failed for good, so the install is dropped: ${problem.technicalSummary}")
            forgetInstallTonight()
            return false
        }
        val offered = state.report?.offered
        if (offered == null) {
            forgetInstallTonight()
            return false
        }
        val request = installer.requestInstall(offered, InstallOrigin.NIGHT)
        val retry = when (request) {
            InstallRequest.Started -> false
            InstallRequest.NeedsMobileDataConsent, InstallRequest.NeedsUnmeteredNetwork -> true
            is InstallRequest.Busy -> when (request.reason) {
                InstallCannotStart.ANOTHER_INSTALL_RUNS ->
                    installer.session.value?.target?.matchesRelease(offered.tag) != true
                InstallCannotStart.UPDATE_WAITS_FOR_RESTART -> false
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

    suspend fun restartTonight() {
        records.update { it.copy(scheduledNightRestart = true) }
        if (!jobs.scheduleNightRestart()) records.update { it.copy(scheduledNightRestart = false) }
    }

    suspend fun cancelRestartTonight() {
        records.update { it.copy(scheduledNightRestart = false) }
        jobs.cancelNightRestart()
    }

    suspend fun runNightRestart(): Boolean {
        if (!records.record.value.scheduledNightRestart) return false
        if (!NightSpan.RESTART.contains(ZonedDateTime.now())) {
            if (!jobs.scheduleNightRestart()) records.update { it.copy(scheduledNightRestart = false) }
            return false
        }
        when (engine.awaitStatus()) {
            EngineStatus.UPDATED_NEED_REBOOT -> restartNow()
            null -> return true
            else -> records.update { it.copy(scheduledNightRestart = false) }
        }
        return false
    }

    private suspend fun scheduleNightInstallOrForget(policy: MobileDataPolicy) {
        if (!jobs.scheduleNightInstall(policy)) forgetInstallTonight()
    }

    private suspend fun forgetInstallTonight() {
        records.update { it.copy(scheduledNightInstallTag = null) }
    }

    fun restartNow() = power.reboot(null)

    private companion object {
        const val TAG = "AutomaticUpdates"
    }
}
