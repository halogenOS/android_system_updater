// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.viewmodel.compose.viewModel
import custom.updater.app.updater
import custom.updater.ui.screens.UpdaterApp
import custom.updater.ui.theme.UpdaterTheme

class UpdaterActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val updater = updater
        setContent {
            UpdaterTheme {
                UpdaterApp(viewModel { UpdaterViewModel(updater) }, onLeave = ::finish)
            }
        }
    }

    companion object {
        fun createStandaloneIntent(context: Context): Intent =
            Intent(context, UpdaterActivity::class.java).addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
            )
    }
}
