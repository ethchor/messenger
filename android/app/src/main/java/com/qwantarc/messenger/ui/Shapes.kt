package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.material3.Text
import androidx.compose.ui.Alignment
import androidx.compose.ui.text.style.TextOverflow
import kotlin.math.abs
import android.provider.Settings
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.asComposePath
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.sin

/**
 * Our own drawings (the same as on the iPhone). The first ten each mean
 * something; the rest are there to pick for a pinned chat. They pop in with a
 * little overshoot, idle in their own way, and squash when tapped. Decoration
 * only: hidden from TalkBack.
 *
 * A picked one is stored under its name here in small letters, as on the
 * iPhone, so these don't change.
 */
enum class ShapeKind(
    val d: String,
    val light: Long, val mid: Long, val deep: Long, val shade: Long,
    val strokeWidth: Float? = null,
    /** Its corners rounded: how wide a line around it does that. */
    rounding: Float? = null,
    /** What's drawn on the body. */
    val details: List<Detail> = emptyList(),
) {
    Heart("M50 90C47 90 6 66 6 35C6 18 18 8 31 8C40 8 46 13 50 21C54 13 60 8 69 8C82 8 94 18 94 35C94 66 53 90 50 90Z", 0xFFFFE0EE, 0xFFFF86BE, 0xFFEE3A8C, 0xFFB8125F),
    Sparkle("M50 4C53 33 67 47 96 50C67 53 53 67 50 96C47 67 33 53 4 50C33 47 47 33 50 4Z", 0xFFFFF6C4, 0xFFFFD84A, 0xFFFFA21F, 0xFFE86A00),
    Bolt("M60 6L22 56H47L39 94L79 40H54L62 6Z", 0xFFFFF3A6, 0xFFFFC524, 0xFFFF7A1A, 0xFFD94E00, rounding = 9f),
    Squiggle("M10 64C18 36 32 32 38 52C44 72 58 74 64 50C70 26 84 24 90 40", 0xFF86E3FF, 0xFF8F86FF, 0xFFFF7CCF, 0xFF5B3FD6, strokeWidth = 15f),
    Moon("M62 6A45 45 0 1 0 94 62A34 34 0 0 1 62 6Z", 0xFFF1ECFF, 0xFFB4A4FF, 0xFF6A57E8, 0xFF3E2DB3),
    Clover("M50 26A24 24 0 1 1 74 50A24 24 0 1 1 50 74A24 24 0 1 1 26 50A24 24 0 1 1 50 26Z", 0xFFDDFFF3, 0xFF5EE3C1, 0xFF0E9F9A, 0xFF06706C),
    Star("M50 12V88M12 50H88M23 23L77 77M77 23L23 77", 0xFFFFE0DF, 0xFFFF7A7A, 0xFFE0313F, 0xFFA3111E, strokeWidth = 12f),
    Bubble("M50 10C76 10 93 26 93 46C93 66 76 81 52 81C46 81 40 80 35 78L15 89L20 70C12 63 7 55 7 46C7 26 24 10 50 10Z", 0xFFE6F5FF, 0xFF7FC8FF, 0xFF3B7CFF, 0xFF1F4FD1),
    Seal("M50 10Q63.7 -1.1 70 15.4Q87.4 12.6 84.6 30Q101.1 36.3 90 50Q101.1 63.7 84.6 70Q87.4 87.4 70 84.6Q63.7 101.1 50 90Q36.3 101.1 30 84.6Q12.6 87.4 15.4 70Q-1.1 63.7 10 50Q-1.1 36.3 15.4 30Q12.6 12.6 30 15.4Q36.3 -1.1 50 10Z", 0xFFE2FFD3, 0xFF63E08F, 0xFF0FA968, 0xFF07734A),
    Pebble("M53 8C79 9 94 27 92 51C90 76 71 92 46 92C22 92 8 75 8 52C9 27 27 7 53 8Z", 0xFFFFE6DA, 0xFFFF9F7E, 0xFFF0582F, 0xFFB8350F),

    // To pick for a pinned chat.
    Flower("M31.3 17.6A19.5 19.5 0 0 1 68.7 17.6A19.5 19.5 0 0 1 87.5 50A19.5 19.5 0 0 1 68.7 82.4A19.5 19.5 0 0 1 31.3 82.4A19.5 19.5 0 0 1 12.5 50A19.5 19.5 0 0 1 31.3 17.6Z", 0xFFFFE6F3, 0xFFFF9FCE, 0xFFF0559B, 0xFFB51F66,
        details = listOf(Detail("M50 37A13 13 0 1 1 50 63A13 13 0 1 1 50 37Z", 0xFFFFD84A))),
    Code("M32 28L10 50L32 72M68 28L90 50L68 72M57 17L43 83", 0xFFD6FBFF, 0xFF4FD5F2, 0xFF0E8FD6, 0xFF075E9C, strokeWidth = 11.5f),
    Flame("M53 4C57 24 83 36 83 63C83 83 68 96 50 96C32 96 17 83 17 64C17 49 26 41 30 28C38 33 42 40 43 47C51 37 56 23 53 4Z", 0xFFFFF1A8, 0xFFFFB02E, 0xFFF4511E, 0xFFB3260B,
        details = listOf(Detail("M52 57C56 65 66 69 66 79C66 88 59 93 50 93C41 93 34 88 34 80C34 71 47 68 52 57Z", 0xFFFFF3B0, alpha = 0.9f))),
    Sun("M50 25A25 25 0 1 1 50 75A25 25 0 1 1 50 25Z", 0xFFFFF8CF, 0xFFFFD748, 0xFFFFA31F, 0xFFE86A00,
        details = listOf(Detail("M50 14.5L50 6M75.1 24.9L81.1 18.9M85.5 50L94 50M75.1 75.1L81.1 81.1M50 85.5L50 94M24.9 75.1L18.9 81.1M14.5 50L6 50M24.9 24.9L18.9 18.9", 0xFFFFB52E, width = 8.5f))),
    Cloud("M27 80C14 80 5 71 5 60C5 49 13 41 24 40C27 25 39 15 54 15C71 15 83 27 85 43C92 45 96 52 96 60C96 72 87 80 76 80Z", 0xFFE4EFFF, 0xFFBFDAFF, 0xFF7FAFF5, 0xFF4F7FD0),
    Crown("M11 32L31 49L50 17L69 49L89 32L81 79H19Z", 0xFFFFF7C9, 0xFFFFD34D, 0xFFF2A100, 0xFFB87300, rounding = 9f,
        details = listOf(Detail("M26 68H74", 0xFFFFFFFF, alpha = 0.6f, width = 5f), Detail("M50 45.5A4.5 4.5 0 1 1 50 54.5A4.5 4.5 0 1 1 50 45.5Z", 0xFFE2466B))),
    Music("M35 24L85 12V68A14 14 0 1 1 74 54.4V32L46 38.6V78A14 14 0 1 1 35 64.4Z", 0xFFFFE3FA, 0xFFFF8BE0, 0xFFC03BE8, 0xFF7E1BA8, rounding = 3f),
    Paw("M17 37A10 10 0 1 1 17 57A10 10 0 1 1 17 37ZM37 13.5A11.5 11.5 0 1 1 37 36.5A11.5 11.5 0 1 1 37 13.5ZM63 13.5A11.5 11.5 0 1 1 63 36.5A11.5 11.5 0 1 1 63 13.5ZM83 37A10 10 0 1 1 83 57A10 10 0 1 1 83 37ZM50 48C64 48 79 64 79 77C79 87 71 92 62 89.5C55 87.5 45 87.5 38 89.5C29 92 21 87 21 77C21 64 36 48 50 48Z", 0xFFFFEEDC, 0xFFF4B882, 0xFFCB763C, 0xFF8A4518),
    Cup("M14 40H74V64C74 79 64 89 50 89H38C24 89 14 79 14 64Z", 0xFFFFF4E8, 0xFFF0C49A, 0xFFC07A42, 0xFF7A4319, rounding = 6f,
        details = listOf(Detail("M77 48H80C88 48 92 52 92 58C92 66 86 71 76 71", 0xFFD9975F, width = 7.5f), Detail("M34 28C30 22 38 18 34 11M54 28C50 22 58 18 54 11", 0xFFC9A78C, alpha = 0.9f, width = 5f))),
    Leaf("M89 10C92 52 77 87 41 87C22 87 11 75 11 58C11 27 48 13 89 10Z", 0xFFF0FFD9, 0xFF9FE65E, 0xFF3FA82B, 0xFF226E17,
        details = listOf(Detail("M20 90C32 66 47 47 68 33", 0xFFFFFFFF, alpha = 0.6f, width = 5f))),
    Game("M30 27H70C87 27 97 44 97 64C97 77 91 83 83 83C75 83 70 76 64 69H36C30 76 25 83 17 83C9 83 3 77 3 64C3 44 13 27 30 27Z", 0xFFECE9FF, 0xFF9A96FF, 0xFF4A3FE0, 0xFF2A2099,
        details = listOf(Detail("M30 40V58M21 49H39", 0xFFFFFFFF, alpha = 0.9f, width = 6.5f), Detail("M64 50A5 5 0 1 1 64 60A5 5 0 1 1 64 50ZM75 38A5 5 0 1 1 75 48A5 5 0 1 1 75 38Z", 0xFFFFFFFF, alpha = 0.9f))),
    Rocket("M50 4C67 17 73 36 70 58L85 72V87L66 79H34L15 87V72L30 58C27 36 33 17 50 4Z", 0xFFFFE6E3, 0xFFFF8F80, 0xFFE8402F, 0xFFA81E12, rounding = 3f,
        details = listOf(Detail("M50 30A10 10 0 1 1 50 50A10 10 0 1 1 50 30Z", 0xFFD8F1FF), Detail("M41 84C41 92 50 98 50 98C50 98 59 92 59 84Z", 0xFFFFB52E))),
    Smile("M50 6A44 44 0 1 1 50 94A44 44 0 1 1 50 6Z", 0xFFFFF9CF, 0xFFFFDF55, 0xFFFFAF22, 0xFFE07A00,
        details = listOf(Detail("M35 36.5A5.5 5.5 0 1 1 35 47.5A5.5 5.5 0 1 1 35 36.5ZM65 36.5A5.5 5.5 0 1 1 65 47.5A5.5 5.5 0 1 1 65 36.5Z", 0xFF4A2A00), Detail("M29 60C36 75 64 75 71 60", 0xFF4A2A00, width = 6.5f))),
    Planet("M50 21A29 29 0 1 1 50 79A29 29 0 1 1 50 21Z", 0xFFFFECF7, 0xFFDBA3FF, 0xFF7A4BE8, 0xFF43209E,
        details = listOf(Detail("M24 38C10 48 3 58 7 64C13 73 42 66 66 52C89 39 99 26 94 19C91 14 82 15 71 20", 0xFFFFD07A, width = 7f))),
    Ghost("M50 7C72 7 87 24 87 46V88C87 93 82 95 78 91L69 83L60 91C57 94 54 93 50 89C46 93 43 94 40 91L31 83L22 91C18 95 13 93 13 88V46C13 24 28 7 50 7Z", 0xFFDFE2F7, 0xFFD9DCF5, 0xFFA6ABDF, 0xFF6C70AE,
        details = listOf(Detail("M37 37A6 6 0 1 1 37 49A6 6 0 1 1 37 37ZM63 37A6 6 0 1 1 63 49A6 6 0 1 1 63 37ZM50 54A5 5 0 1 1 50 64A5 5 0 1 1 50 54Z", 0xFF37335E))),
    Gem("M29 15H71L93 41L50 91L7 41Z", 0xFFE6FDFF, 0xFF84E7F7, 0xFF22A6DC, 0xFF0C6699, rounding = 6f,
        details = listOf(Detail("M8 41H92M30 15L37 41L50 90L63 41L70 15", 0xFFFFFFFF, alpha = 0.6f, width = 3f))),
    House("M50 11L91 46H79V86H21V46H9Z", 0xFFFFF1E4, 0xFFFFBF92, 0xFFEF6C3B, 0xFFA83C14, rounding = 7f,
        details = listOf(Detail("M41 88V67C41 58 59 58 59 67V88Z", 0xFFFFF4E6, alpha = 0.95f))),
    Briefcase("M12 35H88V81H12Z", 0xFFF8E9DA, 0xFFD3A074, 0xFF8F5A2B, 0xFF573112, rounding = 10f,
        details = listOf(Detail("M36 28V24C36 19 39 17 43 17H57C61 17 64 19 64 24V28", 0xFF9A6334, width = 7f), Detail("M9 56H91", 0xFF573112, alpha = 0.45f, width = 4f), Detail("M45 50H55V62H45Z", 0xFFFFE3A3))),
    Plane("M7 47L93 8L63 91L46 58Z", 0xFFE9F6FF, 0xFF8FD0FF, 0xFF2E8BF0, 0xFF1757B0, rounding = 7f,
        details = listOf(Detail("M46 58L91 10", 0xFFFFFFFF, alpha = 0.75f, width = 4f))),
    Book("M50 25C40 15 23 13 8 15V79C23 77 40 79 50 88C60 79 77 77 92 79V15C77 13 60 15 50 25Z", 0xFFE3FFF7, 0xFF74E6CB, 0xFF159E8E, 0xFF07645C, rounding = 3f,
        details = listOf(Detail("M50 27V85", 0xFF07645C, alpha = 0.5f, width = 4f), Detail("M19 34C26 33 33 34 39 37M19 50C26 49 33 50 39 53M81 34C74 33 67 34 61 37M81 50C74 49 67 50 61 53", 0xFFFFFFFF, alpha = 0.75f, width = 4f))),
    Ball("M50 7A43 43 0 1 1 50 93A43 43 0 1 1 50 7Z", 0xFFFFEAD2, 0xFFFFAE5C, 0xFFEE6F1F, 0xFFA8430A,
        details = listOf(Detail("M8 50H92M50 8V92M21 20C38 36 38 64 21 80M79 20C62 36 62 64 79 80", 0xFF6B2A06, alpha = 0.75f, width = 4f))),
    Gift("M14 42H86V88H14Z", 0xFFFFE7F0, 0xFFFF8FB1, 0xFFE23A6E, 0xFF9C1743, rounding = 6f,
        details = listOf(Detail("M11 36H89", 0xFFF7618F, width = 14f), Detail("M50 32V90", 0xFFFFE08A, width = 9f), Detail("M50 28C40 6 20 10 27 22C31 29 44 28 50 28C56 28 69 29 73 22C80 10 60 6 50 28Z", 0xFFFFD24F, width = 6f))),
    Car("M8 64C8 53 14 49 25 47L34 32C37 27 41 25 47 25H61C67 25 71 27 74 32L82 46C91 48 94 53 94 61V67C94 72 91 74 87 74H15C10 74 8 72 8 67Z", 0xFFFFDDD6, 0xFFFF8672, 0xFFE33A2C, 0xFF9B1B14,
        details = listOf(Detail("M37 46L43.5 35C44.5 33 46 32.5 48 32.5H53V46ZM59 46V32.5H61C64 32.5 66 33 67.5 35.5L73.5 46Z", 0xFFDDF3FF), Detail("M29 63.5A10.5 10.5 0 1 1 29 84.5A10.5 10.5 0 1 1 29 63.5ZM73 63.5A10.5 10.5 0 1 1 73 84.5A10.5 10.5 0 1 1 73 63.5Z", 0xFF2B2A33), Detail("M29 70A4 4 0 1 1 29 78A4 4 0 1 1 29 70ZM73 70A4 4 0 1 1 73 78A4 4 0 1 1 73 70Z", 0xFFDADAE4), Detail("M88 53.8A3.2 3.2 0 1 1 88 60.2A3.2 3.2 0 1 1 88 53.8Z", 0xFFFFE08A))),
    Palm("M52 35C41 22 20 23 7 43C22 36 39 36 53 41ZM50 37C46 19 29 8 12 14C27 18 39 27 47 40ZM51 35C62 22 83 23 96 43C81 36 64 36 50 41ZM53 37C57 19 74 8 91 14C76 18 64 27 56 40ZM46 38C41 25 45 11 55 3C59 14 60 27 56 39Z", 0xFFE6FFD6, 0xFF7FDD6B, 0xFF1F9E54, 0xFF0E6636, rounding = 3f,
        details = listOf(Detail("M52 42C57 56 56 74 49 90", 0xFFB9793F, width = 7.5f), Detail("M46 38A5 5 0 1 1 46 48A5 5 0 1 1 46 38ZM57 39A5 5 0 1 1 57 49A5 5 0 1 1 57 39Z", 0xFF7A4A24), Detail("M16 94C26 83 74 83 86 94Z", 0xFFFFD487))),
    Beach("M13.5 56.5C6.9 33.4 18.1 14.6 39.3 8.5C60.4 2.4 79.9 12.5 86.5 35.5C78.8 30.5 72.1 32.4 68.3 40.8C60.6 35.7 53.8 37.6 50 46C42.3 40.9 35.6 42.9 31.7 51.2C24 46.2 17.3 48.1 13.5 56.5Z", 0xFFFFE0DC, 0xFFFF8A7D, 0xFFEE4B4B, 0xFFA81F2C, rounding = 2f,
        details = listOf(Detail("M31.7 51.2C27.7 33.7 30.6 18.3 39.3 8.5C41.9 21.3 46.1 32.5 50 46C42.3 40.9 35.6 42.9 31.7 51.2ZM68.3 40.8C62.3 23.7 51.8 12.2 39.3 8.5C60.4 2.4 79.9 12.5 86.5 35.5C78.8 30.5 72.1 32.4 68.3 40.8Z", 0xFFFFFFFF, alpha = 0.88f), Detail("M50.3 47L63 91.2", 0xFFB9793F, width = 5f), Detail("M5 95C22 81 78 81 95 95Z", 0xFFFFD487))),
    Mountain("M5 81L35 27C37 23 41 23 43 27L56 49L64 37C66 34 69 34 71 37L95 81C97 85 95 88 91 88H9C5 88 3 85 5 81Z", 0xFFE4E8FF, 0xFF9BA8F0, 0xFF5563C8, 0xFF2C3782,
        details = listOf(Detail("M26.5 42L35 27C37 23 41 23 43 27L52 42L46 39L40 46L33 39Z", 0xFFFFFFFF, alpha = 0.95f), Detail("M77 9A9 9 0 1 1 77 27A9 9 0 1 1 77 9Z", 0xFFFFC93F)));

    /** The name it's stored under. */
    val id = name.lowercase()

    /** What TalkBack calls it in the picker. */
    val title: String
        get() = when (this) {
            Bolt -> "Lightning"
            Bubble -> "Speech bubble"
            Cup -> "Coffee"
            Palm -> "Palm tree"
            Plane -> "Paper plane"
            Seal -> "Badge"
            else -> name
        }

    val path: Path by lazy {
        val body = PathParser().parsePathString(d).toPath()
        if (rounding == null) body else {
            val line = android.graphics.Paint().apply {
                style = android.graphics.Paint.Style.STROKE
                strokeWidth = rounding
                strokeJoin = android.graphics.Paint.Join.ROUND
            }
            val edge = android.graphics.Path()
            line.getFillPath(body.asAndroidPath(), edge)
            Path.combine(PathOperation.Union, body, edge.asComposePath())
        }
    }

    /** A line where it has a [width], else filled. */
    class Detail(d: String, argb: Long, alpha: Float = 1f, val width: Float? = null) {
        val color = Color(argb).copy(alpha = alpha)
        val path: Path by lazy { PathParser().parsePathString(d).toPath() }
    }

    companion object {
        /** The order in the picker, six to a row: feelings, trips, work and play, home, nature, and the rest. */
        val picks: List<ShapeKind> by lazy {
            listOf(
                Heart, Flower, Smile, Sparkle, Star, Moon,
                Car, Palm, Beach, Mountain, Plane, Sun,
                Code, Briefcase, Book, Rocket, Game, Ball,
                House, Cup, Gift, Music, Crown, Gem,
                Flame, Leaf, Cloud, Paw, Clover, Planet,
                Bolt, Ghost, Bubble, Seal, Squiggle, Pebble,
            )
        }

        fun named(id: String): ShapeKind? = entries.firstOrNull { it.id == id }
    }
}

/** Shapes and the splash show their final frame, with no motion: the app-switcher cover. */
val LocalHoldStill = androidx.compose.runtime.staticCompositionLocalOf { false }

/** Whether the system asks for less motion (animations off), or the view holds still. */
@Composable
fun reduceMotion(): Boolean {
    val context = LocalContext.current
    val hold = LocalHoldStill.current
    return hold || remember {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
}

/** One shape: pops in after [delayMs], idles, and squashes when tapped. */
@Composable
fun ShapeSticker(
    kind: ShapeKind,
    modifier: Modifier = Modifier,
    size: Dp = 58.dp,
    delayMs: Int = 0,
    phase: Float = 0f,
    tappable: Boolean = false,
    still: Boolean = reduceMotion(),
) {
    val pop = remember { Animatable(if (still) 1f else 0f) }
    val sx = remember { Animatable(1f) }
    val sy = remember { Animatable(1f) }
    val scope = rememberCoroutineScope()
    var time by remember { mutableLongStateOf(0L) }
    LaunchedEffect(Unit) {
        if (still) return@LaunchedEffect
        launch {
            delay(delayMs.toLong())
            pop.animateTo(1f, spring(dampingRatio = 0.5f, stiffness = Spring.StiffnessLow))
        }
        while (true) withFrameMillis { time = it }
    }
    val t = time / 1000.0 + phase
    val m = if (still) ShapeMotion() else idle(kind, t)
    val dxPx = with(LocalDensity.current) { (m.dx * size.value / 58f).dp.toPx() }
    val dyPx = with(LocalDensity.current) { (m.dy * size.value / 58f).dp.toPx() }
    val tap = if (tappable) Modifier.clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
        scope.launch {
            launch { sx.animateTo(1f, keyframes { durationMillis = 620; 1.28f at 136; 0.84f at 298; 1.06f at 446 }) }
            launch { sy.animateTo(1f, keyframes { durationMillis = 620; 0.72f at 136; 1.18f at 298; 0.95f at 446 }) }
        }
    } else Modifier
    Canvas(
        modifier
            .size(size)
            .clearAndSetSemantics {}
            .then(tap)
            .graphicsLayer {
                val p = pop.value
                alpha = p.coerceIn(0f, 1f)
                transformOrigin = TransformOrigin(0.5f, 1f)
                scaleX = p * sx.value
                scaleY = p * sy.value
                translationY = (1f - p) * 18.dp.toPx()
            }
            .graphicsLayer {
                transformOrigin = TransformOrigin(m.ax, m.ay)
                scaleX = m.sx; scaleY = m.sy
                rotationZ = m.rotation
                translationX = dxPx
                translationY = dyPx
            },
    ) {
        val k = this.size.width / 100f
        scale(k, k, pivot = Offset.Zero) {
            val body = Brush.linearGradient(
                0f to Color(kind.light), 0.5f to Color(kind.mid), 1f to Color(kind.deep),
                start = Offset(8f, 92f), end = Offset(92f, 8f),
            )
            val light = Brush.radialGradient(listOf(Color.White.copy(alpha = 0.55f), Color.White.copy(alpha = 0f)), center = Offset(30f, 74f), radius = 46f)
            val shade = Brush.radialGradient(listOf(Color(kind.shade).copy(alpha = 0.42f), Color(kind.shade).copy(alpha = 0f)), center = Offset(84f, 16f), radius = 52f)
            val path = if (kind == ShapeKind.Squiggle && (m.trimFrom > 0f || m.trimTo < 1f)) trimmed(kind.path, m.trimFrom, m.trimTo) else kind.path
            for (brush in listOf(body, light, shade)) {
                val w = kind.strokeWidth
                if (w != null) {
                    drawPath(path, brush, style = Stroke(width = w, cap = StrokeCap.Round, join = StrokeJoin.Round))
                } else {
                    drawPath(path, brush, style = Fill)
                }
            }
            for (detail in kind.details) {
                drawPath(detail.path, detail.color, style = detail.width?.let { Stroke(width = it, cap = StrokeCap.Round, join = StrokeJoin.Round) } ?: Fill)
            }
            if (m.bright > 0f) drawPath(path, Color.White.copy(alpha = m.bright), style = Fill)
        }
    }
}

private fun trimmed(path: Path, from: Float, to: Float): Path {
    val measure = PathMeasure().apply { setPath(path, false) }
    val out = Path()
    measure.getSegment(measure.length * from, measure.length * to, out, true)
    return out
}

private data class ShapeMotion(
    val sx: Float = 1f, val sy: Float = 1f, val rotation: Float = 0f, val dx: Float = 0f, val dy: Float = 0f,
    val ax: Float = 0.5f, val ay: Float = 0.5f, val bright: Float = 0f,
    val trimFrom: Float = 0f, val trimTo: Float = 1f,
)

/** The idle loops from the design, as functions of time (as on the iPhone). */
private fun idle(kind: ShapeKind, t: Double): ShapeMotion {
    fun phase(period: Double) = (((t % period) + period) % period / period)
    fun ease(x: Double) = x * x * (3 - 2 * x)
    fun seg(p: Double, vararg keys: Pair<Double, Double>): Float {
        for (i in 1 until keys.size) if (p <= keys[i].first) {
            val (p0, v0) = keys[i - 1]; val (p1, v1) = keys[i]
            return (v0 + (v1 - v0) * ease((p - p0) / maxOf(p1 - p0, 0.0001))).toFloat()
        }
        return keys.last().second.toFloat()
    }
    return when (kind) {
        ShapeKind.Heart -> {
            val s = seg(phase(2.6), 0.0 to 1.0, 0.1 to 1.12, 0.2 to 0.97, 0.3 to 1.07, 0.45 to 1.0, 1.0 to 1.0)
            ShapeMotion(sx = s, sy = s, ay = 0.55f)
        }
        ShapeKind.Sparkle -> {
            val p = phase(3.8)
            val s = seg(p, 0.0 to 1.0, 0.58 to 1.0, 0.78 to 1.16, 1.0 to 1.0)
            ShapeMotion(sx = s, sy = s, rotation = seg(p, 0.0 to 0.0, 0.58 to 0.0, 0.78 to 90.0, 1.0 to 90.0))
        }
        ShapeKind.Bolt -> {
            val p = phase(3.4)
            val s = seg(p, 0.0 to 1.0, 0.76 to 1.0, 0.8 to 1.14, 0.85 to 0.94, 0.9 to 1.05, 1.0 to 1.0)
            ShapeMotion(sx = s, sy = s, dy = seg(p, 0.0 to 0.0, 0.76 to 0.0, 0.8 to -4.0, 0.85 to 0.0, 1.0 to 0.0),
                bright = seg(p, 0.0 to 0.0, 0.76 to 0.0, 0.8 to 0.15, 0.9 to 0.0, 1.0 to 0.0))
        }
        ShapeKind.Squiggle -> {
            val p = phase(4.2)
            when {
                p < 0.38 -> ShapeMotion(trimTo = ease(p / 0.38).toFloat())
                p > 0.72 -> ShapeMotion(trimFrom = ease((p - 0.72) / 0.28).toFloat())
                else -> ShapeMotion()
            }
        }
        ShapeKind.Moon -> ShapeMotion(dy = (-6 * sin(PI * phase(6.0))).toFloat())
        ShapeKind.Clover -> {
            val p = phase(3.6)
            ShapeMotion(
                sx = seg(p, 0.0 to 1.0, 0.3 to 1.05, 0.6 to 0.97, 1.0 to 1.0),
                sy = seg(p, 0.0 to 1.0, 0.3 to 0.95, 0.6 to 1.04, 1.0 to 1.0),
                dy = seg(p, 0.0 to 0.0, 0.3 to 0.0, 0.6 to -4.0, 1.0 to 0.0), ay = 0.9f,
            )
        }
        ShapeKind.Star, ShapeKind.Seal, ShapeKind.Sun, ShapeKind.Flower -> ShapeMotion(rotation = (360 * phase(22.0)).toFloat())
        ShapeKind.Bubble, ShapeKind.Pebble, ShapeKind.House, ShapeKind.Book, ShapeKind.Mountain -> {
            val p = sin(PI * phase(4.6)).toFloat()
            ShapeMotion(sx = 1 + 0.04f * p, sy = 1 - 0.03f * p, ay = 0.9f)
        }
        // Three keys, then a rest.
        ShapeKind.Code -> {
            val s = seg(phase(3.6), 0.0 to 1.0, 0.66 to 1.0, 0.7 to 0.9, 0.74 to 1.0, 0.78 to 0.9, 0.82 to 1.0, 0.86 to 0.9, 0.92 to 1.05, 1.0 to 1.0)
            ShapeMotion(sx = s, sy = s)
        }
        ShapeKind.Flame -> {
            val s = seg(phase(1.9), 0.0 to 1.0, 0.2 to 1.08, 0.4 to 0.96, 0.62 to 1.05, 0.8 to 0.98, 1.0 to 1.0)
            ShapeMotion(sx = 2 - s, sy = s, ay = 0.95f)
        }
        ShapeKind.Cloud -> ShapeMotion(dx = (4 * sin(2 * PI * phase(7.0))).toFloat(), dy = (-2 * sin(PI * phase(5.0))).toFloat())
        ShapeKind.Ghost, ShapeKind.Plane ->
            ShapeMotion(rotation = (5 * sin(2 * PI * phase(5.2))).toFloat(), dy = (-5 * sin(PI * phase(3.8))).toFloat())
        // Shakes, and goes up.
        ShapeKind.Rocket -> {
            val p = phase(3.6)
            ShapeMotion(
                dx = seg(p, 0.0 to 0.0, 0.5 to 0.0, 0.53 to -1.0, 0.56 to 1.0, 0.6 to -1.0, 0.64 to 0.0, 1.0 to 0.0),
                dy = seg(p, 0.0 to 0.0, 0.5 to 0.0, 0.6 to 2.0, 0.76 to -8.0, 1.0 to 0.0),
            )
        }
        ShapeKind.Crown, ShapeKind.Gift, ShapeKind.Cup, ShapeKind.Briefcase -> {
            val p = phase(3.6)
            ShapeMotion(
                sx = seg(p, 0.0 to 1.0, 0.6 to 1.0, 0.68 to 1.06, 0.8 to 0.97, 0.92 to 1.02, 1.0 to 1.0),
                sy = seg(p, 0.0 to 1.0, 0.6 to 1.0, 0.68 to 0.93, 0.8 to 1.05, 0.92 to 0.98, 1.0 to 1.0),
                dy = seg(p, 0.0 to 0.0, 0.68 to 0.0, 0.8 to -5.0, 0.92 to 0.0, 1.0 to 0.0), ay = 0.9f,
            )
        }
        // Off down the road, over a bump, and back.
        ShapeKind.Car -> {
            val p = phase(3.4)
            ShapeMotion(
                dx = seg(p, 0.0 to 0.0, 0.3 to 5.0, 0.56 to 5.0, 0.86 to -3.0, 1.0 to 0.0),
                dy = seg(p, 0.0 to 0.0, 0.12 to 0.0, 0.17 to -3.0, 0.24 to 0.0, 0.7 to 0.0, 0.75 to -2.0, 0.8 to 0.0, 1.0 to 0.0),
                rotation = seg(p, 0.0 to 0.0, 0.12 to -3.0, 0.2 to 3.0, 0.28 to 0.0, 0.68 to 0.0, 0.76 to 2.0, 0.84 to 0.0, 1.0 to 0.0),
            )
        }
        ShapeKind.Palm, ShapeKind.Beach -> ShapeMotion(rotation = (4 * sin(2 * PI * phase(4.4))).toFloat(), ay = 0.92f)
        ShapeKind.Music, ShapeKind.Leaf -> ShapeMotion(rotation = (8 * sin(2 * PI * phase(3.2))).toFloat(), ay = 0.9f)
        ShapeKind.Paw, ShapeKind.Game, ShapeKind.Smile ->
            ShapeMotion(rotation = seg(phase(3.8), 0.0 to 0.0, 0.6 to 0.0, 0.68 to -10.0, 0.78 to 9.0, 0.88 to -5.0, 1.0 to 0.0))
        ShapeKind.Planet -> ShapeMotion(rotation = (7 * sin(2 * PI * phase(6.0))).toFloat(), dy = (-3 * sin(PI * phase(4.4))).toFloat())
        ShapeKind.Gem -> {
            val p = phase(3.6)
            val s = seg(p, 0.0 to 1.0, 0.64 to 1.0, 0.76 to 1.09, 1.0 to 1.0)
            ShapeMotion(sx = s, sy = s, bright = seg(p, 0.0 to 0.0, 0.64 to 0.0, 0.76 to 0.2, 0.92 to 0.0, 1.0 to 0.0))
        }
        ShapeKind.Ball -> {
            val p = phase(1.8)
            val sy = seg(p, 0.0 to 0.93, 0.1 to 1.0, 0.42 to 1.0, 0.48 to 0.92, 0.56 to 1.0, 0.9 to 1.0, 1.0 to 0.93)
            ShapeMotion(sx = 2 - sy, sy = sy, dy = seg(p, 0.0 to 0.0, 0.24 to -9.0, 0.48 to 0.0, 0.6 to -4.0, 0.72 to 0.0, 1.0 to 0.0), ay = 0.95f)
        }
    }
}

/** What's drawn on a pinned chat's card. */
sealed interface CardIcon {
    data class Drawing(val kind: ShapeKind) : CardIcon
    data class Emoji(val emoji: String) : CardIcon

    companion object {
        /**
         * What was picked for a chat. Null when nothing was, or when it's a
         * drawing from a newer version of the app that we don't have.
         */
        fun of(picked: String?): CardIcon? = when {
            picked == null -> null
            picked.any { it.code > 127 } -> Emoji(picked)
            else -> ShapeKind.named(picked)?.let(::Drawing)
        }
    }
}

/**
 * The colours to pick from for a pinned chat's card: all light, as the words
 * on it are dark. The core keeps the id.
 */
enum class CardColour(val id: String, val color: Color) {
    Marigold("marigold", Color(0xFFFFD23F)),
    Peach("peach", Color(0xFFFFB48A)),
    Coral("coral", Color(0xFFFF8F80)),
    Rose("rose", Color(0xFFF4A6D0)),
    Lilac("lilac", Color(0xFFC9BDFF)),
    Blue("blue", Color(0xFFB9D3FF)),
    Teal("teal", Color(0xFF86DCD2)),
    Green("green", Color(0xFF5DC584)),
    Lime("lime", Color(0xFFCBE86B)),
    Sand("sand", Color(0xFFEBDDC3)),
    Graphite("graphite", Color(0xFFD9DCE2));

    companion object {
        /** Null when none was picked, or one from a newer version of the app that we don't have. */
        fun of(id: String?): CardColour? = entries.firstOrNull { it.id == id }
    }
}

/** A [CardIcon] as a sticker: an emoji pops in and moves like our drawings. [still]: neither. */
@Composable
fun CardSticker(icon: CardIcon, modifier: Modifier = Modifier, size: Dp = 58.dp, delayMs: Int = 0, phase: Float = 0f, still: Boolean = false) {
    when (icon) {
        is CardIcon.Drawing -> ShapeSticker(icon.kind, modifier, size, delayMs, phase, still = still || reduceMotion())
        is CardIcon.Emoji -> EmojiSticker(icon.emoji, modifier, size, delayMs, phase, still)
    }
}

@Composable
private fun EmojiSticker(emoji: String, modifier: Modifier, size: Dp, delayMs: Int, phase: Float, still: Boolean) {
    val stays = still || reduceMotion()
    val pop = remember { Animatable(if (stays) 1f else 0f) }
    var time by remember { mutableLongStateOf(0L) }
    LaunchedEffect(Unit) {
        if (stays) return@LaunchedEffect
        launch {
            delay(delayMs.toLong())
            pop.animateTo(1f, spring(dampingRatio = 0.5f, stiffness = Spring.StiffnessLow))
        }
        while (true) withFrameMillis { time = it }
    }
    Box(
        modifier.size(size).clearAndSetSemantics {}.graphicsLayer {
            val p = pop.value
            val t = time / 1000.0 + phase
            alpha = p.coerceIn(0f, 1f)
            transformOrigin = TransformOrigin(0.5f, 1f)
            scaleX = p; scaleY = p
            translationY = (1f - p) * 18.dp.toPx()
            if (!stays) {
                rotationZ = (6 * sin(2 * PI * t / 5.2)).toFloat()
                translationY -= (3 * abs(sin(PI * t / 3.8)) * size.value / 58).toFloat().dp.toPx()
            }
        },
        contentAlignment = Alignment.Center,
    ) {
        // As big as a drawing, whatever text size is set.
        val fontSize = with(LocalDensity.current) { (size * 0.76f).toSp() }
        Text(emoji, fontSize = fontSize, softWrap = false, overflow = TextOverflow.Visible)
    }
}
