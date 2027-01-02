package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.R
import java.util.concurrent.ConcurrentHashMap

// The app's own type: Bricolage Grotesque for titles and names, and one word
// of Satisfy, a script, where a headline has something to be glad about.
// Screens take them from here and never name a font. What's read is in the
// phone's own font. The iPhone and Mac app has the same (Type.swift).

/** Titles and names. Bricolage Grotesque (bundled, OFL): one variable font, two weights. */
@OptIn(ExperimentalTextApi::class)
private val DisplayFont = FontFamily(
    listOf(600, 700).map {
        Font(R.font.bricolage_grotesque, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it)))
    },
)

/** Satisfy (bundled, Apache 2.0). Only for [AccentHeadline]. */
private val ScriptFont = FontFamily(Font(R.font.satisfy, FontWeight.Normal))

/** Screen titles and names, tight. 600, or 700 for the big ones. */
fun displayStyle(size: TextUnit, bold: Boolean = false) = TextStyle(
    fontFamily = DisplayFont,
    fontSize = size,
    fontWeight = if (bold) FontWeight.Bold else FontWeight.SemiBold,
    letterSpacing = (-0.022).em,
    lineHeight = size * 1.06f,
)

/** The cuts of Bricolage there have been so far, by the size they're for. */
private val cuts = ConcurrentHashMap<Int, FontFamily>()

/**
 * A heading as the drawings have it: in the cut that's made for its size, like
 * the iPhone's. ([displayStyle] always has the one for the largest.)
 */
@OptIn(ExperimentalTextApi::class)
fun headingStyle(size: Int, lineHeight: Int, tracking: Float = -0.02f): TextStyle {
    val cut = cuts.getOrPut(size) {
        val settings = FontVariation.Settings(FontVariation.weight(600), FontVariation.Setting("opsz", size.coerceIn(12, 96).toFloat()))
        FontFamily(Font(R.font.bricolage_grotesque, FontWeight.SemiBold, variationSettings = settings))
    }
    return TextStyle(
        fontFamily = cut, fontSize = size.sp, fontWeight = FontWeight.SemiBold, letterSpacing = tracking.em, lineHeight = lineHeight.sp,
    )
}

/** An amount of money, big: not as tight, so its commas and points stay clear. */
fun amountStyle(size: TextUnit) = displayStyle(size).copy(letterSpacing = 0.em)

/**
 * An amount to show in [amountStyle]. Bricolage has no ₹, only $, ¢, £, ¥ and
 * €. Left alone, Android takes a thin one and thickens it until it touches the
 * number, so this asks for the phone's own semibold, with a little room after.
 */
fun amountInStyle(amount: String) = buildAnnotatedString {
    append(amount)
    amount.forEachIndexed { i, char ->
        if (char.category == CharCategory.CURRENCY_SYMBOL && char !in "$¢£¥€") {
            addStyle(SpanStyle(fontFamily = FontFamily.SansSerif, letterSpacing = 0.06.em), i, i + 1)
        }
    }
}

/**
 * A headline with one word of it, [accent], in yellow script. For welcomes,
 * empty screens and good news only: never for messages, settings, buttons or
 * anything about security. Yellow alone can't be read on a light ground, so
 * there it has the stickers' black outline.
 */
@Composable
fun AccentHeadline(
    text: String,
    accent: String,
    size: TextUnit,
    color: Color,
    modifier: Modifier = Modifier,
    bold: Boolean = false,
    outlined: Boolean = !isDark(),
    textAlign: TextAlign? = null,
) {
    val style = displayStyle(size, bold).copy(lineHeight = size * 1.28f)
    val script = SpanStyle(
        fontFamily = ScriptFont, fontWeight = FontWeight.Normal, fontSize = size * 1.14f, letterSpacing = 0.em,
    )
    fun words(look: SpanStyle) = buildAnnotatedString {
        append(text)
        val at = text.indexOf(accent)
        if (at >= 0) addStyle(look, at, at + accent.length)
        // The outline reaches into the spaces around it, so those are wider.
        for (i in listOf(at - 1, at + accent.length)) {
            if (at >= 0 && text.getOrNull(i) == ' ') addStyle(SpanStyle(letterSpacing = 0.08.em), i, i + 1)
        }
    }
    // Measured from the drawn size: Android grows big text less than small, so
    // a part of the size would grow more than the word does.
    val density = LocalDensity.current
    val drawn = with(density) { size.toPx() }
    // Room for the tails of the script's y and g, which hang below the line.
    val tails = with(density) { (drawn * 0.22f).toDp() }
    Box(modifier.padding(bottom = tails)) {
        if (outlined) {
            Text(
                words(script.copy(color = Palette.Ink, drawStyle = Stroke(width = drawn * 0.13f, join = StrokeJoin.Round))),
                style = style, color = Color.Transparent, textAlign = textAlign, modifier = Modifier.clearAndSetSemantics {},
            )
        }
        Text(words(script.copy(color = Palette.Lemon)), style = style, color = color, textAlign = textAlign)
    }
}
