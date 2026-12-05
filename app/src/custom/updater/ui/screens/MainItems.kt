// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import custom.updater.R
import custom.updater.problem.isTemporary
import custom.updater.text.formatProblem
import custom.updater.text.formatSettingsSummary
import custom.updater.ui.MainScreen
import custom.updater.ui.PageFacts
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.components.GroupRow
import custom.updater.ui.components.NotesCard
import custom.updater.ui.components.PageLine
import custom.updater.ui.components.ProblemCard
import custom.updater.ui.components.RowGroup
import custom.updater.ui.components.UpdaterIcon
import custom.updater.ui.components.annotateArgument
import custom.updater.ui.components.icon
import custom.updater.ui.theme.UpdaterType

@Composable
private fun thisPhoneRow(facts: PageFacts) = GroupRow.Fact(UpdaterIcon.PHONE, stringResource(R.string.this_phone), facts.running.name)

@Composable
private fun settingsRow(facts: PageFacts, openSettings: () -> Unit) = GroupRow.Link(
    icon = UpdaterIcon.TUNE,
    title = stringResource(R.string.settings),
    summary = LocalContext.current.formatSettingsSummary(facts.channel, facts.checkSchedule),
    onClick = openSettings,
)

@Composable
fun AvailableItems(screen: MainScreen.Available, model: UpdaterViewModel, openSettings: () -> Unit) {
    if (screen.stop != null) {
        ProblemCard(
            title = stringResource(R.string.install_stopped),
            message = LocalContext.current.formatProblem(screen.stop),
            action = (stringResource(R.string.action_try_again) to { model.install(screen.release) })
                .takeIf { screen.stop.isTemporary },
        )
    }
    NotesCard(stringResource(R.string.notes_title), screen.release.notes)
    RowGroup(listOf(thisPhoneRow(screen.facts), settingsRow(screen.facts, openSettings)))
}

@Composable
fun InstallingItems(screen: MainScreen.Installing, openSettings: () -> Unit) {
    PageLine(UpdaterIcon.PHONE, stringResource(R.string.use_phone_meanwhile))
    NotesCard(stringResource(R.string.notes_title), screen.release.notes)
    RowGroup(listOf(thisPhoneRow(screen.facts), settingsRow(screen.facts, openSettings)))
}

@Composable
fun ReadyItems(screen: MainScreen.Ready, openSettings: () -> Unit) {
    val resources = LocalContext.current.resources
    RowGroup(
        listOf(
            GroupRow.Statement(
                UpdaterIcon.SHIELD,
                annotateArgument(resources.getString(R.string.rollback_safety), screen.attempt.from.name, UpdaterType.rowStatementEmphasis),
            ),
            GroupRow.Statement(UpdaterIcon.APPS, AnnotatedString(stringResource(R.string.keep_data))),
        ),
    )
    NotesCard(stringResource(R.string.notes_title), screen.attempt.target.notes)
    RowGroup(listOf(settingsRow(screen.facts, openSettings)))
}

@Composable
fun RolledBackItems(screen: MainScreen.RolledBack, openSettings: () -> Unit) {
    NotesCard(stringResource(R.string.notes_title), screen.attempt.target.notes)
    RowGroup(listOf(settingsRow(screen.facts, openSettings)))
}

@Composable
fun UpToDateItems(screen: MainScreen.UpToDate, model: UpdaterViewModel, openSettings: () -> Unit) {
    val context = LocalContext.current
    if (screen.problem != null) {
        ProblemCard(
            title = stringResource(R.string.check_failed),
            message = context.formatProblem(screen.problem),
            action = (stringResource(R.string.action_try_again) to model::check).takeIf { screen.problem.isTemporary },
        )
    }
    val newest = screen.newestNotOffered
    RowGroup(
        listOfNotNull(
            newest?.let {
                GroupRow.Fact(
                    icon = it.tag.kind.icon,
                    title = context.newestTitle(it.tag.kind),
                    buildName = it.tag.text,
                    chip = context.standingChip(it),
                )
            },
            settingsRow(screen.facts, openSettings),
        ),
    )
}
