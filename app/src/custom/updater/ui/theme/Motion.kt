// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext

object UpdaterMotion {
    val settle = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    val drain = CubicBezierEasing(0.45f, 0f, 0.2f, 1f)
    const val ENTRY_DELAY_MILLIS = 250
    const val PRESS_MILLIS = 180
    const val CHANNEL_LEVEL_MILLIS = 520
    const val LEVEL_FOLLOW_MILLIS = 600
    const val TURN_MILLIS = 9_000
    const val SURFACE_DRIFT_MILLIS = 9_000
    const val SURFACE_DRIFT_CHARGING_MILLIS = 4_000
    const val RIPPLE_DRIFT_MILLIS = 7_000
    const val SHEEN_PASS_MILLIS = 2_800
}

val LocalReducedMotion = staticCompositionLocalOf { false }

@Composable
fun rememberReducedMotion(): Boolean {
    val resolver = LocalContext.current.contentResolver
    var reduced by remember { mutableStateOf(readReducedMotion(resolver)) }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                reduced = readReducedMotion(resolver)
            }
        }
        resolver.registerContentObserver(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
            false,
            observer,
        )
        onDispose { resolver.unregisterContentObserver(observer) }
    }
    return reduced
}

private fun readReducedMotion(resolver: android.content.ContentResolver): Boolean =
    Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

fun <T> motionSpec(
    reduced: Boolean,
    durationMillis: Int,
    easing: Easing = UpdaterMotion.settle,
    delayMillis: Int = 0,
): AnimationSpec<T> = if (reduced) snap() else tween(durationMillis, delayMillis, easing)
