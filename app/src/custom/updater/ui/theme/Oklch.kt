// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin

internal data class Oklch(val lightness: Float, val chroma: Float, val hueDegrees: Float) {
    val color: Color
        get() {
            val hue = Math.toRadians(hueDegrees.toDouble())
            return Color(
                lightness,
                (chroma * cos(hue)).toFloat(),
                (chroma * sin(hue)).toFloat(),
                colorSpace = ColorSpaces.Oklab,
            ).convert(ColorSpaces.Srgb)
        }

    /** CSS `color-mix(in oklch, this, other [otherShare])`, which takes the shorter way around the hue circle. */
    fun mixedWith(other: Oklch, otherShare: Float): Oklch {
        val ownShare = 1 - otherShare
        var hueStep = other.hueDegrees - hueDegrees
        if (abs(hueStep) > HALF_TURN) hueStep -= Math.copySign(FULL_TURN, hueStep)
        return Oklch(
            lightness = lightness * ownShare + other.lightness * otherShare,
            chroma = chroma * ownShare + other.chroma * otherShare,
            hueDegrees = (hueDegrees + hueStep * otherShare).mod(FULL_TURN),
        )
    }

    private companion object {
        const val HALF_TURN = 180f
        const val FULL_TURN = 360f
    }
}
