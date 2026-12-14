// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import custom.updater.app.PrivacyPolicyState
import custom.updater.app.Updater
import custom.updater.install.InstallCannotStart
import custom.updater.install.InstallRequest
import custom.updater.install.LocalInstallRequest
import custom.updater.install.LocalResumeRequest
import custom.updater.install.UrlInstallRequest
import custom.updater.local.LocalOtaInspection
import custom.updater.local.LocalOtaPackage
import custom.updater.problem.UpdateProblem
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallAttempt
import custom.updater.record.InstallOrigin
import custom.updater.record.InstallSchedule
import custom.updater.record.MobileDataPolicy
import custom.updater.record.UpdaterRecord
import custom.updater.release.ByteCount
import custom.updater.release.InstallTarget
import custom.updater.release.LocalPackageReason
import custom.updater.release.OfferedRelease
import custom.updater.release.ReleaseTag
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import custom.updater.remote.RemoteOtaPackage
import custom.updater.remote.UntrustedCertificateInfo
import custom.updater.remote.UrlInspectOutcome
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

sealed interface UrlEntryError {
    data class Invalid(val reason: LocalPackageReason) : UrlEntryError

    data class Failed(val problem: UpdateProblem) : UrlEntryError
}

sealed interface MobileDataTarget {
    val downloadSize: ByteCount

    data class Published(val release: OfferedRelease) : MobileDataTarget {
        override val downloadSize: ByteCount
            get() = release.downloadSize
    }

    data class Remote(val target: InstallTarget.RemotePackage) : MobileDataTarget {
        override val downloadSize: ByteCount
            get() = target.payloadSize
    }
}

sealed interface UpdaterDialog {
    data class StockHostConsent(
        val release: OfferedRelease,
        val hosts: List<StockHost>,
        val mobileDataConsent: Boolean,
        val scheduleTonight: Boolean,
    ) : UpdaterDialog

    data object ClearStockHostConsent : UpdaterDialog

    data class MobileDataConsent(val target: MobileDataTarget) : UpdaterDialog

    data object WifiNeeded : UpdaterDialog

    data class InstallBusy(val reason: InstallCannotStart) : UpdaterDialog

    data class AttemptDetails(val attempt: InstallAttempt) : UpdaterDialog

    data class ConfirmLocalInstall(val target: InstallTarget.LocalPackage) : UpdaterDialog

    data class LocalPackageInvalid(val reason: LocalPackageReason) : UpdaterDialog

    data class EnterUrl(
        val initialUrl: String = "",
        val error: UrlEntryError? = null,
        val inspecting: Boolean = false,
    ) : UpdaterDialog {
        override fun toString(): String = "EnterUrl(url=<hidden>, error=$error, inspecting=$inspecting)"
    }

    data class UntrustedCertificate(val certificate: UntrustedCertificateInfo) : UpdaterDialog

    data class ConfirmUrlInstall(
        val target: InstallTarget.RemotePackage,
        val usedCustomCertificate: Boolean,
    ) : UpdaterDialog

    data class NotificationInstallChanged(val requestedTag: ReleaseTag, val replacement: OfferedRelease) : UpdaterDialog

    data class NotificationInstallUnavailable(val requestedTag: ReleaseTag) : UpdaterDialog

    data class NotificationCheckFailed(val problem: UpdateProblem) : UpdaterDialog
}

class UpdaterViewModel(private val updater: Updater) : ViewModel() {
    private val mutableDialog = MutableStateFlow<UpdaterDialog?>(null)
    private var inspectionJob: Job? = null
    private var notificationInstallJob: Job? = null
    private var pendingLocalPackage: LocalOtaPackage? = null
    private var pendingUrlPackage: RemoteOtaPackage? = null
    private var pendingUntrustedUrl: String? = null
    private var pendingUntrustedCertDer: ByteArray? = null
    private var lastMobileDataConsentTag: ReleaseTag? = null

    val dialog: StateFlow<UpdaterDialog?> = mutableDialog.asStateFlow()

    val record: StateFlow<UpdaterRecord> = updater.records.record

    val pendingNotificationInstall: StateFlow<ReleaseTag?> = updater.pendingNotificationInstall

    val privacyPolicy: StateFlow<PrivacyPolicyState> = updater.privacyPolicy

    private val installerView: StateFlow<InstallerView> = combine(
        updater.installer.session,
        updater.installer.lastStop,
        updater.installer.lastNetworkPause,
        updater.installer.skipOptimization,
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
        viewModelScope.launch {
            updater.installer.lastStop.drop(1).collect { stop ->
                val problem = stop?.problem as? UpdateProblem.HostConsentRequired ?: return@collect
                val target = stop.target as? InstallTarget.Published ?: return@collect
                if (mutableDialog.value == null && problem.host !in updater.records.record.value.consentedStockHosts) {
                    mutableDialog.value = UpdaterDialog.StockHostConsent(
                        release = target.release,
                        hosts = listOf(problem.host),
                        mobileDataConsent = lastMobileDataConsentTag == target.release.tag,
                        scheduleTonight = false,
                    )
                }
            }
        }
    }

    fun check() {
        viewModelScope.launch { updater.checker.check() }
    }

    fun install(release: OfferedRelease, mobileDataConsent: Boolean = false) {
        if (mobileDataConsent) {
            lastMobileDataConsentTag = release.tag
        }
        mutableDialog.value = when (val request = updater.installer.requestInstall(release, InstallOrigin.PERSON, mobileDataConsent)) {
            InstallRequest.Started -> null
            is InstallRequest.Busy -> UpdaterDialog.InstallBusy(request.reason)
            is InstallRequest.NeedsStockHostConsent -> UpdaterDialog.StockHostConsent(
                release = release,
                hosts = request.hosts,
                mobileDataConsent = mobileDataConsent,
                scheduleTonight = false,
            )
            InstallRequest.NeedsMobileDataConsent -> UpdaterDialog.MobileDataConsent(MobileDataTarget.Published(release))
            InstallRequest.NeedsUnmeteredNetwork -> UpdaterDialog.WifiNeeded
        }
    }

    fun openUrlInstall(initialUrl: String = "") {
        inspectionJob?.cancel()
        pendingUrlPackage = null
        pendingUntrustedUrl = null
        pendingUntrustedCertDer = null
        mutableDialog.value = UpdaterDialog.EnterUrl(initialUrl = initialUrl)
    }

    fun inspectUrl(rawUrl: String) {
        val trimmed = rawUrl.trim()
        if (!trimmed.startsWith("https://", ignoreCase = true)) {
            mutableDialog.value = UpdaterDialog.EnterUrl(
                initialUrl = trimmed,
                error = UrlEntryError.Invalid(LocalPackageReason.INVALID_URL),
            )
            return
        }
        runUrlInspection(trimmed, acceptedCertDer = null)
    }

    fun acceptUntrustedCertificate() {
        val url = pendingUntrustedUrl ?: return
        val certDer = pendingUntrustedCertDer ?: return
        pendingUntrustedUrl = null
        pendingUntrustedCertDer = null
        runUrlInspection(url, acceptedCertDer = certDer)
    }

    private fun runUrlInspection(url: String, acceptedCertDer: ByteArray?) {
        inspectionJob?.cancel()
        pendingUrlPackage = null
        mutableDialog.value = UpdaterDialog.EnterUrl(initialUrl = url, inspecting = true)
        inspectionJob = viewModelScope.launch {
            mutableDialog.value = when (val outcome = updater.inspectUrl(url, acceptedCertDer)) {
                is UrlInspectOutcome.Ready -> {
                    pendingUrlPackage = outcome.ota
                    UpdaterDialog.ConfirmUrlInstall(outcome.ota.target, outcome.ota.usedCustomCertificate)
                }
                is UrlInspectOutcome.UntrustedCertificate -> {
                    pendingUntrustedUrl = outcome.url
                    pendingUntrustedCertDer = outcome.certificate.der.copyOf()
                    UpdaterDialog.UntrustedCertificate(outcome.certificate)
                }
                is UrlInspectOutcome.Invalid -> UpdaterDialog.EnterUrl(
                    initialUrl = url,
                    error = UrlEntryError.Invalid(outcome.reason),
                )
                is UrlInspectOutcome.Failed -> UpdaterDialog.EnterUrl(
                    initialUrl = url,
                    error = UrlEntryError.Failed(outcome.problem),
                )
            }
        }
    }

    fun confirmUrlInstall(mobileDataConsent: Boolean = false) {
        val ota = pendingUrlPackage ?: return
        when (val request = updater.installer.requestUrlInstall(ota, mobileDataConsent)) {
            UrlInstallRequest.Started -> {
                pendingUrlPackage = null
                mutableDialog.value = null
            }
            UrlInstallRequest.NeedsMobileDataConsent ->
                mutableDialog.value = UpdaterDialog.MobileDataConsent(MobileDataTarget.Remote(ota.target))
            UrlInstallRequest.NeedsUnmeteredNetwork -> {
                pendingUrlPackage = null
                mutableDialog.value = UpdaterDialog.WifiNeeded
            }
            is UrlInstallRequest.Busy -> {
                pendingUrlPackage = null
                mutableDialog.value = UpdaterDialog.InstallBusy(request.reason)
            }
        }
    }

    fun retryRemoteInstall(target: InstallTarget.RemotePackage) {
        val saved = updater.installer.pausedRemotePackageFor(target)
        if (saved != null) {
            pendingUrlPackage = saved
            confirmUrlInstall()
        } else {
            openUrlInstall()
        }
    }

    fun requestStockHostConsent(release: OfferedRelease, hosts: List<StockHost>) {
        val unconsented = hosts.filterNot(updater.records.record.value.consentedStockHosts::contains)
        if (unconsented.isEmpty()) {
            install(release)
            return
        }
        mutableDialog.value = UpdaterDialog.StockHostConsent(
            release = release,
            hosts = unconsented,
            mobileDataConsent = lastMobileDataConsentTag == release.tag,
            scheduleTonight = false,
        )
    }

    fun confirmStockHostConsent(dialog: UpdaterDialog.StockHostConsent) {
        mutableDialog.value = null
        viewModelScope.launch {
            updater.settings.grantStockHostConsent(dialog.hosts)
            if (dialog.scheduleTonight) {
                updater.automatic.installTonight(dialog.release)
            } else {
                install(dialog.release, dialog.mobileDataConsent)
            }
        }
    }

    fun consumeNotificationInstall(tag: ReleaseTag) {
        if (!updater.consumePendingNotificationInstall(tag)) return
        val offered = updater.checker.state.value.report?.offered
        if (offered?.tag == tag) {
            install(offered)
            return
        }
        notificationInstallJob?.cancel()
        notificationInstallJob = viewModelScope.launch {
            if (updater.checker.state.value.stage == null) updater.checker.check()
            val settled = updater.checker.state.first { it.stage == null }
            val checkedOffer = settled.report?.offered
            when {
                checkedOffer?.tag == tag -> install(checkedOffer)
                settled.failure != null && checkedOffer != null ->
                    mutableDialog.value = UpdaterDialog.NotificationCheckFailed(settled.failure.problem)
                settled.failure != null -> Unit
                checkedOffer != null ->
                    mutableDialog.value = UpdaterDialog.NotificationInstallChanged(tag, checkedOffer)
                else ->
                    mutableDialog.value = UpdaterDialog.NotificationInstallUnavailable(tag)
            }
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
            is InstallTarget.Published -> {
                val release = updater.checker.state.value.report?.offered
                    ?.takeIf { it.tag == target.release.tag }
                    ?: target.release
                install(release)
            }
            is InstallTarget.LocalPackage -> {
                mutableDialog.value = when (val request = updater.installer.resumeLocalInstall(target)) {
                    LocalResumeRequest.Started, LocalResumeRequest.NotSuspended -> null
                    is LocalResumeRequest.Busy -> UpdaterDialog.InstallBusy(request.reason)
                }
            }
            is InstallTarget.RemotePackage -> retryRemoteInstall(target)
        }
    }

    fun pause() = updater.installer.pause()

    fun skipOptionalPostinstall() = updater.installer.skipOptionalPostinstall()

    private fun readInstallerView() = InstallerView(
        updater.installer.session.value,
        updater.installer.lastStop.value,
        updater.installer.lastNetworkPause.value,
        updater.installer.skipOptimization.value,
    )

    fun installTonight(release: OfferedRelease) {
        val unconsented = updater.installer.unconsentedStockHosts(release)
        if (unconsented.isNotEmpty()) {
            mutableDialog.value = UpdaterDialog.StockHostConsent(
                release = release,
                hosts = unconsented,
                mobileDataConsent = false,
                scheduleTonight = true,
            )
            return
        }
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
        inspectionJob?.cancel()
        pendingLocalPackage = null
        pendingUrlPackage = null
        pendingUntrustedUrl = null
        pendingUntrustedCertDer = null
        mutableDialog.value = null
    }

    fun chooseChannel(channel: UpdateChannel) {
        viewModelScope.launch { updater.settings.chooseChannel(channel) }
    }

    fun setAutomaticUpdatesEnabled(enabled: Boolean) {
        viewModelScope.launch { updater.settings.setAutomaticUpdatesEnabled(enabled) }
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

    fun requestClearStockHostConsent() {
        mutableDialog.value = UpdaterDialog.ClearStockHostConsent
    }

    fun confirmClearStockHostConsent() {
        mutableDialog.value = null
        viewModelScope.launch { updater.settings.clearStockHostConsent() }
    }
}
