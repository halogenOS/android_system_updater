// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import custom.updater.R
import custom.updater.install.InstallStop
import custom.updater.problem.NextStep
import custom.updater.problem.UpdateProblem
import custom.updater.problem.isTemporary
import custom.updater.problem.localNextStep
import custom.updater.release.InstallTarget
import custom.updater.release.OfferedRelease
import custom.updater.release.StockHost
import custom.updater.text.formatLocalProblem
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
    summary = LocalContext.current.formatSettingsSummary(
        facts.channel,
        facts.automaticUpdatesEnabled,
        facts.checkSchedule,
    ),
    onClick = openSettings,
)

@Composable
private fun localInstallRow(pickLocalZip: () -> Unit) = GroupRow.Link(
    icon = UpdaterIcon.HARD_DRIVE_UPLOAD,
    title = stringResource(R.string.local_install_title),
    summary = stringResource(R.string.local_install_summary),
    onClick = pickLocalZip,
)

@Composable
private fun urlInstallRow(openUrlInstall: () -> Unit) = GroupRow.Link(
    icon = UpdaterIcon.CLOUD_DOWNLOAD,
    title = stringResource(R.string.url_install_title),
    summary = stringResource(R.string.url_install_summary),
    onClick = openUrlInstall,
)

@Composable
private fun StoppedInstallCard(
    stop: InstallStop,
    allowRetry: Boolean,
    onRetryPublished: (OfferedRelease) -> Unit,
    onRetryRemote: (InstallTarget.RemotePackage) -> Unit,
    onApproveFirmwareHost: (OfferedRelease, StockHost) -> Unit,
    pickLocalZip: () -> Unit,
) {
    val context = LocalContext.current
    val (message, action) = when (val target = stop.target) {
        is InstallTarget.Published -> {
            val publishedAction = when (val problem = stop.problem) {
                is UpdateProblem.HostConsentRequired ->
                    (stringResource(R.string.action_approve_firmware_host) to { onApproveFirmwareHost(target.release, problem.host) })
                        .takeIf { allowRetry }
                else ->
                    (stringResource(R.string.action_try_again) to { onRetryPublished(target.release) })
                        .takeIf { allowRetry && problem.isTemporary }
            }
            context.formatProblem(stop.problem) to publishedAction
        }
        is InstallTarget.LocalPackage -> {
            val localAction = when (stop.problem.localNextStep) {
                NextStep.ChooseAnotherFile -> stringResource(R.string.action_choose_another_file) to pickLocalZip
                NextStep.ReselectLocalFile -> stringResource(R.string.action_select_file) to pickLocalZip
                else -> null
            }.takeIf { allowRetry }
            context.formatLocalProblem(stop.problem) to localAction
        }
        is InstallTarget.RemotePackage -> {
            val remoteAction = (stringResource(R.string.action_try_again) to { onRetryRemote(target) })
                .takeIf { allowRetry }
            context.formatProblem(stop.problem) to remoteAction
        }
    }
    ProblemCard(
        title = stringResource(R.string.install_stopped),
        message = message,
        action = action,
    )
}

@Composable
fun AvailableItems(
    screen: MainScreen.Available,
    model: UpdaterViewModel,
    openSettings: () -> Unit,
    pickLocalZip: () -> Unit,
    openUrlInstall: () -> Unit,
) {
    screen.stop?.let {
        StoppedInstallCard(
            stop = it,
            allowRetry = screen.facts.supportsInAppUpdates,
            onRetryPublished = model::install,
            onRetryRemote = model::retryRemoteInstall,
            onApproveFirmwareHost = { release, host -> model.requestStockHostConsent(release, listOf(host)) },
            pickLocalZip = pickLocalZip,
        )
    }
    NotesCard(stringResource(R.string.notes_title), screen.release.notes)
    RowGroup(
        listOfNotNull(
            thisPhoneRow(screen.facts),
            localInstallRow(pickLocalZip).takeIf { screen.facts.supportsInAppUpdates },
            urlInstallRow(openUrlInstall).takeIf { screen.facts.supportsInAppUpdates },
            settingsRow(screen.facts, openSettings),
        ),
    )
}

@Composable
fun InstallingItems(screen: MainScreen.Installing, openSettings: () -> Unit) {
    PageLine(UpdaterIcon.PHONE, stringResource(R.string.use_phone_meanwhile))
    screen.target.notes?.let { NotesCard(stringResource(R.string.notes_title), it) }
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
    screen.attempt.target.notes?.let { NotesCard(stringResource(R.string.notes_title), it) }
    RowGroup(listOf(settingsRow(screen.facts, openSettings)))
}

@Composable
fun RolledBackItems(
    screen: MainScreen.RolledBack,
    openSettings: () -> Unit,
    pickLocalZip: () -> Unit,
    openUrlInstall: () -> Unit,
) {
    screen.attempt.target.notes?.let { NotesCard(stringResource(R.string.notes_title), it) }
    RowGroup(
        listOfNotNull(
            localInstallRow(pickLocalZip).takeIf { screen.facts.supportsInAppUpdates },
            urlInstallRow(openUrlInstall).takeIf { screen.facts.supportsInAppUpdates },
            settingsRow(screen.facts, openSettings),
        ),
    )
}

@Composable
fun UpToDateItems(
    screen: MainScreen.UpToDate,
    model: UpdaterViewModel,
    openSettings: () -> Unit,
    pickLocalZip: () -> Unit,
    openUrlInstall: () -> Unit,
) {
    val context = LocalContext.current
    screen.stop?.let {
        StoppedInstallCard(
            stop = it,
            allowRetry = screen.facts.supportsInAppUpdates,
            onRetryPublished = model::install,
            onRetryRemote = model::retryRemoteInstall,
            onApproveFirmwareHost = { release, host -> model.requestStockHostConsent(release, listOf(host)) },
            pickLocalZip = pickLocalZip,
        )
    }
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
            localInstallRow(pickLocalZip).takeIf { screen.facts.supportsInAppUpdates },
            urlInstallRow(openUrlInstall).takeIf { screen.facts.supportsInAppUpdates },
            settingsRow(screen.facts, openSettings),
        ),
    )
}
