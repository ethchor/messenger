package com.qwantarc.messenger.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.Normalizer

// Finds a setting by its name or by another word for it: "dark" finds Theme.
// The iPhone app has the same list (SettingsSearch.swift).

/** Where a setting is. */
internal enum class SettingsPlace {
    Profile, Status, Look, Notifications, Keywords, Privacy, Blocked, Security, SafetyNumbers, Devices, Account,
    RecoveryKey, Backup, Invite, Saved, Later, Expenses, ResetIdentity, PrivacyPolicy, Terms, Remove, Delete,
}

/** A page of the settings, as it looks on the first one. */
internal enum class SettingsArea(val title: String, val icon: ImageVector, val tint: Color) {
    You("You", Glyphs.Person, Palette.TileSky),
    Profile("Profile", Glyphs.Person, Palette.TileSky),
    Look("Chats and appearance", Glyphs.Palette, Palette.TileYellow),
    Notifications("Notifications", Glyphs.Bell, Palette.TilePeach),
    Privacy("Privacy", Glyphs.Eye, Palette.TileLavender),
    Security("Security", Glyphs.Lock, Palette.TileMint),
    Devices("Linked devices", Glyphs.Devices, Palette.TileApricot),
    Account("Account", Glyphs.Key, Palette.TileSky),
}

internal class SettingsEntry(
    val title: String,
    val area: SettingsArea,
    val place: SettingsPlace,
    /** What else someone may call it. */
    val words: String = "",
) {
    /** A page of its own, not something on one. */
    val isPage: Boolean get() = title == area.title

    companion object {
        /** Everything there is, in the order of the pages. */
        val all = listOf(
            SettingsEntry("Profile", SettingsArea.Profile, SettingsPlace.Profile, "me edit"),
            SettingsEntry("Profile picture", SettingsArea.Profile, SettingsPlace.Profile, "photo avatar image stamp animal"),
            SettingsEntry("Your colour", SettingsArea.Profile, SettingsPlace.Profile, "color ink"),
            SettingsEntry("Status", SettingsArea.Profile, SettingsPlace.Status, "busy away what are you up to"),
            SettingsEntry("Show my local time", SettingsArea.Profile, SettingsPlace.Profile, "timezone clock hours"),
            SettingsEntry("Chats and appearance", SettingsArea.Look, SettingsPlace.Look, "display design"),
            SettingsEntry("Theme", SettingsArea.Look, SettingsPlace.Look, "dark light night day mode"),
            SettingsEntry("Ink", SettingsArea.Look, SettingsPlace.Look, "colour color bubbles accent"),
            SettingsEntry("Chat paper", SettingsArea.Look, SettingsPlace.Look, "wallpaper background pattern"),
            SettingsEntry("Expenses in the tab bar", SettingsArea.Look, SettingsPlace.Look, "tabs money bottom add remove hide"),
            SettingsEntry("Notifications", SettingsArea.Notifications, SettingsPlace.Notifications, "alerts push sounds delivery google ntfy unifiedpush"),
            SettingsEntry("Show names and messages", SettingsArea.Notifications, SettingsPlace.Notifications, "preview lock screen content hide"),
            SettingsEntry("Keywords", SettingsArea.Notifications, SettingsPlace.Keywords, "mentions words alert groups"),
            SettingsEntry("Privacy", SettingsArea.Privacy, SettingsPlace.Privacy),
            SettingsEntry("Read receipts", SettingsArea.Privacy, SettingsPlace.Privacy, "seen ticks read"),
            SettingsEntry("Typing indicators", SettingsArea.Privacy, SettingsPlace.Privacy, "writing dots"),
            SettingsEntry("Link previews", SettingsArea.Privacy, SettingsPlace.Privacy, "links youtube websites cards"),
            SettingsEntry("Blocked", SettingsArea.Privacy, SettingsPlace.Blocked, "block unblock people"),
            SettingsEntry("Security", SettingsArea.Security, SettingsPlace.Security, "safe"),
            SettingsEntry("App lock", SettingsArea.Security, SettingsPlace.Security, "lock face fingerprint pin pattern password passcode"),
            SettingsEntry("Hide in recent apps", SettingsArea.Security, SettingsPlace.Security, "screenshot app switcher blur"),
            SettingsEntry("Block screenshots and screen sharing", SettingsArea.Security, SettingsPlace.Security, "capture record hide"),
            SettingsEntry("Panic wipe", SettingsArea.Security, SettingsPlace.Security, "erase emergency"),
            SettingsEntry("Safety numbers", SettingsArea.Security, SettingsPlace.SafetyNumbers, "verify encryption compare keys"),
            SettingsEntry("Linked devices", SettingsArea.Devices, SettingsPlace.Devices, "mac computer ipad phone qr scan"),
            SettingsEntry("Claude", SettingsArea.Devices, SettingsPlace.Devices, "connector ai assistant connect"),
            SettingsEntry("Account", SettingsArea.Account, SettingsPlace.Account),
            SettingsEntry("Username", SettingsArea.Account, SettingsPlace.Account, "name handle"),
            SettingsEntry("Recovery key", SettingsArea.Account, SettingsPlace.RecoveryKey, "password sign in new phone"),
            SettingsEntry("Chat backup", SettingsArea.Account, SettingsPlace.Backup, "back up restore history messages reinstall new phone"),
            SettingsEntry("Server", SettingsArea.Account, SettingsPlace.Account, "address host"),
            SettingsEntry("Reset identity", SettingsArea.Account, SettingsPlace.ResetIdentity, "stolen lost device"),
            SettingsEntry("Invite someone", SettingsArea.You, SettingsPlace.Invite, "friend code sign up add people"),
            SettingsEntry("Saved messages", SettingsArea.You, SettingsPlace.Saved, "bookmarks reminders remind kept starred later"),
            SettingsEntry("Messages to send later", SettingsArea.You, SettingsPlace.Later, "scheduled schedule send later waiting timed"),
            SettingsEntry("Expenses", SettingsArea.You, SettingsPlace.Expenses, "money split bills owe paid"),
            SettingsEntry("Privacy policy", SettingsArea.You, SettingsPlace.PrivacyPolicy, "data legal"),
            SettingsEntry("Terms", SettingsArea.You, SettingsPlace.Terms, "rules conditions legal"),
            SettingsEntry("Remove from this device", SettingsArea.You, SettingsPlace.Remove, "log out sign out logout leave"),
            SettingsEntry("Delete account", SettingsArea.You, SettingsPlace.Delete, "close erase"),
        )

        /**
         * What fits every word of [query]: names that start with it first,
         * then names with it, then the rest.
         */
        fun matching(query: String, all: List<SettingsEntry> = this.all): List<SettingsEntry> {
            val asked = parts(query)
            if (asked.isEmpty()) return all
            fun rank(entry: SettingsEntry): Int? {
                val name = parts(entry.title)
                val rest = parts(entry.words) + parts(entry.area.title)
                if (!asked.all { ask -> (name + rest).any { it.startsWith(ask) } }) return null
                if (name.first().startsWith(asked.first())) return 0
                return if (asked.any { ask -> name.any { it.startsWith(ask) } }) 1 else 2
            }
            // Sorting keeps the order of those that rank the same.
            return all.mapNotNull { entry -> rank(entry)?.let { it to entry } }.sortedBy { it.first }.map { it.second }
        }

        private val marks = Regex("\\p{Mn}+")
        private val between = Regex("[^\\p{L}\\p{N}]+")

        private fun parts(text: String): List<String> =
            Normalizer.normalize(text, Normalizer.Form.NFD).replace(marks, "").lowercase().split(between).filter { it.isNotEmpty() }
    }
}

/** The settings that fit what's being looked for, each with the page it's on. */
@Composable
internal fun SettingsResults(query: String, terms: Boolean, backups: Boolean, onOpen: (SettingsPlace) -> Unit) {
    val t = tones()
    // What the server doesn't have isn't there to be found.
    val offered = SettingsEntry.all.filter {
        when (it.place) {
            SettingsPlace.Terms, SettingsPlace.PrivacyPolicy -> terms
            SettingsPlace.Backup -> backups
            else -> true
        }
    }
    val found = SettingsEntry.matching(query, offered)
    if (found.isEmpty()) {
        Text(
            "Nothing here called “${query.trim()}”", color = t.secondary, fontSize = 15.sp, textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(top = 40.dp),
        )
        return
    }
    KitCard(radius = 24.dp, inset = 64.dp) {
        found.forEach { entry ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = 58.dp).clickable(role = Role.Button) { onOpen(entry.place) }.padding(horizontal = 14.dp, vertical = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                IconTile(entry.area.icon, entry.area.tint)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                    Text(entry.title, color = t.text, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                    if (!entry.isPage) Text(entry.area.title, color = t.secondary, fontSize = 12.5.sp)
                }
                KitChevron()
            }
        }
    }
}
