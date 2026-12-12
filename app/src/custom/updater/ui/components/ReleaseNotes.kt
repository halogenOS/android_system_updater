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

sealed interface MarkdownInline {
    data class Plain(val text: String) : MarkdownInline

    data class Strong(val parts: List<MarkdownInline>) : MarkdownInline

    data class Emphasis(val parts: List<MarkdownInline>) : MarkdownInline

    data class Code(val text: String) : MarkdownInline

    data class Link(val label: List<MarkdownInline>, val destination: String) : MarkdownInline

    data object LineBreak : MarkdownInline
}

enum class HeadingRank {
    TITLE,
    SECTION,
    SUBSECTION,
}

sealed interface MarkdownBlock {
    data class Heading(val rank: HeadingRank, val text: List<MarkdownInline>) : MarkdownBlock

    data class Paragraph(val text: List<MarkdownInline>) : MarkdownBlock

    data class Bullets(val items: List<List<MarkdownBlock>>) : MarkdownBlock

    data class Numbered(val firstNumber: Int, val items: List<List<MarkdownBlock>>) : MarkdownBlock

    data class CodeBlock(val text: String) : MarkdownBlock

    data class Quote(val blocks: List<MarkdownBlock>) : MarkdownBlock

    data object Rule : MarkdownBlock
}

private val markdownParser: Parser = Parser.builder().build()

fun parseMarkdown(markdown: String): List<MarkdownBlock> = markdownParser.parse(markdown).childBlocks()

private val Node.children: Sequence<Node>
    get() = generateSequence(firstChild) { it.next }

private fun Node.childBlocks(): List<MarkdownBlock> = children.flatMap { it.toMarkdownBlocks() }.toList()

private fun Node.listItems(): List<List<MarkdownBlock>> = children.map { it.childBlocks() }.toList()

private fun String.isHtmlComment(): Boolean {
    val trimmed = trim()
    return trimmed.length >= 7 && trimmed.startsWith("<!--") && trimmed.endsWith("-->")
}

private fun headingRank(level: Int): HeadingRank = when {
    level <= 1 -> HeadingRank.TITLE
    level == 2 -> HeadingRank.SECTION
    else -> HeadingRank.SUBSECTION
}

private fun Node.toMarkdownBlocks(): List<MarkdownBlock> = when (this) {
    is Heading -> listOf(MarkdownBlock.Heading(headingRank(level), childInlines()))
    is Paragraph -> listOf(MarkdownBlock.Paragraph(childInlines()))
    is BulletList -> listOf(MarkdownBlock.Bullets(listItems()))
    is OrderedList -> listOf(MarkdownBlock.Numbered(requireNotNull(markerStartNumber), listItems()))
    is FencedCodeBlock -> listOf(MarkdownBlock.CodeBlock(literal.removeSuffix("\n")))
    is IndentedCodeBlock -> listOf(MarkdownBlock.CodeBlock(literal.removeSuffix("\n")))
    is HtmlBlock -> if (literal.isHtmlComment()) {
        emptyList()
    } else {
        listOf(MarkdownBlock.Paragraph(listOf(MarkdownInline.Plain(literal.removeSuffix("\n")))))
    }
    is BlockQuote -> listOf(MarkdownBlock.Quote(childBlocks()))
    is ThematicBreak -> listOf(MarkdownBlock.Rule)
    is LinkReferenceDefinition -> emptyList()
    else -> childBlocks()
}

private fun Node.childInlines(): List<MarkdownInline> = children.flatMap { it.toMarkdownInlines() }.toList()

private fun Node.toMarkdownInlines(): List<MarkdownInline> = when (this) {
    is Text -> listOf(MarkdownInline.Plain(literal))
    is StrongEmphasis -> listOf(MarkdownInline.Strong(childInlines()))
    is Emphasis -> listOf(MarkdownInline.Emphasis(childInlines()))
    is Code -> listOf(MarkdownInline.Code(literal))
    is Link -> listOf(MarkdownInline.Link(childInlines(), destination.orEmpty()))
    is Image -> childInlines()
    is SoftLineBreak -> listOf(MarkdownInline.Plain(" "))
    is HardLineBreak -> listOf(MarkdownInline.LineBreak)
    is HtmlInline -> if (literal.isHtmlComment()) emptyList() else listOf(MarkdownInline.Plain(literal))
    else -> childInlines()
}
