// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.ui.MainScreen
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.components.FillEntry
import custom.updater.ui.components.FillSurface
import custom.updater.ui.components.FillingCard
import custom.updater.ui.components.FloorHeight
import custom.updater.ui.components.ProblemCard
import custom.updater.ui.components.StackedFloorHeight
import custom.updater.ui.components.UpdaterPage
import custom.updater.ui.components.WideLayout
import custom.updater.ui.components.rememberLevelFill
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterColors
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.VesselTone

private data class CardLook(
    val tone: (UpdaterColors) -> VesselTone,
    val level: Float,
    val entry: FillEntry,
    val floor: Dp,
    val surface: FillSurface = FillSurface.STRAIGHT,
)

private val MainScreen.look: CardLook
    get() = when (this) {
        is MainScreen.Available -> CardLook(
            tone = UpdaterColors::blue,
            level = 0f,
            entry = FillEntry(fromLevel = 0f, durationMillis = 900, fromBelowFloor = true),
            floor = when {
                !facts.supportsInAppUpdates -> 0.dp
                installsTonight -> StackedFloorHeight
                else -> FloorHeight
            },
        )
        is MainScreen.Installing -> CardLook(
            tone = UpdaterColors::blue,
            level = progress.level,
            entry = FillEntry(fromLevel = 0f, durationMillis = 1_600),
            floor = if (canSkipOptimization) StackedFloorHeight else FloorHeight,
            surface = if (paused) FillSurface.STILL_WAVE else FillSurface.WAVE,
        )
        is MainScreen.Ready -> CardLook(
            tone = UpdaterColors::blue,
            level = 1f,
            entry = FillEntry(fromLevel = 0f, durationMillis = 1_200),
            floor = StackedFloorHeight,
        )
        is MainScreen.RolledBack -> CardLook(
            tone = UpdaterColors::red,
            level = 0f,
            entry = FillEntry(fromLevel = 1f, durationMillis = 1_500, easing = UpdaterMotion.drain),
            floor = FloorHeight,
        )
        is MainScreen.UpToDate -> CardLook(
            tone = UpdaterColors::slate,
            level = 0f,
            entry = FillEntry.Resting,
            floor = FloorHeight,
        )
    }

@Composable
fun MainPage(
    screen: MainScreen,
    model: UpdaterViewModel,
    openSettings: () -> Unit,
    pickLocalZip: () -> Unit,
    openUrlInstall: () -> Unit,
    onBack: () -> Unit,
) {
    val look = screen.look
    val fill = rememberLevelFill(look.level, look.entry, look.floor, look.surface)
    UpdaterPage(
        title = stringResource(R.string.app_name),
        backLabel = stringResource(R.string.back),
        onBack = onBack,
        wideLayout = WideLayout.STICKY_CARD,
        card = {
            FillingCard(look.tone(LocalUpdaterColors.current), fill) {
                when (screen) {
                    is MainScreen.Available -> AvailableCard(screen, model)
                    is MainScreen.Installing -> InstallingCard(screen, model)
                    is MainScreen.Ready -> ReadyCard(screen, model)
                    is MainScreen.RolledBack -> RolledBackCard(screen, model, pickLocalZip, openUrlInstall)
                    is MainScreen.UpToDate -> UpToDateCard(screen, model)
                }
            }
        },
    ) {
        if (!screen.facts.supportsInAppUpdates) {
            val messageRes = if (screen is MainScreen.Available) {
                R.string.in_app_updates_unavailable_this_text
            } else {
                R.string.in_app_updates_unavailable_next_text
            }
            ProblemCard(
                title = stringResource(R.string.in_app_updates_unavailable_title),
                message = stringResource(messageRes),
                action = null,
            )
        }
        when (screen) {
            is MainScreen.Available -> AvailableItems(screen, model, openSettings, pickLocalZip, openUrlInstall)
            is MainScreen.Installing -> InstallingItems(screen, openSettings)
            is MainScreen.Ready -> ReadyItems(screen, openSettings)
            is MainScreen.RolledBack -> RolledBackItems(screen, openSettings, pickLocalZip, openUrlInstall)
            is MainScreen.UpToDate -> UpToDateItems(screen, model, openSettings, pickLocalZip, openUrlInstall)
        }
    }
}
