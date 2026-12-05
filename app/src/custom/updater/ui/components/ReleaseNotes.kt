// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import org.commonmark.node.BlockQuote
import org.commonmark.node.BulletList
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.Heading
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Link
import org.commonmark.node.LinkReferenceDefinition
import org.commonmark.node.Node
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text
import org.commonmark.node.ThematicBreak
import org.commonmark.parser.Parser

sealed interface NotesInline {
    data class Plain(val text: String) : NotesInline

    data class Strong(val parts: List<NotesInline>) : NotesInline

    data class Emphasis(val parts: List<NotesInline>) : NotesInline

    data class Code(val text: String) : NotesInline

    data class Link(val label: List<NotesInline>) : NotesInline

    data object LineBreak : NotesInline
}

enum class HeadingRank {
    TITLE,
    SECTION,
}

sealed interface NotesBlock {
    data class Heading(val rank: HeadingRank, val text: List<NotesInline>) : NotesBlock

    data class Paragraph(val text: List<NotesInline>) : NotesBlock

    data class Bullets(val items: List<List<NotesBlock>>) : NotesBlock

    data class Numbered(val firstNumber: Int, val items: List<List<NotesBlock>>) : NotesBlock

    data class CodeBlock(val text: String) : NotesBlock

    data class Quote(val blocks: List<NotesBlock>) : NotesBlock

    data object Rule : NotesBlock
}

private val notesParser: Parser = Parser.builder().build()

fun readReleaseNotes(notes: String): List<NotesBlock> = notesParser.parse(notes).childBlocks()

private val Node.children: Sequence<Node>
    get() = generateSequence(firstChild) { it.next }

private fun Node.childBlocks(): List<NotesBlock> = children.flatMap { it.toNotesBlocks() }.toList()

private fun Node.listItems(): List<List<NotesBlock>> = children.map { it.childBlocks() }.toList()

private fun Node.toNotesBlocks(): List<NotesBlock> = when (this) {
    is Heading -> listOf(NotesBlock.Heading(if (level == 1) HeadingRank.TITLE else HeadingRank.SECTION, childInlines()))
    is Paragraph -> listOf(NotesBlock.Paragraph(childInlines()))
    is BulletList -> listOf(NotesBlock.Bullets(listItems()))
    is OrderedList -> listOf(NotesBlock.Numbered(requireNotNull(markerStartNumber), listItems()))
    is FencedCodeBlock -> listOf(NotesBlock.CodeBlock(literal.removeSuffix("\n")))
    is IndentedCodeBlock -> listOf(NotesBlock.CodeBlock(literal.removeSuffix("\n")))
    is HtmlBlock -> listOf(NotesBlock.Paragraph(listOf(NotesInline.Plain(literal.removeSuffix("\n")))))
    is BlockQuote -> listOf(NotesBlock.Quote(childBlocks()))
    is ThematicBreak -> listOf(NotesBlock.Rule)
    is LinkReferenceDefinition -> emptyList()
    else -> childBlocks()
}

private fun Node.childInlines(): List<NotesInline> = children.flatMap { it.toNotesInlines() }.toList()

private fun Node.toNotesInlines(): List<NotesInline> = when (this) {
    is Text -> listOf(NotesInline.Plain(literal))
    is StrongEmphasis -> listOf(NotesInline.Strong(childInlines()))
    is Emphasis -> listOf(NotesInline.Emphasis(childInlines()))
    is Code -> listOf(NotesInline.Code(literal))
    is Link -> listOf(NotesInline.Link(childInlines()))
    is Image -> childInlines()
    is SoftLineBreak -> listOf(NotesInline.Plain(" "))
    is HardLineBreak -> listOf(NotesInline.LineBreak)
    is HtmlInline -> listOf(NotesInline.Plain(literal))
    else -> childInlines()
}
