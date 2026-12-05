// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LocalReducedMotion
import custom.updater.ui.theme.UpdaterMotion
import custom.updater.ui.theme.UpdaterType
import custom.updater.ui.theme.motionSpec

val FloorHeight = 80.dp
val StackedFloorHeight = 136.dp

private val ButtonRadius = 12.dp
private val ButtonOuterRadius = 20.dp
private val ButtonPressedRadius = 8.dp
private const val DISABLED_ALPHA = 0.6f

enum class ButtonEmphasis {
    FILLED,
    TONAL,
}

data class FloorButton(
    val label: String,
    val icon: UpdaterIcon,
    val emphasis: ButtonEmphasis,
    val onClick: () -> Unit,
    val enabled: Boolean = true,
    val fit: Boolean = false,
)

data class FloorFact(val label: String, val value: String)

@Composable
fun VesselFloor(buttons: List<FloorButton>, fact: FloorFact? = null, stacked: Boolean = false) {
    val height = if (stacked) StackedFloorHeight else FloorHeight
    val padding = Modifier
        .fillMaxWidth()
        .height(height)
        .padding(start = 12.dp, end = 12.dp, bottom = 12.dp)
    if (stacked) {
        Column(padding, verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.Bottom)) {
            buttons.forEachIndexed { index, button ->
                val last = index == buttons.lastIndex
                VesselButton(
                    button,
                    Modifier.fillMaxWidth(),
                    bottomStart = if (last) ButtonOuterRadius else ButtonRadius,
                    bottomEnd = if (last) ButtonOuterRadius else ButtonRadius,
                )
            }
        }
    } else {
        Row(padding, horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.Bottom) {
            if (fact != null) FloorFactCell(fact)
            buttons.forEachIndexed { index, button ->
                VesselButton(
                    button,
                    if (button.fit) Modifier else Modifier.weight(1f),
                    bottomStart = if (index == 0 && fact == null) ButtonOuterRadius else ButtonRadius,
                    bottomEnd = if (index == buttons.lastIndex) ButtonOuterRadius else ButtonRadius,
                )
            }
        }
    }
}

@Composable
private fun RowScope.FloorFactCell(fact: FloorFact) {
    val tone = LocalVesselTone.current
    Column(
        Modifier.weight(1f).defaultMinSize(minHeight = 56.dp).padding(start = 12.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(fact.label, style = UpdaterType.factLabel, color = tone.muted)
        Text(fact.value, style = UpdaterType.factValue, color = tone.text, maxLines = 1)
    }
}

@Composable
fun VesselButton(button: FloorButton, modifier: Modifier, bottomStart: Dp, bottomEnd: Dp) {
    val tone = LocalVesselTone.current
    val reduced = LocalReducedMotion.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    fun corner(resting: Dp) = if (pressed) ButtonPressedRadius else resting
    val spec = motionSpec<Dp>(reduced, UpdaterMotion.PRESS_MILLIS)
    val topRadius by animateDpAsState(corner(ButtonRadius), spec, label = "top corners")
    val bottomStartRadius by animateDpAsState(corner(bottomStart), spec, label = "bottom start corner")
    val bottomEndRadius by animateDpAsState(corner(bottomEnd), spec, label = "bottom end corner")
    val (background, content) = when (button.emphasis) {
        ButtonEmphasis.FILLED -> tone.actionBackground to tone.actionText
        ButtonEmphasis.TONAL -> tone.alternateBackground to tone.alternateText
    }
    Row(
        modifier
            .defaultMinSize(minHeight = 56.dp)
            .clip(RoundedCornerShape(topRadius, topRadius, bottomEndRadius, bottomStartRadius))
            .background(background)
            .clickable(
                interactionSource = interaction,
                indication = null,
                enabled = button.enabled,
                role = Role.Button,
                onClick = button.onClick,
            )
            .alpha(if (button.enabled) 1f else DISABLED_ALPHA)
            .padding(horizontal = if (button.fit) 24.dp else 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(button.icon.vector, contentDescription = null, tint = content, modifier = Modifier.size(20.dp))
        Text(button.label, style = UpdaterType.button, color = content, maxLines = 1, softWrap = false)
    }
}
