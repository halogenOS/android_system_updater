// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import custom.updater.app.PrivacyPolicyState
import custom.updater.ui.UpdaterViewModel

private val ZIP_MIME_TYPES = arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")

private enum class UpdaterRoute {
    MAIN,
    SETTINGS,
    PRIVACY_POLICY,
}

@Composable
fun UpdaterApp(model: UpdaterViewModel, onLeave: () -> Unit) {
    var route by rememberSaveable { mutableStateOf(UpdaterRoute.MAIN) }
    val screen by model.screen.collectAsStateWithLifecycle()
    val record by model.record.collectAsStateWithLifecycle()
    val dialog by model.dialog.collectAsStateWithLifecycle()
    val pendingNotificationInstall by model.pendingNotificationInstall.collectAsStateWithLifecycle()
    val privacyPolicy by model.privacyPolicy.collectAsStateWithLifecycle()
    val localZipPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.inspectLocalPackage(uri)
    }
    LaunchedEffect(route, privacyPolicy) {
        if (route == UpdaterRoute.PRIVACY_POLICY && privacyPolicy is PrivacyPolicyState.Absent) {
            route = UpdaterRoute.SETTINGS
        }
    }
    LaunchedEffect(pendingNotificationInstall) {
        val tag = pendingNotificationInstall ?: return@LaunchedEffect
        route = UpdaterRoute.MAIN
        model.consumeNotificationInstall(tag)
    }
    BackHandler(enabled = route != UpdaterRoute.MAIN) {
        route = when (route) {
            UpdaterRoute.PRIVACY_POLICY -> UpdaterRoute.SETTINGS
            UpdaterRoute.SETTINGS -> UpdaterRoute.MAIN
            UpdaterRoute.MAIN -> UpdaterRoute.MAIN
        }
    }
    when (route) {
        UpdaterRoute.MAIN -> MainPage(
            screen = screen,
            model = model,
            openSettings = { route = UpdaterRoute.SETTINGS },
            pickLocalZip = { localZipPicker.launch(ZIP_MIME_TYPES) },
            openUrlInstall = { model.openUrlInstall() },
            onBack = onLeave,
        )
        UpdaterRoute.SETTINGS -> SettingsPage(
            record = record,
            supportsInAppUpdates = screen.facts.supportsInAppUpdates,
            model = model,
            onOpenPrivacyPolicy = { route = UpdaterRoute.PRIVACY_POLICY }.takeIf { privacyPolicy is PrivacyPolicyState.Available },
            onBack = { route = UpdaterRoute.MAIN },
        )
        UpdaterRoute.PRIVACY_POLICY -> PrivacyPolicyPage(
            blocks = (privacyPolicy as? PrivacyPolicyState.Available)?.blocks,
            onBack = { route = UpdaterRoute.SETTINGS },
        )
    }
    dialog?.let { UpdaterDialogContent(it, model, openSettings = { route = UpdaterRoute.SETTINGS }) }
}
