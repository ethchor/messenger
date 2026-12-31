package com.qwantarc.messenger.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.platform.LocalContext
import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.core.PersonProfile

// The look of the app: inks to colour it, papers to put behind chats, and
// drawn avatars (see AvatarArt.kt). The inks are deep, like fountain pen ink,
// so white text reads well on the bubbles you send.

/**
 * The colours to choose from. Yours tints the app, and others see your
 * avatar in it. [light] and [dark] are for lines and buttons in each mode;
 * [darkBubble] is your bubbles in dark mode. Each passes 5:1 or better.
 */
enum class Ink(val id: String, val label: String, val light: Color, val dark: Color, val darkBubble: Color) {
    Marigold("marigold", "Marigold", Color(0xFF7A5600), Color(0xFFFFD23F), Color(0xFFE9BE2E)),
    BlueBlack("blue-black", "Blue-black", Color(0xFF26457E), Color(0xFF9BB4E6), Color(0xFF2E4F8A)),
    Teal("teal", "Teal", Color(0xFF0B6E6E), Color(0xFF6CCFCB), Color(0xFF0F6767)),
    Forest("forest", "Forest", Color(0xFF2D6A39), Color(0xFF8ACF97), Color(0xFF2B6436)),
    Oxblood("oxblood", "Oxblood", Color(0xFF872235), Color(0xFFEE9AAA), Color(0xFF7E2434)),
    Aubergine("aubergine", "Aubergine", Color(0xFF5C3886), Color(0xFFC3A6EC), Color(0xFF583882)),
    Saffron("saffron", "Saffron", Color(0xFF8A5A00), Color(0xFFEDC15A), Color(0xFF7A5100)),
    Sepia("sepia", "Sepia", Color(0xFF6A4A2D), Color(0xFFD9B58F), Color(0xFF684A2E)),
    Graphite("graphite", "Graphite", Color(0xFF3E4550), Color(0xFFC5CBD4), Color(0xFF3D444E)),
    ;

    /** Lines, buttons and links. */
    fun color(dark: Boolean) = if (dark) this.dark else light

    /** A pinned card for someone in this ink: the design's bright colours. */
    val card: Color get() = when (this) {
        Marigold -> Color(0xFFFFD23F)
        BlueBlack -> Color(0xFFB9D3FF)
        Teal -> Color(0xFF9EDCB4)
        Forest -> Color(0xFF5DC584)
        Oxblood -> Color(0xFFF4A6D0)
        Aubergine -> Color(0xFFC9BDFF)
        Saffron -> Color(0xFFFFB48A)
        Sepia -> Color(0xFFFFD9A8)
        Graphite -> Color(0xFFD9DCE2)
    }

    /** What runs into the Q on your card ([BigQ]): the ink at its brightest, a light and a deep one, and one beside them. */
    val flow: List<Color> get() = when (this) {
        Marigold -> listOf(0xFFFFD23F, 0xFFFFE99A, 0xFFFFA629, 0xFFFF8A63)
        BlueBlack -> listOf(0xFF8FB4FF, 0xFFD3E1FF, 0xFF5B86F0, 0xFFB79BFF)
        Teal -> listOf(0xFF63D2BE, 0xFFB9F0E4, 0xFF2BA79A, 0xFF7FC4FF)
        Forest -> listOf(0xFF5DC584, 0xFFB6EFC4, 0xFF2E9E5E, 0xFFD9E36A)
        Oxblood -> listOf(0xFFF28BA6, 0xFFFFD0DB, 0xFFD94F74, 0xFFFFB26B)
        Aubergine -> listOf(0xFFB79BFF, 0xFFE4DAFF, 0xFF8A63E8, 0xFFFF9CCB)
        Saffron -> listOf(0xFFFFB35C, 0xFFFFDFB0, 0xFFF28A2E, 0xFFFF8F7A)
        Sepia -> listOf(0xFFE5B27C, 0xFFF7E2C6, 0xFFC08A50, 0xFFF2C94C)
        Graphite -> listOf(0xFFC5CBD4, 0xFFF1F3F6, 0xFF8F98A6, 0xFF9BB4E6)
    }.map { Color(it) }

    /** The bubbles you send, with [onBubble] text on them. Marigold is bright in both modes, with dark text. */
    fun bubble(dark: Boolean) = when {
        this == Marigold -> if (dark) darkBubble else Color(0xFFFFD23F)
        dark -> darkBubble
        else -> light
    }

    /** Text on your bubbles. */
    val onBubble: Color get() = if (this == Marigold) Palette.Ink else Color.White

    /** A pale wash, behind selected things. */
    fun wash(dark: Boolean) = if (dark) this.dark.copy(alpha = 0.2f) else light.copy(alpha = 0.12f)

    /** The pale circle behind someone's avatar. The same in dark mode, like a photo would be. */
    val pastel: Color
        get() = when (this) {
            Marigold -> Color(0xFFFCEFC6)
            BlueBlack -> Color(0xFFDCE6FA)
            Teal -> Color(0xFFD2F0EC)
            Forest -> Color(0xFFDCF1DA)
            Oxblood -> Color(0xFFF9DDE3)
            Aubergine -> Color(0xFFEADFF8)
            Saffron -> Color(0xFFFCEFC6)
            Sepia -> Color(0xFFF3E6D5)
            Graphite -> Color(0xFFE3E6EB)
        }

    companion object {
        fun byId(id: String?): Ink? = entries.firstOrNull { it.id == id }

        /** A steady ink for someone who hasn't picked one. Marigold is left out, so everyone keeps the ink they had. */
        fun forName(name: String): Ink {
            val inks = entries.filter { it != Marigold }
            return inks[name.sumOf { it.code } % inks.size]
        }
    }
}

/** What goes behind a chat, drawn in the ink. */
sealed class Paper(val id: String, val label: String) {
    data object Plain : Paper("plain", "Plain")
    data object Dots : Paper("dots", "Dots")
    data object Grid : Paper("grid", "Grid")

    /** Lines that move and answer a touch. Stored as "live:<name>". */
    data class Live(val live: LivePaper) : Paper("live:" + live.id, live.title)

    companion object {
        /**
         * Three still papers, then the two that move. Papers that are gone
         * (ruled, doodles, the ink wash, the wallpapers and scenes) don't
         * read back, so chats that had one turn plain.
         */
        val entries: List<Paper> by lazy { listOf(Plain, Dots, Grid) + LivePaper.entries.map { Live(it) } }

        fun byId(id: String?): Paper? = entries.firstOrNull { it.id == id }
    }
}

/** Bubbles from others. Opaque, so chat paper doesn't show through text. */
fun incomingBubble(dark: Boolean) = if (dark) Color(0xFF2A2A2F) else Color(0xFFFFFFFF)

/**
 * This device's choices: the ink, the paper behind chats, and papers picked
 * for single chats. The ink is also shared, through the profile.
 */
class Appearance(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("appearance", Context.MODE_PRIVATE)

    var ink by mutableStateOf(Ink.byId(prefs.getString(KEY_INK, null)) ?: Ink.Marigold)
        private set
    var paper by mutableStateOf(Paper.byId(prefs.getString(KEY_PAPER, null)) ?: Paper.Plain)
        private set
    var chatPapers by mutableStateOf(loadChatPapers())
        private set

    /** Your card on You has your ink in the Q. Otherwise it's black on black. */
    var inkedCard by mutableStateOf(prefs.getBoolean(KEY_INKED_CARD, false))
        private set

    init {
        ThemeSetting.choice = ThemeChoice.byId(prefs.getString(KEY_THEME, null))
    }

    /** Light, dark, or as the system is. */
    val theme: ThemeChoice get() = ThemeSetting.choice

    fun changeTheme(value: ThemeChoice) {
        ThemeSetting.choice = value
        prefs.edit().putString(KEY_THEME, value.id).apply()
    }

    fun changeInk(value: Ink) {
        ink = value
        prefs.edit().putString(KEY_INK, value.id).apply()
    }

    fun changePaper(value: Paper) {
        paper = value
        prefs.edit().putString(KEY_PAPER, value.id).apply()
    }

    fun changeInkedCard(value: Boolean) {
        inkedCard = value
        prefs.edit().putBoolean(KEY_INKED_CARD, value).apply()
    }

    fun paperFor(conversationId: String): Paper = chatPapers[conversationId] ?: paper

    /** A paper for one chat, or null to follow the default. */
    fun changeChatPaper(conversationId: String, value: Paper?) {
        chatPapers = if (value == null) chatPapers - conversationId else chatPapers + (conversationId to value)
        prefs.edit().putStringSet(KEY_CHAT_PAPERS, chatPapers.map { (id, p) -> "$id=${p.id}" }.toSet()).apply()
    }

    /** Back to the start, when the account leaves this device. */
    fun reset() {
        prefs.edit().clear().apply()
        ink = Ink.Marigold
        paper = Paper.Plain
        chatPapers = emptyMap()
        inkedCard = false
        ThemeSetting.choice = ThemeChoice.System
    }

    private fun loadChatPapers(): Map<String, Paper> =
        prefs.getStringSet(KEY_CHAT_PAPERS, emptySet()).orEmpty().mapNotNull { entry ->
            val (id, paperId) = entry.split('=', limit = 2).takeIf { it.size == 2 } ?: return@mapNotNull null
            Paper.byId(paperId)?.let { id to it }
        }.toMap()

    private companion object {
        const val KEY_INK = "ink"
        const val KEY_PAPER = "paper"
        const val KEY_CHAT_PAPERS = "chatPapers"
        const val KEY_THEME = "theme"
        const val KEY_INKED_CARD = "inkedCard"
    }
}

val LocalAppearance = staticCompositionLocalOf<Appearance> { error("MessengerTheme provides the appearance") }

/** Everyone's avatar and ink we know of, by username. */
val LocalProfiles = compositionLocalOf<Map<String, PersonProfile>> { emptyMap() }

/** This account's username, for "you" on maps. */
val LocalMyName = compositionLocalOf<String?> { null }

/** Profile photos on this device, by username. */
val LocalProfilePhotos = compositionLocalOf<Map<String, String>> { emptyMap() }

/** Someone's ink: the one they picked, or a steady one from their name. */
fun inkFor(username: String, profiles: Map<String, PersonProfile>): Ink =
    Ink.byId(profiles[username]?.ink) ?: Ink.forName(username)

/** Forces the dark look, whatever the system's setting: vanish mode does. */
val LocalForceDark = staticCompositionLocalOf { false }

/** Light, dark, or as the system is: You → Chats and appearance → Theme. */
enum class ThemeChoice(val id: String, val label: String) {
    Light("light", "Light"), Dark("dark", "Dark"), System("system", "System");

    companion object {
        fun byId(id: String?): ThemeChoice = entries.firstOrNull { it.id == id } ?: System
    }
}

/** The theme in force, read wherever the app decides light or dark. */
object ThemeSetting {
    var choice by mutableStateOf(ThemeChoice.System)
}

/** Whether to draw dark: the chosen theme, unless something forces it. */
@Composable
fun isDark(): Boolean = LocalForceDark.current || when (ThemeSetting.choice) {
    ThemeChoice.Light -> false
    ThemeChoice.Dark -> true
    ThemeChoice.System -> isSystemInDarkTheme()
}

@Composable
fun MessengerTheme(appearance: Appearance, systemBars: Boolean = true, content: @Composable () -> Unit) {
    val dark = isDark()
    val ink = appearance.ink
    val colors = if (dark) {
        darkColorScheme(
            primary = ink.dark,
            onPrimary = Color(0xFF111318),
            primaryContainer = ink.darkBubble,
            onPrimaryContainer = Color.White,
            secondary = lerp(Color(0xFFC6C8CE), ink.dark, 0.25f),
            surfaceVariant = Color(0xFF2A2A2F),
            // The design's dark ground, with raised near-black cards.
            background = Color(0xFF0F0F11),
            onBackground = Color(0xFFF3F2EE),
            surface = Color(0xFF18181B),
            onSurface = Color(0xFFF3F2EE),
            surfaceContainer = Color(0xFF18181B),
            surfaceContainerHigh = Color(0xFF1F1F23),
            surfaceContainerHighest = Color(0xFF2A2A2F),
            onSurfaceVariant = Color(0xFFA3A1A9),
            outlineVariant = Color(0xFF2A2A2F),
            error = Color(0xFFFF8A7A),
        )
    } else {
        lightColorScheme(
            primary = ink.light,
            onPrimary = Color.White,
            primaryContainer = lerp(Color.White, ink.light, 0.14f),
            onPrimaryContainer = ink.light,
            secondary = lerp(Color(0xFF5B5E66), ink.light, 0.25f),
            surfaceVariant = Color(0xFFF3F1EB),
            // The design's warm ground, with white cards.
            background = Color(0xFFFAF9F6),
            onBackground = Color(0xFF141414),
            surface = Color(0xFFFFFFFF),
            onSurface = Color(0xFF141414),
            surfaceContainer = Color(0xFFFFFFFF),
            surfaceContainerHigh = Color(0xFFFFFFFF),
            surfaceContainerHighest = Color(0xFFF3F1EB),
            onSurfaceVariant = Color(0xFF5F5E66),
            outlineVariant = Color(0xFFE8E6DF),
            error = Color(0xFFB42318),
        )
    }
    // The bars' icons follow the theme: dark icons on the light ground. A
    // screen that sets them itself (the chat) passes systemBars = false.
    val view = androidx.compose.ui.platform.LocalView.current
    if (!view.isInEditMode && systemBars) {
        androidx.compose.runtime.DisposableEffect(dark) {
            val window = (view.context as? android.app.Activity)?.window
            val bars = window?.let { androidx.core.view.WindowCompat.getInsetsController(it, view) }
            val before = bars?.isAppearanceLightStatusBars
            bars?.isAppearanceLightStatusBars = !dark
            bars?.isAppearanceLightNavigationBars = !dark
            onDispose {
                if (before != null) {
                    bars.isAppearanceLightStatusBars = before
                    bars.isAppearanceLightNavigationBars = before
                }
            }
        }
    }
    CompositionLocalProvider(LocalAppearance provides appearance) {
        MaterialTheme(colorScheme = colors, typography = AppTypography, content = content)
    }
}

/** A chat's paper, filling [modifier]. A live one holds [still] as a swatch. */
@Composable
fun PaperBackground(
    paper: Paper,
    ink: Ink,
    modifier: Modifier = Modifier,
    still: Boolean = false,
    touch: LiveTouch? = null,
    pulse: LivePulse? = null,
    /** What the paper is drawn on; the dark sheet unless said. */
    background: Color? = null,
) {
    val dark = isDark()
    val inkColor = ink.color(dark)
    val base = background ?: sheetColor()
    val strength = if (dark) 0.22f else 0.16f
    if (paper is Paper.Live) {
        val own = rememberLiveTouch()
        Box(modifier.background(base)) {
            LivePaperCanvas(paper.live, inkColor, strength, touch ?: own, still = still, pulse = pulse, modifier = Modifier.matchParentSize())
        }
        return
    }
    Canvas(modifier) {
        drawRect(base)
        val line = inkColor.copy(alpha = strength)
        when (paper) {
            Paper.Dots -> {
                val gap = 18.dp.toPx()
                val radius = 1.1.dp.toPx()
                var x = gap / 2
                while (x < size.width) {
                    var y = gap / 2
                    while (y < size.height) {
                        drawCircle(line, radius, Offset(x, y))
                        y += gap
                    }
                    x += gap
                }
            }
            Paper.Grid -> {
                val gap = 22.dp.toPx()
                val width = 0.5.dp.toPx()
                var x = 0f
                while (x < size.width) {
                    drawLine(line, Offset(x, 0f), Offset(x, size.height), width)
                    x += gap
                }
                var y = 0f
                while (y < size.height) {
                    drawLine(line, Offset(0f, y), Offset(size.width, y), width)
                    y += gap
                }
            }
            Paper.Plain, is Paper.Live -> Unit
        }
    }
}

/**
 * A dialog over the whole screen, bars included: a page, or a sheet at the
 * bottom. Left to itself, its window is one status bar too low on Android 15
 * and later, with its end off the screen.
 *
 * [lightTop], [lightBottom]: it's light under that bar, whose icons are dark then.
 */
@Composable
fun ScreenDialog(onDismiss: () -> Unit, lightTop: Boolean = false, lightBottom: Boolean = !isDark(), content: @Composable () -> Unit) {
    androidx.compose.ui.window.Dialog(
        onDismissRequest = onDismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val window = (androidx.compose.ui.platform.LocalView.current.parent as? androidx.compose.ui.window.DialogWindowProvider)?.window
        if (window != null && android.os.Build.VERSION.SDK_INT >= 35) {
            androidx.compose.runtime.DisposableEffect(window) {
                window.attributes = window.attributes.apply {
                    fitInsetsTypes = 0
                    fitInsetsSides = 0
                    layoutInDisplayCutoutMode = android.view.WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                }
                // What has a text field makes room for the keyboard itself.
                @Suppress("DEPRECATION")
                window.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
                onDispose {}
            }
            androidx.compose.runtime.SideEffect {
                androidx.core.view.WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = lightTop
                    isAppearanceLightNavigationBars = lightBottom
                }
            }
        }
        // Without a Surface around it, text would be black, in the dark too.
        androidx.compose.runtime.CompositionLocalProvider(androidx.compose.material3.LocalContentColor provides tones().text) {
            content()
            // The app's own is under this page.
            ToastPill()
        }
    }
}

/** What there is to confirm just now, for the [ToastPill]. */
val LocalToast = compositionLocalOf<String?> { null }

/** Confirmations: a dark pill above the tab bar, or where it would be. */
@Composable
fun ToastPill() {
    val said = LocalToast.current
    val t = tones()
    Box(Modifier.fillMaxSize().navigationBarsPadding().padding(bottom = 96.dp), contentAlignment = Alignment.BottomCenter) {
        AnimatedVisibility(
            visible = said != null,
            enter = fadeIn(tween(200)) + slideInVertically(tween(300)) { it / 2 },
            exit = fadeOut(tween(200)),
        ) {
            var last by remember { mutableStateOf("") }
            said?.let { last = it }
            Text(
                last,
                fontSize = 14.sp, fontWeight = FontWeight.Medium, color = t.home,
                modifier = Modifier.shadow(12.dp, CircleShape).clip(CircleShape).background(t.text)
                    .padding(horizontal = 18.dp, vertical = 11.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}

/**
 * A black page over everything, for a photo or a video: black under the
 * system's bars too, with what's on it between them.
 */
@Composable
fun BlackScreenDialog(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    if (android.os.Build.VERSION.SDK_INT >= 35) {
        ScreenDialog(onDismiss, lightBottom = false) {
            Box(Modifier.fillMaxSize().background(Color.Black).systemBarsPadding()) { content() }
        }
    } else {
        androidx.compose.ui.window.Dialog(
            onDismissRequest = onDismiss,
            properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = true),
        ) {
            BlackDialogWindow()
            content()
        }
    }
}

/** Inside a dialog: a black window, bars included, with light bar icons. */
@Composable
private fun BlackDialogWindow() {
    val window = (androidx.compose.ui.platform.LocalView.current.parent as? androidx.compose.ui.window.DialogWindowProvider)?.window
    androidx.compose.runtime.SideEffect {
        window ?: return@SideEffect
        window.setLayout(android.view.ViewGroup.LayoutParams.MATCH_PARENT, android.view.ViewGroup.LayoutParams.MATCH_PARENT)
        window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(android.graphics.Color.BLACK))
        @Suppress("DEPRECATION")
        window.statusBarColor = android.graphics.Color.BLACK
        @Suppress("DEPRECATION")
        window.navigationBarColor = android.graphics.Color.BLACK
        androidx.core.view.WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }
    }
}
