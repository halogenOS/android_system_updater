// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.record.CheckSchedule
import custom.updater.record.InstallSchedule
import custom.updater.record.MobileDataPolicy
import custom.updater.record.UpdaterRecord
import custom.updater.release.StockHost
import custom.updater.release.UpdateChannel
import custom.updater.text.formatHostList
import custom.updater.ui.UpdaterViewModel
import custom.updater.ui.components.FillingCard
import custom.updater.ui.components.GroupRow
import custom.updater.ui.components.LocalVesselTone
import custom.updater.ui.components.PlainCard
import custom.updater.ui.components.RowGroup
import custom.updater.ui.components.SegmentedSetting
import custom.updater.ui.components.UpdaterIcon
import custom.updater.ui.components.UpdaterPage
import custom.updater.ui.components.WideLayout
import custom.updater.ui.components.rememberRowsFill
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

private val ChoiceHeight = 80.dp
private val ChoicesBottomPadding = 12.dp

@Composable
fun SettingsPage(
    record: UpdaterRecord,
    supportsInAppUpdates: Boolean,
    model: UpdaterViewModel,
    onOpenPrivacyPolicy: (() -> Unit)?,
    onBack: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    UpdaterPage(
        title = stringResource(R.string.settings),
        backLabel = stringResource(R.string.back),
        onBack = onBack,
        wideLayout = WideLayout.EVEN_COLUMNS,
        card = { ChannelCard(record.channel, model::chooseChannel) },
    ) {
        PlainCard(
            title = stringResource(R.string.automatic_updates),
            heading = false,
            headerModifier = Modifier
                .defaultMinSize(minHeight = 48.dp)
                .clip(RoundedCornerShape(12.dp))
                .toggleable(
                    value = record.automaticUpdatesEnabled,
                    role = Role.Switch,
                    onValueChange = model::setAutomaticUpdatesEnabled,
                ),
            headerAction = {
                Switch(
                    checked = record.automaticUpdatesEnabled,
                    onCheckedChange = null,
                    colors = SwitchDefaults.colors(
                        checkedThumbColor = colors.segmentOnText,
                        checkedTrackColor = colors.segmentOnBackground,
                        uncheckedThumbColor = colors.cardMuted,
                        uncheckedTrackColor = colors.segmentBackground,
                        uncheckedBorderColor = colors.cardMuted,
                    ),
                )
            },
        ) {
            SegmentedSetting(
                name = stringResource(R.string.setting_checks),
                icon = UpdaterIcon.CLOCK,
                options = CheckSchedule.entries.map { it to stringResource(it.labelRes) },
                chosen = record.checkSchedule,
                onChoose = model::chooseCheckSchedule,
                enabled = record.automaticUpdatesEnabled,
            )
            SegmentedSetting(
                name = stringResource(R.string.setting_install_time),
                icon = UpdaterIcon.MOON,
                options = InstallSchedule.entries.map { it to stringResource(it.labelRes) },
                chosen = record.installSchedule,
                onChoose = model::chooseInstallSchedule,
                enabled = record.automaticUpdatesEnabled && supportsInAppUpdates,
                hint = stringResource(
                    if (supportsInAppUpdates) R.string.install_at_night_hint else R.string.in_app_updates_unavailable_settings_hint,
                ),
            )
        }
        PlainCard(stringResource(R.string.downloads_title)) {
            SegmentedSetting(
                name = stringResource(R.string.setting_mobile_data),
                icon = UpdaterIcon.SIGNAL,
                options = MobileDataPolicy.entries.map { it to stringResource(it.labelRes) },
                chosen = record.mobileDataPolicy,
                onChoose = model::chooseMobileDataPolicy,
                enabled = supportsInAppUpdates,
                hint = stringResource(R.string.in_app_updates_unavailable_settings_hint).takeUnless { supportsInAppUpdates },
            )
            if (record.consentedStockHosts.isNotEmpty()) {
                ApprovedFirmwareHostsRow(
                    hosts = record.consentedStockHosts.sorted(),
                    onClear = model::requestClearStockHostConsent,
                )
            }
        }
        if (onOpenPrivacyPolicy != null) {
            RowGroup(
                listOf(
                    GroupRow.Link(
                        icon = UpdaterIcon.SHIELD,
                        title = stringResource(R.string.privacy_policy_title),
                        summary = stringResource(R.string.privacy_policy_summary),
                        onClick = onOpenPrivacyPolicy,
                    ),
                ),
            )
        }
    }
}

@Composable
private fun ApprovedFirmwareHostsRow(hosts: List<StockHost>, onClear: () -> Unit) {
    val colors = LocalUpdaterColors.current
    val clearDescription = stringResource(R.string.action_clear_approved_firmware_hosts)
    Row(
        Modifier.fillMaxWidth().padding(top = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            UpdaterIcon.SHIELD.vector,
            contentDescription = null,
            tint = colors.cardIcon,
            modifier = Modifier.size(20.dp),
        )
        Column(Modifier.weight(1f)) {
            Text(
                stringResource(R.string.approved_firmware_hosts_title),
                style = UpdaterType.settingName,
                color = colors.cardText,
            )
            Text(
                formatHostList(hosts),
                style = UpdaterType.hint,
                color = colors.cardMuted,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        TextButton(
            onClick = onClear,
            modifier = Modifier.semantics { contentDescription = clearDescription },
        ) {
            Text(
                stringResource(R.string.action_clear),
                style = UpdaterType.button,
                color = colors.cardIcon,
            )
        }
    }
}

@Composable
private fun ChannelCard(chosen: UpdateChannel, onChoose: (UpdateChannel) -> Unit) {
    val fill = rememberRowsFill(chosen.offeredKinds.size, ChoiceHeight, ChoicesBottomPadding)
    FillingCard(LocalUpdaterColors.current.blue, fill) {
        val tone = LocalVesselTone.current
        Column(Modifier.padding(start = 24.dp, end = 24.dp, top = 20.dp, bottom = 22.dp)) {
            Text(
                stringResource(R.string.channel_title),
                style = UpdaterType.channelState,
                color = tone.text,
                modifier = Modifier.semantics { heading() },
            )
            Text(
                stringResource(R.string.channel_hint),
                style = UpdaterType.hint,
                color = tone.muted,
                modifier = Modifier.padding(top = 10.dp),
            )
        }
        Column(Modifier.padding(bottom = ChoicesBottomPadding).selectableGroup()) {
            UpdateChannel.entries.sortedByDescending { it.offeredKinds.size }.forEach { channel ->
                ChannelChoice(channel, channel == chosen) { onChoose(channel) }
            }
        }
    }
}

@Composable
private fun ChannelChoice(channel: UpdateChannel, chosen: Boolean, onClick: () -> Unit) {
    val tone = LocalVesselTone.current
    Row(
        Modifier
            .fillMaxWidth()
            .height(ChoiceHeight)
            .selectable(selected = chosen, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 24.dp),
        horizontalArrangement = Arrangement.spacedBy(16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(20.dp).border(2.dp, if (chosen) tone.actionBackground else tone.muted, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            if (chosen) Box(Modifier.size(10.dp).background(tone.actionBackground, CircleShape))
        }
        Column {
            Text(
                stringResource(channel.nameRes),
                style = if (chosen) UpdaterType.choiceNameChosen else UpdaterType.choiceName,
                color = tone.text,
            )
            Text(stringResource(channel.descriptionRes), style = UpdaterType.choiceSub, color = tone.muted)
        }
    }
}

private val UpdateChannel.nameRes: Int
    get() = when (this) {
        UpdateChannel.TEST -> R.string.channel_test
        UpdateChannel.RELEASE_CANDIDATE -> R.string.channel_release_candidate
        UpdateChannel.RELEASE -> R.string.channel_release
    }

private val UpdateChannel.descriptionRes: Int
    get() = when (this) {
        UpdateChannel.TEST -> R.string.channel_test_sub
        UpdateChannel.RELEASE_CANDIDATE -> R.string.channel_release_candidate_sub
        UpdateChannel.RELEASE -> R.string.channel_release_sub
    }

private val CheckSchedule.labelRes: Int
    get() = when (this) {
        CheckSchedule.DAILY -> R.string.checks_daily
        CheckSchedule.WEEKLY -> R.string.checks_weekly
    }

private val MobileDataPolicy.labelRes: Int
    get() = when (this) {
        MobileDataPolicy.ASK -> R.string.mobile_data_ask
        MobileDataPolicy.ALWAYS -> R.string.mobile_data_always
        MobileDataPolicy.NEVER -> R.string.mobile_data_never
    }

private val InstallSchedule.labelRes: Int
    get() = when (this) {
        InstallSchedule.NOTIFY_ONLY -> R.string.install_notify_only
        InstallSchedule.AT_NIGHT -> R.string.install_at_night
        InstallSchedule.RIGHT_AWAY -> R.string.install_right_away
    }
