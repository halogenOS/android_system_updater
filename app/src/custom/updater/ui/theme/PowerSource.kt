// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext

enum class PowerSource {
    BATTERY,
    CHARGER,
}

val LocalPowerSource = staticCompositionLocalOf { PowerSource.BATTERY }

@Composable
fun rememberPowerSource(): PowerSource {
    val context = LocalContext.current
    var powerSource by remember(context) {
        mutableStateOf(
            readPowerSource(
                context.registerReceiver(
                    null,
                    IntentFilter(Intent.ACTION_BATTERY_CHANGED),
                    Context.RECEIVER_NOT_EXPORTED,
                ),
            ),
        )
    }
    DisposableEffect(context) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(receiverContext: Context, intent: Intent) {
                powerSource = readPowerSource(intent)
            }
        }
        val sticky = context.registerReceiver(
            receiver,
            IntentFilter(Intent.ACTION_BATTERY_CHANGED),
            Context.RECEIVER_NOT_EXPORTED,
        )
        powerSource = readPowerSource(sticky)
        onDispose { context.unregisterReceiver(receiver) }
    }
    return powerSource
}

private fun readPowerSource(intent: Intent?): PowerSource {
    val plugged = intent?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0
    return if (plugged != 0) PowerSource.CHARGER else PowerSource.BATTERY
}
