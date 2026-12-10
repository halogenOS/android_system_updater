// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LocalReducedMotion
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.UpdaterType
import custom.updater.ui.theme.motionSpec

private val OuterRadius = 16.dp
private val InnerRadius = 6.dp
private val SegmentGap = 3.dp
private const val DISABLED_ALPHA = 0.38f

@Composable
fun <T> SegmentedSetting(
    name: String,
    icon: UpdaterIcon,
    options: List<Pair<T, String>>,
    chosen: T,
    onChoose: (T) -> Unit,
    enabled: Boolean = true,
    hint: String? = null,
) {
    val colors = LocalUpdaterColors.current
    val reduced = LocalReducedMotion.current
    val contentAlpha by animateFloatAsState(
        targetValue = if (enabled) 1f else DISABLED_ALPHA,
        animationSpec = motionSpec(reduced, UpdaterMotion.PRESS_MILLIS, easing = LinearEasing),
        label = "segmented setting alpha",
    )
    Column(Modifier.padding(top = 20.dp).alpha(contentAlpha)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon.vector, contentDescription = null, tint = colors.cardIcon, modifier = Modifier.size(20.dp))
            Text(name, style = UpdaterType.settingName, color = colors.cardText)
        }
        SegmentRow(Modifier.fillMaxWidth().padding(top = 10.dp).selectableGroup()) {
            options.forEachIndexed { index, (value, label) ->
                Segment(
                    label = label,
                    chosen = value == chosen,
                    enabled = enabled,
                    startRadius = if (index == 0) OuterRadius else InnerRadius,
                    endRadius = if (index == options.lastIndex) OuterRadius else InnerRadius,
                    onClick = { onChoose(value) },
                )
            }
        }
        if (hint != null) {
            Text(
                hint,
                style = UpdaterType.hint,
                color = colors.cardMuted,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

/**
 * The columns of the draft, `grid-auto-columns: minmax(max-content, 1fr)`: segments share the width equally, a
 * segment whose label needs more keeps the width of its label and the others share the rest. When the labels need
 * more than the whole width, each segment gets a share in proportion to its label and its label wraps.
 */
@Composable
private fun SegmentRow(modifier: Modifier, content: @Composable () -> Unit) {
    Layout(content, modifier) { segments, constraints ->
        val gap = SegmentGap.roundToPx()
        val available = (constraints.maxWidth - gap * (segments.size - 1)).coerceAtLeast(0)
        val widths = shareWidth(available, segments.map { it.maxIntrinsicWidth(constraints.maxHeight) })
        val height = segments.zip(widths) { segment, width -> segment.minIntrinsicHeight(width) }.maxOrNull() ?: 0
        val placeables = segments.zip(widths) { segment, width -> segment.measure(Constraints.fixed(width, height)) }
        layout(constraints.maxWidth, height) {
            var x = 0
            placeables.forEach {
                it.placeRelative(x, 0)
                x += it.width + gap
            }
        }
    }
}

private fun shareWidth(available: Int, needed: List<Int>): List<Int> {
    val total = needed.sum()
    if (total > available) return needed.map { (it.toLong() * available / total.coerceAtLeast(1)).toInt() }
    val keeping = mutableSetOf<Int>()
    while (true) {
        val flexible = needed.indices - keeping
        val share = (available - keeping.sumOf { needed[it] }) / flexible.size.coerceAtLeast(1)
        val wider = flexible.filter { needed[it] > share }
        if (wider.isEmpty()) return needed.indices.map { if (it in keeping) needed[it] else share }
        keeping += wider
    }
}

@Composable
private fun Segment(
    label: String,
    chosen: Boolean,
    enabled: Boolean,
    startRadius: Dp,
    endRadius: Dp,
    onClick: () -> Unit,
) {
    val colors = LocalUpdaterColors.current
    val reduced = LocalReducedMotion.current
    val dpSpec = motionSpec<Dp>(reduced, UpdaterMotion.PRESS_MILLIS)
    val colorSpec = motionSpec<Color>(reduced, UpdaterMotion.PRESS_MILLIS, easing = LinearEasing)
    val start by animateDpAsState(if (chosen) OuterRadius else startRadius, dpSpec, label = "segment start")
    val end by animateDpAsState(if (chosen) OuterRadius else endRadius, dpSpec, label = "segment end")
    val background by animateColorAsState(
        if (chosen) colors.segmentOnBackground else colors.segmentBackground,
        colorSpec,
        label = "segment background",
    )
    Box(
        Modifier
            .defaultMinSize(minHeight = 48.dp)
            .background(background, RoundedCornerShape(topStart = start, topEnd = end, bottomEnd = end, bottomStart = start))
            .selectable(selected = chosen, enabled = enabled, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            style = UpdaterType.segment,
            color = if (chosen) colors.segmentOnText else colors.segmentText,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
