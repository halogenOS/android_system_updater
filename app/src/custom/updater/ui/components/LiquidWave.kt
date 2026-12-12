// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.lerp as lerpColor
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LiquidTone
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.VesselTone
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.random.Random

internal class Bubble(
    val x0Dp: Float,
    var yDp: Float,
    val radiusDp: Float,
    val spawnYDp: Float,
    val speedShare: Float,
    val swayAmpShare: Float,
    val swayHzShare: Float,
    var swayPhase: Float,
    var rise: Float,
    var fade: Float = 1f,
    var leaving: Boolean = false,
)

internal data class WaveGeometry(
    val topDp: Float,
    val mix: Float,
    val widthDp: Float,
    val heightDp: Float,
    val midDp: Float,
    val controlDp: Float,
    val rippleDp: Float,
    val rippleOffsetDp: Float,
    val startXDp: Float,
)

internal class LiquidState {
    var phase: Float = 0f
    var ripplePhase: Float = 0f
    var sheenPhase: Float = 0f
    val bubbles = ArrayList<Bubble>()
    var spawnClockMs: Float = 0f
    var seeded: Boolean = false
    var cardWidthPx: Float = 0f
    var cardHeightPx: Float = 0f
    val surfacePath = Path()
    val liquidPath = Path()
    private var frameTick by mutableLongStateOf(0L)
    var hasBubbles by mutableStateOf(false)
        private set

    fun observeFrame() {
        frameTick
    }

    fun waveGeometry(topDp: Float, widthDp: Float, heightDp: Float, mix: Float): WaveGeometry = WaveGeometry(
        topDp = topDp,
        mix = mix,
        widthDp = widthDp,
        heightDp = heightDp,
        midDp = topDp - WAVE_RAISE_DP + WAVE_MIDDLE_DP,
        controlDp = lerp(BATTERY_CONTROL_DP, CHARGING_CONTROL_DP, mix),
        rippleDp = lerp(BATTERY_RIPPLE_DP, CHARGING_RIPPLE_DP, mix),
        rippleOffsetDp = ripplePhase * WAVE_REPEAT_DP,
        startXDp = (phase * WAVE_REPEAT_DP).mod(WAVE_REPEAT_DP) - WAVE_REPEAT_DP,
    )

    fun clearBubbles() {
        if (bubbles.isEmpty() && !seeded && !hasBubbles) return
        bubbles.clear()
        seeded = false
        spawnClockMs = 0f
        hasBubbles = false
        frameTick += 1L
    }

    fun advance(
        dtMs: Float,
        mix: Float,
        moving: Boolean,
        enableBubbles: Boolean,
        density: Density,
        fill: VesselFill,
    ) {
        if (moving && dtMs > 0f) {
            val driftMs = lerp(
                UpdaterMotion.SURFACE_DRIFT_MILLIS.toFloat(),
                UpdaterMotion.SURFACE_DRIFT_CHARGING_MILLIS.toFloat(),
                mix,
            )
            phase = (phase + dtMs / driftMs) % 1f
            ripplePhase = (ripplePhase + dtMs / UpdaterMotion.RIPPLE_DRIFT_MILLIS) % 1f
            sheenPhase = (sheenPhase + dtMs / UpdaterMotion.SHEEN_PASS_MILLIS) % 1f
        }
        if (enableBubbles && cardWidthPx > 0f && cardHeightPx > 0f && density.density > 0f) {
            val unit = density.density
            val geometry = waveGeometry(
                topDp = fill.topIn(density, cardHeightPx) / unit,
                widthDp = cardWidthPx / unit,
                heightDp = cardHeightPx / unit,
                mix = mix,
            )
            updateBubbles(geometry, dtMs, mix, moving)
        }
        frameTick += 1L
    }

    private fun updateBubbles(geometry: WaveGeometry, dtMs: Float, mix: Float, moving: Boolean) {
        val liquidHeightDp = max(0f, geometry.heightDp - geometry.midDp)
        val density = lerp(1f / BATTERY_DP2_PER_BUBBLE, 1f / CHARGING_DP2_PER_BUBBLE, mix)
        val target = if (moving) (density * geometry.widthDp * liquidHeightDp).roundToInt() else 0
        if (moving && !seeded) {
            repeat(target) { bubbles.add(newBubble(geometry, Random.nextFloat())) }
            seeded = true
        }
        var staying = 0
        for (i in bubbles.indices) {
            if (!bubbles[i].leaving) staying += 1
        }
        if (moving && staying < target) {
            spawnClockMs -= dtMs
            if (spawnClockMs <= 0f) {
                bubbles.add(newBubble(geometry, riseFraction = 0f))
                staying += 1
                val meanBatterySpeed = (BATTERY_BIRTH_SPEED_MIN_DP + BATTERY_BIRTH_SPEED_MAX_DP) / 2f
                val meanChargingSpeed = (CHARGING_BIRTH_SPEED_MIN_DP + CHARGING_BIRTH_SPEED_MAX_DP) / 2f
                val meanSpeed = lerp(meanBatterySpeed, meanChargingSpeed, mix) * ((1f + BUBBLE_SPEED_GAIN_AT_SURFACE) / 2f)
                val riseMs = (liquidHeightDp / meanSpeed) * MILLIS_PER_SECOND
                spawnClockMs = (riseMs / max(1, target)) * (0.6f + Random.nextFloat() * 0.8f)
            }
        }
        var excess = if (moving) staying - target else 0
        val dtSeconds = dtMs / MILLIS_PER_SECOND
        var writeIndex = 0
        for (i in bubbles.indices) {
            val bubble = bubbles[i]
            if (excess > 0 && !bubble.leaving) {
                bubble.leaving = true
                excess -= 1
            }
            if (bubble.leaving) {
                bubble.fade -= dtMs / BUBBLE_LEAVE_MS
            }
            val birthSpeed = lerp(
                lerp(BATTERY_BIRTH_SPEED_MIN_DP, BATTERY_BIRTH_SPEED_MAX_DP, bubble.speedShare),
                lerp(CHARGING_BIRTH_SPEED_MIN_DP, CHARGING_BIRTH_SPEED_MAX_DP, bubble.speedShare),
                mix,
            )
            bubble.yDp -= birthSpeed * lerp(1f, BUBBLE_SPEED_GAIN_AT_SURFACE, bubble.rise) * dtSeconds
            val hz = lerp(
                lerp(BATTERY_SWAY_MIN_HZ, BATTERY_SWAY_MAX_HZ, bubble.swayHzShare),
                lerp(CHARGING_SWAY_MIN_HZ, CHARGING_SWAY_MAX_HZ, bubble.swayHzShare),
                mix,
            )
            bubble.swayPhase += TAU * hz * dtSeconds
            val spanDp = max(1f, bubble.spawnYDp - geometry.midDp)
            bubble.rise = ((bubble.spawnYDp - bubble.yDp) / spanDp).coerceIn(0f, 1f)
            if (bubble.fade > 0f && bubble.yDp - bubble.radiusDp > surfaceYDp(geometry, bubbleXDp(bubble, mix))) {
                bubbles[writeIndex++] = bubble
            }
        }
        while (bubbles.size > writeIndex) {
            bubbles.removeAt(bubbles.lastIndex)
        }
        hasBubbles = bubbles.isNotEmpty()
    }
}

internal fun DrawScope.drawWave(
    tone: VesselTone,
    top: Float,
    state: LiquidState,
    chargingMix: Float,
    reduced: Boolean,
) {
    state.observeFrame()
    val unit = 1.dp.toPx()
    val liquidTone = tone.liquid
    val mix = if (liquidTone != null) chargingMix else 0f
    val geometry = state.waveGeometry(top / unit, size.width / unit, size.height / unit, mix)
    buildWavePaths(geometry, unit, state.surfacePath, state.liquidPath)
    drawPath(path = state.liquidPath, brush = fillGradient(top, tone))

    val edgeColor = if (liquidTone != null) lerpColor(tone.edge, liquidTone.edgeCharging, mix) else tone.edge
    val edgeWidthPx = (if (liquidTone != null) lerp(BATTERY_EDGE_WIDTH_DP, CHARGING_EDGE_WIDTH_DP, mix) else EdgeHeight.value) * unit

    if (liquidTone != null) {
        clipPath(state.liquidPath) {
            val crestPx = (geometry.midDp - geometry.controlDp / 2f - geometry.rippleDp) * unit
            val glowHeightPx = lerp(BATTERY_GLOW_DP, CHARGING_GLOW_DP, mix) * unit
            val glowAlpha = lerp(liquidTone.batteryGlowAlpha, liquidTone.chargingGlowAlpha, mix)
            drawRect(
                brush = Brush.verticalGradient(
                    0f to edgeColor.copy(alpha = glowAlpha),
                    1f to edgeColor.copy(alpha = 0f),
                    startY = crestPx,
                    endY = crestPx + glowHeightPx,
                ),
                topLeft = Offset(0f, crestPx),
                size = Size(size.width, glowHeightPx),
            )
            if (!reduced && state.bubbles.isNotEmpty()) {
                drawBubbles(geometry, state.bubbles, liquidTone, mix, unit)
            }
            val innerAlpha = liquidTone.chargingInnerAlpha * mix
            if (innerAlpha > ALPHA_EPSILON) {
                translate(top = INNER_OFFSET_DP * unit) {
                    drawPath(
                        path = state.surfacePath,
                        color = liquidTone.crestSheen.copy(alpha = innerAlpha),
                        style = Stroke(width = INNER_WIDTH_DP * unit, join = StrokeJoin.Round),
                    )
                }
            }
        }
    }

    drawPath(
        path = state.surfacePath,
        color = edgeColor,
        style = Stroke(width = edgeWidthPx, join = StrokeJoin.Round),
    )

    val sheenAlpha = if (liquidTone != null && !reduced) mix * mix * liquidTone.chargingSheenPeak else 0f
    if (sheenAlpha > ALPHA_EPSILON && liquidTone != null) {
        val sheenWidthPx = SHEEN_WIDTH_DP * unit
        val halfPx = sheenWidthPx / 2f
        val centerX = -halfPx + state.sheenPhase * (size.width + sheenWidthPx)
        val startX = centerX - halfPx
        val endX = centerX + halfPx
        fun sheenBrush(peakAlpha: Float): Brush = Brush.horizontalGradient(
            0f to liquidTone.crestSheen.copy(alpha = 0f),
            0.5f to liquidTone.crestSheen.copy(alpha = peakAlpha),
            1f to liquidTone.crestSheen.copy(alpha = 0f),
            startX = startX,
            endX = endX,
        )
        drawPath(
            path = state.surfacePath,
            brush = sheenBrush(sheenAlpha * SHEEN_HALO_SHARE),
            style = Stroke(width = SHEEN_HALO_DP * unit, join = StrokeJoin.Round),
        )
        drawPath(
            path = state.surfacePath,
            brush = sheenBrush(sheenAlpha),
            style = Stroke(width = edgeWidthPx, join = StrokeJoin.Round),
        )
    }
}

private fun DrawScope.drawBubbles(
    geometry: WaveGeometry,
    bubbles: List<Bubble>,
    liquid: LiquidTone,
    mix: Float,
    unit: Float,
) {
    val fillAlpha = lerp(liquid.batteryBubbleFillAlpha, liquid.chargingBubbleFillAlpha, mix)
    val ringAlpha = lerp(liquid.batteryBubbleRingAlpha, liquid.chargingBubbleRingAlpha, mix)
    val rimStroke = Stroke(width = BUBBLE_RIM_WIDTH_DP * unit)
    for (i in bubbles.indices) {
        val bubble = bubbles[i]
        val xDp = bubbleXDp(bubble, mix)
        val depthDp = bubble.yDp - bubble.radiusDp - surfaceYDp(geometry, xDp)
        if (depthDp <= 0f) continue
        val dissolve = smoothstep(0f, BUBBLE_DISSOLVE_DP, depthDp)
        val alpha = dissolve * smoothstep(0f, BUBBLE_FADE_IN_RISE, bubble.rise) * bubble.fade.coerceIn(0f, 1f)
        if (alpha <= BUBBLE_ALPHA_EPSILON) continue
        val radiusPx = bubble.radiusDp * (1f + BUBBLE_DISSOLVE_GROW * (1f - dissolve)) * unit
        val center = Offset(xDp * unit, bubble.yDp * unit)
        drawCircle(
            color = liquid.bubble.copy(alpha = fillAlpha * alpha),
            radius = radiusPx,
            center = center,
        )
        drawCircle(
            color = liquid.bubbleRim.copy(alpha = ringAlpha * alpha),
            radius = radiusPx,
            center = center,
            style = rimStroke,
        )
    }
}

private fun newBubble(geometry: WaveGeometry, riseFraction: Float): Bubble {
    val radiusDp = lerp(
        BUBBLE_MIN_RADIUS_DP,
        BUBBLE_MAX_RADIUS_DP,
        Random.nextFloat().pow(BUBBLE_RADIUS_SKEW),
    )
    val marginDp = radiusDp + BUBBLE_SIDE_MARGIN_DP
    val spawnYDp = geometry.heightDp + radiusDp + BUBBLE_SPAWN_BELOW_DP
    val highestYDp = geometry.midDp + BUBBLE_DISSOLVE_DP + radiusDp
    val yDp = lerp(spawnYDp, min(spawnYDp, highestYDp), riseFraction)
    val spanDp = max(1f, spawnYDp - geometry.midDp)
    return Bubble(
        x0Dp = marginDp + Random.nextFloat() * max(0f, geometry.widthDp - 2f * marginDp),
        yDp = yDp,
        radiusDp = radiusDp,
        spawnYDp = spawnYDp,
        speedShare = Random.nextFloat(),
        swayAmpShare = Random.nextFloat(),
        swayHzShare = Random.nextFloat(),
        swayPhase = Random.nextFloat() * TAU,
        rise = ((spawnYDp - yDp) / spanDp).coerceIn(0f, 1f),
    )
}

private fun bubbleXDp(bubble: Bubble, mix: Float): Float {
    val amplitude = lerp(
        lerp(BATTERY_SWAY_MIN_DP, BATTERY_SWAY_MAX_DP, bubble.swayAmpShare),
        lerp(CHARGING_SWAY_MIN_DP, CHARGING_SWAY_MAX_DP, bubble.swayAmpShare),
        mix,
    )
    return bubble.x0Dp + amplitude * sin(bubble.swayPhase)
}

private fun surfaceYDp(geometry: WaveGeometry, xDp: Float): Float {
    val u = (xDp - geometry.startXDp) / WAVE_SEGMENT_DP
    val segmentIndex = floor(u).toInt()
    val fraction = u - segmentIndex
    val crest = segmentIndex % 2 == 0
    var y = geometry.midDp + 2f * fraction * (1f - fraction) * (if (crest) -geometry.controlDp else geometry.controlDp)
    if (geometry.rippleDp > 0f) {
        y += geometry.rippleDp * sin(TAU * (xDp + geometry.rippleOffsetDp) / RIPPLE_WAVELENGTH_DP)
    }
    return y
}

private fun buildWavePaths(geometry: WaveGeometry, unit: Float, surface: Path, liquid: Path) {
    surface.rewind()
    liquid.rewind()
    val left = -PATH_BLEED_DP
    val right = geometry.widthDp + PATH_BLEED_DP
    var x = left
    while (true) {
        val sampleX = min(x, right)
        val px = sampleX * unit
        val py = surfaceYDp(geometry, sampleX) * unit
        if (x == left) {
            surface.moveTo(px, py)
            liquid.moveTo(px, py)
        } else {
            surface.lineTo(px, py)
            liquid.lineTo(px, py)
        }
        if (sampleX >= right) break
        x += PATH_STEP_DP
    }
    val bottomPx = (geometry.heightDp + PATH_BLEED_DP) * unit
    liquid.lineTo(right * unit, bottomPx)
    liquid.lineTo(left * unit, bottomPx)
    liquid.close()
}

private fun lerp(a: Float, b: Float, t: Float): Float = a + (b - a) * t

private fun smoothstep(from: Float, to: Float, x: Float): Float {
    val t = ((x - from) / (to - from)).coerceIn(0f, 1f)
    return t * t * (3f - 2f * t)
}

private const val TAU = (2.0 * PI).toFloat()
private val MILLIS_PER_SECOND = TimeUnit.SECONDS.toMillis(1).toFloat()
private const val ALPHA_EPSILON = 0.002f
private const val BUBBLE_ALPHA_EPSILON = 0.003f

private const val WAVE_REPEAT_DP = 480f
private const val WAVE_SEGMENT_DP = 120f
private const val WAVE_RAISE_DP = 12f
private const val WAVE_MIDDLE_DP = 7f
private const val BATTERY_CONTROL_DP = 6f
private const val CHARGING_CONTROL_DP = 7.5f
private const val BATTERY_RIPPLE_DP = 0f
private const val CHARGING_RIPPLE_DP = 1.2f
private const val RIPPLE_WAVELENGTH_DP = 160f
private const val BATTERY_EDGE_WIDTH_DP = 2f
private const val CHARGING_EDGE_WIDTH_DP = 2.5f
private const val BATTERY_GLOW_DP = 28f
private const val CHARGING_GLOW_DP = 44f
private const val INNER_OFFSET_DP = 3f
private const val INNER_WIDTH_DP = 3f
private const val SHEEN_WIDTH_DP = 140f
private const val SHEEN_HALO_DP = 8f
private const val SHEEN_HALO_SHARE = 0.22f
private const val PATH_STEP_DP = 2f
private const val PATH_BLEED_DP = 4f

private const val BATTERY_DP2_PER_BUBBLE = 7_000f
private const val CHARGING_DP2_PER_BUBBLE = 3_700f
private const val BATTERY_BIRTH_SPEED_MIN_DP = 18f
private const val BATTERY_BIRTH_SPEED_MAX_DP = 26f
private const val CHARGING_BIRTH_SPEED_MIN_DP = 45f
private const val CHARGING_BIRTH_SPEED_MAX_DP = 63f
private const val BATTERY_SWAY_MIN_DP = 1.5f
private const val BATTERY_SWAY_MAX_DP = 4.0f
private const val CHARGING_SWAY_MIN_DP = 1.0f
private const val CHARGING_SWAY_MAX_DP = 3.0f
private const val BATTERY_SWAY_MIN_HZ = 0.35f
private const val BATTERY_SWAY_MAX_HZ = 0.7f
private const val CHARGING_SWAY_MIN_HZ = 0.6f
private const val CHARGING_SWAY_MAX_HZ = 1.1f
private const val BUBBLE_MIN_RADIUS_DP = 2.0f
private const val BUBBLE_MAX_RADIUS_DP = 5.0f
private const val BUBBLE_RADIUS_SKEW = 1.5f
private const val BUBBLE_SPEED_GAIN_AT_SURFACE = 1.3f
private const val BUBBLE_FADE_IN_RISE = 0.22f
private const val BUBBLE_DISSOLVE_DP = 10f
private const val BUBBLE_DISSOLVE_GROW = 0.20f
private const val BUBBLE_RIM_WIDTH_DP = 1.0f
private const val BUBBLE_LEAVE_MS = 400f
private const val BUBBLE_SIDE_MARGIN_DP = 6f
private const val BUBBLE_SPAWN_BELOW_DP = 2f
