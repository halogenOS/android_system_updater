// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import custom.updater.app.Updater
import custom.updater.install.InstallCannotStart
import custom.updater.install.InstallRequest
import custom.updater.install.LocalInstallRequest
import custom.updater.install.LocalResumeRequest
import custom.updater.local.LocalOtaInspection
import custom.updater.local.LocalOtaPackage
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.InstallSchedule
import custom.updater.record.MobileDataPolicy
import custom.updater.record.UpdaterRecord
import custom.updater.release.InstallTarget
import custom.updater.release.LocalPackageReason
import custom.updater.release.OfferedRelease
import custom.updater.release.UpdateChannel
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

sealed interface UpdaterDialog {
    data class MobileDataConsent(val release: OfferedRelease) : UpdaterDialog

    data object WifiNeeded : UpdaterDialog

    data class InstallBusy(val reason: InstallCannotStart) : UpdaterDialog

    data class AttemptDetails(val attempt: InstallAttempt) : UpdaterDialog

    data class ConfirmLocalInstall(val target: InstallTarget.LocalPackage) : UpdaterDialog

    data class LocalPackageInvalid(val reason: LocalPackageReason) : UpdaterDialog
}

class UpdaterViewModel(private val updater: Updater) : ViewModel() {
    private val mutableDialog = MutableStateFlow<UpdaterDialog?>(null)
    private var inspectionJob: Job? = null
    private var pendingLocalPackage: LocalOtaPackage? = null

    val dialog: StateFlow<UpdaterDialog?> = mutableDialog.asStateFlow()

    val record: StateFlow<UpdaterRecord> = updater.records.record

    private val installerView: StateFlow<InstallerView> = combine(
        updater.installer.session,
        updater.installer.lastStop,
        updater.installer.lastNetworkPause,
        ::InstallerView,
    ).stateIn(viewModelScope, SharingStarted.Eagerly, readInstallerView())

    val screen: StateFlow<MainScreen> = combine(
        updater.records.record,
        updater.checker.state,
        installerView,
        updater.engine.state,
    ) { record, check, installer, engine -> deriveMainScreen(record, check, installer, engine, updater.system) }
        .stateIn(
            viewModelScope,
            SharingStarted.Eagerly,
            deriveMainScreen(
                updater.records.record.value,
                updater.checker.state.value,
                installerView.value,
                updater.engine.state.value,
                updater.system,
            ),
        )

    init {
        if (updater.checker.state.value.report == null) check()
    }

    fun check() {
        viewModelScope.launch { updater.checker.check() }
    }

    fun install(release: OfferedRelease, mobileDataConsent: Boolean = false) {
        mutableDialog.value = when (val request = updater.installer.requestInstall(release, InstallOrigin.PERSON, mobileDataConsent)) {
            InstallRequest.Started -> null
            is InstallRequest.Busy -> UpdaterDialog.InstallBusy(request.reason)
            InstallRequest.NeedsMobileDataConsent -> UpdaterDialog.MobileDataConsent(release)
            InstallRequest.NeedsUnmeteredNetwork -> UpdaterDialog.WifiNeeded
        }
    }

    fun inspectLocalPackage(uri: Uri) {
        inspectionJob?.cancel()
        pendingLocalPackage = null
        inspectionJob = viewModelScope.launch {
            mutableDialog.value = when (val inspection = updater.inspectLocalPackage(uri)) {
                is LocalOtaInspection.Ready -> {
                    pendingLocalPackage = inspection.ota
                    UpdaterDialog.ConfirmLocalInstall(inspection.ota.target)
                }
                is LocalOtaInspection.Invalid -> UpdaterDialog.LocalPackageInvalid(inspection.reason)
            }
        }
    }

    fun confirmLocalInstall() {
        val ota = pendingLocalPackage ?: return
        pendingLocalPackage = null
        mutableDialog.value = when (val request = updater.installer.requestLocalInstall(ota)) {
            LocalInstallRequest.Started -> null
            is LocalInstallRequest.Busy -> UpdaterDialog.InstallBusy(request.reason)
        }
    }

    fun resume(target: InstallTarget) {
        when (target) {
            is InstallTarget.Published -> install(target.release)
            is InstallTarget.LocalPackage -> {
                mutableDialog.value = when (val request = updater.installer.resumeLocalInstall(target)) {
                    LocalResumeRequest.Started, LocalResumeRequest.NotSuspended -> null
                    is LocalResumeRequest.Busy -> UpdaterDialog.InstallBusy(request.reason)
                }
            }
        }
    }

    fun pause() = updater.installer.pause()

    private fun readInstallerView() = InstallerView(
        updater.installer.session.value,
        updater.installer.lastStop.value,
        updater.installer.lastNetworkPause.value,
    )

    fun installTonight(release: OfferedRelease) {
        viewModelScope.launch { updater.automatic.installTonight(release) }
    }

    fun cancelInstallTonight() {
        viewModelScope.launch { updater.automatic.cancelInstallTonight() }
    }

    fun restartNow() = updater.automatic.restartNow()

    fun restartTonight() {
        viewModelScope.launch { updater.automatic.restartTonight() }
    }

    fun cancelRestartTonight() {
        viewModelScope.launch { updater.automatic.cancelRestartTonight() }
    }

    fun showDetails(attempt: InstallAttempt) {
        mutableDialog.value = UpdaterDialog.AttemptDetails(attempt)
    }

    fun dismissDialog() {
        pendingLocalPackage = null
        mutableDialog.value = null
    }

    fun chooseChannel(channel: UpdateChannel) {
        viewModelScope.launch { updater.settings.chooseChannel(channel) }
    }

    fun chooseCheckSchedule(schedule: CheckSchedule) {
        viewModelScope.launch { updater.settings.chooseCheckSchedule(schedule) }
    }

    fun chooseMobileDataPolicy(policy: MobileDataPolicy) {
        viewModelScope.launch { updater.settings.chooseMobileDataPolicy(policy) }
    }

    fun chooseInstallSchedule(schedule: InstallSchedule) {
        viewModelScope.launch { updater.settings.chooseInstallSchedule(schedule) }
    }
}
