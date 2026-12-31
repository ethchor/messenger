package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.ExpenseEntry
import com.qwantarc.messenger.core.ExpenseHome
import com.qwantarc.messenger.core.ExpenseList
import com.qwantarc.messenger.core.ExpensePart
import com.qwantarc.messenger.core.ExpenseView
import com.qwantarc.messenger.core.HistoryKind
import com.qwantarc.messenger.core.HomeChat
import com.qwantarc.messenger.core.HomeEntry
import com.qwantarc.messenger.core.HomePerson
import com.qwantarc.messenger.core.MoneyAmount
import com.qwantarc.messenger.core.MoneyView
import com.qwantarc.messenger.core.PaymentState
import com.qwantarc.messenger.core.PaymentView
import com.qwantarc.messenger.core.currencyDigits
import java.math.BigDecimal
import java.text.NumberFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Currency
import kotlin.math.absoluteValue
import kotlinx.coroutines.launch

// Shared expenses: the card in a message's bubble, what's behind it, a chat's
// balances, and the home for all chats. Adding one is in ExpenseForm.kt. The
// iPhone app has the same (Expenses.swift).

/** "₹1,200", or "₹1,200.50". Without a sign: words say whose it is. */
internal fun amountText(amount: ULong, currency: String): String {
    val digits = currencyDigits(currency).toInt()
    val value = BigDecimal.valueOf(amount.toLong(), digits)
    val whole = value.stripTrailingZeros().scale() <= 0
    return runCatching {
        NumberFormat.getCurrencyInstance().apply {
            this.currency = Currency.getInstance(currency)
            minimumFractionDigits = if (whole) 0 else digits
            maximumFractionDigits = if (whole) 0 else digits
        }.format(value)
    }.getOrElse { "$currency ${value.toPlainString()}" }
}

private val Long.size: ULong get() = absoluteValue.toULong()

internal val MoneyAmount.text: String get() = amountText(amount.size, currency)

/** What an expense was for. The ids are the same in every app. */
internal enum class ExpenseKind(val id: String, val title: String, val emoji: String, val tint: Color) {
    Food("food", "Food", "🍽️", Palette.TileYellow),
    Groceries("groceries", "Groceries", "🛒", Palette.TileMint),
    Travel("travel", "Travel", "🚕", Palette.TileSky),
    Stay("stay", "Stay", "🛏️", Palette.TileLavender),
    Home("home", "Home", "🏠", Palette.TileApricot),
    Fun("fun", "Fun", "🎟️", Palette.TilePink),
    Shopping("shopping", "Shopping", "🛍️", Palette.TileLavender),
    Health("health", "Health", "💊", Palette.TileMint),
    Other("other", "Other", "🧾", Palette.TilePeach);

    companion object {
        /** One we don't know is another. */
        fun of(id: String) = entries.firstOrNull { it.id == id } ?: Other
    }
}

/** A category's tile, or money that changed hands. */
@Composable
internal fun ExpenseTile(kind: ExpenseKind?, size: Int = 42) = Box(
    Modifier.size(size.dp).clip(RoundedCornerShape((size / 3).dp)).background(kind?.tint ?: Palette.TileMint).clearAndSetSemantics {},
    contentAlignment = Alignment.Center,
) { Text(kind?.emoji ?: "💸", fontSize = (size * 0.48f).sp) }

/** What people are called, with us as "You". */
internal class Who(private val profiles: Profiles, val me: String) {
    fun name(username: String) = profiles.nameOf(username)
    fun starts(username: String) = if (username == me) "You" else name(username)
    fun within(username: String) = if (username == me) "you" else name(username)

    /** "Maya paid", "Maya and you paid", "3 people paid". */
    fun paid(expense: ExpenseView): String {
        val verb = if (expense.refund) "got it back" else "paid"
        return when (expense.paid.size) {
            1 -> "${starts(expense.paid[0].username)} $verb"
            2 -> "${starts(expense.paid[0].username)} and ${within(expense.paid[1].username)} $verb"
            else -> "${expense.paid.size} people $verb"
        }
    }

    fun says(payment: PaymentView) = "${starts(payment.from)} paid ${within(payment.to)}"
}

@Composable
internal fun rememberWho(me: String?): Who {
    val profiles = LocalProfiles.current
    return remember(profiles, me) { Who(profiles, me.orEmpty()) }
}

internal val ExpenseView.ourPart: String
    get() = when {
        deleted -> "Deleted"
        !isIn -> "You’re not in it"
        mine == 0L -> "You’re even"
        mine > 0 -> "You get ${amountText(mine.size, currency)} back"
        else -> "You owe ${amountText(mine.size, currency)}"
    }

private val PaymentState.title: String
    get() = when (this) {
        PaymentState.NOT_CONFIRMED -> "Not confirmed yet"
        PaymentState.ARRIVED -> "Arrived"
        PaymentState.NOT_ARRIVED -> "Didn’t arrive, so it doesn’t count"
        PaymentState.TAKEN_BACK -> "Taken back"
    }

private val PaymentState.counts get() = this == PaymentState.NOT_CONFIRMED || this == PaymentState.ARRIVED

private val MoneyView.gone: Boolean get() = expense?.deleted ?: payment?.state?.counts?.not() ?: false
private val MoneyView.id: String get() = expense?.id ?: payment?.id.orEmpty()
private val MoneyView.amount: String
    get() = expense?.let { amountText(it.amount, it.currency) } ?: payment?.let { amountText(it.amount, it.currency) }.orEmpty()

private fun struck(gone: Boolean) = if (gone) TextDecoration.LineThrough else null

/** Nothing is kept in vanish mode, so there are no expenses in it. */
internal val ConversationSummary.takesExpenses: Boolean
    get() = active && !leaving && !blocked && !vanishMode && mayPost

// ---- in the chat ----

/** What one can do with the expenses in a chat. */
internal class MoneyActions(
    /** Our own username. */
    val me: String,
    val open: (MoneyView) -> Unit,
    /** Says whether a payment to us arrived. */
    val answer: (PaymentView, Boolean) -> Unit,
)

/** An expense, a change to one, or a payment in its bubble. */
@Composable
internal fun MoneyCard(
    money: MoneyView,
    colors: PollColors,
    /** Null where it's only looked at. */
    actions: MoneyActions?,
    me: String,
    modifier: Modifier = Modifier,
    foot: @Composable () -> Unit,
) {
    val who = rememberWho(me)
    val expense = money.expense
    val payment = money.payment
    val quiet = colors.words.copy(alpha = 0.75f)
    Column(modifier.width(272.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
            ExpenseTile(expense?.let { ExpenseKind.of(it.category) })
            Column(Modifier.weight(1f)) {
                Text(
                    when {
                        expense != null -> if (money.isChange && !expense.deleted) "${expense.what} (changed)" else expense.what
                        else -> payment?.let(who::says).orEmpty()
                    },
                    color = colors.words, fontSize = 16.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold,
                    textDecoration = struck(money.gone), maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    if (expense == null) "Payment"
                    else "${who.paid(expense)}, " + if (expense.owed.size == 1) "for ${who.within(expense.owed[0].username)}" else "split ${expense.owed.size} ways",
                    color = quiet, fontSize = 13.sp, lineHeight = 17.sp,
                )
            }
            Text(money.amount, color = colors.words, fontSize = 17.sp, fontWeight = FontWeight.Bold, textDecoration = struck(money.gone), maxLines = 1, softWrap = false)
        }
        if (payment != null && payment.mayAnswer && payment.state == PaymentState.NOT_CONFIRMED && actions != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Answer("It arrived", colors.ours, colors.onOurs) { actions.answer(payment, true) }
                Answer("It didn’t", colors.words.copy(alpha = 0.09f), colors.words) { actions.answer(payment, false) }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(expense?.ourPart ?: payment?.state?.title.orEmpty(), color = colors.words, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            foot()
        }
    }
}

@Composable
private fun RowScope.Answer(label: String, ground: Color, words: Color, onClick: () -> Unit) = Box(
    Modifier.weight(1f).height(44.dp).clip(CircleShape).background(ground).clickable(role = Role.Button, onClick = onClick),
    contentAlignment = Alignment.Center,
) { Text(label, color = words, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold) }

// ---- everything about one ----

/** Everything about an expense or a payment, and what one can do about it. [onOpen] leads to its message. */
@Composable
internal fun MoneySheet(first: MoneyView, conversationId: String, state: UiState, model: AppViewModel, onOpen: (() -> Unit)? = null, onDismiss: () -> Unit) {
    val turns by model.moneyTurns.collectAsState()
    var now by remember(first.id) { mutableStateOf(first) }
    var editing by remember { mutableStateOf(false) }
    var working by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(turns) { model.expenses(conversationId)?.entries?.firstOrNull { it.messageId == first.id }?.let { now = it.money } }
    fun run(action: suspend () -> Unit) {
        working = true
        scope.launch {
            action()
            working = false
        }
    }
    val expense = now.expense
    val payment = now.payment
    val who = rememberWho(state.account?.username)
    BottomSheet(if (expense == null) "Payment" else if (expense.refund) "Refund" else "Expense", close = "Done", onDismiss) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            KitPanel(padding = 16.dp) {
                Row(Modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    ExpenseTile(expense?.let { ExpenseKind.of(it.category) }, size = 48)
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(expense?.what ?: payment?.let(who::says).orEmpty(), color = tones().text, fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold)
                        Text(expense?.ourPart ?: payment?.state?.title.orEmpty(), color = tones().secondary, fontSize = 14.sp, lineHeight = 18.sp)
                    }
                    Text(amountInStyle(now.amount), style = amountStyle(22.sp), color = tones().text, textDecoration = struck(now.gone), maxLines = 1, softWrap = false)
                }
            }
            if (expense != null) {
                KitLabel(if (expense.refund) "Got it back" else "Paid")
                PeopleAmounts(expense.paid, expense.currency, who)
                KitLabel(if (expense.refund) "It was for" else "Split between")
                PeopleAmounts(expense.owed, expense.currency, who)
                KitGap()
                KitCard {
                    KitRow("Date") { KitValueText(dayText(expense.dayMs)) }
                    KitRow("Category") { KitValueText(ExpenseKind.of(expense.category).title) }
                    if (expense.note.isNotEmpty()) Text(expense.note, color = tones().text, fontSize = 16.sp, lineHeight = 21.sp, modifier = Modifier.fillMaxWidth().padding(14.dp))
                }
                KitLabel("What happened")
                KitCard {
                    expense.history.forEach { item ->
                        val did = when (item.kind) {
                            HistoryKind.ADDED -> "added it"
                            HistoryKind.CHANGED -> "changed it"
                            HistoryKind.DELETED -> "deleted it"
                            HistoryKind.BROUGHT_BACK -> "brought it back"
                        }
                        KitRow("${who.starts(item.by)} $did", hint = dayAndTime(item.atMs)) { KitValueText(amountText(item.amount, item.currency)) }
                    }
                }
                if (expense.mayChange) {
                    KitGap()
                    KitCard {
                        if (expense.deleted) {
                            KitButton("Bring it back", enabled = !working) { run { model.restoreExpense(conversationId, expense.id) } }
                        } else {
                            KitButton("Change it", enabled = !working) { editing = true }
                            KitButton("Delete expense", color = tones().danger, enabled = !working) { run { model.changeExpense(conversationId, expense.id, null) } }
                        }
                    }
                }
                KitFoot("Whoever added it, and everyone in it, can change it. Each change shows in the chat.")
            }
            if (payment != null) {
                if (payment.mayAnswer || payment.mayTakeBack) KitCard {
                    if (payment.mayAnswer && payment.state != PaymentState.ARRIVED) {
                        KitButton("It arrived", enabled = !working) { run { model.confirmPayment(conversationId, payment.id, true) } }
                    }
                    if (payment.mayAnswer && payment.state != PaymentState.NOT_ARRIVED) {
                        KitButton("It didn’t arrive", color = tones().danger, enabled = !working) { run { model.confirmPayment(conversationId, payment.id, false) } }
                    }
                    if (payment.mayTakeBack) {
                        KitButton("Take it back", color = tones().danger, enabled = !working) { run { model.takeBackPayment(conversationId, payment.id) } }
                    }
                }
                KitFoot("Qchat only keeps count. It doesn’t move money, and can’t see whether a payment went through.")
            }
            if (onOpen != null) KitCard { KitButton("Show in chat", onClick = onOpen) }
        }
    }
    if (editing) ExpenseForm(conversationId, state, model, editing = expense) { editing = false }
}

internal fun dayText(ms: Long): String =
    Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))

/** People with an amount each. */
@Composable
private fun PeopleAmounts(parts: List<ExpensePart>, currency: String, who: Who) = KitCard {
    parts.forEach { part -> PersonLine(part.username, who.starts(part.username)) { KitValueText(amountText(part.amount, currency)) } }
}

/** Someone, and what goes with them. */
@Composable
internal fun PersonLine(username: String, title: String, hint: String? = null, modifier: Modifier = Modifier, end: @Composable RowScope.() -> Unit) = Row(
    modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 14.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    Avatar(username, size = 34)
    Column(Modifier.weight(1f)) {
        Text(title, color = tones().text, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (hint != null) Text(hint, color = tones().secondary, fontSize = 13.sp, lineHeight = 17.sp)
    }
    end()
}

/** An amount in green when it comes to us, in red when we owe it. */
@Composable
internal fun OwedText(amounts: List<MoneyAmount>, gets: String = "you get", owes: String = "you owe") {
    val t = tones()
    Column(horizontalAlignment = Alignment.End) {
        if (amounts.isEmpty()) Text("Settled up", color = t.secondary, fontSize = 14.sp)
        amounts.forEach { amount ->
            Text(amount.text, color = if (amount.amount > 0) t.typing else t.danger, fontSize = 15.5.sp, lineHeight = 19.sp, fontWeight = FontWeight.SemiBold)
            Text(if (amount.amount > 0) gets else owes, color = t.secondary, fontSize = 12.sp, lineHeight = 15.sp)
        }
    }
}

/** A line of a list of expenses; [chat] says which it's in, among others. */
@Composable
private fun EntryLine(entry: ExpenseEntry, who: Who, chat: String? = null, onClick: () -> Unit) {
    val t = tones()
    val expense = entry.money.expense
    val payment = entry.money.payment
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        ExpenseTile(expense?.let { ExpenseKind.of(it.category) }, size = 38)
        Column(Modifier.weight(1f)) {
            Text(expense?.what ?: payment?.let(who::says).orEmpty(), color = t.text, fontSize = 16.sp, textDecoration = struck(entry.money.gone), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                listOfNotNull(chat, expense?.ourPart ?: payment?.state?.title, shortTime(expense?.dayMs ?: entry.atMs)).joinToString(" · "),
                color = t.secondary, fontSize = 13.sp, lineHeight = 17.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
        Text(entry.money.amount, color = t.text, fontSize = 15.5.sp, fontWeight = FontWeight.SemiBold, textDecoration = struck(entry.money.gone), maxLines = 1, softWrap = false)
    }
}

// ---- a chat's list ----

/** What to pay, to whom, and in which chat. */
internal class Due(val conversationId: String, val other: String, val iPay: Boolean, val currency: String, val amount: ULong)

/** Everyone's balance in a chat, how to settle them, and everything that was added. */
@Composable
internal fun ChatExpenses(conversationId: String, state: UiState, model: AppViewModel) {
    val turns by model.moneyTurns.collectAsState()
    var read by remember(conversationId) { mutableStateOf<ExpenseList?>(null) }
    LaunchedEffect(conversationId, turns) { model.expenses(conversationId)?.let { read = it } }
    var adding by remember { mutableStateOf(false) }
    var paying by remember { mutableStateOf<Due?>(null) }
    var opened by remember { mutableStateOf<ExpenseEntry?>(null) }
    var sharingUpi by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val who = rememberWho(state.account?.username)
    val chat = state.conversations.firstOrNull { it.id == conversationId }
    val list = read ?: return

    if (chat?.takesExpenses == true) BigButton("Add an expense", enabled = true) { adding = true }
    if (list.mayLack) KitNote("Some expenses may be missing here. The balances have been asked for, and come once someone’s device is on.")
    list.doubts.firstOrNull()?.let { first ->
        KitNote("${list.doubts.joinToString { who.name(it) }} ${if (list.doubts.size == 1) "has" else "have"} other balances than you. Someone’s list may lack an expense.")
        KitCard { KitButton("Take ${who.name(first)}’s balances") { scope.launch { model.askForBalances(conversationId, first) } } }
    }
    list.askedBy?.let { asker ->
        KitNote("${who.name(asker)} has a new key and asks for the balances here. Send them only if you’re sure it’s them.")
        KitCard { KitButton("Send the balances") { scope.launch { model.sendBalances(conversationId) } } }
    }
    if (list.balances.isEmpty() && list.entries.isEmpty()) {
        Text(
            "Nothing here yet. Add what someone paid, and Qchat keeps count of who owes whom.",
            fontSize = 14.5.sp, lineHeight = 20.sp, color = tones().secondary, textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 30.dp),
        )
    } else {
        KitLabel("Balances")
        KitCard(radius = 24.dp) {
            if (list.balances.isEmpty()) KitRow("Everyone is settled up") { Icon(Glyphs.Checked, contentDescription = null, tint = tones().typing, modifier = Modifier.size(20.dp)) }
            // Each person once, us first.
            list.balances.groupBy { it.username }.entries.sortedBy { it.key != who.me }.forEach { (name, balances) ->
                val mine = name == who.me
                PersonLine(name, who.starts(name), modifier = Modifier.semantics(mergeDescendants = true) {}) {
                    OwedText(balances.map { MoneyAmount(it.currency, it.amount) }, gets = if (mine) "you get" else "gets", owes = if (mine) "you owe" else "owes")
                }
            }
        }
        if (list.plan.isNotEmpty()) {
            KitLabel("To settle up")
            KitCard(radius = 24.dp) {
                // What we can do something about comes first.
                list.plan.sortedBy { !it.iPay && !it.iGet }.forEach { step ->
                    val other = if (step.iPay) step.to else step.from
                    PersonLine(
                        other,
                        when {
                            step.iPay -> "Pay ${who.name(step.to)}"
                            step.iGet -> "${who.name(step.from)} pays you"
                            else -> "${who.name(step.from)} pays ${who.name(step.to)}"
                        },
                        hint = amountText(step.amount, step.currency),
                    ) {
                        if ((step.iPay || step.iGet) && chat != null && chat.active && !chat.leaving && !chat.vanishMode) {
                            SmallPill(if (step.iPay) "Pay" else "Got it") { paying = Due(conversationId, other, step.iPay, step.currency, step.amount) }
                        }
                    }
                }
            }
            if (list.balances.distinctBy { it.username }.size > 2) KitFoot("The fewest payments that settle everyone. So you may pay someone who didn’t pay for you.")
        }
        if (list.entries.isEmpty()) {
            KitFoot("These are the balances from before you joined, or before this device had them.")
        } else {
            // A long list is a slow one to draw at once.
            var most by remember { mutableIntStateOf(60) }
            KitLabel("Expenses and payments")
            KitCard(radius = 24.dp) {
                list.entries.take(most).forEach { entry -> EntryLine(entry, who) { opened = entry } }
                if (list.entries.size > most) KitButton("Show more") { most += 200 }
            }
        }
        if (list.totals.isNotEmpty()) {
            KitLabel("Spent in all")
            KitCard { list.totals.forEach { total -> KitRow(signed(total.spent, total.currency)) { KitValueText("your share ${signed(total.mine, total.currency)}") } } }
        }
    }
    KitGap()
    val myUpi = list.upi.firstOrNull { it.username == who.me }?.upi
    KitCard {
        KitRow("Your UPI ID here", hint = "So people in this chat can pay you with a tap", modifier = Modifier.clickable(role = Role.Button) { sharingUpi = true }) {
            KitValueText(myUpi ?: "Not shared")
        }
    }

    if (adding) ExpenseForm(conversationId, state, model) { adding = false }
    paying?.let { due -> PaySheet(due, list.upi.firstOrNull { it.username == due.other }?.upi, model) { paying = null } }
    opened?.let { MoneySheet(it.money, conversationId, state, model) { opened = null } }
    if (sharingUpi) UpiSheet(conversationId, myUpi.orEmpty(), model) { sharingUpi = false }
}

private fun signed(amount: Long, currency: String) = (if (amount < 0) "−" else "") + amountText(amount.size, currency)

/** Something to know about a list. */
@Composable
private fun KitNote(text: String) = Text(
    text, color = Color(0xFF5A3E00), fontSize = 14.sp, lineHeight = 19.sp,
    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(Color(0xFFFFE3A3)).padding(14.dp),
)

@Composable
private fun SmallPill(label: String, onClick: () -> Unit) = Box(
    Modifier.heightIn(min = 44.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick),
    contentAlignment = Alignment.Center,
) {
    Text(
        label, color = Palette.Ink, fontSize = 14.5.sp, fontWeight = FontWeight.Bold,
        modifier = Modifier.clip(CircleShape).background(Palette.Marigold).padding(horizontal = 16.dp, vertical = 8.dp),
    )
}

/** Under the chat's name: what we owe or get there. A tap shows the whole list. */
@Composable
internal fun ChatOwes(conversationId: String, model: AppViewModel, onOpen: () -> Unit) {
    val turns by model.moneyTurns.collectAsState()
    var mine by remember(conversationId) { mutableStateOf<List<MoneyAmount>>(emptyList()) }
    LaunchedEffect(conversationId, turns) {
        val list = model.expenses(conversationId) ?: return@LaunchedEffect
        // Each currency by itself; what we owe comes first.
        val all = list.balances.filter { it.isMe }.map { MoneyAmount(it.currency, it.amount) }
        mine = all.filter { it.amount < 0 }.ifEmpty { all }
    }
    val first = mine.firstOrNull() ?: return
    Box(Modifier.fillMaxWidth().padding(bottom = 4.dp), contentAlignment = Alignment.Center) {
        Row(
            Modifier.clip(CircleShape).background(Palette.Cream).border(1.dp, tones().line, CircleShape)
                .clickable(onClickLabel = "Show this chat’s expenses", role = Role.Button, onClick = onOpen).padding(horizontal = 13.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text("💸", fontSize = 12.sp, modifier = Modifier.clearAndSetSemantics {})
            Text(
                (if (first.amount > 0) "You get " else "You owe ") + mine.joinToString { it.text },
                color = Palette.Ink, fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.SemiBold,
            )
            Icon(Glyphs.Forward, contentDescription = null, tint = Palette.Ink.copy(alpha = 0.6f), modifier = Modifier.size(11.dp))
        }
    }
}

/** A chat's expenses on a sheet, from the chat. */
@Composable
internal fun ChatExpensesSheet(conversationId: String, title: String, state: UiState, model: AppViewModel, onDismiss: () -> Unit) {
    BottomSheet(title, close = "Done", onDismiss) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            ChatExpenses(conversationId, state, model)
        }
    }
}

// ---- the home for all chats ----

/** What we get and owe in all chats, with whom, and what happened lately. */
@Composable
internal fun ExpensesScreen(state: UiState, model: AppViewModel) {
    val t = tones()
    val turns by model.moneyTurns.collectAsState()
    var read by remember { mutableStateOf<ExpenseHome?>(null) }
    LaunchedEffect(turns) { model.expenseHome()?.let { read = it } }
    val who = rememberWho(state.account?.username)
    var picking by remember { mutableStateOf(false) }
    var addingTo by remember { mutableStateOf<String?>(null) }
    var chat by remember { mutableStateOf<HomeChat?>(null) }
    var person by remember { mutableStateOf<HomePerson?>(null) }
    var entry by remember { mutableStateOf<HomeEntry?>(null) }
    var showsSettled by remember { mutableStateOf(false) }
    fun title(chat: HomeChat) = if (chat.isGroup) chat.title else who.name(chat.title)

    BackHandler(onBack = model::closeExpenses)
    HeaderPage(
        header = {
            Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 20.dp, end = 16.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (!state.expensesTab) {
                    Box(
                        Modifier.offset(x = (-10).dp).size(44.dp).clip(CircleShape).clickable(role = Role.Button, onClick = model::closeExpenses),
                        contentAlignment = Alignment.Center,
                    ) { Icon(Glyphs.Back, contentDescription = "Back", tint = t.text, modifier = Modifier.size(22.dp)) }
                }
                Text("Expenses", style = displayStyle(30.sp), color = t.text, modifier = Modifier.weight(1f).semantics { heading() })
                RoundButton(Glyphs.Plus, "Add an expense", filled = true) { picking = true }
            }
        },
    ) { top ->
        HomeGround(Modifier.matchParentSize())
        val home = read
        if (home != null && home.chats.isEmpty()) {
            EmptyState(
                Illustration.Chats,
                title = "Who paid for dinner?",
                accent = "dinner?",
                text = "Add what someone paid in a chat, and Qchat keeps count of who owes whom. Only the people in the chat can read it." +
                    if (home.someLocked) " There are expenses in a locked chat: open the chat to see them." else "",
                modifier = Modifier.padding(top),
            ) { MarigoldButton("Add an expense") { picking = true } }
            Box(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(start = 16.dp, end = 16.dp, bottom = 90.dp)) { ExpensesTabSwitch(state, model) }
        } else if (home != null) Column(
            Modifier.fillMaxSize().verticalScroll(top.scroll).padding(top).padding(start = 16.dp, end = 16.dp, bottom = 120.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Total("You get", home.owedToUs, t.typing)
                Total("You owe", home.weOwe, t.danger)
            }
            if (home.people.isNotEmpty()) {
                KitLabel("People")
                KitCard(radius = 24.dp) {
                    home.people.forEach { one ->
                        PersonLine(
                            one.username, who.name(one.username),
                            hint = if (one.chats.size == 1) title(one.chats[0]) else "In ${one.chats.size} chats",
                            modifier = Modifier.clickable(role = Role.Button) { person = one },
                        ) { OwedText(one.amounts) }
                    }
                }
            }
            val (settled, open) = home.chats.partition { it.amounts.isEmpty() }
            @Composable
            fun Chats(chats: List<HomeChat>) = KitCard(radius = 24.dp) {
                chats.forEach { item ->
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) { chat = item }.heightIn(min = 56.dp).padding(horizontal = 14.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        state.conversations.firstOrNull { it.id == item.conversationId }?.let { ChatAvatar(it, size = 38, stamp = true) }
                        Text(title(item), color = t.text, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        OwedText(item.amounts)
                    }
                }
            }
            if (open.isNotEmpty()) {
                KitLabel("Chats")
                Chats(open)
            }
            if (settled.isNotEmpty()) {
                Row(
                    Modifier.clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { showsSettled = !showsSettled }
                        .semantics { stateDescription = if (showsSettled) "Shown" else "Hidden" }.heightIn(min = 44.dp).padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("Settled up (${settled.size})", color = t.secondary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    Icon(Glyphs.Down, contentDescription = null, tint = t.secondary, modifier = Modifier.size(13.dp).rotate(if (showsSettled) 180f else 0f))
                }
                if (showsSettled) Chats(settled)
            }
            if (home.lately.isNotEmpty()) {
                KitLabel("Lately")
                KitCard(radius = 24.dp) { home.lately.take(20).forEach { item -> EntryLine(item.entry, who, chat = title(item.chat)) { entry = item } } }
            }
            if (home.someLocked) KitFoot("There are expenses in a locked chat too. Open the chat to see them.")
            Spacer(Modifier.height(6.dp))
            ExpensesTabSwitch(state, model)
        }
    }

    if (picking) PickChatSheet(state, onPick = { picking = false; addingTo = it }) { picking = false }
    addingTo?.let { ExpenseForm(it, state, model) { addingTo = null } }
    chat?.let { ChatExpensesSheet(it.conversationId, title(it), state, model) { chat = null } }
    person?.let { PersonSheet(it, who, model) { person = null } }
    entry?.let { item ->
        MoneySheet(
            item.entry.money, item.chat.conversationId, state, model,
            onOpen = {
                entry = null
                model.go(Destination(item.chat.conversationId, message = item.entry.messageId))
            },
        ) { entry = null }
    }
}

/** Adds Expenses to the tabs, or takes it out: here and in the settings. */
@Composable
internal fun ExpensesTabSwitch(state: UiState, model: AppViewModel) {
    KitCard {
        SwitchRow(
            "Expenses in the tab bar", checked = state.expensesTab,
            supporting = if (state.expensesTab) null else "It's on You, and under + in Chats", onChange = model::setExpensesTab,
        )
    }
}

@Composable
private fun RowScope.Total(label: String, amounts: List<MoneyAmount>, color: Color) {
    val t = tones()
    val shape = RoundedCornerShape(24.dp)
    Column(
        Modifier.weight(1f).fillMaxHeight().clip(shape).background(t.surface).border(1.dp, Kit.cardLine(), shape).padding(16.dp).semantics(mergeDescendants = true) {},
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(label, color = t.secondary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        if (amounts.isEmpty()) Text("Nothing", style = displayStyle(22.sp), color = t.secondary)
        amounts.forEach { Text(amountInStyle(it.text), style = amountStyle(22.sp), color = color) }
    }
}

/** Asks which chat an expense is for. */
@Composable
private fun PickChatSheet(state: UiState, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    var query by remember { mutableStateOf("") }
    val chats = state.conversations.filter { it.takesExpenses && !it.locked && state.profiles.isCalled(it, query.trim()) }
    BottomSheet("Add an expense in…", close = "Cancel", onDismiss) {
        ComposeSearchField(query, { query = it }, placeholder = "Search chats")
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            if (chats.isEmpty()) {
                Text("There’s no chat to add it in.", color = tones().secondary, fontSize = 14.5.sp, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(20.dp))
            } else KitCard(radius = 24.dp) {
                chats.forEach { chat ->
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) { onPick(chat.id) }.padding(horizontal = 14.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        ChatAvatar(chat, size = 40, stamp = true)
                        Text(state.profiles.nameOf(chat), fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = tones().text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        KitChevron()
                    }
                }
            }
        }
    }
}

/** What's between us and someone, chat by chat, and settling all of it. */
@Composable
private fun PersonSheet(person: HomePerson, who: Who, model: AppViewModel, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var working by remember { mutableStateOf(false) }
    BottomSheet(who.name(person.username), close = "Done", onDismiss) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            KitCard(radius = 24.dp) {
                person.chats.forEach { chat -> KitRow(if (chat.isGroup) chat.title else "Your 1:1 chat", modifier = Modifier.semantics(mergeDescendants = true) {}) { OwedText(chat.amounts) } }
            }
            person.amounts.forEach { amount ->
                BigButton((if (amount.amount < 0) "I paid " else "I got ") + amount.text, enabled = true, working = working) {
                    working = true
                    scope.launch {
                        if (model.settleWith(person.username, amount.currency)) onDismiss()
                        working = false
                    }
                }
            }
            KitFoot("Records a payment in each of these chats, so all of it is settled. Qchat doesn’t move the money itself.")
        }
    }
}
