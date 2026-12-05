// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.record.InstallAttempt
import custom.updater.text.formatBytes
import custom.updater.text.formatCannotStart
import custom.updater.text.formatMoment
import custom.updater.text.formatProblem
import custom.updater.ui.UpdaterDialog
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

@Composable
fun UpdaterDialogContent(dialog: UpdaterDialog, model: UpdaterViewModel, openSettings: () -> Unit) {
    when (dialog) {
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
            title = stringResource(R.string.busy_title),
            text = LocalContext.current.formatCannotStart(dialog.reason),
            confirm = stringResource(R.string.action_ok) to model::dismissDialog,
            dismiss = null,
            onDismiss = model::dismissDialog,
        )
        is UpdaterDialog.AttemptDetails -> AttemptDetailsDialog(dialog.attempt, model::dismissDialog)
    }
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
    val colors = LocalUpdaterColors.current
    val context = LocalContext.current
    val details = listOf(
        stringResource(R.string.details_new_build) to attempt.target.tag.text,
        stringResource(R.string.details_previous_build) to attempt.from.name,
        stringResource(R.string.details_install_started) to context.formatMoment(attempt.startedAt),
        stringResource(R.string.details_last_error) to
            (attempt.lastProblem?.let(context::formatProblem) ?: stringResource(R.string.details_no_error)),
    )
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.cardBackground,
        titleContentColor = colors.cardText,
        title = { Text(stringResource(R.string.details_title), style = UpdaterType.cardTitle) },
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
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_close), style = UpdaterType.button, color = colors.cardIcon)
            }
        },
    )
}
