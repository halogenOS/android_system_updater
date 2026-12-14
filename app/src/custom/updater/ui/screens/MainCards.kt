// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import custom.updater.R
import custom.updater.install.InstallStep
import custom.updater.install.SkipOptimizationState
import custom.updater.release.InstallTarget
import custom.updater.schedule.NightSpan
import custom.updater.text.formatAmount
import custom.updater.text.formatBytes
import custom.updater.text.formatCheckStage
import custom.updater.text.formatDate
import custom.updater.text.formatMoment
import custom.updater.text.formatNetworkPause
import custom.updater.text.formatTimeLeft
import custom.updater.text.formatTimeOfDay
import custom.updater.text.labelRes
import custom.updater.ui.MainScreen
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.components.ButtonEmphasis
import custom.updater.ui.components.FloorButton
import custom.updater.ui.components.FloorFact
import custom.updater.ui.components.InstallReading
import custom.updater.ui.components.InstallStepItem
import custom.updater.ui.components.InstallSteps
import custom.updater.ui.components.MarkShape
import custom.updater.ui.components.StateHeading
import custom.updater.ui.components.StepState
import custom.updater.ui.components.UpdaterIcon
import custom.updater.ui.components.VesselFact
import custom.updater.ui.components.VesselFacts
import custom.updater.ui.components.VesselFloor
import custom.updater.ui.components.VesselHead
import custom.updater.ui.components.VesselLine
import custom.updater.ui.components.VersionText
import custom.updater.ui.components.annotateArgument
import custom.updater.ui.theme.UpdaterType

@Composable
fun AvailableCard(screen: MainScreen.Available, model: UpdaterViewModel) {
    val context = LocalContext.current
    val release = screen.release
    VesselHead(MarkShape.COOKIE9, UpdaterIcon.DOWNLOAD, tag = release.tag.kind) {
        StateHeading(stringResource(R.string.state_available))
        VersionText(release.tag.text)
        VesselFacts(
            listOfNotNull(
                VesselFact(stringResource(R.string.fact_released), formatDate(release.publishedAt)),
                release.securityPatch?.let { VesselFact(stringResource(R.string.fact_security_patch), formatDate(it)) },
                VesselFact(
                    stringResource(R.string.fact_download),
                    context.formatBytes(release.downloadSize),
                    note = if (release.downloadsOnlyChanges) stringResource(R.string.fact_only_changes) else null,
                ),
                VesselFact(stringResource(R.string.fact_full_build), context.formatBytes(release.fullSize)),
            ),
        )
        if (screen.installsTonight) {
            VesselLine(AnnotatedString(stringResource(R.string.installs_tonight)), UpdaterIcon.MOON)
        }
        screen.networkPause?.let { VesselLine(AnnotatedString(context.formatNetworkPause(it)), UpdaterIcon.PAUSE) }
    }
    if (screen.facts.supportsInAppUpdates) {
        VesselFloor(
            stacked = screen.installsTonight,
            buttons = listOf(
                FloorButton(stringResource(R.string.action_install_now), UpdaterIcon.DOWNLOAD, ButtonEmphasis.FILLED, { model.install(release) }),
                if (screen.installsTonight) {
                    FloorButton(stringResource(R.string.action_cancel_install_tonight), UpdaterIcon.MOON, ButtonEmphasis.TONAL, model::cancelInstallTonight)
                } else {
                    FloorButton(stringResource(R.string.action_install_tonight), UpdaterIcon.MOON, ButtonEmphasis.TONAL, { model.installTonight(release) })
                },
            ),
        )
    }
}

@Composable
fun InstallingCard(screen: MainScreen.Installing, model: UpdaterViewModel) {
    val context = LocalContext.current
    VesselHead(MarkShape.COOKIE9, UpdaterIcon.DOWNLOAD, working = !screen.paused, tag = screen.target.kind) {
        StateHeading(stringResource(R.string.state_installing), small = true)
        VersionText(screen.target.displayName)
    }
    val progress = screen.progress
    val percent = progress.percent
    val amount = screen.download
        ?.takeIf { progress.step == InstallStep.WRITING }
        ?.let { context.formatAmount(it.downloaded, it.total) }
    val note = when {
        screen.paused -> screen.pauseReason?.let(context::formatNetworkPause) ?: stringResource(R.string.paused)
        screen.retrying -> stringResource(R.string.retrying)
        screen.skipOptimization == SkipOptimizationState.SKIPPING -> stringResource(R.string.skipping_optimization)
        screen.skipOptimization == SkipOptimizationState.UNAVAILABLE -> stringResource(R.string.optimization_cannot_be_skipped)
        progress.step == InstallStep.WRITING -> screen.download?.remaining?.let(context::formatTimeLeft)
        else -> null
    }
    val percentText = stringResource(R.string.percent, percent)
    InstallReading(
        percent = percent,
        amount = amount,
        note = note,
        label = stringResource(R.string.installation_progress),
        description = when {
            amount != null && note != null -> stringResource(R.string.progress_description, percentText, amount, note)
            amount != null -> stringResource(R.string.progress_description_detail, percentText, amount)
            note != null -> stringResource(R.string.progress_description_detail, percentText, note)
            else -> percentText
        },
    )
    InstallSteps(
        InstallStep.entries.map { step ->
            val state = when {
                step < progress.step -> StepState.DONE
                step == progress.step -> StepState.NOW
                else -> StepState.NEXT
            }
            InstallStepItem(
                label = stringResource(step.labelRes(finished = state == StepState.DONE, transfer = progress.transfer)),
                state = state,
                percent = progress.stepPercent.takeIf { state == StepState.NOW },
            )
        },
    )
    val showSkip = screen.canSkipOptimization
    VesselFloor(
        stacked = showSkip,
        buttons = if (screen.paused) {
            listOf(
                FloorButton(stringResource(R.string.action_resume), UpdaterIcon.DOWNLOAD, ButtonEmphasis.FILLED, { model.resume(screen.target) }),
            )
        } else {
            listOfNotNull(
                FloorButton(
                    label = stringResource(R.string.action_pause),
                    icon = UpdaterIcon.PAUSE,
                    emphasis = ButtonEmphasis.TONAL,
                    onClick = model::pause,
                ),
                FloorButton(
                    label = stringResource(R.string.action_skip_optimizing),
                    icon = UpdaterIcon.SKIP_FORWARD,
                    emphasis = ButtonEmphasis.TONAL,
                    onClick = model::skipOptionalPostinstall,
                    enabled = screen.skipOptimization != SkipOptimizationState.SKIPPING,
                ).takeIf { showSkip },
            )
        },
    )
}

@Composable
fun ReadyCard(screen: MainScreen.Ready, model: UpdaterViewModel) {
    val restartAt = LocalContext.current.formatTimeOfDay(NightSpan.RESTART.start)
    VesselHead(MarkShape.FLOWER8, UpdaterIcon.RESTART, tag = screen.attempt.target.kind) {
        StateHeading(stringResource(R.string.state_ready))
        VersionText(screen.attempt.target.displayName)
        VesselLine(AnnotatedString(stringResource(R.string.installed_second_slot)), UpdaterIcon.CHECK)
        if (screen.restartTonight) {
            VesselLine(AnnotatedString(stringResource(R.string.restarts_tonight, restartAt)), UpdaterIcon.MOON)
        }
    }
    VesselFloor(
        stacked = true,
        buttons = listOf(
            FloorButton(stringResource(R.string.action_restart_now), UpdaterIcon.RESTART, ButtonEmphasis.FILLED, model::restartNow),
            if (screen.restartTonight) {
                FloorButton(stringResource(R.string.action_cancel_restart_tonight), UpdaterIcon.MOON, ButtonEmphasis.TONAL, model::cancelRestartTonight)
            } else {
                FloorButton(stringResource(R.string.action_restart_tonight, restartAt), UpdaterIcon.MOON, ButtonEmphasis.TONAL, model::restartTonight)
            },
        ),
    )
}

@Composable
fun RolledBackCard(
    screen: MainScreen.RolledBack,
    model: UpdaterViewModel,
    pickLocalZip: () -> Unit,
    openUrlInstall: () -> Unit,
) {
    val attempt = screen.attempt
    VesselHead(MarkShape.CLOVER4, UpdaterIcon.HISTORY, tag = attempt.target.kind) {
        StateHeading(stringResource(R.string.state_rolled_back))
        VersionText(attempt.target.displayName)
        VesselLine(annotateArgument(LocalContext.current.resources.getString(R.string.rolled_back_line), attempt.from.name, UpdaterType.lineEmphasis))
    }
    VesselFloor(
        listOfNotNull(
            when (val target = attempt.target) {
                is InstallTarget.Published ->
                    FloorButton(stringResource(R.string.action_install_again), UpdaterIcon.DOWNLOAD, ButtonEmphasis.FILLED, { model.install(target.release) })
                is InstallTarget.LocalPackage ->
                    FloorButton(stringResource(R.string.action_choose_another_file), UpdaterIcon.HARD_DRIVE_UPLOAD, ButtonEmphasis.FILLED, pickLocalZip)
                is InstallTarget.RemotePackage ->
                    FloorButton(stringResource(R.string.action_enter_url), UpdaterIcon.CLOUD_DOWNLOAD, ButtonEmphasis.FILLED, openUrlInstall)
            }.takeIf { screen.facts.supportsInAppUpdates },
            FloorButton(stringResource(R.string.action_show_details), UpdaterIcon.NOTES, ButtonEmphasis.TONAL, { model.showDetails(attempt) }),
        ),
    )
}

@Composable
fun UpToDateCard(screen: MainScreen.UpToDate, model: UpdaterViewModel) {
    val context = LocalContext.current
    VesselHead(MarkShape.COOKIE12, UpdaterIcon.CHECK, working = screen.checking, tag = screen.facts.runningKind) {
        StateHeading(
            stringResource(
                when {
                    screen.checking -> R.string.state_checking
                    screen.checked -> R.string.state_up_to_date
                    else -> R.string.state_not_checked
                },
            ),
        )
        VersionText(screen.facts.running.name)
        if (screen.stage != null) {
            VesselLine(AnnotatedString(context.formatCheckStage(screen.stage)), UpdaterIcon.SIGNAL)
        } else if (screen.checked && screen.newestNotOffered != null) {
            VesselLine(AnnotatedString(context.waitingLine(screen.facts.channel)), UpdaterIcon.CLOCK)
        }
    }
    VesselFloor(
        fact = FloorFact(
            stringResource(R.string.last_checked),
            screen.lastCheckedAt?.let(context::formatMoment) ?: stringResource(R.string.last_checked_never),
        ),
        buttons = listOf(
            FloorButton(
                label = stringResource(if (screen.checking) R.string.state_checking else R.string.action_check_now),
                icon = UpdaterIcon.REFRESH,
                emphasis = ButtonEmphasis.FILLED,
                onClick = model::check,
                enabled = !screen.checking,
                fit = true,
            ),
        ),
    )
}
