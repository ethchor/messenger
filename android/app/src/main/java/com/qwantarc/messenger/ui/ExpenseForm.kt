package com.qwantarc.messenger.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ExpensePart
import com.qwantarc.messenger.core.ExpenseSplit
import com.qwantarc.messenger.core.ExpenseView
import com.qwantarc.messenger.core.NewExpense
import com.qwantarc.messenger.core.SplitKind
import com.qwantarc.messenger.core.currencyDigits
import com.qwantarc.messenger.core.parseMoney
import com.qwantarc.messenger.core.splitExpense
import java.math.BigDecimal
import java.time.Instant
import java.time.ZoneId
import java.util.Currency
import kotlinx.coroutines.launch

// Adding or changing an expense, and settling up. The iPhone app has the same
// (ExpenseForm.swift).

/** Someone who can be in an expense. */
private data class Sharer(
    val username: String,
    /** They're in it, for an equal split and with something on top. */
    val isIn: Boolean = true,
    /** What was typed for them: an amount, a percentage, shares, or extra. */
    val typed: String = "",
    /** What they paid, when several did. */
    val paid: String = "",
)

private val SplitKind.title: String
    get() = when (this) {
        SplitKind.EQUAL -> "Equally"
        SplitKind.EXACT -> "Amounts"
        SplitKind.PERCENT -> "Percent"
        SplitKind.SHARES -> "Shares"
        SplitKind.EXTRA -> "Extra"
    }

private val SplitKind.hint: String
    get() = when (this) {
        SplitKind.EQUAL -> "Tap whoever isn’t in it."
        SplitKind.EXACT -> "What each has to bear."
        SplitKind.PERCENT -> "They add up to 100%."
        SplitKind.SHARES -> "A couple counts as 2, a child as 0.5."
        SplitKind.EXTRA -> "Equal, and something on top for some."
    }

private val currencies = listOf("INR", "USD", "EUR", "GBP", "AED", "AUD", "CAD", "CHF", "IDR", "JPY", "KWD", "LKR", "MYR", "NPR", "SGD", "THB", "VND")

/** An amount as one would type it. */
private fun typed(amount: ULong, currency: String): String =
    BigDecimal.valueOf(amount.toLong(), currencyDigits(currency).toInt()).let { if (it.stripTrailingZeros().scale() <= 0) it.toBigInteger().toString() else it.toPlainString() }

private fun hundredths(value: ULong) = typed(value, "USD")

private fun List<ExpensePart>.sum() = fold(0uL) { sum, part -> sum + part.amount }

/** An expense as it's written. [editing] is the one to change; [onDone] comes before [onDismiss] once it's added. */
@Composable
internal fun ExpenseForm(
    conversationId: String,
    state: UiState,
    model: AppViewModel,
    editing: ExpenseView? = null,
    onDone: () -> Unit = {},
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val kept = remember { context.getSharedPreferences("expenses", Context.MODE_PRIVATE) }
    val who = rememberWho(state.account?.username)
    var currency by remember { mutableStateOf(editing?.currency ?: kept.getString("currency", null) ?: "INR") }
    var what by remember { mutableStateOf(editing?.what.orEmpty()) }
    var amount by remember { mutableStateOf(editing?.let { typed(it.amount, it.currency) }.orEmpty()) }
    var category by remember { mutableStateOf(editing?.let { ExpenseKind.of(it.category) } ?: ExpenseKind.Food) }
    var refund by remember { mutableStateOf(editing?.refund ?: false) }
    var dayMs by remember { mutableLongStateOf(editing?.dayMs ?: System.currentTimeMillis()) }
    var note by remember { mutableStateOf(editing?.note.orEmpty()) }
    var kind by remember { mutableStateOf(editing?.split?.kind ?: SplitKind.EQUAL) }
    var several by remember { mutableStateOf((editing?.paid?.size ?: 1) > 1) }
    var payer by remember { mutableStateOf(editing?.paid?.singleOrNull()?.username ?: who.me) }
    var people by remember { mutableStateOf<List<Sharer>>(emptyList()) }
    var more by remember { mutableStateOf(editing != null && (editing.note.isNotEmpty() || editing.refund)) }
    var working by remember { mutableStateOf(false) }
    var pickingDay by remember { mutableStateOf(false) }
    var asksToLeave by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val t = tones()

    LaunchedEffect(conversationId) {
        val names = runCatching { model.members(conversationId) }.getOrDefault(emptyList()).map { it.username }.filter { it != who.me }.sortedBy { who.name(it).lowercase() }
        // Someone who left stays in what they were in.
        val were = (editing?.paid.orEmpty() + editing?.owed.orEmpty()).map { it.username }
        people = (listOf(who.me) + names + were).distinct().map { name ->
            if (editing == null) return@map Sharer(name)
            val part = editing.split.parts.firstOrNull { it.username == name }
            Sharer(
                name,
                isIn = part != null,
                typed = part?.amount?.takeIf { it > 0uL }?.let { if (kind == SplitKind.PERCENT || kind == SplitKind.SHARES) hundredths(it) else typed(it, currency) }.orEmpty(),
                paid = if (several) editing.paid.firstOrNull { it.username == name }?.let { typed(it.amount, currency) }.orEmpty() else "",
            )
        }
    }

    fun change(person: Sharer, now: Sharer) {
        people = people.map { if (it.username == person.username) now else it }
    }

    val toggles = kind == SplitKind.EQUAL || kind == SplitKind.EXTRA
    val total = parseMoney(amount, currency)?.takeIf { it > 0uL }
    // What was typed for each, as the split takes it. Null: one isn't a number.
    val split: ExpenseSplit? = run {
        val parts = people.filter { it.isIn || !toggles }.map { person ->
            val text = person.typed.trim()
            val value = when {
                kind == SplitKind.EQUAL || text.isEmpty() -> 0uL
                // Hundredths of a percent, and of a share.
                kind == SplitKind.PERCENT || kind == SplitKind.SHARES -> parseMoney(text, "USD")
                else -> parseMoney(text, currency)
            } ?: return@run null
            ExpensePart(person.username, value)
        }
        ExpenseSplit(kind, parts.filter { toggles || it.amount > 0uL })
    }
    val payments: List<ExpensePart>? = people.filter { it.paid.isNotBlank() }.map { ExpensePart(it.username, parseMoney(it.paid, currency) ?: 0uL) }.filter { it.amount > 0uL }
    val paid = when {
        total == null -> null
        !several -> listOf(ExpensePart(payer, total))
        else -> payments?.takeIf { it.sum() == total }
    }
    val shares = if (total != null && split != null && split.parts.isNotEmpty()) splitExpense(total, split)?.associate { it.username to it.amount } else null

    fun left(sum: ULong, for_: String) = total?.let {
        if (sum < it) "${amountText(it - sum, currency)} left $for_." else "That’s ${amountText(sum - it, currency)} too much."
    }
    val problem = when {
        total == null -> if (amount.isEmpty()) null else "That isn’t an amount."
        several && paid == null -> left(payments.orEmpty().sum(), "to say who paid it")
        shares != null || people.isEmpty() -> null
        split == null -> "One of the parts isn’t a number."
        else -> {
            val sum = split.parts.sum()
            when (kind) {
                SplitKind.EQUAL, SplitKind.SHARES -> "Say who it’s for."
                SplitKind.EXACT -> left(sum, "to split")
                SplitKind.PERCENT -> if (sum < 10_000uL) "${hundredths(10_000uL - sum)}% left to split." else "That’s ${hundredths(sum - 10_000uL)}% too much."
                SplitKind.EXTRA -> if (split.parts.isEmpty()) "Say who it’s for." else "What’s on top is more than the amount."
            }
        }
    }
    val ready = if (what.isBlank() || total == null || paid == null || split == null || shares == null) null
    else NewExpense(what.trim(), currency, total, paid, split, dayMs, refund, category.id, note)

    /** Whether it says what it said before: nothing to tell anyone about. */
    fun unchanged(now: NewExpense): Boolean = editing != null && now.what == editing.what && now.currency == editing.currency &&
        now.amount == editing.amount && now.paid.toSet() == editing.paid.toSet() && now.split.kind == editing.split.kind &&
        now.split.parts.toSet() == editing.split.parts.toSet() && now.dayMs == editing.dayMs && now.refund == editing.refund &&
        category == ExpenseKind.of(editing.category) && now.note == editing.note

    fun save() {
        val now = ready ?: return
        if (unchanged(now)) return onDismiss()
        working = true
        scope.launch {
            val went = if (editing != null) {
                model.changeExpense(conversationId, editing.id, now)
            } else {
                kept.edit().putString("currency", currency).apply()
                model.addExpense(conversationId, now)
            }
            working = false
            if (went) {
                onDone()
                onDismiss()
            }
        }
    }
    // What was typed isn't lost to a tap beside the sheet.
    val leave: () -> Unit = { if (editing == null && (what.isNotBlank() || amount.isNotBlank())) asksToLeave = true else onDismiss() }

    BottomSheet(if (editing == null) "New expense" else "Change expense", close = "Cancel", leave) {
        val focus = remember { FocusRequester() }
        val focusManager = LocalFocusManager.current
        // In the sheet, which has the field to focus.
        LaunchedEffect(Unit) { if (editing == null) focus.requestFocus() }
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            KitCard(radius = 24.dp) {
                TextLine("What was it for?", what, Modifier.focusRequester(focus)) { if (it.length <= 100) what = it }
                Row(Modifier.fillMaxWidth().heightIn(min = 62.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    CurrencyMenu(currency) { currency = it }
                    NumberField(amount, "Amount", Modifier.weight(1f), size = 26, weight = FontWeight.Bold) { amount = it }
                }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ExpenseKind.entries.forEach { item ->
                    ChoiceChip("${item.emoji} ${item.title}", item == category) {
                        category = item
                        focusManager.clearFocus()
                    }
                }
            }
            KitLabel(if (refund) "Who got it back" else "Who paid")
            KitCard {
                if (several) people.forEach { person ->
                    PersonLine(person.username, who.starts(person.username)) {
                        NumberField(person.paid, "Paid by ${who.within(person.username)}", Modifier.width(110.dp)) { change(person, person.copy(paid = it)) }
                    }
                } else {
                    var open by remember { mutableStateOf(false) }
                    Box {
                        PersonLine(payer, who.starts(payer), modifier = Modifier.clickable(onClickLabel = "Pick who paid", role = Role.DropdownList) { open = true }) {
                            Icon(Glyphs.Down, contentDescription = null, tint = t.secondary, modifier = Modifier.size(14.dp))
                        }
                        DropdownMenu(open, { open = false }) {
                            people.forEach { person ->
                                DropdownMenuItem({ Text(who.starts(person.username)) }, onClick = { payer = person.username; open = false })
                            }
                            if (people.size > 1) DropdownMenuItem({ Text("Several people") }, onClick = { several = true; open = false })
                        }
                    }
                }
                if (several) KitButton("One person paid", weight = FontWeight.SemiBold) { several = false }
            }
            KitLabel("Split")
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SplitKind.entries.forEach { item ->
                    ChoiceChip(item.title, item == kind) {
                        // Out of the way of the people.
                        focusManager.clearFocus()
                        if (item != kind) {
                            kind = item
                            people = people.map { it.copy(typed = if (item == SplitKind.SHARES) "1" else "") }
                        }
                    }
                }
            }
            KitCard {
                people.forEach { person ->
                    PersonLine(
                        person.username, who.starts(person.username),
                        hint = if (toggles && !person.isIn) "Not in it" else shares?.get(person.username)?.let { amountText(it, currency) },
                        modifier = if (toggles) Modifier.toggleable(person.isIn, role = Role.Checkbox) { change(person, person.copy(isIn = it)) } else Modifier,
                    ) {
                        if (kind != SplitKind.EQUAL && (person.isIn || !toggles)) {
                            if (kind == SplitKind.EXTRA) Text("+", color = t.secondary, fontSize = 16.sp)
                            NumberField(
                                person.typed, "${kind.title} of ${who.within(person.username)}",
                                Modifier.width(if (kind == SplitKind.PERCENT || kind == SplitKind.SHARES) 64.dp else 100.dp),
                            ) { change(person, person.copy(typed = it)) }
                            if (kind == SplitKind.PERCENT) Text("%", color = t.secondary, fontSize = 16.sp)
                        }
                        if (toggles) PickTick(person.isIn)
                    }
                }
            }
            KitFoot(kind.hint)
            if (more) {
                KitLabel("More")
                KitCard {
                    KitRow("Date", modifier = Modifier.clickable(onClickLabel = "Pick another day", role = Role.Button) { pickingDay = true }) { KitValueText(dayText(dayMs)) }
                    SwitchRow("Refund", refund, supporting = "Money that came back. It counts the other way.") { refund = it }
                    TextLine("Note", note, lines = 5) { if (it.length <= 500) note = it }
                }
            } else {
                KitCard { KitButton("Date, note or refund") { more = true } }
            }
            if ((state.conversations.firstOrNull { it.id == conversationId }?.disappearAfterS ?: 0u) > 0u) {
                KitFoot("Messages disappear in this chat. The expense stays in its list.")
            }
        }
        if (problem != null) Text(problem, color = t.danger, fontSize = 13.5.sp, modifier = Modifier.padding(horizontal = 22.dp).semantics { liveRegion = LiveRegionMode.Polite })
        BigButton(
            if (editing != null) "Save" else if (refund) "Add refund" else "Add expense",
            enabled = ready != null, working = working, modifier = Modifier.padding(horizontal = 16.dp),
        ) { save() }
    }

    if (pickingDay) {
        val zone = ZoneId.systemDefault()
        PickDay(Instant.ofEpochMilli(dayMs).atZone(zone).toLocalDate(), past = true, onDismiss = { pickingDay = false }) { day ->
            dayMs = day.atTime(12, 0).atZone(zone).toInstant().toEpochMilli()
        }
    }
    if (asksToLeave) AlertDialog(
        onDismissRequest = { asksToLeave = false },
        title = { Text("Leave this expense?") },
        text = { Text("What you typed isn’t kept.") },
        confirmButton = { TextButton(onClick = { asksToLeave = false; onDismiss() }) { Text("Leave") } },
        dismissButton = { TextButton(onClick = { asksToLeave = false }) { Text("Keep writing") } },
    )
}

@Composable
private fun CurrencyMenu(currency: String, onPick: (String) -> Unit) {
    val t = tones()
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.clip(CircleShape).background(t.ground).clickable(role = Role.DropdownList) { open = true }
                .semantics(mergeDescendants = true) { contentDescription = "Currency" }.heightIn(min = 40.dp).padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(currency, color = t.text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            Icon(Glyphs.Down, contentDescription = null, tint = t.text, modifier = Modifier.size(11.dp))
        }
        DropdownMenu(open, { open = false }) {
            (listOf(currency) + currencies).distinct().sortedBy { currencies.indexOf(it) }.forEach { code ->
                val name = remember(code) { runCatching { Currency.getInstance(code).displayName }.getOrDefault("") }
                DropdownMenuItem({ Text("$code  $name") }, onClick = { onPick(code); open = false })
            }
        }
    }
}

@Composable
private fun TextLine(hint: String, value: String, modifier: Modifier = Modifier, lines: Int = 1, onChange: (String) -> Unit) {
    val t = tones()
    Box(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 14.dp, vertical = 14.dp), contentAlignment = Alignment.CenterStart) {
        if (value.isEmpty()) Text(hint, color = t.secondary, fontSize = 17.sp, modifier = Modifier.clearAndSetSemantics {})
        BasicTextField(
            value, onChange, singleLine = lines == 1, maxLines = lines,
            textStyle = TextStyle(fontFamily = TextFont, color = t.text, fontSize = 17.sp),
            cursorBrush = SolidColor(t.text),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = if (lines == 1) ImeAction.Next else ImeAction.Default),
            modifier = modifier.fillMaxWidth().semantics { contentDescription = hint },
        )
    }
}

/** A number to type, on the right. Typing replaces what's there when it's tapped. */
@Composable
private fun NumberField(text: String, label: String, modifier: Modifier = Modifier, size: Int = 16, weight: FontWeight = FontWeight.SemiBold, onChange: (String) -> Unit) {
    val t = tones()
    var value by remember { mutableStateOf(TextFieldValue(text)) }
    // Set from outside, such as by another kind of split.
    if (value.text != text) value = TextFieldValue(text, TextRange(text.length))
    var focused by remember { mutableStateOf(false) }
    LaunchedEffect(focused) { if (focused) value = value.copy(selection = TextRange(0, value.text.length)) }
    val style = TextStyle(fontFamily = TextFont, color = t.text, fontSize = size.sp, fontWeight = weight, textAlign = TextAlign.End)
    BasicTextField(
        value,
        onValueChange = {
            value = it
            if (it.text != text) onChange(it.text)
        },
        singleLine = true,
        textStyle = style,
        cursorBrush = SolidColor(t.text),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
        modifier = modifier.onFocusChanged { focused = it.isFocused }.semantics { contentDescription = label },
        decorationBox = { field ->
            Box(Modifier.heightIn(min = 44.dp), contentAlignment = Alignment.CenterEnd) {
                if (value.text.isEmpty()) Text("0", style = style, color = t.secondary.copy(alpha = 0.6f), modifier = Modifier.clearAndSetSemantics {})
                field()
            }
        },
    )
}

@Composable
private fun ChoiceChip(title: String, on: Boolean, onClick: () -> Unit) {
    val t = tones()
    Box(
        Modifier.height(40.dp).clip(CircleShape).background(if (on) t.text else t.surface).border(1.dp, if (on) t.text else t.line, CircleShape)
            .selectable(on, role = Role.RadioButton, onClick = onClick).padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) { Text(title, color = if (on) t.home else t.text, fontSize = 14.5.sp, fontWeight = FontWeight.Medium, maxLines = 1, softWrap = false) }
}

/** Paying someone back, or saying that they paid us. [upi] is where they said they can be paid. */
@Composable
internal fun PaySheet(due: Due, upi: String?, model: AppViewModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val name = LocalProfiles.current.nameOf(due.other)
    var amount by remember { mutableStateOf(typed(due.amount, due.currency)) }
    var working by remember { mutableStateOf(false) }
    // What came of a tap. A toast would be behind the sheet.
    var said by remember { mutableStateOf<String?>(null) }
    val value = parseMoney(amount, due.currency)?.takeIf { it > 0uL }
    BottomSheet(if (due.iPay) "Pay $name" else "$name paid you", close = "Cancel", onDismiss) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            KitCard(radius = 24.dp) {
                Row(Modifier.fillMaxWidth().heightIn(min = 62.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(due.currency, color = tones().secondary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                    NumberField(amount, "Amount", Modifier.weight(1f), size = 26, weight = FontWeight.Bold) { amount = it }
                }
            }
            if (upi != null && due.iPay && due.currency == "INR") {
                KitLabel("With UPI")
                KitCard(radius = 24.dp) {
                    KitButton("Open a payment app", weight = FontWeight.SemiBold, enabled = value != null) {
                        val link = Uri.Builder().scheme("upi").authority("pay")
                            .appendQueryParameter("pa", upi).appendQueryParameter("pn", name)
                            .appendQueryParameter("am", typed(value ?: 0uL, "INR")).appendQueryParameter("cu", "INR").build()
                        try {
                            context.startActivity(Intent(Intent.ACTION_VIEW, link))
                        } catch (_: ActivityNotFoundException) {
                            said = "No app here can pay by UPI. Copy the ID instead."
                        }
                    }
                    KitRow("Copy the UPI ID", modifier = Modifier.clickable(role = Role.Button) {
                        clipboard.setText(AnnotatedString(upi))
                        said = "Copied"
                    }) { KitValueText(upi) }
                }
                said?.let { KitFoot(it) }
            }
            BigButton((if (due.iPay) "I paid " else "I got ") + value?.let { amountText(it, due.currency) }.orEmpty(), enabled = value != null, working = working) {
                working = true
                scope.launch {
                    if (model.recordPayment(due.conversationId, due.other, due.iPay, due.currency, value ?: 0uL)) onDismiss()
                    working = false
                }
            }
            KitFoot(
                if (due.iPay) "This only writes it down, once you’ve paid. $name can say whether it arrived."
                else "This writes down that you got it. It counts as arrived.",
            )
        }
    }
}

/** Where we can be paid, for the people in a chat. */
@Composable
internal fun UpiSheet(conversationId: String, now: String, model: AppViewModel, onDismiss: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    var upi by remember { mutableStateOf(now) }
    var working by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { if (now.isEmpty()) model.lastUpi()?.let { if (upi.isEmpty()) upi = it } }
    BottomSheet("Your UPI ID", close = "Cancel", onDismiss) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            KitCard {
                Box(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(14.dp), contentAlignment = Alignment.CenterStart) {
                    if (upi.isEmpty()) Text("name@bank", color = t.secondary, fontSize = 16.sp, modifier = Modifier.clearAndSetSemantics {})
                    BasicTextField(
                        upi, { upi = it }, singleLine = true,
                        textStyle = TextStyle(fontFamily = TextFont, color = t.text, fontSize = 16.sp),
                        cursorBrush = SolidColor(t.text),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email, imeAction = ImeAction.Done),
                        modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Your UPI ID" },
                    )
                }
            }
            KitFoot("Everyone in this chat sees it, and keeps it. It often has your phone number in it.")
            BigButton(if (upi.isBlank() && now.isNotEmpty()) "Stop sharing" else "Share in this chat", enabled = upi.trim() != now, working = working) {
                working = true
                scope.launch {
                    if (model.shareUpi(conversationId, upi.trim())) onDismiss()
                    working = false
                }
            }
        }
    }
}
