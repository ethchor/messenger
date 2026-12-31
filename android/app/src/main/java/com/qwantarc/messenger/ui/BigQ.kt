package com.qwantarc.messenger.ui

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path as NativePath
import android.graphics.Shader
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.asComposePath
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin

private val Radius = 124.dp

/**
 * The ground of the card at the top of You: matte black with a fine grain, and
 * the app's Q engraved in it, polished, with a light going round. Your ink can
 * run into it. The iPhone app has the same (BigQ.swift).
 *
 * [colors] are the ink at its brightest, a light and a deep one, and one
 * beside them. [down] is how much further down the Q is, on something taller
 * than the card. [cut] is how much of the letter is cut and [ink] how far the ink
 * has come in it, each from 0 to 1: round the ring, then down the tail.
 */
@Composable
internal fun BigQ(colors: List<Color>, cut: () -> Float, ink: () -> Float, still: Boolean, modifier: Modifier = Modifier, down: Dp = 0.dp) {
    var time by remember { mutableDoubleStateOf(0.0) }
    if (!still) LaunchedEffect(Unit) {
        // Thirty times a second is enough for this.
        while (true) withFrameMillis { if (it / 1000.0 - time > 0.03) time = it / 1000.0 }
    }
    Spacer(
        modifier.drawWithCache {
            val middle = middleOf(size, down)
            val plate = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                shader = LinearGradient(0f, 0f, size.width, size.height, 0xFF19191C.toInt(), 0xFF0B0B0D.toInt(), Shader.TileMode.CLAMP)
                // The card is thick, so the cut is deep.
                setShadowLayer(5.dp.toPx(), 0f, 3.dp.toPx(), 0xBF000000.toInt())
            }
            val specks = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply {
                shader = BitmapShader(Grain, Shader.TileMode.REPEAT, Shader.TileMode.REPEAT).apply {
                    setLocalMatrix(Matrix().apply { setScale(density / 2.4f, density / 2.4f) })
                }
            }
            // Black, with a bright spot and a dimmer one across from it.
            val shine = Brush.sweepGradient(
                0f to Color(0xFF08080A), 0.11f to Color(0xFF3C3C43), 0.24f to Color(0xFF0A0A0C), 0.5f to Color(0xFF08080A),
                0.62f to Color(0xFF2A2A30), 0.76f to Color(0xFF08080A), 1f to Color(0xFF08080A), center = middle,
            )
            val edge = Brush.verticalGradient(listOf(Color.White.copy(alpha = 0.05f), Color.White.copy(alpha = 0.5f)))
            var letter = Path()
            var around = NativePath()
            var shown = -1f
            onDrawBehind {
                // Whole degrees a second, so nothing jumps after an hour.
                val t = if (still) 0.0 else time % 3600
                val poured = ink()
                if (poured < 1f) rotate((120 + t * 24).toFloat(), middle) {
                    drawRect(shine, middle - Offset(size.width, size.width), Size(size.width * 2, size.width * 2))
                }
                if (poured >= 1f) inks(colors, middle, t)
                else if (poured > 0f) clipPath(letterOf(size, poured, down)) { inks(colors, middle, t) }
                if (cut() != shown) {
                    shown = cut()
                    letter = letterOf(size, shown, down)
                    around = NativePath().apply {
                        fillType = NativePath.FillType.EVEN_ODD
                        val over = 40.dp.toPx()
                        addRect(-over, -over, size.width + over, size.height + over, NativePath.Direction.CW)
                        addPath(letter.asAndroidPath())
                    }
                }
                drawIntoCanvas {
                    it.nativeCanvas.drawPath(around, plate)
                    it.nativeCanvas.drawPath(around, specks)
                }
                drawPath(letter, edge, style = Stroke(0.7.dp.toPx()))
            }
        },
    )
}

/** What's drawn where the ink has come in the Q, or with [on] false, everywhere else. */
internal fun Modifier.onInk(ink: () -> Float, on: Boolean): Modifier = drawWithContent {
    val poured = ink()
    if (poured <= 0f) {
        if (!on) drawContent()
    } else {
        clipPath(letterOf(size, poured), if (on) ClipOp.Intersect else ClipOp.Difference) { this@drawWithContent.drawContent() }
    }
}

/** Each colour of the ink: where it is on the ring, how fast it goes round, in degrees a second, and how far it reaches. */
private class Place(val color: Int, val angle: Double, val pace: Double, val reach: Float)

private val Places = listOf(Place(1, 215.0, 18.0, 0.95f), Place(2, 40.0, 18.0, 1.05f), Place(3, 300.0, -13.0, 0.72f), Place(2, 130.0, 23.0, 0.55f))

private fun DrawScope.inks(colors: List<Color>, middle: Offset, t: Double) {
    drawRect(colors[0])
    val radius = Radius.toPx()
    for (place in Places) {
        val angle = (place.angle + t * place.pace) * PI / 180
        val at = middle + Offset(cos(angle).toFloat(), sin(angle).toFloat()) * (radius * 0.9f)
        val color = colors[place.color]
        drawCircle(Brush.radialGradient(listOf(color, color.copy(alpha = 0f)), at, radius * place.reach), radius * place.reach, at)
    }
}

private fun Density.middleOf(size: Size, down: Dp) = Offset(size.width - 115.dp.toPx(), (30.dp + down).toPx())

/** The Q as on the app's icon (scripts/app-icons.py), in its own units. */
private fun Density.letterOf(size: Size, cut: Float, down: Dp = 0.dp): Path {
    if (cut <= 0f) return Path()
    val middle = middleOf(size, down)
    val unit = Radius.toPx() / 44.535f
    // From where the tail is, all the way round.
    val round = (cut / 0.8f).coerceAtMost(1f)
    val pen = Paint().apply {
        style = Paint.Style.STROKE
        strokeWidth = 12.99f * unit
        strokeCap = if (round < 1f) Paint.Cap.ROUND else Paint.Cap.BUTT
    }
    val letter = NativePath()
    val r = 38.04f * unit
    pen.getFillPath(NativePath().apply { addArc(middle.x - r, middle.y - r, middle.x + r, middle.y + r, 45f, 359.99f * round) }, letter)
    val out = (cut - 0.7f) / 0.3f
    if (out > 0f) {
        pen.strokeWidth = 14.7f * unit
        pen.strokeCap = Paint.Cap.ROUND
        val from = 15.78f * unit
        val to = from + 24.34f * out * unit
        val tail = NativePath()
        pen.getFillPath(NativePath().apply { moveTo(middle.x + from, middle.y + from); lineTo(middle.x + to, middle.y + to) }, tail)
        letter.op(tail, NativePath.Op.UNION)
    }
    return letter.asComposePath()
}

/** Fine white specks, each as clear as the dice say. */
private val Grain: Bitmap by lazy {
    val side = 192
    var dice = 7
    val pixels = IntArray(side * side) {
        dice = dice * 1_664_525 + 1_013_904_223
        val speck = (((dice ushr 8) / (1 shl 24).toDouble()).pow(1.6) * 0.17 * 255).toInt()
        speck shl 24 or 0xFFFFFF
    }
    Bitmap.createBitmap(pixels, side, side, Bitmap.Config.ARGB_8888)
}
