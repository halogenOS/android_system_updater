// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.theme

import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

private const val ROBOTO_FLEX = "roboto-flex"

private const val TABULAR_FIGURES = "tnum"

private const val NORMAL_WIDTH = 100f

private fun flex(
    size: TextUnit,
    lineHeight: TextUnit,
    weight: Int,
    letterSpacing: TextUnit = 0.sp,
    widthPercent: Float = NORMAL_WIDTH,
    tabular: Boolean = false,
): TextStyle {
    val fontWeight = FontWeight(weight)
    val family = FontFamily(
        Font(
            familyName = DeviceFontFamilyName(ROBOTO_FLEX),
            weight = fontWeight,
            variationSettings = FontVariation.Settings(
                FontVariation.weight(weight),
                FontVariation.width(widthPercent),
                FontVariation.opticalSizing(size),
            ),
        ),
    )
    return TextStyle(
        fontFamily = family,
        fontWeight = fontWeight,
        fontSize = size,
        lineHeight = lineHeight,
        letterSpacing = letterSpacing,
        fontFeatureSettings = if (tabular) TABULAR_FIGURES else null,
        platformStyle = PlatformTextStyle(includeFontPadding = false),
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    )
}

object UpdaterType {
    val barTitle = flex(22.sp, 28.sp, 450)
    val state = flex(40.sp, 44.sp, 330, letterSpacing = (-0.02).em)
    val stateSmall = flex(22.sp, 28.sp, 560)
    val channelState = flex(34.sp, 40.sp, 330, letterSpacing = (-0.02).em)
    val version = flex(32.sp, 38.4.sp, 560, widthPercent = 78f, tabular = true)
    val versionSeparator = flex(32.sp, 38.4.sp, 400, widthPercent = 78f, tabular = true)
    val line = flex(16.sp, 24.sp, 400)
    val lineEmphasis = flex(16.sp, 24.sp, 600, tabular = true)
    val factLabel = flex(13.sp, 18.sp, 500)
    val factValue = flex(17.sp, 24.sp, 560, tabular = true)
    val factSub = flex(13.sp, 18.sp, 450)
    val button = flex(16.sp, 24.sp, 600)
    val pageLine = flex(14.sp, 20.sp, 400)
    val cardTitle = flex(18.sp, 24.sp, 600)
    val body = flex(16.sp, 24.sp, 400)
    val notesTitle = flex(17.sp, 24.sp, 640)
    val notesSection = flex(16.sp, 24.sp, 620)
    val notesStrong = FontWeight(620)
    val rowTitle = flex(16.sp, 24.sp, 500)
    val rowStatement = flex(16.sp, 24.sp, 420)
    val rowStatementEmphasis = flex(16.sp, 24.sp, 600, tabular = true)
    val rowSub = flex(14.sp, 20.sp, 400)
    val rowSubTabular = flex(14.sp, 20.sp, 400, tabular = true)
    val chip = flex(13.sp, 16.sp, 560)
    val tag = flex(14.sp, 20.sp, 560)
    val percent = flex(120.sp, 100.sp, 380, letterSpacing = (-0.045).em, tabular = true)
    val percentUnit = flex(40.sp, 100.sp, 360)
    val amount = flex(17.sp, 24.sp, 600, tabular = true)
    val amountSub = flex(14.sp, 20.sp, 400)
    val step = flex(15.sp, 20.sp, 400)
    val stepNow = flex(15.sp, 20.sp, 600)
    val hint = flex(14.sp, 20.sp, 400)
    val choiceName = flex(17.sp, 24.sp, 520)
    val choiceNameChosen = flex(17.sp, 24.sp, 640)
    val choiceSub = flex(14.sp, 20.sp, 400)
    val settingName = flex(16.sp, 24.sp, 500)
    val segment = flex(14.sp, 20.sp, 560)
}
