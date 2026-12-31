package com.qwantarc.messenger.ui

import android.graphics.Typeface
import android.os.Bundle
import android.text.SpannableString
import android.text.Spanned
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import android.util.TypedValue
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.TextView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.qwantarc.messenger.core.BlockKind
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.TextBlock
import com.qwantarc.messenger.core.TextMark
import com.qwantarc.messenger.core.TextRun
import com.qwantarc.messenger.core.markSelection

// How a message's text is drawn: bold, italic, struck out and code, quotes
// and lists, with its mentions and links. The core takes the text apart
// (formatting.rs), so every device draws the same; this only draws what it
// says. The iPhone app has the same (Formatting.swift).

/**
 * The parts of a [text], one below the other: a message's, or what a poll
 * asks. [color] is the bubble's: the bar beside a quote and the ground under
 * code are a lighter shade of it.
 */
@Composable
internal fun MessageParts(text: String, blocks: List<TextBlock>, color: Color, pressed: PressedLink, modifier: Modifier = Modifier) {
    if (blocks.isEmpty()) {
        Text(text, color = color, modifier = modifier)
        return
    }
    val profiles = LocalProfiles.current
    // As wide as the widest, so "9." stands above "10.".
    val widestMarker = remember(blocks) { blocks.map { it.marker }.maxByOrNull { it.length }.orEmpty() }
    Column(modifier.spokenWords(blocks, profiles), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        blocks.forEach { block ->
            val words = remember(block, profiles, color) { buildAnnotatedString { appendWords(block, profiles, color) } }
            val above = Modifier.padding(top = if (block.gap) 8.dp else 0.dp)
            when (block.kind) {
                BlockKind.TEXT -> Words(words, color, pressed, above)
                BlockKind.QUOTE -> Words(
                    words, color, pressed,
                    above
                        .drawBehind {
                            drawRoundRect(color.copy(alpha = 0.5f), size = Size(3.dp.toPx(), size.height), cornerRadius = CornerRadius(1.5.dp.toPx()))
                        }
                        .padding(start = 10.dp),
                )
                BlockKind.ITEM -> Row(above.padding(start = (block.indent.toInt() * 16).dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.alignByBaseline(), contentAlignment = Alignment.CenterEnd) {
                        Text(widestMarker, color = Color.Transparent)
                        Text(block.marker, color = color)
                    }
                    Words(words, color, pressed, Modifier.alignByBaseline())
                }
                BlockKind.CODE -> Words(
                    words, color, pressed,
                    above.background(color.copy(alpha = 0.1f), RoundedCornerShape(10.dp)).padding(horizontal = 10.dp, vertical = 8.dp),
                )
            }
        }
    }
}

/** One part's words, which know the link under a finger. */
@Composable
private fun Words(words: AnnotatedString, color: Color, pressed: PressedLink, modifier: Modifier) {
    val layout = remember { arrayOfNulls<TextLayoutResult>(1) }
    Text(
        words,
        color = color,
        onTextLayout = { layout[0] = it },
        modifier = modifier.then(with(pressed) { Modifier.findsLink { layout[0] } }),
    )
}

/**
 * What a part says: mentions bold and by the name we know the person by,
 * what's for us bolder and on marigold, links underlined.
 */
private fun AnnotatedString.Builder.appendWords(block: TextBlock, profiles: Profiles, color: Color) {
    for (piece in block.runs) {
        val start = length
        append(piece.mention?.let { "@" + profiles.nameOf(it) } ?: piece.text)
        addStyle(piece.look(color, inBlock = block.kind == BlockKind.CODE), start, length)
        piece.link?.let { addStringAnnotation(LINK, it, start, length) }
    }
}

private fun TextRun.look(color: Color, inBlock: Boolean) = SpanStyle(
    color = if (forUs) Palette.Ink else Color.Unspecified,
    background = when {
        forUs -> Palette.Marigold
        // A block of code has its own ground.
        code && !inBlock -> color.copy(alpha = 0.12f)
        else -> Color.Unspecified
    },
    fontWeight = when {
        forUs -> FontWeight.ExtraBold
        bold -> FontWeight.Bold
        mention != null -> FontWeight.SemiBold
        else -> null
    },
    fontStyle = if (italic) FontStyle.Italic else null,
    fontFamily = if (code) FontFamily.Monospace else null,
    textDecoration = when {
        strike && link != null -> TextDecoration.combine(listOf(TextDecoration.LineThrough, TextDecoration.Underline))
        strike -> TextDecoration.LineThrough
        link != null -> TextDecoration.Underline
        else -> null
    },
)

/** The text in one piece, for where there's no room for its parts. */
internal fun MessageView.words(profiles: Profiles, color: Color): AnnotatedString {
    if (blocks.isEmpty()) return AnnotatedString(text)
    return buildAnnotatedString {
        blocks.forEachIndexed { i, block ->
            if (i > 0) append(if (block.gap) "\n\n" else "\n")
            if (block.marker.isNotEmpty()) append("    ".repeat(block.indent.toInt()) + block.marker + " ")
            appendWords(block, profiles, color)
        }
    }
}

/** The text without its marks, for where it's shown in short. */
internal val MessageView.textInShort: String
    get() = if (blocks.isEmpty()) {
        text
    } else {
        blocks.joinToString("\n") { block ->
            (if (block.marker.isEmpty()) "" else block.marker + " ") + block.runs.joinToString("") { it.text }
        }
    }

/**
 * A message's words with the phone's own handles, all of them chosen at
 * first, and its menu: Copy, Share, Translate. Compose has no way to choose
 * them all from the start.
 */
@Composable
internal fun SelectableWords(words: AnnotatedString, color: Color) {
    val size = MaterialTheme.typography.bodyLarge.fontSize
    AndroidView(
        modifier = Modifier.heightIn(max = 380.dp).verticalScroll(rememberScrollState()),
        factory = { context ->
            TextView(context).apply {
                setTextIsSelectable(true)
                useTextFont()
                setTextSize(TypedValue.COMPLEX_UNIT_SP, size.value)
                setTextColor(color.toArgb())
                highlightColor = color.copy(alpha = 0.28f).toArgb()
                setText(words.spanned(), TextView.BufferType.SPANNABLE)
                // Chosen the way a screen reader does it, which brings the
                // handles and the menu without a touch.
                val all = Bundle().apply {
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0)
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, words.length)
                }
                postDelayed({ performAccessibilityAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, all) }, 80)
            }
        },
    )
}

private fun AnnotatedString.spanned(): Spanned = SpannableString(text).also { spanned ->
    for ((style, start, end) in spanStyles) {
        fun put(what: Any) = spanned.setSpan(what, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        if ((style.fontWeight?.weight ?: 400) >= 600) put(StyleSpan(Typeface.BOLD))
        if (style.fontStyle == FontStyle.Italic) put(StyleSpan(Typeface.ITALIC))
        if (style.fontFamily == FontFamily.Monospace) put(TypefaceSpan("monospace"))
        if (style.textDecoration?.contains(TextDecoration.Underline) == true) put(UnderlineSpan())
        if (style.textDecoration?.contains(TextDecoration.LineThrough) == true) put(StrikethroughSpan())
    }
}

/**
 * For TalkBack: a mention is read as the person's name, a link as the site it
 * goes to, and what only shows is said.
 */
private fun Modifier.spokenWords(blocks: List<TextBlock>, profiles: Profiles): Modifier {
    val spoken = blocks.joinToString("\n") { block ->
        val says = block.runs.joinToString("") { piece ->
            val words = piece.mention?.let { profiles.nameOf(it) } ?: piece.text
            piece.link?.let { "link to ${siteOf(it)}" } ?: if (piece.strike) "$words, crossed out," else words
        }
        when (block.kind) {
            BlockKind.TEXT -> says
            BlockKind.QUOTE -> "Quote: $says"
            BlockKind.ITEM -> if (block.marker == "•") says else "${block.marker} $says"
            BlockKind.CODE -> "Code: $says"
        }
    }
    return clearAndSetSemantics { text = AnnotatedString(spoken) }
}

// ---- while typing ----

/** Takes the place of "+" while words are selected: makes them bold and the like. */
@Composable
internal fun FormatButton(field: TextFieldValue, onChange: (TextFieldValue) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        Box(
            Modifier
                .size(46.dp)
                .clip(CircleShape)
                .border(1.5.dp, MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f), CircleShape)
                .clickable(role = Role.Button) { open = true }
                .semantics { contentDescription = "Format" },
            contentAlignment = Alignment.Center,
        ) {
            Text("Aa", fontSize = 17.sp, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.clearAndSetSemantics {})
        }
        PopMenu(open, onDismissRequest = { open = false }, whileTyping = true) {
            TextMark.entries.forEachIndexed { i, mark ->
                PopMenuItem(mark.label, first = i == 0) {
                    open = false
                    field.marked(mark)?.let(onChange)
                }
            }
        }
    }
}

private val TextMark.label: String
    get() = when (this) {
        TextMark.BOLD -> "Bold"
        TextMark.ITALIC -> "Italic"
        TextMark.STRIKE -> "Strikethrough"
        TextMark.CODE -> "Code"
    }

/** With marks around what's selected, or without them if they're there. */
private fun TextFieldValue.marked(mark: TextMark): TextFieldValue? {
    val change = markSelection(text, selection.min.toUInt(), selection.max.toUInt(), mark) ?: return null
    return TextFieldValue(
        text.replaceRange(change.start.toInt(), change.end.toInt(), change.text),
        TextRange(change.selectStart.toInt(), change.selectEnd.toInt()),
    )
}
