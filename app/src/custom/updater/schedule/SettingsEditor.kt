// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import custom.updater.check.UpdateChecker
import custom.updater.engine.UpdateEngineController
import custom.updater.install.Installer
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallSchedule
import custom.updater.record.MobileDataPolicy
import custom.updater.record.RecordStore
import custom.updater.release.InstallTarget
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel

class SettingsEditor(
    private val records: RecordStore,
    private val checker: UpdateChecker,
    private val jobs: UpdateJobs,
    private val automatic: AutomaticUpdates,
    private val installer: Installer,
    private val engine: UpdateEngineController,
) {
    suspend fun chooseChannel(channel: UpdateChannel) {
        records.update { it.copy(chosenChannel = channel) }
        checker.check()
    }

    suspend fun setAutomaticUpdatesEnabled(enabled: Boolean) {
        val record = records.update { it.copy(automaticUpdatesEnabled = enabled) }
        jobs.scheduleChecks(record.automaticUpdatesEnabled, record.checkSchedule)
        if (!enabled) {
            automatic.cancelAutomaticInstallTonight()
            automatic.cancelAutomaticRestartTonight()
        }
    }

    suspend fun chooseCheckSchedule(schedule: CheckSchedule) {
        val record = records.update { it.copy(checkSchedule = schedule) }
        jobs.scheduleChecks(record.automaticUpdatesEnabled, record.checkSchedule)
    }

    suspend fun chooseMobileDataPolicy(policy: MobileDataPolicy) {
        records.update { it.copy(mobileDataPolicy = policy) }
        automatic.rescheduleInstallTonight()
    }

    suspend fun chooseInstallSchedule(schedule: InstallSchedule) {
        records.update { it.copy(installSchedule = schedule) }
        if (schedule != InstallSchedule.AT_NIGHT) automatic.cancelAutomaticInstallTonight()
    }

    suspend fun grantStockHostConsent(hosts: Collection<StockHost>) {
        if (hosts.isEmpty()) return
        records.update { record ->
            record.copy(consentedStockHosts = (record.consentedStockHosts + hosts).toSortedSet())
        }
    }

    suspend fun clearStockHostConsent() {
        records.update { it.copy(consentedStockHosts = emptySet()) }
        val activePublished = installer.session.value?.target as? InstallTarget.Published
        val pastDownload = engine.state.value?.status?.isPastDownload == true
        if (activePublished != null && activePublished.release.stockFirmwareHosts.isNotEmpty() && !pastDownload) {
            installer.pause()
        }
        automatic.cancelInstallTonight()
    }
}
