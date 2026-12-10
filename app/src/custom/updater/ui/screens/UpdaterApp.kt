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
import custom.updater.ui.UpdaterViewModel

private val ZIP_MIME_TYPES = arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")

@Composable
fun UpdaterApp(model: UpdaterViewModel, onLeave: () -> Unit) {
    var settingsOpen by rememberSaveable { mutableStateOf(false) }
    val screen by model.screen.collectAsStateWithLifecycle()
    val record by model.record.collectAsStateWithLifecycle()
    val dialog by model.dialog.collectAsStateWithLifecycle()
    val pendingNotificationInstall by model.pendingNotificationInstall.collectAsStateWithLifecycle()
    val localZipPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.inspectLocalPackage(uri)
    }
    LaunchedEffect(pendingNotificationInstall) {
        val tag = pendingNotificationInstall ?: return@LaunchedEffect
        settingsOpen = false
        model.consumeNotificationInstall(tag)
    }
    BackHandler(enabled = settingsOpen) { settingsOpen = false }
    if (settingsOpen) {
        SettingsPage(record, screen.facts.supportsInAppUpdates, model, onBack = { settingsOpen = false })
    } else {
        MainPage(
            screen = screen,
            model = model,
            openSettings = { settingsOpen = true },
            pickLocalZip = { localZipPicker.launch(ZIP_MIME_TYPES) },
            onBack = onLeave,
        )
    }
    dialog?.let { UpdaterDialogContent(it, model, openSettings = { settingsOpen = true }) }
}
