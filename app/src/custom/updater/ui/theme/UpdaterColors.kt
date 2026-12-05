// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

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
    val teal: VesselTone,
    val sea: VesselTone,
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
        cardIcon = pick(Teal.l440, Teal.l800),
        cardPress = pick(Grey.l995.mixedWith(Grey.l140, 0.07f), Grey.l215.mixedWith(Grey.l935, 0.09f)),
        chipBackground = pick(Grey.l935, Grey.l290),
        chipText = pick(Grey.l245, Grey.l880),
        segmentBackground = pick(Grey.l935, Grey.l290),
        segmentText = pick(Grey.l245, Grey.l880),
        segmentOnBackground = pick(Teal.l400, Teal.l800),
        segmentOnText = pick(Grey.l995, Teal.l200),
        tagTest = TagColors(pick(Indigo.l470, Indigo.l800), pick(Grey.l995, Indigo.l230)),
        tagRelease = TagColors(pick(Teal.l400, Teal.l800), pick(Grey.l995, Teal.l200)),
        teal = VesselTone(
            empty = pick(Teal.l978, Teal.l225),
            fillTop = pick(Teal.l885, Teal.l345),
            fillDeep = pick(Teal.l850, Teal.l300),
            edge = pick(Teal.l560, Teal.l720),
            text = pick(Teal.l200, Teal.l955),
            muted = pick(Teal.l400, Teal.l800),
            actionBackground = pick(Teal.l400, Teal.l800),
            actionText = pick(Grey.l995, Teal.l200),
            alternateBackground = pick(Teal.l955, Teal.l250),
            alternateText = pick(Teal.l250, Teal.l920),
        ),
        sea = VesselTone(
            empty = pick(Sea.l978, Sea.l225),
            fillTop = pick(Sea.l900, Sea.l345),
            fillDeep = pick(Sea.l870, Sea.l305),
            edge = pick(Sea.l560, Sea.l700),
            text = pick(Sea.l220, Sea.l955),
            muted = pick(Sea.l400, Sea.l820),
            actionBackground = pick(Teal.l400, Teal.l800),
            actionText = pick(Grey.l995, Teal.l200),
            alternateBackground = pick(Sea.l955, Sea.l260),
            alternateText = pick(Sea.l260, Sea.l955),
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
