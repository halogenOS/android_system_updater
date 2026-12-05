// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.PathNode
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

sealed interface IconPart {
    val nodes: List<PathNode>

    data class Line(override val nodes: List<PathNode>) : IconPart

    data class Area(override val nodes: List<PathNode>) : IconPart
}

private fun line(pathData: String) = IconPart.Line(addPathNodes(pathData))

private fun circle(centreX: Float, centreY: Float, radius: Float, filled: Boolean = false): IconPart {
    val nodes = PathBuilder().apply {
        moveTo(centreX - radius, centreY)
        arcToRelative(radius, radius, 0f, isMoreThanHalf = true, isPositiveArc = false, dx1 = 2 * radius, dy1 = 0f)
        arcToRelative(radius, radius, 0f, isMoreThanHalf = true, isPositiveArc = false, dx1 = -2 * radius, dy1 = 0f)
        close()
    }.nodes
    return if (filled) IconPart.Area(nodes) else IconPart.Line(nodes)
}

private fun roundRect(left: Float, top: Float, width: Float, height: Float, radius: Float) = IconPart.Line(
    PathBuilder().apply {
        moveTo(left + radius, top)
        horizontalLineToRelative(width - 2 * radius)
        arcToRelative(radius, radius, 0f, isMoreThanHalf = false, isPositiveArc = true, dx1 = radius, dy1 = radius)
        verticalLineToRelative(height - 2 * radius)
        arcToRelative(radius, radius, 0f, isMoreThanHalf = false, isPositiveArc = true, dx1 = -radius, dy1 = radius)
        horizontalLineToRelative(-(width - 2 * radius))
        arcToRelative(radius, radius, 0f, isMoreThanHalf = false, isPositiveArc = true, dx1 = -radius, dy1 = -radius)
        verticalLineToRelative(-(height - 2 * radius))
        arcToRelative(radius, radius, 0f, isMoreThanHalf = false, isPositiveArc = true, dx1 = radius, dy1 = -radius)
        close()
    }.nodes,
)

private val releaseSeal = IconPart.Line(
    Scallop(lobes = 8, depth = 0.08f, peakRadius = 9.4f, centre = 12f, samplesPerLobe = 12).toPathNodes(),
)

enum class UpdaterIcon(vararg val parts: IconPart) {
    BACK(line("M19.5 12H5.5"), line("M11.5 6l-6 6 6 6")),
    CHEVRON(line("M9.5 6.5 15 12l-5.5 5.5")),
    CHECK(line("M5 12.5 9.5 17 19 7.5")),
    DOWNLOAD(line("M12 4.5V15"), line("M7.5 10.5 12 15l4.5-4.5"), line("M5.5 19.5h13")),
    RESTART(line("M10.6 20.9A8 8 0 0 1 5.07 9"), line("M13.4 20.9A8 8 0 0 0 12 5"), line("M14 2.5 11.5 5 14 7.5")),
    HISTORY(line("M4.5 12A8 8 0 1 0 6.84 6.34"), line("M2 9.5 4.5 12 7 9.5"), line("M12.5 8v4.5l3 2")),
    PHONE(roundRect(6.5f, 2.5f, 11f, 19f, 2.5f), line("M10.5 18.5h3")),
    SHIELD(line("M12 3.2 5.5 5.8v5.3c0 4.3 2.8 8.1 6.5 9.3 3.7-1.2 6.5-5 6.5-9.3V5.8Z"), line("m9.2 12 2 2 3.8-3.9")),
    APPS(
        roundRect(4f, 4f, 6.5f, 6.5f, 1.6f),
        roundRect(13.5f, 4f, 6.5f, 6.5f, 1.6f),
        roundRect(4f, 13.5f, 6.5f, 6.5f, 1.6f),
        roundRect(13.5f, 13.5f, 6.5f, 6.5f, 1.6f),
    ),
    FLASK(
        line("M9.5 3.5h5"),
        line("M10.5 3.5V9l-5.1 8.4A1.7 1.7 0 0 0 6.9 20h10.2a1.7 1.7 0 0 0 1.5-2.6L13.5 9V3.5"),
        line("M7.6 15h8.8"),
    ),
    SEAL(releaseSeal, line("m8.7 12.1 2.3 2.3 4.4-4.6")),
    REFRESH(line("M19 12a7 7 0 1 1-2.05-4.95"), line("M17.5 3.8v3.7h-3.7")),
    SIGNAL(line("M6 19v-3"), line("M12 19v-7"), line("M18 19V5")),
    MOON(line("M19.5 14.6A8 8 0 1 1 9.4 4.5a6.5 6.5 0 0 0 10.1 10.1Z")),
    CLOCK(circle(12f, 12f, 8.5f), line("M12 7.5V12l3 2")),
    PAUSE(line("M9 6.5v11"), line("M15 6.5v11")),
    NOTES(line("M5 7h14"), line("M5 12h14"), line("M5 17h9")),
    TUNE(line("M4 7h10"), line("M18 7h2"), line("M16 5v4"), line("M4 17h2"), line("M10 17h10"), line("M8 15v4")),
    STEP_NOW(circle(12f, 12f, 8f), circle(12f, 12f, 4f, filled = true)),
    STEP_NEXT(circle(12f, 12f, 8f)),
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
                when (part) {
                    is IconPart.Line -> addPath(
                        pathData = part.nodes,
                        stroke = SolidColor(Color.Black),
                        strokeLineWidth = LINE_WIDTH,
                        strokeLineCap = StrokeCap.Round,
                        strokeLineJoin = StrokeJoin.Round,
                    )
                    is IconPart.Area -> addPath(pathData = part.nodes, fill = SolidColor(Color.Black))
                }
            }
        }.build()
    }

    private companion object {
        const val GRID = 24f
        const val LINE_WIDTH = 2f
    }
}
