// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LocalPowerSource
import custom.updater.ui.theme.LocalReducedMotion
import custom.updater.ui.theme.PowerSource
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.VesselTone
import custom.updater.ui.theme.motionSpec
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

val LocalVesselTone = staticCompositionLocalOf<VesselTone> { error("a filling card provides its tone") }

private val VesselShape = RoundedCornerShape(32.dp)
internal val EdgeHeight = 2.dp
private val GlowHeight = 36.dp
private const val GLOW_ALPHA = 0.16f
private const val DEEP_STOP = 0.75f

enum class FillSurface {
    STRAIGHT,
    WAVE,
    STILL_WAVE,
}

@Stable
class VesselFill internal constructor(
    val surface: FillSurface,
    internal val topIn: Density.(cardHeight: Float) -> Float,
    internal val edgeAlpha: () -> Float,
)

data class FillEntry(
    val fromLevel: Float,
    val durationMillis: Int,
    val easing: Easing = UpdaterMotion.settle,
    val fromBelowFloor: Boolean = false,
) {
    companion object {
        val Resting = FillEntry(fromLevel = 0f, durationMillis = 0)
    }
}

@Composable
fun rememberLevelFill(level: Float, entry: FillEntry, floor: Dp, surface: FillSurface = FillSurface.STRAIGHT): VesselFill {
    val reduced = LocalReducedMotion.current
    val shownLevel = remember { Animatable(if (reduced) level else entry.fromLevel) }
    val belowFloor = remember { Animatable(if (!reduced && entry.fromBelowFloor) 1f else 0f) }
    val edge = remember { Animatable(if (shownLevel.value >= 1f) 0f else 1f) }
    val lastEntry = remember { mutableStateOf<FillEntry?>(null) }
    LaunchedEffect(level, entry, reduced) {
        val previous = lastEntry.value
        val entering = previous != entry
        lastEntry.value = entry
        if (entering && previous == FillEntry.Resting && !reduced) {
            shownLevel.snapTo(entry.fromLevel)
            belowFloor.snapTo(if (entry.fromBelowFloor) 1f else 0f)
            edge.snapTo(if (entry.fromLevel >= 1f) 0f else 1f)
        }
        val duration = if (entering) entry.durationMillis else UpdaterMotion.LEVEL_FOLLOW_MILLIS
        val delay = if (entering) UpdaterMotion.ENTRY_DELAY_MILLIS else 0
        val easing = if (entering) entry.easing else UpdaterMotion.settle
        val full = level >= 1f
        coroutineScope {
            launch { shownLevel.animateTo(level, motionSpec(reduced, duration, easing, delay)) }
            launch { belowFloor.animateTo(0f, motionSpec(reduced, duration, easing, delay)) }
            launch {
                val edgeDelay = if (full) delay + duration * EDGE_OUT_START / 100 else delay
                val edgeDuration = duration * (if (full) 100 - EDGE_OUT_START else EDGE_IN_SHARE) / 100
                edge.animateTo(
                    if (full) 0f else 1f,
                    motionSpec(reduced, edgeDuration, LinearEasing, edgeDelay),
                )
            }
        }
    }
    return remember(floor, surface) {
        VesselFill(
            surface = surface,
            topIn = { height ->
                val floorPx = floor.toPx()
                (1 - shownLevel.value) * (height - floorPx) + belowFloor.value * floorPx
            },
            edgeAlpha = { edge.value },
        )
    }
}

@Composable
fun rememberRowsFill(rows: Int, rowHeight: Dp, bottomPadding: Dp): VesselFill {
    val reduced = LocalReducedMotion.current
    val shownRows = remember { Animatable(rows.toFloat()) }
    LaunchedEffect(rows, reduced) {
        shownRows.animateTo(rows.toFloat(), motionSpec(reduced, UpdaterMotion.CHANNEL_LEVEL_MILLIS))
    }
    return remember(rowHeight, bottomPadding) {
        VesselFill(
            surface = FillSurface.STRAIGHT,
            topIn = { height -> height - shownRows.value * rowHeight.toPx() - bottomPadding.toPx() },
            edgeAlpha = { 1f },
        )
    }
}

@Composable
fun FillingCard(
    tone: VesselTone,
    fill: VesselFill,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shownTone = animateTone(tone)
    val reduced = LocalReducedMotion.current
    val powerSource = LocalPowerSource.current
    val chargingWave = fill.surface == FillSurface.WAVE && powerSource == PowerSource.CHARGER
    val chargingMix = animateFloatAsState(
        targetValue = if (chargingWave) 1f else 0f,
        animationSpec = motionSpec(reduced, UpdaterMotion.LEVEL_FOLLOW_MILLIS),
        label = "charging mix",
    )
    val density = LocalDensity.current
    val liquidState = remember { LiquidState() }
    val isWave = fill.surface == FillSurface.WAVE || fill.surface == FillSurface.STILL_WAVE
    val moving = fill.surface == FillSurface.WAVE && !reduced
    val hasLiquid = tone.liquid != null

    val latestFill by rememberUpdatedState(fill)
    val latestDensity by rememberUpdatedState(density)
    val latestMoving by rememberUpdatedState(moving)
    val latestHasLiquid by rememberUpdatedState(hasLiquid)

    LaunchedEffect(reduced, isWave, hasLiquid) {
        if (reduced || !isWave || !hasLiquid) liquidState.clearBubbles()
    }

    val runLoop = !reduced && isWave && (moving || liquidState.hasBubbles)
    LaunchedEffect(runLoop) {
        if (!runLoop) return@LaunchedEffect
        var lastNanos = 0L
        while (true) {
            withFrameNanos { frameNanos ->
                val dtMs = if (lastNanos == 0L) {
                    0f
                } else {
                    ((frameNanos - lastNanos) / NANOS_PER_MILLI).coerceIn(0f, MAX_FRAME_DT_MS)
                }
                lastNanos = frameNanos
                liquidState.advance(
                    dtMs = dtMs,
                    mix = if (latestHasLiquid) chargingMix.value else 0f,
                    moving = latestMoving,
                    enableBubbles = latestHasLiquid,
                    density = latestDensity,
                    fill = latestFill,
                )
            }
        }
    }

    CompositionLocalProvider(LocalVesselTone provides shownTone) {
        Column(
            modifier = modifier
                .clip(VesselShape)
                .background(shownTone.empty)
                .onSizeChanged { size ->
                    liquidState.cardWidthPx = size.width.toFloat()
                    liquidState.cardHeightPx = size.height.toFloat()
                }
                .drawBehind {
                    drawFill(
                        tone = shownTone,
                        fill = fill,
                        state = liquidState,
                        chargingMix = chargingMix.value,
                        reduced = reduced,
                    )
                },
            content = content,
        )
    }
}

@Composable
private fun animateTone(tone: VesselTone): VesselTone {
    val reduced = LocalReducedMotion.current
    @Composable
    fun animate(target: Color): Color =
        animateColorAsState(target, motionSpec(reduced, UpdaterMotion.LEVEL_FOLLOW_MILLIS), label = "tone").value
    val liquid = tone.liquid?.let { target ->
        target.copy(
            edgeCharging = animate(target.edgeCharging),
            crestSheen = animate(target.crestSheen),
            bubble = animate(target.bubble),
            bubbleRim = animate(target.bubbleRim),
        )
    }
    return VesselTone(
        empty = animate(tone.empty),
        fillTop = animate(tone.fillTop),
        fillDeep = animate(tone.fillDeep),
        edge = animate(tone.edge),
        text = animate(tone.text),
        muted = animate(tone.muted),
        actionBackground = animate(tone.actionBackground),
        actionText = animate(tone.actionText),
        alternateBackground = animate(tone.alternateBackground),
        alternateText = animate(tone.alternateText),
        liquid = liquid,
    )
}

private fun DrawScope.drawFill(
    tone: VesselTone,
    fill: VesselFill,
    state: LiquidState,
    chargingMix: Float,
    reduced: Boolean,
) {
    if (size.width <= 0f || size.height <= 0f) return
    val top = fill.topIn(this, size.height)
    when (fill.surface) {
        FillSurface.STRAIGHT -> drawStraight(tone, top, fill.edgeAlpha())
        FillSurface.WAVE, FillSurface.STILL_WAVE -> drawWave(tone, top, state, chargingMix, reduced)
    }
}

internal fun DrawScope.fillGradient(top: Float, tone: VesselTone): Brush = Brush.verticalGradient(
    0f to tone.fillTop,
    1f to tone.fillDeep,
    startY = top,
    endY = top + size.height * DEEP_STOP,
)

private fun DrawScope.drawStraight(tone: VesselTone, top: Float, alpha: Float) {
    if (top < size.height) {
        drawRect(
            brush = fillGradient(top, tone),
            topLeft = Offset(0f, top),
            size = Size(size.width, size.height - top),
        )
    }
    if (alpha <= 0f) return
    val edgeHeight = EdgeHeight.toPx()
    drawRect(tone.edge.copy(alpha = alpha), topLeft = Offset(0f, top), size = Size(size.width, edgeHeight))
    val glowTop = top + edgeHeight
    val glowHeight = GlowHeight.toPx()
    drawRect(
        brush = Brush.verticalGradient(
            listOf(tone.edge.copy(alpha = GLOW_ALPHA * alpha), tone.edge.copy(alpha = 0f)),
            startY = glowTop,
            endY = glowTop + glowHeight,
        ),
        topLeft = Offset(0f, glowTop),
        size = Size(size.width, glowHeight),
    )
}

private val NANOS_PER_MILLI = TimeUnit.MILLISECONDS.toNanos(1).toFloat()
private const val MAX_FRAME_DT_MS = 50f
private const val EDGE_OUT_START = 82
private const val EDGE_IN_SHARE = 10
