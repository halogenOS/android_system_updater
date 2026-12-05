// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import custom.updater.ui.UpdaterViewModel

@Composable
fun UpdaterApp(model: UpdaterViewModel, onLeave: () -> Unit) {
    var settingsOpen by rememberSaveable { mutableStateOf(false) }
    val screen by model.screen.collectAsStateWithLifecycle()
    val record by model.record.collectAsStateWithLifecycle()
    val dialog by model.dialog.collectAsStateWithLifecycle()
    BackHandler(enabled = settingsOpen) { settingsOpen = false }
    if (settingsOpen) {
        SettingsPage(record, model, onBack = { settingsOpen = false })
    } else {
        MainPage(screen, model, openSettings = { settingsOpen = true }, onBack = onLeave)
    }
    dialog?.let { UpdaterDialogContent(it, model, openSettings = { settingsOpen = true }) }
}
