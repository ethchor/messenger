package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.UiState

/** Who can read what's here, under the chats. Opens [PrivacySheet]. */
@Composable
internal fun PrivacyLine(modifier: Modifier = Modifier, onOpen: () -> Unit) {
    val t = tones()
    Row(
        modifier.clip(CircleShape).clickable(role = Role.Button, onClickLabel = "See how it works", onClick = onOpen)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(Glyphs.Lock, contentDescription = null, tint = t.secondary, modifier = Modifier.size(12.dp))
        Text("Only the people in a chat can read it", color = t.secondary, fontSize = 12.5.sp)
        Icon(Glyphs.Forward, contentDescription = null, tint = t.secondary, modifier = Modifier.size(10.dp))
    }
}

/**
 * What [PrivacyLine] opens: what that goes for, and how it works. It's in the
 * app, so it's there offline too. What it says is in docs/ARCHITECTURE.md
 * ("What the server learns"); keep them the same. The iPhone app has the same
 * (PrivacySheet.swift).
 */
@Composable
internal fun PrivacySheet(state: UiState, onDismiss: () -> Unit) {
    var explains by rememberSaveable { mutableStateOf(false) }
    LinkSheet(onDismiss) {
        BackHandler(enabled = explains) { explains = false }
        if (explains) How(state) { explains = false } else What(onDismiss) { explains = true }
    }
}

@Composable
private fun What(onClose: () -> Unit, onHow: () -> Unit) {
    val t = tones()
    Box(Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            LockedBubbles(Modifier.padding(top = 8.dp))
            Text(
                "Only the people in a chat can read it", style = displayStyle(27.sp, bold = true), color = t.text,
                textAlign = TextAlign.Center, modifier = Modifier.padding(top = 16.dp).semantics { heading() },
            )
            Text(
                "Your phone locks everything before it leaves. Not even we can open it. That goes for:",
                color = t.secondary, fontSize = 15.sp, lineHeight = 21.sp, textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 8.dp, bottom = 14.dp),
            )
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Thing(Glyphs.ChatsFilled, Palette.TileYellow, "Messages and voice notes")
                Thing(Glyphs.Phone, Palette.TileMint, "Voice and video calls")
                Thing(Glyphs.Photo, Palette.TilePeach, "Photos, videos and files")
                Thing(Glyphs.Location, Palette.TileLavender, "Where you are, when you share it")
                Thing(Glyphs.Person, Palette.TileSky, "Your profile and group names")
            }
            MarigoldButton("See how it works", Modifier.padding(top = 20.dp).fillMaxWidth(), onClick = onHow)
        }
        Round(Glyphs.Close, "Close", Modifier.align(Alignment.TopEnd), onClose)
    }
}

@Composable
private fun How(state: UiState, onBack: () -> Unit) {
    val t = tones()
    val context = LocalContext.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Text("How it works", style = displayStyle(22.sp), color = t.text, modifier = Modifier.semantics { heading() })
            Round(Glyphs.Back, "Back", Modifier.align(Alignment.CenterStart), onBack)
        }
        MessageTrip(state, Modifier.padding(top = 18.dp))
        Box(Modifier.padding(vertical = 14.dp).fillMaxWidth().heightIn(min = 1.dp).background(t.line))
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Fact(
                Glyphs.Eye, Palette.TilePeach, "What our server does see",
                "Your username, your internet address, and when and how much is sent. With notifications on, also who you chat with.",
            )
            Fact(Glyphs.Checked, Palette.TileLavender, "Be sure who it is", "Compare safety numbers with someone in their chat info.")
        }
        if (state.terms) {
            Box(
                Modifier.padding(top = 20.dp).fillMaxWidth().heightIn(min = 46.dp).clip(CircleShape).border(1.5.dp, t.text, CircleShape)
                    .clickable(role = Role.Button) { openLink(context, serverPage(state.serverUrl, PRIVACY_POLICY)) },
                contentAlignment = Alignment.Center,
            ) { Text("Privacy policy", color = t.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold) }
        }
    }
}

@Composable
private fun Thing(icon: ImageVector, tint: Color, words: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        IconTile(icon, tint)
        Text(words, color = tones().text, fontSize = 16.sp)
    }
}

@Composable
private fun Fact(icon: ImageVector, tint: Color, title: String, words: String) {
    val t = tones()
    Row(Modifier.semantics(mergeDescendants = true) {}, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        IconTile(icon, tint)
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(title, color = t.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Text(words, color = t.secondary, fontSize = 14.sp, lineHeight = 19.sp)
        }
    }
}

@Composable
private fun Round(icon: ImageVector, label: String, modifier: Modifier, onClick: () -> Unit) {
    val t = tones()
    Box(
        modifier.size(40.dp).clip(CircleShape).border(1.5.dp, t.text, CircleShape)
            .clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = t.text, modifier = Modifier.size(17.dp)) }
}

/** Two bubbles, the front one with a padlock on it. */
@Composable
private fun LockedBubbles(modifier: Modifier) {
    Canvas(modifier.size(180.dp, 115.dp)) {
        scale(size.width / 150f, pivot = Offset.Zero) {
            val line = Stroke(2f, cap = StrokeCap.Round, join = StrokeJoin.Round)
            fun bubble(rect: Rect, radius: Float, tail: List<Offset>, fill: Color) {
                val body = Path().apply { addRoundRect(RoundRect(rect, CornerRadius(radius))) }
                val point = Path().apply {
                    moveTo(tail[0].x, tail[0].y)
                    tail.drop(1).forEach { lineTo(it.x, it.y) }
                    close()
                }
                val path = Path().apply { op(body, point, PathOperation.Union) }
                drawPath(path, fill)
                drawPath(path, Palette.Ink, style = line)
            }
            bubble(Rect(58f, 8f, 138f, 60f), 13f, listOf(Offset(106f, 58f), Offset(123f, 58f), Offset(123f, 74f)), Palette.TileLavender)
            bubble(Rect(11f, 20f, 103f, 74f), 14f, listOf(Offset(29f, 72f), Offset(48f, 72f), Offset(29f, 90f)), Palette.Marigold)
            val shackle = Path().apply {
                moveTo(48f, 47f)
                lineTo(48f, 39f)
                arcTo(Rect(48f, 30f, 66f, 48f), 180f, 180f, false)
                lineTo(66f, 47f)
            }
            drawPath(shackle, Palette.Ink, style = Stroke(4f, cap = StrokeCap.Round))
            drawRoundRect(Palette.Ink, Offset(42f, 45f), Size(30f, 22f), CornerRadius(5f))
            drawCircle(Palette.Marigold, 3f, Offset(57f, 56f))
        }
    }
}

private val STEPS = listOf(
    "You write it, and your phone locks it.",
    "Our server passes it on. All it gets is gibberish.",
    "Only your friend's phone can open it.",
)
private val EXCUSES = listOf("“x7#kQ!2f? No idea.”", "“Still no idea.”", "“I just carry them.”")

/** From 0 on our phone to 2 on theirs, with a rest at each. */
private fun place(t: Float): Float {
    fun ease(from: Float, to: Float): Float {
        val x = ((t - from) / (to - from)).coerceIn(0f, 1f)
        return x * x * (3 - 2 * x)
    }
    return ease(0.22f, 0.42f) + ease(0.58f, 0.76f)
}

/**
 * A message on its way: written on our phone, gibberish past the server, and
 * readable again on a friend's. The server peeks when it's tapped. Without
 * motion it stands still at the server, and all three lines are there.
 */
@Composable
private fun MessageTrip(state: UiState, modifier: Modifier) {
    val t = tones()
    val still = reduceMotion()
    var peeks by remember { mutableIntStateOf(0) }
    val time = if (still) 0.5f else {
        val run by rememberInfiniteTransition(label = "trip")
            .animateFloat(0f, 1f, infiniteRepeatable(tween(8000, easing = LinearEasing), RepeatMode.Restart), label = "trip")
        run
    }
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Stage(state, time, peeks) { peeks++ }
        if (still) {
            STEPS.forEach { Text(it, color = t.text, fontSize = 14.sp, textAlign = TextAlign.Center) }
        } else {
            val step = if (time < 0.24f) 0 else if (time < 0.79f) 1 else 2
            Box(Modifier.clearAndSetSemantics { contentDescription = STEPS.joinToString(" ") }, contentAlignment = Alignment.Center) {
                STEPS.forEachIndexed { i, words ->
                    Text(
                        words, color = t.text, fontSize = 15.sp, fontWeight = FontWeight.Medium, textAlign = TextAlign.Center,
                        modifier = Modifier.alpha(if (i == step) 1f else 0f),
                    )
                }
            }
        }
        Text(
            if (peeks == 0) "Tap the server to let it peek" else EXCUSES[(peeks - 1) % EXCUSES.size],
            color = t.secondary, fontSize = 13.sp,
        )
    }
}

@Composable
private fun Stage(state: UiState, time: Float, peeks: Int, onPeek: () -> Unit) {
    val t = tones()
    val me = state.account?.username ?: "?"
    // The friend is a dog, unless we are.
    val friend = if (state.profiles[me]?.avatar == AvatarDrawing.Dog.id) AvatarDrawing.Fox else AvatarDrawing.Dog
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(300.dp, 164.dp)) {
            Canvas(Modifier.size(300.dp, 164.dp)) {
                drawLine(
                    t.secondary, Offset(92.dp.toPx(), 148.dp.toPx()), Offset(208.dp.toPx(), 148.dp.toPx()), 2.dp.toPx(), StrokeCap.Round,
                    PathEffect.dashPathEffect(floatArrayOf(1.dp.toPx(), 8.dp.toPx())),
                )
            }
            TripPhone(Palette.TileMint, Modifier.offset(22.dp, 54.dp)) { Avatar(me, 46) }
            TripPhone(Palette.TileSky, Modifier.offset(210.dp, 54.dp)) { AvatarFace(friend, Ink.Teal, "", 46, false) }
            ServerFace(peeks > 0, Modifier.offset(112.dp, 62.dp), onPeek)
            TripMessage(time > 0.22f && time < 0.79f, Modifier.offset(x = (92 * place(time)).dp))
        }
        Row(Modifier.clearAndSetSemantics {}) {
            listOf("You" to 112, "Our server" to 76, "Your friend" to 112).forEach { (words, width) ->
                Text(words, color = t.secondary, fontSize = 12.sp, textAlign = TextAlign.Center, modifier = Modifier.width(width.dp))
            }
        }
    }
}

@Composable
private fun TripPhone(tint: Color, modifier: Modifier, face: @Composable () -> Unit) {
    val shape = RoundedCornerShape(15.dp)
    Box(modifier.size(68.dp, 108.dp).background(tint, shape).border(2.dp, Palette.Ink, shape).clearAndSetSemantics {}) {
        Box(Modifier.align(Alignment.Center).offset(y = (-4).dp)) { face() }
        Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 9.dp).size(18.dp, 2.5.dp).background(Palette.Ink, CircleShape))
    }
}

@Composable
private fun TripMessage(locked: Boolean, modifier: Modifier) {
    val shape = RoundedCornerShape(16.dp)
    Row(
        modifier.size(112.dp, 36.dp).background(if (locked) Palette.Ink else Palette.Marigold, shape)
            .border(2.dp, if (locked) tones().pillLine else Palette.Ink, shape).clearAndSetSemantics {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
    ) {
        if (locked) Icon(Glyphs.Lock, contentDescription = null, tint = Palette.Marigold, modifier = Modifier.size(13.dp))
        Text(
            if (locked) "x7#kQ!2f" else "See you at 8!", color = if (locked) Palette.Marigold else Palette.Ink,
            fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1,
        )
    }
}

/** The server, half asleep. It frowns once it has tried to peek. */
@Composable
private fun ServerFace(puzzled: Boolean, modifier: Modifier, onPeek: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Canvas(
        modifier.pressScale(source).size(76.dp, 100.dp)
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onPeek)
            .semantics { contentDescription = "Let the server peek" },
    ) {
        scale(size.width / 76f, pivot = Offset.Zero) {
            val line = Stroke(2f, cap = StrokeCap.Round, join = StrokeJoin.Round)
            drawRoundRect(Palette.TileLavender, Offset(4f, 4f), Size(68f, 92f), CornerRadius(14f))
            drawRoundRect(Palette.Ink, Offset(4f, 4f), Size(68f, 92f), CornerRadius(14f), line)
            for (x in listOf(16f, 44f)) {
                drawLine(Palette.Ink, Offset(x, 32f), Offset(x + 16, 32f), 3f, StrokeCap.Round)
                drawCircle(Palette.Ink, 4f, Offset(x + 8, 36f))
            }
            val at = if (puzzled) 57f else 54f
            val mouth = Path().apply {
                moveTo(31f, at)
                quadraticTo(38f, if (puzzled) 48f else 54f, 45f, at)
            }
            drawPath(mouth, Palette.Ink, style = line)
            for (y in listOf(72f, 84f)) drawLine(Palette.Ink, Offset(14f, y), Offset(62f, y), 2f, StrokeCap.Round)
        }
    }
}
