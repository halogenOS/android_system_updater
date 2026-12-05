// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

private val RowRadius = 6.dp
private val GroupRadius = 24.dp

sealed interface GroupRow {
    val icon: UpdaterIcon

    data class Fact(
        override val icon: UpdaterIcon,
        val title: String,
        val buildName: String,
        val chip: String? = null,
    ) : GroupRow

    data class Link(override val icon: UpdaterIcon, val title: String, val summary: String, val onClick: () -> Unit) : GroupRow

    data class Statement(override val icon: UpdaterIcon, val text: AnnotatedString) : GroupRow
}

@Composable
fun RowGroup(rows: List<GroupRow>) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        rows.forEachIndexed { index, row ->
            val shape = RoundedCornerShape(
                topStart = if (index == 0) GroupRadius else RowRadius,
                topEnd = if (index == 0) GroupRadius else RowRadius,
                bottomEnd = if (index == rows.lastIndex) GroupRadius else RowRadius,
                bottomStart = if (index == rows.lastIndex) GroupRadius else RowRadius,
            )
            GroupRowContent(row, shape)
        }
    }
}

@Composable
private fun GroupRowContent(row: GroupRow, shape: RoundedCornerShape) {
    val colors = LocalUpdaterColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val statement = row is GroupRow.Statement
    val clickable = if (row is GroupRow.Link) {
        Modifier.clickable(interactionSource = interaction, indication = null, role = Role.Button, onClick = row.onClick)
    } else {
        Modifier
    }
    Row(
        Modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = if (statement) 0.dp else 72.dp)
            .background(if (pressed) colors.cardPress else colors.cardBackground, shape)
            .then(clickable)
            .padding(start = 20.dp, end = 16.dp, top = if (statement) 16.dp else 12.dp, bottom = if (statement) 16.dp else 12.dp),
        horizontalArrangement = Arrangement.spacedBy(16.dp),
        verticalAlignment = if (statement) Alignment.Top else Alignment.CenterVertically,
    ) {
        Icon(row.icon.vector, contentDescription = null, tint = colors.cardIcon, modifier = Modifier.size(24.dp))
        Column(Modifier.weight(1f)) {
            when (row) {
                is GroupRow.Fact -> {
                    Text(row.title, style = UpdaterType.rowTitle, color = colors.cardText)
                    Text(row.buildName, style = UpdaterType.rowSubTabular, color = colors.cardMuted, maxLines = 1)
                }
                is GroupRow.Link -> {
                    Text(row.title, style = UpdaterType.rowTitle, color = colors.cardText)
                    Text(row.summary, style = UpdaterType.rowSub, color = colors.cardMuted)
                }
                is GroupRow.Statement -> Text(row.text, style = UpdaterType.rowStatement, color = colors.cardText)
            }
        }
        if (row is GroupRow.Fact && row.chip != null) Chip(row.chip)
        if (row is GroupRow.Link) {
            Icon(UpdaterIcon.CHEVRON.vector, contentDescription = null, tint = colors.cardMuted, modifier = Modifier.size(24.dp))
        }
    }
}

@Composable
private fun Chip(text: String) {
    val colors = LocalUpdaterColors.current
    Row(
        Modifier
            .height(28.dp)
            .background(colors.chipBackground, RoundedCornerShape(8.dp))
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, style = UpdaterType.chip, color = colors.chipText, maxLines = 1)
    }
}
