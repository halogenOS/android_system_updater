// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.components

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.PathNode
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

data class Scallop(
    val lobes: Int,
    val depth: Float,
    val peakRadius: Float,
    val centre: Float,
    val samplesPerLobe: Int = 24,
    val turnDegrees: Float = -90f,
) {
    val points: List<Offset>
        get() {
            val baseRadius = peakRadius / (1 + depth)
            val turn = Math.toRadians(turnDegrees.toDouble())
            val samples = lobes * samplesPerLobe
            return List(samples) { index ->
                val angle = 2 * PI * index / samples
                val radius = baseRadius * (1 + depth * cos(lobes * (angle - turn)))
                Offset((centre + radius * cos(angle)).toFloat(), (centre + radius * sin(angle)).toFloat())
            }
        }

    fun toPath(): Path = Path().apply {
        val outline = points
        moveTo(outline.first().x, outline.first().y)
        outline.drop(1).forEach { lineTo(it.x, it.y) }
        close()
    }

    fun toPathNodes(): List<PathNode> = PathBuilder().apply {
        val outline = points
        moveTo(outline.first().x, outline.first().y)
        outline.drop(1).forEach { lineTo(it.x, it.y) }
        close()
    }.nodes
}

enum class MarkShape(val scallop: Scallop) {
    COOKIE9(Scallop(lobes = 9, depth = 0.075f, peakRadius = 49f, centre = 50f)),
    FLOWER8(Scallop(lobes = 8, depth = 0.13f, peakRadius = 49f, centre = 50f)),
    COOKIE12(Scallop(lobes = 12, depth = 0.04f, peakRadius = 49f, centre = 50f)),
    CLOVER4(Scallop(lobes = 4, depth = 0.2f, peakRadius = 49f, centre = 50f, turnDegrees = -45f)),
    ;

    companion object {
        const val BOX = 100f
    }
}
