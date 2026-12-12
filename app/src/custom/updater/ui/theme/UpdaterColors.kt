// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

@Immutable
data class LiquidTone(
    val edgeCharging: Color,
    val crestSheen: Color,
    val bubble: Color,
    val bubbleRim: Color,
    val batteryGlowAlpha: Float,
    val chargingGlowAlpha: Float,
    val chargingInnerAlpha: Float,
    val chargingSheenPeak: Float,
    val batteryBubbleFillAlpha: Float,
    val chargingBubbleFillAlpha: Float,
    val batteryBubbleRingAlpha: Float,
    val chargingBubbleRingAlpha: Float,
)

@Immutable
data class VesselTone(
    val empty: Color,
    val fillTop: Color,
    val fillDeep: Color,
    val edge: Color,
    val text: Color,
    val muted: Color,
    val actionBackground: Color,
    val actionText: Color,
    val alternateBackground: Color,
    val alternateText: Color,
    val liquid: LiquidTone? = null,
)

@Immutable
data class TagColors(val background: Color, val text: Color)

@Immutable
data class UpdaterColors(
    val pageBackground: Color,
    val pageText: Color,
    val pageMuted: Color,
    val pagePress: Color,
    val cardBackground: Color,
    val cardText: Color,
    val cardMuted: Color,
    val cardIcon: Color,
    val cardPress: Color,
    val chipBackground: Color,
    val chipText: Color,
    val segmentBackground: Color,
    val segmentText: Color,
    val segmentOnBackground: Color,
    val segmentOnText: Color,
    val tagTest: TagColors,
    val tagRelease: TagColors,
    val blue: VesselTone,
    val slate: VesselTone,
    val red: VesselTone,
)

fun updaterColors(dark: Boolean): UpdaterColors {
    fun pick(light: Oklch, darkValue: Oklch): Color = (if (dark) darkValue else light).color
    return UpdaterColors(
        pageBackground = pick(Grey.l950, Grey.l140),
        pageText = pick(Grey.l140, Grey.l935),
        pageMuted = pick(Grey.l420, Grey.l720),
        pagePress = if (dark) Grey.l935.color.copy(alpha = 0.10f) else Grey.l140.color.copy(alpha = 0.08f),
        cardBackground = pick(Grey.l995, Grey.l215),
        cardText = pick(Grey.l140, Grey.l935),
        cardMuted = pick(Grey.l420, Grey.l720),
        cardIcon = pick(Blue.l500, Blue.l780),
        cardPress = pick(Grey.l995.mixedWith(Grey.l140, 0.07f), Grey.l215.mixedWith(Grey.l935, 0.09f)),
        chipBackground = pick(Grey.l935, Grey.l290),
        chipText = pick(Grey.l245, Grey.l880),
        segmentBackground = pick(Grey.l935, Grey.l290),
        segmentText = pick(Grey.l245, Grey.l880),
        segmentOnBackground = pick(Blue.l500, Blue.l780),
        segmentOnText = pick(Grey.l995, Blue.l200),
        tagTest = TagColors(pick(Indigo.l470, Indigo.l800), pick(Grey.l995, Indigo.l230)),
        tagRelease = TagColors(pick(Blue.l500, Blue.l780), pick(Grey.l995, Blue.l200)),
        blue = VesselTone(
            empty = pick(Blue.l975, Blue.l220),
            fillTop = pick(Blue.l885, Blue.l390),
            fillDeep = pick(Blue.l850, Blue.l330),
            edge = pick(Blue.l580, Blue.l720),
            text = pick(Blue.l200, Blue.l955),
            muted = pick(Blue.l420, Blue.l820),
            actionBackground = pick(Blue.l500, Blue.l780),
            actionText = pick(Grey.l995, Blue.l200),
            alternateBackground = pick(Blue.l955, Blue.l250),
            alternateText = pick(Blue.l250, Blue.l920),
            liquid = LiquidTone(
                edgeCharging = pick(Blue.l600, Blue.l890),
                crestSheen = pick(Grey.l995, Blue.l975),
                bubble = pick(Grey.l995, Blue.l600),
                bubbleRim = pick(Blue.l580, Blue.l720),
                batteryGlowAlpha = if (dark) 0.10f else 0.12f,
                chargingGlowAlpha = if (dark) 0.07f else 0.22f,
                chargingInnerAlpha = if (dark) 0.22f else 0.45f,
                chargingSheenPeak = if (dark) 0.85f else 0.95f,
                batteryBubbleFillAlpha = if (dark) 0.15f else 0.42f,
                chargingBubbleFillAlpha = if (dark) 0.20f else 0.54f,
                batteryBubbleRingAlpha = if (dark) 0.28f else 0.22f,
                chargingBubbleRingAlpha = if (dark) 0.40f else 0.32f,
            ),
        ),
        slate = VesselTone(
            empty = pick(Slate.l978, Slate.l225),
            fillTop = pick(Slate.l900, Slate.l345),
            fillDeep = pick(Slate.l870, Slate.l305),
            edge = pick(Slate.l560, Slate.l700),
            text = pick(Slate.l220, Slate.l955),
            muted = pick(Slate.l400, Slate.l820),
            actionBackground = pick(Blue.l500, Blue.l780),
            actionText = pick(Grey.l995, Blue.l200),
            alternateBackground = pick(Slate.l955, Slate.l260),
            alternateText = pick(Slate.l260, Slate.l955),
        ),
        red = VesselTone(
            empty = pick(Red.l978, Red.l225),
            fillTop = pick(Red.l930, Red.l340),
            fillDeep = pick(Red.l900, Red.l300),
            edge = pick(Red.l600, Red.l720),
            text = pick(Red.l240, Red.l955),
            muted = pick(Red.l420, Red.l860),
            actionBackground = pick(Red.l500, Red.l810),
            actionText = pick(Grey.l995, Red.l240),
            alternateBackground = pick(Red.l955, Red.l280),
            alternateText = pick(Red.l280, Red.l955),
        ),
    )
}
