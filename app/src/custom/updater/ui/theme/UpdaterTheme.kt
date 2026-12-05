// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf

val LocalUpdaterColors = staticCompositionLocalOf<UpdaterColors> { error("UpdaterTheme provides the colours") }

@Composable
fun UpdaterTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val colors = remember(dark) { updaterColors(dark) }
    val scheme = remember(colors, dark) {
        val base = if (dark) darkColorScheme() else lightColorScheme()
        base.copy(
            primary = colors.cardIcon,
            background = colors.pageBackground,
            onBackground = colors.pageText,
            surface = colors.cardBackground,
            onSurface = colors.cardText,
            onSurfaceVariant = colors.cardMuted,
            surfaceContainerHigh = colors.cardBackground,
        )
    }
    CompositionLocalProvider(
        LocalUpdaterColors provides colors,
        LocalReducedMotion provides rememberReducedMotion(),
    ) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}
