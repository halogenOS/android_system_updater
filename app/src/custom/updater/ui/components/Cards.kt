// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

val CardShape = RoundedCornerShape(24.dp)

@Composable
fun PlainCard(
    title: String,
    heading: Boolean = true,
    headerModifier: Modifier = Modifier,
    headerAction: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalUpdaterColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(colors.cardBackground, CardShape)
            .padding(start = 20.dp, end = 20.dp, top = 20.dp, bottom = 22.dp),
    ) {
        Row(
            headerModifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                title,
                style = UpdaterType.cardTitle,
                color = colors.cardText,
                modifier = Modifier.weight(1f).let { if (heading) it.semantics { heading() } else it },
            )
            headerAction?.invoke()
        }
        content()
    }
}

@Composable
fun NotesCard(title: String, notes: String) {
    val blocks = remember(notes) { readReleaseNotes(notes) }
    if (blocks.isEmpty()) return
    PlainCard(title) { NotesBlocks(blocks, gapAboveFirst = true) }
}

private val NotesBlock.gapAbove: Dp
    get() = when (this) {
        is NotesBlock.Heading, NotesBlock.Rule -> 18.dp
        is NotesBlock.Paragraph, is NotesBlock.Bullets, is NotesBlock.Numbered, is NotesBlock.CodeBlock, is NotesBlock.Quote -> 10.dp
    }

@Composable
private fun NotesBlocks(blocks: List<NotesBlock>, gapAboveFirst: Boolean) {
    blocks.forEachIndexed { index, block ->
        val gap = if (index == 0 && !gapAboveFirst) 0.dp else block.gapAbove
        NotesBlockLayout(block, Modifier.padding(top = gap))
    }
}

@Composable
private fun NotesBlockLayout(block: NotesBlock, modifier: Modifier) {
    val colors = LocalUpdaterColors.current
    when (block) {
        is NotesBlock.Heading -> NotesText(
            block.text,
            style = when (block.rank) {
                HeadingRank.TITLE -> UpdaterType.notesTitle
                HeadingRank.SECTION -> UpdaterType.notesSection
            },
            modifier = modifier.semantics { heading() },
        )
        is NotesBlock.Paragraph -> NotesText(block.text, modifier = modifier)
        is NotesBlock.Bullets -> NotesList(block.items, modifier) { NotesBullet() }
        is NotesBlock.Numbered -> NotesList(block.items, modifier) { index ->
            Text(
                stringResource(R.string.notes_number, block.firstNumber + index),
                style = UpdaterType.body,
                color = colors.cardMuted,
                modifier = Modifier.padding(end = 8.dp),
            )
        }
        is NotesBlock.CodeBlock -> Text(
            block.text,
            style = UpdaterType.body.copy(fontFamily = FontFamily.Monospace),
            color = colors.cardText,
            modifier = modifier
                .fillMaxWidth()
                .background(colors.cardPress, RoundedCornerShape(8.dp))
                .padding(horizontal = 10.dp, vertical = 6.dp),
        )
        is NotesBlock.Quote -> Column(
            modifier
                .drawBehind { drawRect(colors.cardPress, size = Size(3.dp.toPx(), size.height)) }
                .padding(start = 14.dp),
        ) {
            NotesBlocks(block.blocks, gapAboveFirst = false)
        }
        NotesBlock.Rule -> HorizontalDivider(modifier, color = colors.cardPress)
    }
}

@Composable
private fun NotesList(items: List<List<NotesBlock>>, modifier: Modifier, marker: @Composable (index: Int) -> Unit) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        items.forEachIndexed { index, item ->
            Row {
                marker(index)
                Column { NotesBlocks(item, gapAboveFirst = false) }
            }
        }
    }
}

@Composable
private fun NotesBullet() {
    Box(
        Modifier
            .padding(start = 4.dp, top = 9.dp, end = 12.dp)
            .size(6.dp)
            .background(LocalUpdaterColors.current.cardIcon, RoundedCornerShape(2.dp)),
    )
}

@Composable
private fun NotesText(parts: List<NotesInline>, modifier: Modifier = Modifier, style: TextStyle = UpdaterType.body) {
    val colors = LocalUpdaterColors.current
    val text = remember(parts, colors.cardPress) {
        buildAnnotatedString { appendNotes(parts, codeStyle = SpanStyle(fontFamily = FontFamily.Monospace, background = colors.cardPress)) }
    }
    Text(text, style = style, color = colors.cardText, modifier = modifier)
}

private fun AnnotatedString.Builder.appendNotes(parts: List<NotesInline>, codeStyle: SpanStyle) {
    parts.forEach { part ->
        when (part) {
            is NotesInline.Plain -> append(part.text)
            is NotesInline.Strong -> withStyle(SpanStyle(fontWeight = UpdaterType.notesStrong)) { appendNotes(part.parts, codeStyle) }
            is NotesInline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { appendNotes(part.parts, codeStyle) }
            is NotesInline.Code -> withStyle(codeStyle) { append(part.text) }
            is NotesInline.Link -> appendNotes(part.label, codeStyle)
            NotesInline.LineBreak -> append('\n')
        }
    }
}

@Composable
fun ProblemCard(title: String, message: String, action: Pair<String, () -> Unit>?) {
    val colors = LocalUpdaterColors.current
    PlainCard(title) {
        Text(message, style = UpdaterType.body, color = colors.cardText, modifier = Modifier.padding(top = 10.dp))
        if (action != null) {
            val (label, onClick) = action
            TextButton(onClick = onClick, modifier = Modifier.padding(top = 6.dp)) {
                Text(label, style = UpdaterType.button, color = colors.cardIcon)
            }
        }
    }
}

@Composable
fun PageLine(icon: UpdaterIcon, text: String) {
    val colors = LocalUpdaterColors.current
    Row(
        Modifier.padding(start = 12.dp, end = 12.dp, top = 2.dp, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(icon.vector, contentDescription = null, tint = colors.pageMuted, modifier = Modifier.size(20.dp))
        Text(text, style = UpdaterType.pageLine, color = colors.pageMuted)
    }
}
