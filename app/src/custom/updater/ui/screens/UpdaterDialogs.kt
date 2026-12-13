// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.install.InstallCannotStart
import custom.updater.record.InstallAttempt
import custom.updater.release.InstallTarget
import custom.updater.text.formatBytes
import custom.updater.text.formatCannotStart
import custom.updater.text.formatDate
import custom.updater.text.formatLocalPackageReason
import custom.updater.text.formatLocalProblem
import custom.updater.text.formatMoment
import custom.updater.text.formatProblem
import custom.updater.ui.UpdaterDialog
import custom.updater.ui.UpdaterViewModel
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
            text = stringResource(R.string.mobile_data_text, LocalContext.current.formatBytes(dialog.release.downloadSize)),
            confirm = stringResource(R.string.action_download) to { model.install(dialog.release, mobileDataConsent = true) },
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
            is InstallTarget.Published -> context.formatProblem(problem)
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
