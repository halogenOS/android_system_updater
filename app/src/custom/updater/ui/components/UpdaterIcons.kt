// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathNode
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

internal data class IconPart(
    val nodes: List<PathNode>,
    val stroked: Boolean = true,
    val filled: Boolean = false,
) {
    init {
        require(stroked || filled) { "IconPart must be stroked, filled, or both" }
    }
}

internal fun iconPart(
    pathData: String,
    stroked: Boolean = true,
    filled: Boolean = false,
) = IconPart(
    nodes = addPathNodes(pathData),
    stroked = stroked,
    filled = filled,
)

enum class UpdaterIcon(private val parts: List<IconPart>) {
    BACK(GeneratedLucideIcons.ARROW_LEFT),
    CHEVRON(GeneratedLucideIcons.CHEVRON_RIGHT),
    CHECK(GeneratedLucideIcons.CHECK),
    DOWNLOAD(GeneratedLucideIcons.DOWNLOAD),
    HARD_DRIVE_UPLOAD(GeneratedLucideIcons.HARD_DRIVE_UPLOAD),
    CLOUD_DOWNLOAD(GeneratedLucideIcons.CLOUD_DOWNLOAD),
    RESTART(GeneratedLucideIcons.ROTATE_CW),
    HISTORY(GeneratedLucideIcons.CLOCK_ARROW_LEFT),
    PHONE(GeneratedLucideIcons.SMARTPHONE),
    SHIELD(GeneratedLucideIcons.SHIELD_CHECK),
    APPS(GeneratedLucideIcons.LAYOUT_GRID),
    FLASK(GeneratedLucideIcons.FLASK_CONICAL),
    SEAL(GeneratedLucideIcons.BADGE_CHECK),
    REFRESH(GeneratedLucideIcons.REFRESH_CW),
    SIGNAL(GeneratedLucideIcons.SIGNAL),
    MOON(GeneratedLucideIcons.MOON),
    CLOCK(GeneratedLucideIcons.CLOCK),
    PAUSE(GeneratedLucideIcons.PAUSE),
    SKIP_FORWARD(GeneratedLucideIcons.SKIP_FORWARD),
    NOTES(GeneratedLucideIcons.FILE_TEXT),
    TUNE(GeneratedLucideIcons.SLIDERS_HORIZONTAL),
    STEP_DONE(GeneratedLucideIcons.CIRCLE_CHECK),
    STEP_NOW(GeneratedLucideIcons.CIRCLE_DOT),
    STEP_NEXT(GeneratedLucideIcons.CIRCLE),
    ;

    val vector: ImageVector by lazy {
        ImageVector.Builder(
            name = name,
            defaultWidth = GRID.dp,
            defaultHeight = GRID.dp,
            viewportWidth = GRID,
            viewportHeight = GRID,
        ).apply {
            parts.forEach { part ->
                addPath(
                    pathData = part.nodes,
                    fill = if (part.filled) SolidColor(Color.Black) else null,
                    stroke = if (part.stroked) SolidColor(Color.Black) else null,
                    strokeLineWidth = if (part.stroked) LINE_WIDTH else 0f,
                    strokeLineCap = StrokeCap.Round,
                    strokeLineJoin = StrokeJoin.Round,
                )
            }
        }.build()
    }

    private companion object {
        const val GRID = 24f
        const val LINE_WIDTH = 2f
    }
}
