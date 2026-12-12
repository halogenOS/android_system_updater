// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

@file:OptIn(ExperimentalTextApi::class)

package custom.updater.ui.theme

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

private const val DEFAULT_FONT_FAMILY = "sans-serif"
private const val HEADLINE_FONT_CONFIG = "config_headlineFontFamily"
private const val BODY_FONT_CONFIG = "config_bodyFontFamily"
private const val TABULAR_FIGURES = "tnum"

private fun systemFontFamilyName(context: Context, configName: String): String {
    val id = context.resources.getIdentifier(configName, "string", "android")
    if (id == 0) return DEFAULT_FONT_FAMILY
    return context.resources.getString(id).takeIf { it.isNotEmpty() } ?: DEFAULT_FONT_FAMILY
}

private fun systemText(
    familyName: String,
    size: TextUnit,
    lineHeight: TextUnit,
    weight: Int,
    letterSpacing: TextUnit = 0.sp,
    tabular: Boolean = false,
): TextStyle {
    val fontWeight = FontWeight(weight)
    return TextStyle(
        fontFamily = FontFamily(Font(DeviceFontFamilyName(familyName), weight = fontWeight)),
        fontWeight = fontWeight,
        fontSize = size,
        lineHeight = lineHeight,
        letterSpacing = letterSpacing,
        fontFeatureSettings = if (tabular) TABULAR_FIGURES else null,
        platformStyle = PlatformTextStyle(includeFontPadding = false),
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    )
}

@Immutable
class UpdaterTypography(
    headlineFamily: String,
    bodyFamily: String,
) {
    val barTitle = systemText(headlineFamily, 22.sp, 28.sp, 450)
    val state = systemText(headlineFamily, 40.sp, 44.sp, 330, letterSpacing = (-0.02).em)
    val stateSmall = systemText(headlineFamily, 22.sp, 28.sp, 560)
    val channelState = systemText(headlineFamily, 34.sp, 40.sp, 330, letterSpacing = (-0.02).em)
    val version = systemText(headlineFamily, 32.sp, 38.4.sp, 560, tabular = true)
    val versionSeparator = systemText(headlineFamily, 32.sp, 38.4.sp, 400, tabular = true)
    val line = systemText(bodyFamily, 16.sp, 24.sp, 400)
    val lineEmphasis = systemText(bodyFamily, 16.sp, 24.sp, 600, tabular = true)
    val factLabel = systemText(bodyFamily, 13.sp, 18.sp, 500)
    val factValue = systemText(bodyFamily, 17.sp, 24.sp, 560, tabular = true)
    val factSub = systemText(bodyFamily, 13.sp, 18.sp, 450)
    val button = systemText(bodyFamily, 16.sp, 24.sp, 600)
    val pageLine = systemText(bodyFamily, 14.sp, 20.sp, 400)
    val cardTitle = systemText(headlineFamily, 18.sp, 24.sp, 600)
    val body = systemText(bodyFamily, 16.sp, 24.sp, 400)
    val notesTitle = systemText(headlineFamily, 17.sp, 24.sp, 640)
    val notesSection = systemText(headlineFamily, 16.sp, 24.sp, 620)
    val rowTitle = systemText(bodyFamily, 16.sp, 24.sp, 500)
    val rowStatement = systemText(bodyFamily, 16.sp, 24.sp, 420)
    val rowStatementEmphasis = systemText(bodyFamily, 16.sp, 24.sp, 600, tabular = true)
    val rowSub = systemText(bodyFamily, 14.sp, 20.sp, 400)
    val rowSubTabular = systemText(bodyFamily, 14.sp, 20.sp, 400, tabular = true)
    val chip = systemText(bodyFamily, 13.sp, 16.sp, 560)
    val tag = systemText(bodyFamily, 14.sp, 20.sp, 560)
    val percent = systemText(headlineFamily, 120.sp, 100.sp, 380, letterSpacing = (-0.045).em, tabular = true)
    val percentUnit = systemText(headlineFamily, 40.sp, 100.sp, 360)
    val amount = systemText(bodyFamily, 17.sp, 24.sp, 600, tabular = true)
    val amountSub = systemText(bodyFamily, 14.sp, 20.sp, 400)
    val step = systemText(bodyFamily, 15.sp, 20.sp, 400)
    val stepNow = systemText(bodyFamily, 15.sp, 20.sp, 600, tabular = true)
    val hint = systemText(bodyFamily, 14.sp, 20.sp, 400)
    val choiceName = systemText(bodyFamily, 17.sp, 24.sp, 520)
    val choiceNameChosen = systemText(bodyFamily, 17.sp, 24.sp, 640)
    val choiceSub = systemText(bodyFamily, 14.sp, 20.sp, 400)
    val settingName = systemText(bodyFamily, 16.sp, 24.sp, 500)
    val segment = systemText(bodyFamily, 14.sp, 20.sp, 560)
}

fun updaterTypography(context: Context): UpdaterTypography = UpdaterTypography(
    headlineFamily = systemFontFamilyName(context, HEADLINE_FONT_CONFIG),
    bodyFamily = systemFontFamilyName(context, BODY_FONT_CONFIG),
)

val LocalUpdaterType = staticCompositionLocalOf<UpdaterTypography> { error("UpdaterTheme provides the typography") }

object UpdaterType {
    val barTitle: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.barTitle
    val state: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.state
    val stateSmall: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.stateSmall
    val channelState: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.channelState
    val version: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.version
    val versionSeparator: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.versionSeparator
    val line: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.line
    val lineEmphasis: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.lineEmphasis
    val factLabel: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.factLabel
    val factValue: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.factValue
    val factSub: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.factSub
    val button: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.button
    val pageLine: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.pageLine
    val cardTitle: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.cardTitle
    val body: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.body
    val notesTitle: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.notesTitle
    val notesSection: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.notesSection
    val notesStrong = FontWeight(620)
    val rowTitle: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.rowTitle
    val rowStatement: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.rowStatement
    val rowStatementEmphasis: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.rowStatementEmphasis
    val rowSub: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.rowSub
    val rowSubTabular: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.rowSubTabular
    val chip: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.chip
    val tag: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.tag
    val percent: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.percent
    val percentUnit: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.percentUnit
    val amount: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.amount
    val amountSub: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.amountSub
    val step: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.step
    val stepNow: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.stepNow
    val hint: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.hint
    val choiceName: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.choiceName
    val choiceNameChosen: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.choiceNameChosen
    val choiceSub: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.choiceSub
    val settingName: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.settingName
    val segment: TextStyle @Composable @ReadOnlyComposable get() = LocalUpdaterType.current.segment
}
