package com.qwantarc.messenger.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.addOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp

/**
 * Dark glass over pictures, the same in both modes: what's under it shows
 * through, blurred. [page] is that, kept as it's drawn ([keptAs]) from the
 * window's top left corner. Null where Android can't blur (before 12): then
 * there's more of the [tint]. The iPhone has Apple's material for this.
 */
@Composable
internal fun Modifier.darkGlass(page: GraphicsLayer?, shape: Shape, tint: Color, line: Color): Modifier {
    var at by remember { mutableStateOf(Offset.Zero) }
    return onGloballyPositioned { at = it.positionInRoot() }.drawWithCache {
        val outline = Path().apply { addOutline(shape.createOutline(size, layoutDirection, this@drawWithCache)) }
        val sigma = 22.dp.toPx()
        // Around it too, for its rim to have what's beside it.
        val room = 2 * sigma
        val under = page?.let {
            obtainGraphicsLayer().apply {
                // Android turns a radius into a sigma this way; we need it the other way round.
                val radius = (sigma - 0.5f) / 0.57735f
                renderEffect = BlurEffect(radius, radius, TileMode.Clamp)
                colorFilter = ColorFilter.colorMatrix(ColorMatrix().apply { setToSaturation(1.6f) })
            }
        }
        val area = IntSize((size.width + 2 * room).toInt().coerceAtLeast(1), (size.height + 2 * room).toInt().coerceAtLeast(1))
        val colour = if (under == null) tint.copy(alpha = 1 - (1 - tint.alpha) / 2) else tint
        val hairline = Stroke(0.7.dp.toPx() * 2)
        onDrawBehind {
            clipPath(outline) {
                if (under != null) {
                    under.record(size = area) { translate(room - at.x, room - at.y) { drawLayer(page) } }
                    translate(-room, -room) { drawLayer(under) }
                }
                drawPath(outline, colour)
                // Half of it is outside.
                drawPath(outline, line, style = hairline)
            }
        }
    }
}
