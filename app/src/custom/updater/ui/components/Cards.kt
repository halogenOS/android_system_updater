// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType
import java.util.Locale

private const val TAG = "Cards"

val CardShape = RoundedCornerShape(24.dp)

@Composable
private fun CardSurface(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .background(LocalUpdaterColors.current.cardBackground, CardShape)
            .padding(start = 20.dp, end = 20.dp, top = 20.dp, bottom = 22.dp),
        content = content,
    )
}

@Composable
fun PlainCard(
    title: String,
    heading: Boolean = true,
    headerModifier: Modifier = Modifier,
    headerAction: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalUpdaterColors.current
    CardSurface {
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
    val blocks = remember(notes) { parseMarkdown(notes) }
    if (blocks.isEmpty()) return
    PlainCard(title) { MarkdownBlocks(blocks, gapAboveFirst = true, clickableLinks = false) }
}

@Composable
fun MarkdownCard(blocks: List<MarkdownBlock>) {
    if (blocks.isEmpty()) return
    CardSurface {
        MarkdownBlocks(blocks, gapAboveFirst = false, clickableLinks = true)
    }
}

private val MarkdownBlock.gapAbove: Dp
    get() = when (this) {
        is MarkdownBlock.Heading -> when (rank) {
            HeadingRank.TITLE, HeadingRank.SECTION -> 18.dp
            HeadingRank.SUBSECTION -> 14.dp
        }
        MarkdownBlock.Rule -> 18.dp
        is MarkdownBlock.Paragraph,
        is MarkdownBlock.Bullets,
        is MarkdownBlock.Numbered,
        is MarkdownBlock.CodeBlock,
        is MarkdownBlock.Quote,
        -> 10.dp
    }

@Composable
private fun MarkdownBlocks(
    blocks: List<MarkdownBlock>,
    gapAboveFirst: Boolean,
    clickableLinks: Boolean = false,
) {
    blocks.forEachIndexed { index, block ->
        val gap = if (index == 0 && !gapAboveFirst) 0.dp else block.gapAbove
        MarkdownBlockLayout(block, Modifier.padding(top = gap), clickableLinks)
    }
}

@Composable
private fun MarkdownBlockLayout(
    block: MarkdownBlock,
    modifier: Modifier,
    clickableLinks: Boolean = false,
) {
    val colors = LocalUpdaterColors.current
    when (block) {
        is MarkdownBlock.Heading -> MarkdownText(
            block.text,
            style = when (block.rank) {
                HeadingRank.TITLE -> UpdaterType.cardTitle
                HeadingRank.SECTION -> UpdaterType.notesTitle
                HeadingRank.SUBSECTION -> UpdaterType.notesSection
            },
            modifier = modifier.semantics { heading() },
            clickableLinks = clickableLinks,
        )
        is MarkdownBlock.Paragraph -> MarkdownText(
            block.text,
            modifier = modifier,
            clickableLinks = clickableLinks,
        )
        is MarkdownBlock.Bullets -> MarkdownList(block.items, modifier, clickableLinks) { MarkdownBullet() }
        is MarkdownBlock.Numbered -> MarkdownList(block.items, modifier, clickableLinks) { index ->
            Text(
                stringResource(R.string.notes_number, block.firstNumber + index),
                style = UpdaterType.body,
                color = colors.cardMuted,
                modifier = Modifier.padding(end = 8.dp),
            )
        }
        is MarkdownBlock.CodeBlock -> Text(
            block.text,
            style = UpdaterType.body.copy(fontFamily = FontFamily.Monospace),
            color = colors.cardText,
            modifier = modifier
                .fillMaxWidth()
                .background(colors.cardPress, RoundedCornerShape(8.dp))
                .padding(horizontal = 10.dp, vertical = 6.dp),
        )
        is MarkdownBlock.Quote -> Column(
            modifier
                .drawBehind { drawRect(colors.cardPress, size = Size(3.dp.toPx(), size.height)) }
                .padding(start = 14.dp),
        ) {
            MarkdownBlocks(block.blocks, gapAboveFirst = false, clickableLinks = clickableLinks)
        }
        MarkdownBlock.Rule -> HorizontalDivider(modifier, color = colors.cardPress)
    }
}

@Composable
private fun MarkdownList(
    items: List<List<MarkdownBlock>>,
    modifier: Modifier,
    clickableLinks: Boolean = false,
    marker: @Composable (index: Int) -> Unit,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        items.forEachIndexed { index, item ->
            Row {
                marker(index)
                Column { MarkdownBlocks(item, gapAboveFirst = false, clickableLinks = clickableLinks) }
            }
        }
    }
}

@Composable
private fun MarkdownBullet() {
    Box(
        Modifier
            .padding(start = 4.dp, top = 9.dp, end = 12.dp)
            .size(6.dp)
            .background(LocalUpdaterColors.current.cardIcon, RoundedCornerShape(2.dp)),
    )
}

@Composable
private fun MarkdownText(
    parts: List<MarkdownInline>,
    modifier: Modifier = Modifier,
    style: TextStyle = UpdaterType.body,
    clickableLinks: Boolean = false,
) {
    val colors = LocalUpdaterColors.current
    val context = LocalContext.current
    val text = remember(parts, colors.cardPress, colors.cardIcon, context, clickableLinks) {
        buildAnnotatedString {
            appendMarkdown(
                parts = parts,
                codeStyle = SpanStyle(fontFamily = FontFamily.Monospace, background = colors.cardPress),
                linkColor = colors.cardIcon,
                clickableLinks = clickableLinks,
                onOpenLink = { openExternalLink(context, it) },
            )
        }
    }
    Text(text, style = style, color = colors.cardText, modifier = modifier)
}

private fun AnnotatedString.Builder.appendMarkdown(
    parts: List<MarkdownInline>,
    codeStyle: SpanStyle,
    linkColor: Color,
    clickableLinks: Boolean = false,
    onOpenLink: (String) -> Unit,
) {
    parts.forEach { part ->
        when (part) {
            is MarkdownInline.Plain -> append(part.text)
            is MarkdownInline.Strong -> withStyle(SpanStyle(fontWeight = UpdaterType.notesStrong)) {
                appendMarkdown(part.parts, codeStyle, linkColor, clickableLinks, onOpenLink)
            }
            is MarkdownInline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) {
                appendMarkdown(part.parts, codeStyle, linkColor, clickableLinks, onOpenLink)
            }
            is MarkdownInline.Code -> withStyle(codeStyle) { append(part.text) }
            is MarkdownInline.Link -> {
                val safeUrl = if (clickableLinks) safeLinkDestination(part.destination) else null
                if (safeUrl != null) {
                    val link = LinkAnnotation.Url(
                        url = safeUrl,
                        styles = TextLinkStyles(
                            style = SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline),
                        ),
                        linkInteractionListener = { onOpenLink(safeUrl) },
                    )
                    withLink(link) { appendMarkdown(part.label, codeStyle, linkColor, clickableLinks, onOpenLink) }
                } else {
                    appendMarkdown(part.label, codeStyle, linkColor, clickableLinks, onOpenLink)
                }
            }
            MarkdownInline.LineBreak -> append('\n')
        }
    }
}

private fun safeLinkDestination(destination: String): String? {
    val trimmed = destination.trim()
    if (trimmed.isEmpty()) return null
    val uri = Uri.parse(trimmed)
    return when (uri.scheme?.lowercase(Locale.ROOT)) {
        "https" -> trimmed.takeUnless { uri.host.isNullOrBlank() }
        "mailto" -> trimmed.takeUnless { uri.schemeSpecificPart.isNullOrBlank() }
        else -> null
    }
}

private fun openExternalLink(context: Context, url: String) {
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
        if (context !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    try {
        context.startActivity(intent)
    } catch (missing: ActivityNotFoundException) {
        Log.w(TAG, "No activity available to open link", missing)
    } catch (refused: SecurityException) {
        Log.w(TAG, "Permission refused opening link", refused)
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
