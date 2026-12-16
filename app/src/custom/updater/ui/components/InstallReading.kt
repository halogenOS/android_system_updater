// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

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
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import custom.updater.R
import custom.updater.ui.theme.UpdaterType

private enum class InstallReadingSlot {
    PERCENT,
    DETAIL_SIDE,
    DETAIL_BELOW,
}

@Composable
fun InstallReading(percent: Int, amount: String?, note: String?, label: String, description: String) {
    val tone = LocalVesselTone.current
    val hasDetail = amount != null || note != null
    SubcomposeLayout(
        Modifier
            .fillMaxWidth()
            .padding(start = 24.dp, end = 24.dp, top = 14.dp)
            .semantics(mergeDescendants = true) {
                contentDescription = label
                stateDescription = description
                progressBarRangeInfo = ProgressBarRangeInfo(percent / 100f, 0f..1f)
            },
    ) { constraints ->
        val maxWidth = constraints.maxWidth
        val loose = Constraints(maxWidth = maxWidth, maxHeight = Constraints.Infinity)
        val percentPlaceable = subcompose(InstallReadingSlot.PERCENT) {
            Row(Modifier.offset(x = (-4).dp)) {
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
                    modifier = Modifier.padding(start = 4.dp).alignByBaseline(),
                )
            }
        }.first().measure(loose)

        if (!hasDetail) {
            return@SubcomposeLayout layout(maxWidth, percentPlaceable.height) {
                percentPlaceable.placeRelative(0, 0)
            }
        }

        val horizontalGap = 12.dp.roundToPx()
        val sideTopOffset = 10.dp.roundToPx()
        val stackedGap = 8.dp.roundToPx()

        val sidePlaceable = subcompose(InstallReadingSlot.DETAIL_SIDE) {
            InstallReadingDetail(amount = amount, note = note, alignEnd = true, singleLine = true)
        }.first().measure(Constraints())

        if (percentPlaceable.width + horizontalGap + sidePlaceable.width <= maxWidth) {
            val height = maxOf(percentPlaceable.height, sideTopOffset + sidePlaceable.height)
            layout(maxWidth, height) {
                percentPlaceable.placeRelative(0, 0)
                sidePlaceable.placeRelative(maxWidth - sidePlaceable.width, sideTopOffset)
            }
        } else {
            val detailPlaceable = subcompose(InstallReadingSlot.DETAIL_BELOW) {
                InstallReadingDetail(amount = amount, note = note, alignEnd = false, singleLine = false)
            }.first().measure(loose)
            val height = percentPlaceable.height + stackedGap + detailPlaceable.height
            layout(maxWidth, height) {
                percentPlaceable.placeRelative(0, 0)
                detailPlaceable.placeRelative(0, percentPlaceable.height + stackedGap)
            }
        }
    }
}

@Composable
private fun InstallReadingDetail(
    amount: String?,
    note: String?,
    alignEnd: Boolean,
    singleLine: Boolean,
) {
    val tone = LocalVesselTone.current
    val alignment = if (alignEnd) Alignment.End else Alignment.Start
    val textAlign = if (alignEnd) TextAlign.End else TextAlign.Start
    Column(horizontalAlignment = alignment) {
        if (amount != null) {
            Text(
                amount,
                style = UpdaterType.amount,
                color = tone.text,
                textAlign = textAlign,
                maxLines = if (singleLine) 1 else 2,
                softWrap = !singleLine,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (note != null) {
            Text(
                note,
                style = UpdaterType.amountSub,
                color = tone.muted,
                textAlign = textAlign,
                maxLines = if (singleLine) 1 else 2,
                softWrap = !singleLine,
                overflow = TextOverflow.Ellipsis,
            )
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
                    StepState.DONE -> Icon(UpdaterIcon.STEP_DONE.vector, null, tint = tone.actionBackground, modifier = Modifier.size(20.dp))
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
