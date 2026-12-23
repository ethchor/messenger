package com.qwantarc.messenger.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.LinkCheck
import kotlinx.coroutines.launch

// Before a link from a message opens. It leaves the app, for a site that
// could be anyone's: so this shows the whole address and what's odd about it
// (opening.rs in the core), and asks. Nothing here calls a link safe: one
// with nothing odd about it can still be a bad one. The iPhone app has the
// same (LinkQuestion.swift).

/** Opens a link once the person agrees, or at once for a site they chose not to be asked about. */
internal val LocalOpenLink = staticCompositionLocalOf<(String) -> Unit> { {} }

/** For a link that's held: shows what can be done with it. */
internal val LocalHoldLink = staticCompositionLocalOf<(String) -> Unit> { {} }

@Composable
internal fun AsksBeforeLinks(model: AppViewModel, content: @Composable () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var asking by remember { mutableStateOf<LinkCheck?>(null) }
    val open: (String) -> Unit = remember(model, context) {
        { link ->
            scope.launch {
                val check = model.checkLink(link)
                if (check?.ask == true) asking = check else if (check != null) openLink(context, link)
            }
        }
    }
    var held by remember { mutableStateOf<LinkCheck?>(null) }
    val hold: (String) -> Unit = remember(model) { { link -> scope.launch { held = model.checkLink(link) } } }
    CompositionLocalProvider(LocalOpenLink provides open, LocalHoldLink provides hold, content = content)
    held?.let { check -> LinkActions(check, onOpen = { held = null; open(check.url) }, onDismiss = { held = null }) }
    asking?.let { check ->
        LinkQuestion(
            check,
            onOpen = { dontAsk ->
                asking = null
                if (dontAsk) model.trustSite(check.url)
                openLink(context, check.url)
            },
            onDismiss = { asking = null },
        )
    }
}

/** What can be done with a link that's held: see where it goes, open it (after the usual question), or copy it. */
@Composable
private fun LinkActions(check: LinkCheck, onOpen: () -> Unit, onDismiss: () -> Unit) {
    val clipboard = LocalClipboardManager.current
    val showToast = LocalShowToast.current
    LinkSheet(onDismiss) {
        KitPanel(radius = 20.dp) { Site(check, copies = false) }
        KitCard {
            ActionRow("Open link", Glyphs.ArrowUpRight, onClick = onOpen)
            ActionRow("Copy link", Glyphs.Copy) {
                clipboard.setText(AnnotatedString(check.url))
                showToast("Link copied")
                onDismiss()
            }
        }
    }
}

/** A card from the bottom, as tall as what's in it. */
@Composable
private fun LinkSheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val t = tones()
    ScreenDialog(onDismiss) {
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f))
                .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }, onClick = onDismiss),
        ) {
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth().clip(RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)).background(t.home)
                    .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }) {}
                    // Scrolls only when it doesn't fit (very large text).
                    .verticalScroll(rememberScrollState())
                    .navigationBarsPadding().padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Box(Modifier.align(Alignment.CenterHorizontally).size(40.dp, 5.dp).clip(CircleShape).background(t.line))
                content()
            }
        }
    }
}

@Composable
private fun LinkQuestion(check: LinkCheck, onOpen: (dontAsk: Boolean) -> Unit, onDismiss: () -> Unit) {
    val t = tones()
    var dontAsk by remember { mutableStateOf(false) }
    LinkSheet(onDismiss) {
        Text(
            if (check.risky) "Careful with this link" else "Open this link?",
            style = displayStyle(24.sp), color = t.text, modifier = Modifier.padding(horizontal = 4.dp).semantics { heading() },
        )
        KitPanel(radius = 20.dp) { Site(check) }
        check.warnings.forEach { warning ->
            Row(Modifier.padding(horizontal = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(
                    Glyphs.Warning, contentDescription = null, tint = if (check.risky) t.danger else Color(0xFFD98E04),
                    modifier = Modifier.padding(top = 1.dp).size(18.dp),
                )
                Text(warning, fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium, color = t.text)
            }
        }
        Text(
            "It opens outside Messenger, and it could be unsafe. Open it only if you trust it.",
            fontSize = 15.sp, lineHeight = 21.sp, color = t.secondary, modifier = Modifier.padding(horizontal = 4.dp),
        )
        if (check.warnings.isEmpty()) {
            KitCard { SwitchRow("Don’t ask again for ${check.siteName}", checked = dontAsk) { dontAsk = it } }
        }
        Row(Modifier.padding(top = 2.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (check.risky) {
                Choice("Open anyway", color = t.danger) { onOpen(false) }
                Choice("Don’t open", main = true, onClick = onDismiss)
            } else {
                Choice("Cancel", color = t.text, onClick = onDismiss)
                Choice("Open", main = true) { onOpen(dontAsk) }
            }
        }
    }
}

@Composable
private fun Site(check: LinkCheck, copies: Boolean = true) {
    val t = tones()
    val clipboard = LocalClipboardManager.current
    var copied by remember { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        SiteTile(check.site, size = 42.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(check.siteName, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
            // The whole address, with its site standing out.
            Text(
                buildAnnotatedString {
                    append(check.scheme)
                    withStyle(SpanStyle(color = t.text, fontWeight = FontWeight.Bold)) { append(check.host) }
                    append(check.page)
                },
                fontSize = 14.sp, lineHeight = 19.sp, color = t.secondary, maxLines = 6, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.semantics { contentDescription = check.url },
            )
        }
        if (copies) IconButton(onClick = { clipboard.setText(AnnotatedString(check.url)); copied = true }, modifier = Modifier.size(36.dp)) {
            Icon(
                if (copied) Glyphs.Checked else Glyphs.Copy, contentDescription = if (copied) "Copied" else "Copy link",
                tint = t.secondary, modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
private fun RowScope.Choice(label: String, main: Boolean = false, color: Color = Palette.Ink, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier.weight(1f).height(54.dp).pressScale(source).clip(CircleShape)
            .then(if (main) Modifier.background(Palette.Marigold) else Modifier.border(1.5.dp, color, CircleShape))
            .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, fontSize = 16.sp, fontWeight = if (main) FontWeight.Bold else FontWeight.SemiBold, color = color)
    }
}

/** On the Privacy page: the sites that open without asking, while there are any. */
@Composable
internal fun TrustedSites(model: AppViewModel) {
    var sites by remember { mutableStateOf(emptyList<String>()) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { sites = model.trustedSites() }
    if (sites.isEmpty()) return
    KitGap()
    KitCard {
        KitButton("Ask before every link again") {
            scope.launch {
                model.askAboutAllSites()
                sites = model.trustedSites()
            }
        }
    }
    val names = if (sites.size < 2) sites.joinToString() else "${sites.dropLast(1).joinToString()} and ${sites.last()}"
    KitFoot("Links to $names open without asking.")
}
