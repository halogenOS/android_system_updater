// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.install.InstallCannotStart
import custom.updater.record.InstallAttempt
import custom.updater.release.InstallTarget
import custom.updater.remote.UntrustedCertificateInfo
import custom.updater.text.formatBytes
import custom.updater.text.formatCannotStart
import custom.updater.text.formatDate
import custom.updater.text.formatLocalPackageReason
import custom.updater.text.formatLocalProblem
import custom.updater.text.formatMoment
import custom.updater.text.formatProblem
import custom.updater.ui.MobileDataTarget
import custom.updater.ui.UpdaterDialog
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.UrlEntryError
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

@Composable
fun UpdaterDialogContent(dialog: UpdaterDialog, model: UpdaterViewModel, openSettings: () -> Unit) {
    when (dialog) {
        is UpdaterDialog.StockHostConsent -> StockHostConsentDialog(
            dialog = dialog,
            onApprove = { model.confirmStockHostConsent(dialog) },
            onDismiss = model::dismissDialog,
        )
        UpdaterDialog.ClearStockHostConsent -> UpdaterAlert(
            title = stringResource(R.string.firmware_host_clear_title),
            text = stringResource(R.string.firmware_host_clear_text),
            confirm = stringResource(R.string.action_clear) to model::confirmClearStockHostConsent,
            dismiss = stringResource(R.string.action_cancel) to model::dismissDialog,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.MobileDataConsent -> UpdaterAlert(
            title = stringResource(R.string.mobile_data_title),
            text = stringResource(R.string.mobile_data_text, LocalContext.current.formatBytes(dialog.target.downloadSize)),
            confirm = stringResource(R.string.action_download) to {
                when (val target = dialog.target) {
                    is MobileDataTarget.Published -> model.install(target.release, mobileDataConsent = true)
                    is MobileDataTarget.Remote -> model.confirmUrlInstall(mobileDataConsent = true)
                }
            },
            dismiss = stringResource(R.string.action_cancel) to model::dismissDialog,
            onDismiss = model::dismissDialog,
        )
        UpdaterDialog.WifiNeeded -> UpdaterAlert(
            title = stringResource(R.string.wifi_needed_title),
            text = stringResource(R.string.wifi_needed_text),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = stringResource(R.string.settings) to {
                model.dismissDialog()
                openSettings()
            },
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.InstallBusy -> UpdaterAlert(
            title = stringResource(
                if (dialog.reason == InstallCannotStart.IN_APP_UPDATES_UNAVAILABLE) {
                    R.string.in_app_updates_unavailable_title
                } else {
                    R.string.busy_title
                },
            ),
            text = LocalContext.current.formatCannotStart(dialog.reason),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = null,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.AttemptDetails -> AttemptDetailsDialog(dialog.attempt, model::dismissDialog)
        is UpdaterDialog.ConfirmLocalInstall -> ConfirmLocalInstallDialog(
            target = dialog.target,
            onInstall = model::confirmLocalInstall,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.LocalPackageInvalid -> UpdaterAlert(
            title = stringResource(R.string.local_package_invalid_title),
            text = LocalContext.current.formatLocalPackageReason(dialog.reason),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = null,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.EnterUrl -> EnterUrlDialog(
            dialog = dialog,
            onInspect = model::inspectUrl,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.UntrustedCertificate -> UntrustedCertificateDialog(
            certificate = dialog.certificate,
            onAccept = model::acceptUntrustedCertificate,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.ConfirmUrlInstall -> ConfirmUrlInstallDialog(
            target = dialog.target,
            usedCustomCertificate = dialog.usedCustomCertificate,
            onInstall = { model.confirmUrlInstall() },
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.NotificationInstallChanged -> UpdaterAlert(
            title = stringResource(R.string.notification_install_changed_title),
            text = stringResource(
                R.string.notification_install_changed_text,
                dialog.requestedTag.text,
                dialog.replacement.tag.text,
            ),
            confirm = stringResource(R.string.action_install) to { model.install(dialog.replacement) },
            dismiss = stringResource(R.string.action_cancel) to model::dismissDialog,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.NotificationInstallUnavailable -> UpdaterAlert(
            title = stringResource(R.string.notification_install_unavailable_title),
            text = stringResource(R.string.notification_install_unavailable_text, dialog.requestedTag.text),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = null,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.NotificationCheckFailed -> UpdaterAlert(
            title = stringResource(R.string.check_failed),
            text = LocalContext.current.formatProblem(dialog.problem),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = null,
            onDismiss = model::dismissDialog,
        )
    }
}

@Composable
private fun StockHostConsentDialog(
    dialog: UpdaterDialog.StockHostConsent,
    onApprove: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    val count = dialog.hosts.size
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        textContentColor = colors.cardText,
        title = {
            Text(
                pluralStringResource(R.plurals.firmware_host_consent_title, count),
                style = UpdaterType.cardTitle,
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    pluralStringResource(R.plurals.firmware_host_consent_intro, count),
                    style = UpdaterType.body,
                    color = colors.cardText,
                )
                Column(
                    Modifier
                        .fillMaxWidth()
                        .background(colors.cardPress, RoundedCornerShape(12.dp))
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    dialog.hosts.forEach { host ->
                        Text(
                            host.value,
                            style = UpdaterType.rowStatementEmphasis,
                            color = colors.cardText,
                        )
                    }
                }
                Text(
                    pluralStringResource(R.plurals.firmware_host_consent_notice, count),
                    style = UpdaterType.hint,
                    color = colors.cardMuted,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onApprove) {
                Text(stringResource(R.string.action_approve), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
    )
}

@Composable
private fun UpdaterAlert(
    title: String,
    text: String,
    confirm: Pair<String, () -> Unit>,
    dismiss: Pair<String, () -> Unit>?,
    onDismiss: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        textContentColor = colors.cardText,
        title = { Text(title, style = UpdaterType.cardTitle) },
        text = { Text(text, style = UpdaterType.body) },
        confirmButton = {
            TextButton(onClick = confirm.second) { Text(confirm.first, style = UpdaterType.button, color = colors.cardIcon) }
        },
        dismissButton = dismiss?.let { (label, onClick) ->
            { TextButton(onClick = onClick) { Text(label, style = UpdaterType.button, color = colors.cardIcon) } }
        },
    )
}

@Composable
private fun AttemptDetailsDialog(attempt: InstallAttempt, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val lastError = attempt.lastProblem?.let { problem ->
        when (attempt.target) {
            is InstallTarget.Published, is InstallTarget.RemotePackage -> context.formatProblem(problem)
            is InstallTarget.LocalPackage -> context.formatLocalProblem(problem)
        }
    } ?: stringResource(R.string.details_no_error)
    LabeledDetailsDialog(
        title = stringResource(R.string.details_title),
        details = listOf(
            stringResource(R.string.details_new_build) to attempt.target.displayName,
            stringResource(R.string.details_previous_build) to attempt.from.name,
            stringResource(R.string.details_install_started) to context.formatMoment(attempt.startedAt),
            stringResource(R.string.details_last_error) to lastError,
        ),
        confirm = stringResource(R.string.action_close) to onDismiss,
        dismiss = null,
        onDismiss = onDismiss,
    )
}

@Composable
private fun ConfirmLocalInstallDialog(target: InstallTarget.LocalPackage, onInstall: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    LabeledDetailsDialog(
        title = stringResource(R.string.local_confirm_title),
        details = listOfNotNull(
            stringResource(R.string.local_confirm_package) to target.displayName,
            target.device?.let { stringResource(R.string.local_confirm_device) to it },
            target.postBuild?.takeIf { it != target.displayName }?.let { stringResource(R.string.local_confirm_build) to it },
            target.builtAt?.let { stringResource(R.string.local_confirm_built) to formatDate(it) },
            target.securityPatch?.let { stringResource(R.string.fact_security_patch) to formatDate(it) },
            stringResource(R.string.local_confirm_size) to context.formatBytes(target.payloadSize),
        ),
        confirm = stringResource(R.string.action_install) to onInstall,
        dismiss = stringResource(R.string.action_cancel) to onDismiss,
        onDismiss = onDismiss,
    )
}

@Composable
private fun EnterUrlDialog(
    dialog: UpdaterDialog.EnterUrl,
    onInspect: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalUpdaterColors.current
    var urlText by remember(dialog.initialUrl) { mutableStateOf(dialog.initialUrl) }
    val errorText = when (val error = dialog.error) {
        is UrlEntryError.Invalid -> context.formatLocalPackageReason(error.reason)
        is UrlEntryError.Failed -> context.formatProblem(error.problem)
        null -> null
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        textContentColor = colors.cardText,
        title = { Text(stringResource(R.string.url_install_title), style = UpdaterType.cardTitle) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.url_enter_hint), style = UpdaterType.body, color = colors.cardText)
                OutlinedTextField(
                    value = urlText,
                    onValueChange = { urlText = it },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !dialog.inspecting,
                    singleLine = true,
                    isError = errorText != null,
                    label = { Text(stringResource(R.string.url_enter_label)) },
                    placeholder = { Text(stringResource(R.string.url_enter_placeholder)) },
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Go,
                    ),
                    keyboardActions = KeyboardActions(
                        onGo = { if (!dialog.inspecting && urlText.isNotBlank()) onInspect(urlText) },
                    ),
                )
                if (errorText != null) {
                    Text(errorText, style = UpdaterType.hint, color = colors.red.text)
                }
                if (dialog.inspecting) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(18.dp),
                            strokeWidth = 2.dp,
                            color = colors.cardIcon,
                        )
                        Text(stringResource(R.string.url_enter_inspecting), style = UpdaterType.hint, color = colors.cardMuted)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onInspect(urlText) },
                enabled = !dialog.inspecting && urlText.isNotBlank(),
            ) {
                Text(stringResource(R.string.action_continue), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
    )
}

@Composable
private fun UntrustedCertificateDialog(
    certificate: UntrustedCertificateInfo,
    onAccept: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    val titleRes = if (certificate.isSelfSigned) {
        R.string.url_cert_self_signed_title
    } else {
        R.string.url_cert_untrusted_title
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        textContentColor = colors.cardText,
        title = { Text(stringResource(titleRes), style = UpdaterType.cardTitle) },
        text = {
            Column(
                modifier = Modifier
                    .heightIn(max = 360.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(stringResource(R.string.url_cert_disclaimer), style = UpdaterType.body, color = colors.cardText)
                Column(
                    Modifier
                        .fillMaxWidth()
                        .background(colors.cardPress, RoundedCornerShape(12.dp))
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    CertificateDetail(stringResource(R.string.url_cert_host), certificate.originLabel)
                    if (certificate.subject.isNotBlank()) {
                        CertificateDetail(stringResource(R.string.url_cert_subject), certificate.subject)
                    }
                    if (certificate.issuer.isNotBlank()) {
                        CertificateDetail(stringResource(R.string.url_cert_issuer), certificate.issuer)
                    }
                    if (certificate.notBefore.isNotBlank() || certificate.notAfter.isNotBlank()) {
                        CertificateDetail(
                            stringResource(R.string.url_cert_valid),
                            stringResource(R.string.url_cert_valid_range, certificate.notBefore, certificate.notAfter),
                        )
                    }
                    CertificateDetail(
                        label = stringResource(R.string.url_cert_sha256),
                        value = certificate.sha256Fingerprint,
                        monospace = true,
                    )
                    if (certificate.sans.isNotEmpty()) {
                        CertificateDetail(stringResource(R.string.url_cert_sans), certificate.sans.joinToString(", "))
                    }
                    if (certificate.verifyError.isNotBlank()) {
                        CertificateDetail(stringResource(R.string.url_cert_reason), certificate.verifyError)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onAccept) {
                Text(stringResource(R.string.action_accept_certificate), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
    )
}

@Composable
private fun CertificateDetail(label: String, value: String, monospace: Boolean = false) {
    val colors = LocalUpdaterColors.current
    Column(Modifier) {
        Text(label, style = UpdaterType.factLabel, color = colors.cardMuted)
        Text(
            value,
            style = if (monospace) UpdaterType.rowSub.copy(fontFamily = FontFamily.Monospace) else UpdaterType.rowSub,
            color = colors.cardText,
        )
    }
}

@Composable
private fun ConfirmUrlInstallDialog(
    target: InstallTarget.RemotePackage,
    usedCustomCertificate: Boolean,
    onInstall: () -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    LabeledDetailsDialog(
        title = stringResource(R.string.url_confirm_title),
        details = listOfNotNull(
            stringResource(R.string.local_confirm_package) to target.displayName,
            stringResource(R.string.url_confirm_host) to target.host,
            target.device?.let { stringResource(R.string.local_confirm_device) to it },
            target.postBuild?.takeIf { it != target.displayName }?.let { stringResource(R.string.local_confirm_build) to it },
            target.builtAt?.let { stringResource(R.string.local_confirm_built) to formatDate(it) },
            target.securityPatch?.let { stringResource(R.string.fact_security_patch) to formatDate(it) },
            stringResource(R.string.local_confirm_size) to context.formatBytes(target.payloadSize),
            if (usedCustomCertificate) {
                stringResource(R.string.url_confirm_certificate) to stringResource(R.string.url_confirm_certificate_custom)
            } else {
                null
            },
        ),
        confirm = stringResource(R.string.action_install) to onInstall,
        dismiss = stringResource(R.string.action_cancel) to onDismiss,
        onDismiss = onDismiss,
    )
}

@Composable
private fun LabeledDetailsDialog(
    title: String,
    details: List<Pair<String, String>>,
    confirm: Pair<String, () -> Unit>,
    dismiss: Pair<String, () -> Unit>?,
    onDismiss: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        title = { Text(title, style = UpdaterType.cardTitle) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                details.forEach { (label, value) ->
                    Column(Modifier) {
                        Text(label, style = UpdaterType.factLabel, color = colors.cardMuted)
                        Text(value, style = UpdaterType.rowStatement, color = colors.cardText)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = confirm.second) {
                Text(confirm.first, style = UpdaterType.button, color = colors.cardIcon)
            }
        },
        dismissButton = dismiss?.let { (label, onClick) ->
            { TextButton(onClick = onClick) { Text(label, style = UpdaterType.button, color = colors.cardIcon) } }
        },
    )
}
