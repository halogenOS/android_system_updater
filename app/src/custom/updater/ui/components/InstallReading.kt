// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.ui.theme.UpdaterType

@Composable
fun InstallReading(percent: Int, amount: String?, note: String?, label: String, description: String) {
    val tone = LocalVesselTone.current
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = 24.dp, end = 24.dp, top = 14.dp)
            .semantics(mergeDescendants = true) {
                contentDescription = label
                stateDescription = description
                progressBarRangeInfo = ProgressBarRangeInfo(percent / 100f, 0f..1f)
            },
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.Top,
    ) {
        Row(Modifier.offset(x = (-5).dp)) {
            Text(
                "$percent",
                style = UpdaterType.percent,
                color = tone.text,
                maxLines = 1,
                softWrap = false,
                modifier = Modifier.alignByBaseline(),
            )
            Text(
                PERCENT_SIGN,
                style = UpdaterType.percentUnit,
                color = tone.muted,
                modifier = Modifier.padding(start = 6.dp).alignByBaseline(),
            )
        }
        Column(Modifier.weight(1f).padding(top = 14.dp, start = 12.dp), horizontalAlignment = Alignment.End) {
            if (amount != null) {
                Text(
                    amount,
                    style = UpdaterType.amount,
                    color = tone.text,
                    textAlign = TextAlign.End,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (note != null) {
                Text(
                    note,
                    style = UpdaterType.amountSub,
                    color = tone.muted,
                    textAlign = TextAlign.End,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

private const val PERCENT_SIGN = "%"

enum class StepState {
    DONE,
    NOW,
    NEXT,
}

data class InstallStepItem(
    val label: String,
    val state: StepState,
    val percent: Int?,
)

@Composable
fun InstallSteps(steps: List<InstallStepItem>) {
    val tone = LocalVesselTone.current
    Column(
        Modifier.padding(start = 24.dp, end = 24.dp, top = 22.dp, bottom = 8.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        steps.forEach { item ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .defaultMinSize(minHeight = 38.dp)
                    .semantics(mergeDescendants = true) {},
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                when (item.state) {
                    StepState.DONE -> DoneStepIcon()
                    StepState.NOW -> Icon(UpdaterIcon.STEP_NOW.vector, null, tint = tone.actionBackground, modifier = Modifier.size(20.dp))
                    StepState.NEXT -> Icon(UpdaterIcon.STEP_NEXT.vector, null, tint = tone.muted, modifier = Modifier.size(20.dp))
                }
                Text(
                    item.label,
                    modifier = Modifier.weight(1f),
                    style = if (item.state == StepState.NOW) UpdaterType.stepNow else UpdaterType.step,
                    color = if (item.state == StepState.NEXT) tone.muted else tone.text,
                )
                if (item.state == StepState.NOW && item.percent != null) {
                    Text(
                        stringResource(R.string.percent, item.percent),
                        style = UpdaterType.stepNow,
                        color = tone.text,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
        }
    }
}

@Composable
private fun DoneStepIcon() {
    val tone = LocalVesselTone.current
    val check = Path().apply {
        moveTo(7.9f, 12.2f)
        relativeLineTo(2.7f, 2.7f)
        relativeLineTo(5.5f, -5.6f)
    }
    Canvas(Modifier.size(20.dp)) {
        scale(size.width / ICON_GRID, pivot = Offset.Zero) {
            drawCircle(tone.actionBackground, radius = 9f, center = Offset(12f, 12f))
            drawPath(check, tone.actionText, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

private const val ICON_GRID = 24f
