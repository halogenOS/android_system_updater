// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import custom.updater.release.BuildKind
import custom.updater.text.formatKindTag
import custom.updater.ui.theme.LocalReducedMotion
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.UpdaterType

val VesselHeadPadding = 24.dp

private val VersionMaxSize = 32.sp
private const val VERSION_LINE_HEIGHT = 1.2f
private const val VERSION_SEPARATORS = ".-"

@Composable
fun VesselHead(
    mark: MarkShape,
    markIcon: UpdaterIcon,
    working: Boolean = false,
    tag: BuildKind? = null,
    content: @Composable () -> Unit,
) {
    Column(Modifier.padding(start = VesselHeadPadding, end = VesselHeadPadding, top = 20.dp, bottom = VesselHeadPadding)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.Top) {
            Mark(mark, markIcon, working)
            if (tag != null) BuildTag(tag)
        }
        content()
    }
}

@Composable
fun Mark(shape: MarkShape, icon: UpdaterIcon, working: Boolean) {
    val tone = LocalVesselTone.current
    val turning = working && !LocalReducedMotion.current
    val path = remember(shape) { shape.scallop.toPath() }
    val angle = if (turning) {
        rememberInfiniteTransition(label = "mark").animateFloat(
            initialValue = 0f,
            targetValue = 360f,
            animationSpec = infiniteRepeatable(tween(UpdaterMotion.TURN_MILLIS, easing = LinearEasing), RepeatMode.Restart),
            label = "mark turn",
        )
    } else {
        null
    }
    Box(Modifier.size(56.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(56.dp).rotate(angle?.value ?: 0f)) {
            scale(size.width / MarkShape.BOX, pivot = Offset.Zero) {
                drawPath(path, tone.actionBackground)
            }
        }
        Icon(icon.vector, contentDescription = null, tint = tone.actionText, modifier = Modifier.size(26.dp))
    }
}

@Composable
fun BuildTag(kind: BuildKind) {
    val colors = LocalUpdaterColors.current
    val tagColors = if (kind == BuildKind.TEST) colors.tagTest else colors.tagRelease
    val icon = kind.icon
    Row(
        Modifier
            .height(32.dp)
            .background(tagColors.background, RoundedCornerShape(10.dp))
            .padding(start = 8.dp, end = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon.vector, contentDescription = null, tint = tagColors.text, modifier = Modifier.size(18.dp))
        Text(LocalContext.current.formatKindTag(kind), style = UpdaterType.tag, color = tagColors.text, maxLines = 1)
    }
}

val BuildKind.icon: UpdaterIcon
    get() = when (this) {
        BuildKind.TEST, BuildKind.RELEASE_CANDIDATE -> UpdaterIcon.FLASK
        BuildKind.RELEASE -> UpdaterIcon.SEAL
    }

@Composable
fun StateHeading(text: String, small: Boolean = false) {
    Text(
        text,
        style = if (small) UpdaterType.stateSmall else UpdaterType.state,
        color = LocalVesselTone.current.text,
        modifier = Modifier.padding(top = if (small) 18.dp else 20.dp).semantics { heading() },
    )
}

@Composable
fun VersionText(name: String) {
    val tone = LocalVesselTone.current
    val versionStyle = UpdaterType.version
    val separator = UpdaterType.versionSeparator
    val annotated = remember(name, tone.muted, separator) {
        buildAnnotatedString {
            name.forEach { character ->
                if (character in VERSION_SEPARATORS) {
                    withStyle(SpanStyle(fontFamily = separator.fontFamily, fontWeight = separator.fontWeight, color = tone.muted)) {
                        append(character)
                    }
                } else {
                    append(character)
                }
            }
        }
    }
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(Modifier.padding(top = 6.dp)) {
        val availablePx = if (constraints.hasBoundedWidth) constraints.maxWidth else Int.MAX_VALUE
        val size = remember(annotated, versionStyle, availablePx, measurer) {
            if (availablePx <= 0 || availablePx == Int.MAX_VALUE) {
                VersionMaxSize
            } else {
                val fitsAt: (Float) -> Boolean = { candidateSp ->
                    measurer.measure(
                        annotated,
                        style = versionStyle.copy(fontSize = candidateSp.sp),
                        maxLines = 1,
                        softWrap = false,
                        constraints = Constraints(),
                    ).size.width <= availablePx
                }
                if (fitsAt(VersionMaxSize.value)) {
                    VersionMaxSize
                } else {
                    var low = 1f
                    var high = VersionMaxSize.value
                    repeat(10) {
                        val mid = (low + high) / 2f
                        if (fitsAt(mid)) low = mid else high = mid
                    }
                    low.sp
                }
            }
        }
        Text(
            annotated,
            style = versionStyle.copy(fontSize = size, lineHeight = size * VERSION_LINE_HEIGHT),
            color = tone.text,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
fun VesselLine(text: AnnotatedString, icon: UpdaterIcon? = null) {
    val tone = LocalVesselTone.current
    Row(Modifier.padding(top = 14.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        if (icon != null) {
            Icon(icon.vector, contentDescription = null, tint = tone.muted, modifier = Modifier.padding(top = 2.dp).size(20.dp))
        }
        Text(text, style = UpdaterType.line, color = tone.text)
    }
}

data class VesselFact(val label: String, val value: String, val note: String? = null)

@Composable
fun VesselFacts(facts: List<VesselFact>) {
    val tone = LocalVesselTone.current
    Column(Modifier.padding(top = 20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        facts.chunked(2).forEach { pair ->
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                pair.forEach { fact ->
                    Column(Modifier.weight(1f)) {
                        Text(fact.label, style = UpdaterType.factLabel, color = tone.muted)
                        Text(fact.value, style = UpdaterType.factValue, color = tone.text, maxLines = 1, softWrap = false)
                        if (fact.note != null) Text(fact.note, style = UpdaterType.factSub, color = tone.muted)
                    }
                }
                if (pair.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
}

fun annotateArgument(template: String, argument: String, argumentStyle: TextStyle): AnnotatedString {
    val parts = template.split(ARGUMENT)
    require(parts.size == 2) { "the template has exactly one argument: $template" }
    return buildAnnotatedString {
        append(parts[0])
        withStyle(argumentStyle.toSpanStyle()) { append(argument) }
        append(parts[1])
    }
}

private const val ARGUMENT = "%1\$s"
