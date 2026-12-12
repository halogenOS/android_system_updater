// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import custom.updater.ui.theme.LocalUpdaterColors
import custom.updater.ui.theme.UpdaterType

/** The width from which a page shows two columns, as the draft switches at 840 px. */
private val TwoColumnWidth = 840.dp
private val SingleColumnMaxWidth = 600.dp
private val ItemGap = 12.dp

enum class WideLayout {
    STICKY_CARD,

    EVEN_COLUMNS,
}

@Composable
fun UpdaterPage(
    title: String,
    backLabel: String,
    onBack: () -> Unit,
    wideLayout: WideLayout,
    card: @Composable () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    PageScaffold(title, backLabel, onBack) { wide, bottomInset ->
        when {
            !wide -> Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Column(
                    Modifier
                        .widthIn(max = SingleColumnMaxWidth)
                        .padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 32.dp + bottomInset),
                    verticalArrangement = Arrangement.spacedBy(ItemGap),
                ) {
                    card()
                    content()
                }
            }
            wideLayout == WideLayout.STICKY_CARD -> Row(
                Modifier.fillMaxSize().padding(horizontal = 24.dp),
                horizontalArrangement = Arrangement.spacedBy(24.dp, Alignment.CenterHorizontally),
            ) {
                Column(
                    Modifier
                        .weight(1f, fill = false)
                        .widthIn(max = 440.dp)
                        .verticalScroll(rememberScrollState())
                        .padding(top = 8.dp, bottom = 40.dp + bottomInset),
                ) { card() }
                Column(
                    Modifier
                        .weight(1f, fill = false)
                        .widthIn(max = 480.dp)
                        .verticalScroll(rememberScrollState())
                        .padding(top = 8.dp, bottom = 40.dp + bottomInset),
                    verticalArrangement = Arrangement.spacedBy(ItemGap),
                    content = content,
                )
            }
            else -> Row(
                Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(start = 24.dp, end = 24.dp, top = 8.dp, bottom = 40.dp + bottomInset),
                horizontalArrangement = Arrangement.spacedBy(24.dp, Alignment.CenterHorizontally),
                verticalAlignment = Alignment.Top,
            ) {
                Box(Modifier.weight(1f, fill = false).widthIn(max = 440.dp)) { card() }
                Column(
                    Modifier.weight(1f, fill = false).widthIn(max = 440.dp),
                    verticalArrangement = Arrangement.spacedBy(ItemGap),
                    content = content,
                )
            }
        }
    }
}

@Composable
fun UpdaterDocumentPage(
    title: String,
    backLabel: String,
    onBack: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    PageScaffold(title, backLabel, onBack) { wide, bottomInset ->
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                Modifier
                    .widthIn(max = SingleColumnMaxWidth)
                    .fillMaxWidth()
                    .padding(
                        start = if (wide) 24.dp else 16.dp,
                        end = if (wide) 24.dp else 16.dp,
                        top = if (wide) 8.dp else 4.dp,
                        bottom = (if (wide) 40.dp else 32.dp) + bottomInset,
                    ),
                verticalArrangement = Arrangement.spacedBy(ItemGap),
                content = content,
            )
        }
    }
}

@Composable
private fun PageScaffold(
    title: String,
    backLabel: String,
    onBack: () -> Unit,
    body: @Composable (wide: Boolean, bottomInset: Dp) -> Unit,
) {
    val colors = LocalUpdaterColors.current
    val bottomInset = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues().calculateBottomPadding()
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(colors.pageBackground)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
    ) {
        val wide = maxWidth >= TwoColumnWidth
        Column(Modifier.fillMaxSize()) {
            TopBar(title, backLabel, onBack, wide)
            body(wide, bottomInset)
        }
    }
}

@Composable
private fun TopBar(title: String, backLabel: String, onBack: () -> Unit, wide: Boolean) {
    val colors = LocalUpdaterColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    Row(
        Modifier
            .fillMaxWidth()
            .height(64.dp)
            .background(colors.pageBackground)
            .padding(start = if (wide) 12.dp else 4.dp, end = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .size(48.dp)
                .background(if (pressed) colors.pagePress else Color.Transparent, CircleShape)
                .clickable(interactionSource = interaction, indication = null, role = Role.Button, onClick = onBack)
                .semantics { contentDescription = backLabel },
            contentAlignment = Alignment.Center,
        ) {
            Icon(UpdaterIcon.BACK.vector, contentDescription = null, tint = colors.pageText, modifier = Modifier.size(24.dp))
        }
        Text(title, style = UpdaterType.barTitle, color = colors.pageText, modifier = Modifier.semantics { heading() })
    }
}
