import SwiftUI

// Shared expenses: the card in a message's bubble, what's behind it, a chat's
// balances, and the home for all chats. Adding one is in ExpenseForm.swift.
// The Android app has the same (Expenses.kt).

/// "₹1,200", or "₹1,200.50". Without a sign: words say whose it is.
func amountText(_ amount: UInt64, _ currency: String) -> String {
    let digits = Int(currencyDigits(currency: currency))
    var unit = Decimal(1)
    for _ in 0..<digits { unit *= 10 }
    let value = Decimal(amount) / unit
    let whole = digits == 0 || amount % UInt64(NSDecimalNumber(decimal: unit).intValue) == 0
    return value.formatted(.currency(code: currency).presentation(.narrow).precision(.fractionLength(whole ? 0 : digits)))
}

extension MoneyAmount {
    var size: String { amountText(amount.magnitude, currency) }
}

/// What an expense was for. The words are the same in every app.
enum ExpenseKind: String, CaseIterable {
    case food, groceries, travel, stay, home, fun, shopping, health, other

    /// One we don't know is another.
    init(_ category: String) { self = ExpenseKind(rawValue: category) ?? .other }

    var title: String {
        switch self {
        case .food: "Food"
        case .groceries: "Groceries"
        case .travel: "Travel"
        case .stay: "Stay"
        case .home: "Home"
        case .fun: "Fun"
        case .shopping: "Shopping"
        case .health: "Health"
        case .other: "Other"
        }
    }

    var emoji: String {
        switch self {
        case .food: "🍽️"
        case .groceries: "🛒"
        case .travel: "🚕"
        case .stay: "🛏️"
        case .home: "🏠"
        case .fun: "🎟️"
        case .shopping: "🛍️"
        case .health: "💊"
        case .other: "🧾"
        }
    }

    var tint: Color {
        switch self {
        case .food: Palette.tileYellow
        case .groceries, .health: Palette.tileMint
        case .travel: Palette.tileSky
        case .stay, .shopping: Palette.tileLavender
        case .home: Palette.tileApricot
        case .fun: Palette.tilePink
        case .other: Palette.tilePeach
        }
    }
}

/// A category's tile, or money that changed hands.
struct ExpenseTile: View {
    var kind: ExpenseKind?
    var size: CGFloat = 42

    var body: some View {
        Text(kind?.emoji ?? "💸")
            .font(.system(size: size * 0.5))
            .frame(width: size, height: size)
            .background(kind?.tint ?? Palette.tileMint, in: RoundedRectangle(cornerRadius: size / 3, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// The wide button at the end of a sheet.
struct KitBigButton: View {
    let label: String
    var enabled = true
    var working = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Group {
                if working { ProgressView() } else { Text(label) }
            }
            .font(.system(size: 17, weight: .bold))
            .foregroundStyle(enabled ? Palette.ink : Palette.secondary)
            .frame(maxWidth: .infinity, minHeight: 56)
            .background(enabled ? Palette.marigold : Palette.line, in: Capsule())
        }
        .buttonStyle(PressScale())
        .disabled(!enabled || working)
    }
}

extension AppModel {
    /// "You", or what we call them.
    func who(_ username: String) -> String { username == account?.username ? "You" : name(username) }

    /// In the middle of a sentence.
    func whom(_ username: String) -> String { username == account?.username ? "you" : name(username) }

    /// "Maya paid", "Maya and you paid", "3 people paid".
    func whoPaid(_ expense: ExpenseView) -> String {
        let verb = expense.refund ? "got it back" : "paid"
        switch expense.paid.count {
        case 1: return "\(who(expense.paid[0].username)) \(verb)"
        case 2: return "\(who(expense.paid[0].username)) and \(whom(expense.paid[1].username)) \(verb)"
        default: return "\(expense.paid.count) people \(verb)"
        }
    }

    func ourPart(_ expense: ExpenseView) -> String {
        if expense.deleted { return "Deleted" }
        if !expense.isIn { return "You’re not in it" }
        if expense.mine == 0 { return "You’re even" }
        let amount = amountText(expense.mine.magnitude, expense.currency)
        return expense.mine > 0 ? "You get \(amount) back" : "You owe \(amount)"
    }

    func says(_ payment: PaymentView) -> String { "\(who(payment.from)) paid \(whom(payment.to))" }
}

extension PaymentState {
    var title: String {
        switch self {
        case .notConfirmed: "Not confirmed yet"
        case .arrived: "Arrived"
        case .notArrived: "Didn’t arrive, so it doesn’t count"
        case .takenBack: "Taken back"
        }
    }

    var counts: Bool { self == .notConfirmed || self == .arrived }
}

// MARK: - In the chat

/// An expense, a change to one, or a payment in its bubble. A tap shows
/// everything about it.
struct MoneyCard<Foot: View>: View {
    @Environment(AppModel.self) private var model
    let money: MoneyView
    let conversationId: String
    let colors: PollColors
    @ViewBuilder let foot: Foot
    @State private var opened = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 11) {
                ExpenseTile(kind: self.money.expense.map { ExpenseKind($0.category) })
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 16, weight: .semibold))
                        .strikethrough(gone)
                        .lineLimit(2)
                    Text(line).font(.system(size: 13)).opacity(0.75)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(amount)
                    .font(.system(size: 17, weight: .bold))
                    .monospacedDigit()
                    .strikethrough(gone)
                    .fixedSize()
            }
            if let payment = self.money.payment, payment.mayAnswer, payment.state == .notConfirmed, !conversationId.isEmpty {
                HStack(spacing: 8) {
                    answer("It arrived", true, payment, filled: true)
                    answer("It didn’t", false, payment, filled: false)
                }
            }
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(part).font(.system(size: 13.5, weight: .semibold))
                Spacer(minLength: 0)
                foot
            }
        }
        .foregroundStyle(colors.words)
        .frame(width: 272, alignment: .leading)
        .padding(.top, 3)
        .contentShape(Rectangle())
        .onTapGesture { opened = true }
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: "Show details") { opened = true }
        .sheet(isPresented: $opened) { MoneySheet(first: self.money, conversationId: conversationId) }
    }

    private var gone: Bool { money.expense?.deleted ?? (money.payment.map { !$0.state.counts } ?? false) }

    private var title: String {
        if let expense = money.expense { return money.isChange && !expense.deleted ? "\(expense.what) (changed)" : expense.what }
        return money.payment.map { model.says($0) } ?? ""
    }

    private var line: String {
        guard let expense = money.expense else { return "Payment" }
        let ways = expense.owed.count == 1 ? "for \(model.whom(expense.owed[0].username))" : "split \(expense.owed.count) ways"
        return "\(model.whoPaid(expense)), \(ways)"
    }

    private var amount: String {
        if let expense = money.expense { return amountText(expense.amount, expense.currency) }
        return money.payment.map { amountText($0.amount, $0.currency) } ?? ""
    }

    private var part: String { money.expense.map { model.ourPart($0) } ?? money.payment?.state.title ?? "" }

    private func answer(_ label: String, _ arrived: Bool, _ payment: PaymentView, filled: Bool) -> some View {
        Button { Task { await model.confirmPayment(payment.id, in: conversationId, arrived: arrived) } } label: {
            Text(label)
                .font(.system(size: 14.5, weight: .semibold))
                .foregroundStyle(filled ? colors.onOurs : colors.words)
                .frame(maxWidth: .infinity, minHeight: 44)
                .background(filled ? colors.ours : colors.words.opacity(0.09), in: Capsule())
        }
        .buttonStyle(PressScale())
    }
}

/// Everything about an expense or a payment, and what one can do about it.
struct MoneySheet: View {
    @Environment(AppModel.self) private var model
    let first: MoneyView
    let conversationId: String
    /// Leads to its message, from a list.
    var open: (() -> Void)?
    @State private var now: MoneyView?
    @State private var editing = false
    @State private var working = false

    private var id: String { first.expense?.id ?? first.payment?.id ?? "" }
    private var shown: MoneyView { now ?? first }

    var body: some View {
        KitSheet(title: shown.expense == nil ? "Payment" : shown.expense?.refund == true ? "Refund" : "Expense", close: "Done") {
            if let expense = shown.expense { about(expense) }
            if let payment = shown.payment { about(payment) }
            if let open {
                KitCard { KitButton(label: "Show in chat", action: open) }.padding(.top, 4)
            }
        }
        .task(id: model.moneyTurns) {
            guard let list = await model.expenses(in: conversationId) else { return }
            now = list.entries.first { $0.messageId == id }?.money ?? now
        }
        .sheet(isPresented: $editing) {
            ExpenseForm(conversationId: conversationId, editing: shown.expense)
        }
    }

    private func top(_ tile: ExpenseTile, _ title: String, _ amount: String, gone: Bool, under: String) -> some View {
        KitCard(radius: 24, padding: 16) {
            HStack(spacing: 14) {
                tile
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 17, weight: .semibold))
                    Text(under).font(.system(size: 14)).foregroundStyle(Palette.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(amount).font(.display(22)).strikethrough(gone).fixedSize()
            }
            .foregroundStyle(Palette.text)
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder private func about(_ expense: ExpenseView) -> some View {
        let kind = ExpenseKind(expense.category)
        top(ExpenseTile(kind: kind, size: 48), expense.what, amountText(expense.amount, expense.currency), gone: expense.deleted, under: model.ourPart(expense))
        KitLabel(expense.refund ? "Got it back" : "Paid")
        PeopleAmounts(parts: expense.paid, currency: expense.currency)
        KitLabel(expense.refund ? "It was for" : "Split between")
        PeopleAmounts(parts: expense.owed, currency: expense.currency)
        KitCard {
            KitValue("Date", value: Date(ms: expense.dayMs).formatted(date: .abbreviated, time: .omitted))
            KitSeparator()
            KitValue("Category", value: kind.title)
            if !expense.note.isEmpty {
                KitSeparator()
                Text(expense.note)
                    .font(.system(size: 16))
                    .foregroundStyle(Palette.text)
                    .padding(14)
            }
        }
        .padding(.top, 8)
        KitLabel("What happened")
        KitCard {
            ForEach(Array(expense.history.enumerated()), id: \.offset) { i, item in
                if i > 0 { KitSeparator() }
                KitValue(says(item, model), value: amountText(item.amount, item.currency), hint: dayAndTime(item.atMs))
            }
        }
        if expense.mayChange {
            KitCard {
                if expense.deleted {
                    KitButton(label: "Bring it back") { run { await model.restoreExpense(expense.id, in: conversationId) } }
                } else {
                    KitButton(label: "Change it") { editing = true }
                    KitSeparator()
                    KitButton(label: "Delete expense", color: Palette.danger) {
                        run { await model.changeExpense(expense.id, in: conversationId, to: nil) }
                    }
                }
            }
            .disabled(working)
            .padding(.top, 8)
        }
        KitFoot("Whoever added it, and everyone in it, can change it. Each change shows in the chat.")
    }

    private func says(_ item: ExpenseHistory, _ model: AppModel) -> String {
        let who = model.who(item.by)
        switch item.kind {
        case .added: return "\(who) added it"
        case .changed: return "\(who) changed it"
        case .deleted: return "\(who) deleted it"
        case .broughtBack: return "\(who) brought it back"
        }
    }

    @ViewBuilder private func about(_ payment: PaymentView) -> some View {
        top(ExpenseTile(size: 48), model.says(payment), amountText(payment.amount, payment.currency), gone: !payment.state.counts, under: payment.state.title)
        if payment.mayAnswer || payment.mayTakeBack {
            KitCard {
                if payment.mayAnswer {
                    if payment.state != .arrived {
                        KitButton(label: "It arrived") { run { await model.confirmPayment(payment.id, in: conversationId, arrived: true) } }
                    }
                    if payment.state == .notConfirmed { KitSeparator() }
                    if payment.state != .notArrived {
                        KitButton(label: "It didn’t arrive", color: Palette.danger) {
                            run { await model.confirmPayment(payment.id, in: conversationId, arrived: false) }
                        }
                    }
                }
                if payment.mayTakeBack {
                    KitButton(label: "Take it back", color: Palette.danger) { run { await model.takeBackPayment(payment.id, in: conversationId) } }
                }
            }
            .disabled(working)
            .padding(.top, 8)
        }
        KitFoot("Qchat only keeps count. It doesn’t move money, and can’t see whether a payment went through.")
    }

    private func run(_ action: @escaping () async -> Void) {
        working = true
        Task {
            await action()
            working = false
        }
    }
}

/// People with an amount each.
private struct PeopleAmounts: View {
    @Environment(AppModel.self) private var model
    let parts: [ExpensePart]
    let currency: String

    var body: some View {
        KitCard {
            ForEach(parts, id: \.username) { part in
                if part.username != parts.first?.username { KitSeparator() }
                MemberRow(username: part.username, title: model.who(part.username)) {
                    Text(amountText(part.amount, currency)).font(.system(size: 15)).foregroundStyle(Palette.secondary).monospacedDigit()
                }
            }
        }
    }
}

/// Someone, and what goes with them.
struct MemberRow<Trailing: View>: View {
    let username: String
    let title: String
    var hint: String?
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: 12) {
            Avatar(title: username, size: 34)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 16)).foregroundStyle(Palette.text).lineLimit(1)
                if let hint { Text(hint).font(.system(size: 13)).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frame(minHeight: 54)
        .contentShape(Rectangle())
    }
}

/// An amount in green when it comes to us, in red when we owe it.
struct OwedText: View {
    let amounts: [MoneyAmount]
    /// "Settled up", where there's nothing.
    var nothing = "Settled up"
    var gets = "you get"
    var owes = "you owe"

    var body: some View {
        VStack(alignment: .trailing, spacing: 1) {
            if amounts.isEmpty { Text(nothing).font(.system(size: 14)).foregroundStyle(Palette.secondary) }
            ForEach(amounts, id: \.currency) { amount in
                Text(amount.size)
                    .font(.system(size: 15.5, weight: .semibold))
                    .monospacedDigit()
                    .foregroundStyle(amount.amount > 0 ? Kit.okGreen : Palette.danger)
                Text(amount.amount > 0 ? gets : owes).font(.system(size: 12)).foregroundStyle(Palette.secondary)
            }
        }
        .fixedSize()
    }
}

private extension ExpenseList {
    struct Person {
        let username: String
        let isMe: Bool
        var amounts: [MoneyAmount]
    }

    /// Everyone's balances, each person once and us first.
    var people: [Person] {
        var all: [Person] = []
        for balance in balances {
            let amount = MoneyAmount(currency: balance.currency, amount: balance.amount)
            if let i = all.firstIndex(where: { $0.username == balance.username }) {
                all[i].amounts.append(amount)
            } else {
                all.append(Person(username: balance.username, isMe: balance.isMe, amounts: [amount]))
            }
        }
        return all.filter(\.isMe) + all.filter { !$0.isMe }
    }
}

/// A line of a list of expenses.
struct EntryRow: View {
    @Environment(AppModel.self) private var model
    let entry: ExpenseEntry
    /// The chat it's in, among others.
    var chat: String?

    var body: some View {
        let expense = entry.money.expense
        let payment = entry.money.payment
        let gone = expense?.deleted ?? (payment.map { !$0.state.counts } ?? false)
        HStack(spacing: 12) {
            ExpenseTile(kind: expense.map { ExpenseKind($0.category) }, size: 38)
            VStack(alignment: .leading, spacing: 1) {
                Text(expense?.what ?? payment.map { model.says($0) } ?? "")
                    .font(.system(size: 16))
                    .strikethrough(gone)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Text(under(expense, payment)).font(.system(size: 13)).foregroundStyle(Palette.secondary).lineLimit(2).multilineTextAlignment(.leading)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(expense.map { amountText($0.amount, $0.currency) } ?? payment.map { amountText($0.amount, $0.currency) } ?? "")
                .font(.system(size: 15.5, weight: .semibold))
                .monospacedDigit()
                .strikethrough(gone)
                .foregroundStyle(Palette.text)
                .fixedSize()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .frame(minHeight: 56)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private func under(_ expense: ExpenseView?, _ payment: PaymentView?) -> String {
        let what = expense.map { model.ourPart($0) } ?? payment?.state.title ?? ""
        let day = shortTime(expense?.dayMs ?? entry.atMs)
        return [chat, what, day].compactMap { $0 }.joined(separator: " · ")
    }
}

// MARK: - A chat's list

/// What to pay, to whom, and in which chat.
struct Due: Identifiable {
    let conversationId: String
    let other: String
    let iPay: Bool
    let currency: String
    let amount: UInt64

    var id: String { conversationId + other + currency + "\(iPay)" }
}

/// Everyone's balance in a chat, how to settle them, and everything that was
/// added.
struct ChatExpenses: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    @State private var list: ExpenseList?
    @State private var adding = false
    @State private var paying: Due?
    @State private var opened: OpenedEntry?
    @State private var sharingUpi = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let list {
                if model.canAddExpense(in: conversationId) {
                    KitBigButton(label: "Add an expense") { adding = true }.padding(.bottom, 4)
                }
                notes(list)
                if list.balances.isEmpty && list.entries.isEmpty {
                    NothingHere(text: "Nothing here yet. Add what someone paid, and Qchat keeps count of who owes whom.")
                } else {
                    balances(list)
                    if !list.plan.isEmpty { plan(list) }
                    entries(list)
                    totals(list)
                }
                upi(list)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: model.moneyTurns) {
            if let read = await model.expenses(in: conversationId) { list = read }
        }
        .sheet(isPresented: $adding) { ExpenseForm(conversationId: conversationId) }
        .sheet(item: $paying) { due in PaySheet(due: due, upi: list?.upi.first { $0.username == due.other }?.upi) }
        .sheet(item: $opened) { MoneySheet(first: $0.entry.money, conversationId: conversationId) }
        .sheet(isPresented: $sharingUpi) {
            UpiSheet(conversationId: conversationId, now: list?.upi.first { $0.username == model.account?.username }?.upi ?? "")
        }
    }

    @ViewBuilder private func notes(_ list: ExpenseList) -> some View {
        if list.mayLack {
            Note(text: "Some expenses may be missing here. The balances have been asked for, and come once someone’s device is on.")
        }
        if !list.doubts.isEmpty {
            Note(text: "\(list.doubts.map { model.name($0) }.joined(separator: ", ")) \(list.doubts.count == 1 ? "has" : "have") other balances than you. Someone’s list may lack an expense.")
            if let first = list.doubts.first {
                KitCard {
                    KitButton(label: "Take \(model.name(first))’s balances") { Task { await model.askForBalances(of: first, in: conversationId) } }
                }
            }
        }
        if let asker = list.askedBy {
            Note(text: "\(model.name(asker)) has a new key and asks for the balances here. Send them only if you’re sure it’s them.")
            KitCard { KitButton(label: "Send the balances") { Task { await model.sendBalances(in: conversationId) } } }
        }
    }

    @ViewBuilder private func balances(_ list: ExpenseList) -> some View {
        KitLabel("Balances")
        KitCard(radius: 24) {
            if list.balances.isEmpty {
                KitValue(label: "Everyone is settled up") { Image(systemName: "checkmark.circle.fill").foregroundStyle(Kit.okGreen) }
            }
            let people = list.people
            ForEach(people, id: \.username) { person in
                if person.username != people.first?.username { KitSeparator() }
                MemberRow(username: person.username, title: model.who(person.username)) {
                    OwedText(amounts: person.amounts, gets: person.isMe ? "you get" : "gets", owes: person.isMe ? "you owe" : "owes")
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    @ViewBuilder private func plan(_ list: ExpenseList) -> some View {
        KitLabel("To settle up")
        KitCard(radius: 24) {
            // What we can do something about comes first.
            let steps = list.plan.filter { $0.iPay || $0.iGet } + list.plan.filter { !$0.iPay && !$0.iGet }
            ForEach(Array(steps.enumerated()), id: \.offset) { i, step in
                if i > 0 { KitSeparator() }
                MemberRow(
                    username: step.iPay ? step.to : step.from,
                    title: step.iPay ? "Pay \(model.name(step.to))" : step.iGet ? "\(model.name(step.from)) pays you" : "\(model.name(step.from)) pays \(model.name(step.to))",
                    hint: amountText(step.amount, step.currency)
                ) {
                    if step.iPay || step.iGet, model.canSettle(in: conversationId) {
                        SmallPill(label: step.iPay ? "Pay" : "Got it") {
                            paying = Due(conversationId: conversationId, other: step.iPay ? step.to : step.from, iPay: step.iPay, currency: step.currency, amount: step.amount)
                        }
                    }
                }
            }
        }
        if list.people.count > 2 {
            KitFoot("The fewest payments that settle everyone. So you may pay someone who didn’t pay for you.")
        }
    }

    @ViewBuilder private func entries(_ list: ExpenseList) -> some View {
        if !list.entries.isEmpty {
            KitLabel("Expenses and payments")
            KitCard(radius: 24) {
                // Only what's in sight of a long list is made.
                LazyVStack(spacing: 0) {
                    ForEach(list.entries, id: \.messageId) { entry in
                        if entry.messageId != list.entries.first?.messageId { KitSeparator() }
                        Button { opened = OpenedEntry(entry: entry) } label: { EntryRow(entry: entry) }.buttonStyle(.plain)
                    }
                }
            }
        } else {
            KitFoot("These are the balances from before you joined, or before this device had them.")
        }
    }

    @ViewBuilder private func totals(_ list: ExpenseList) -> some View {
        if !list.totals.isEmpty {
            KitLabel("Spent in all")
            KitCard {
                ForEach(list.totals, id: \.currency) { total in
                    if total.currency != list.totals.first?.currency { KitSeparator() }
                    KitValue(signed(total.spent, total.currency), value: "your share \(signed(total.mine, total.currency))")
                }
            }
        }
    }

    private func signed(_ amount: Int64, _ currency: String) -> String {
        (amount < 0 ? "−" : "") + amountText(amount.magnitude, currency)
    }

    @ViewBuilder private func upi(_ list: ExpenseList) -> some View {
        let mine = list.upi.first { $0.username == model.account?.username }?.upi
        KitCard {
            Button { sharingUpi = true } label: {
                KitValue("Your UPI ID here", value: mine ?? "Not shared", hint: "So people in this chat can pay you with a tap")
            }
            .buttonStyle(.plain)
        }
        .padding(.top, 10)
    }
}

/// Something to know about a list.
private struct Note: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 14))
            .foregroundStyle(Color(rgb: 0x5A3E00))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(rgb: 0xFFE3A3), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }
}

struct SmallPill: View {
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 14.5, weight: .bold))
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 16)
                .frame(minWidth: 60, minHeight: 36)
                .background(Palette.marigold, in: Capsule())
                .padding(.vertical, 4)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
    }
}

struct OpenedEntry: Identifiable {
    let entry: ExpenseEntry
    var conversationId = ""
    var id: String { entry.messageId }
}

/// Over the chat: what we owe or get there. A tap shows the whole list.
struct ChatOwes: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    @State private var mine: [MoneyAmount] = []
    @State private var opened = false

    var body: some View {
        // Not a group: with nothing in it, that wouldn't ever look.
        VStack(spacing: 0) {
            if let first = mine.first {
                Button { opened = true } label: {
                    HStack(spacing: 6) {
                        Text("💸").font(.system(size: 12))
                        Text((first.amount > 0 ? "You get " : "You owe ") + mine.map(\.size).joined(separator: ", "))
                            .font(.system(size: 13, weight: .semibold))
                        Image(systemName: "chevron.right").font(.system(size: 10, weight: .bold)).opacity(0.6)
                    }
                    .foregroundStyle(Palette.ink)
                    .padding(.horizontal, 13)
                    .frame(minHeight: 32)
                    .background(Palette.cream, in: Capsule())
                    .padding(.bottom, 4)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressScale())
                .accessibilityHint("Shows this chat’s expenses")
            }
        }
        .frame(maxWidth: .infinity)
        .task(id: model.moneyTurns) {
            guard let list = await model.expenses(in: conversationId) else { return }
            // Each currency by itself; what we owe comes first.
            let all = list.balances.filter(\.isMe).map { MoneyAmount(currency: $0.currency, amount: $0.amount) }
            let owe = all.filter { $0.amount < 0 }
            mine = owe.isEmpty ? all : owe
        }
        .sheet(isPresented: $opened) { ChatExpensesSheet(conversationId: conversationId) }
    }
}

/// A chat's expenses on a sheet, from the chat.
struct ChatExpensesSheet: View {
    let conversationId: String
    var title = "Expenses"

    var body: some View {
        KitSheet(title: title, close: "Done") { ChatExpenses(conversationId: conversationId) }
    }
}

// MARK: - The home for all chats

/// What we get and owe in all chats, with whom, and what happened lately.
struct ExpensesHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    /// Where it was opened from, when it isn't a tab.
    var back: String?
    @State private var home: ExpenseHome?
    @State private var picking = false
    @State private var addingTo: OpenedChat?
    @State private var chat: OpenedChat?
    @State private var person: HomePerson?
    @State private var entry: OpenedEntry?
    @State private var showsSettled = false

    struct OpenedChat: Identifiable {
        let id: String
        var title = ""
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                if let home {
                    content(home)
                    ExpensesTabToggle().padding(.top, 14)
                }
            }
            .padding(.horizontal, 16)
            // Clear of the floating tabs.
            .padding(.bottom, 110)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .background { HomeGround().ignoresSafeArea() }
        .pageHeader {
            HStack {
                if let back {
                    Button { dismiss() } label: {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 21, weight: .semibold))
                            .foregroundStyle(Palette.text)
                            .frame(width: 30, height: 44, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Back to \(back)")
                }
                Text("Expenses").font(.display(34)).displayTracking(34).foregroundStyle(Palette.text).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { picking = true } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 18, weight: .bold))
                        .foregroundStyle(Palette.ink)
                        .frame(width: 46, height: 46)
                        .background(Palette.marigold, in: Circle())
                        .overlay(Circle().strokeBorder(Palette.stampLine, lineWidth: 1.5))
                }
                .buttonStyle(PressScale())
                .accessibilityLabel("Add an expense")
            }
            .padding(.leading, 20)
            .padding(.trailing, 16)
            .padding(.top, 8)
        }
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        .background { if back != nil { PopGesture() } }
        #endif
        .task(id: model.moneyTurns) { if let read = await model.expenseHome() { home = read } }
        .sheet(isPresented: $picking) {
            ChatPicker(title: "Add an expense in…", only: { model.canAddExpense(in: $0.id) }) { id in
                picking = false
                // Once this sheet has gone.
                Task { try? await Task.sleep(for: .milliseconds(350)); addingTo = OpenedChat(id: id) }
            }
        }
        .sheet(item: $addingTo) { ExpenseForm(conversationId: $0.id) }
        .sheet(item: $chat) { ChatExpensesSheet(conversationId: $0.id, title: $0.title) }
        .sheet(item: $person) { PersonSheet(first: $0) }
        .sheet(item: $entry) { item in
            MoneySheet(first: item.entry.money, conversationId: item.conversationId) {
                entry = nil
                model.go(to: Place(conversationId: item.conversationId, thread: nil, message: item.entry.messageId, fromPage: true))
            }
        }
    }

    @ViewBuilder private func content(_ home: ExpenseHome) -> some View {
        if home.chats.isEmpty {
            EmptyState(
                illustration: .chats,
                title: "Who paid for dinner?",
                accent: "dinner?",
                text: "Add what someone paid in a chat, and Qchat keeps count of who owes whom. Only the people in the chat can read it."
            ) {
                Button("Add an expense") { picking = true }.buttonStyle(.marigold)
            }
            .padding(.top, 30)
        } else {
            HStack(spacing: 10) {
                total("You get", home.owedToUs, Kit.okGreen)
                total("You owe", home.weOwe, Palette.danger)
            }
            // Both as tall as the taller one.
            .fixedSize(horizontal: false, vertical: true)
            if !home.people.isEmpty {
                KitLabel("People")
                KitCard(radius: 24) {
                    ForEach(home.people, id: \.username) { one in
                        if one.username != home.people.first?.username { KitSeparator() }
                        Button { person = one } label: {
                            MemberRow(username: one.username, title: model.name(one.username), hint: inChats(one)) { OwedText(amounts: one.amounts) }
                                .accessibilityElement(children: .combine)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            let open = home.chats.filter { !$0.amounts.isEmpty }
            let settled = home.chats.filter(\.amounts.isEmpty)
            if !open.isEmpty { KitLabel("Chats"); chats(open) }
            if !settled.isEmpty {
                Button { withAnimation(.easeOut(duration: 0.2)) { showsSettled.toggle() } } label: {
                    HStack(spacing: 6) {
                        Text("Settled up (\(settled.count))")
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold)).rotationEffect(.degrees(showsSettled ? 180 : 0))
                    }
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .padding(.horizontal, 4)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityValue(showsSettled ? "Shown" : "Hidden")
                if showsSettled { chats(settled) }
            }
            if !home.lately.isEmpty {
                KitLabel("Lately")
                KitCard(radius: 24) {
                    ForEach(Array(home.lately.prefix(20).enumerated()), id: \.element.entry.messageId) { i, item in
                        if i > 0 { KitSeparator() }
                        Button { entry = OpenedEntry(entry: item.entry, conversationId: item.chat.conversationId) } label: {
                            EntryRow(entry: item.entry, chat: title(item.chat))
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        if home.someLocked {
            KitFoot("There are expenses in a locked chat too. Open the chat to see them.")
        }
    }

    private func total(_ label: String, _ amounts: [MoneyAmount], _ colour: Color) -> some View {
        KitCard(radius: 24, padding: 16) {
            Text(label).font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.secondary)
            if amounts.isEmpty {
                Text("Nothing").font(.display(24)).foregroundStyle(Palette.secondary)
            }
            ForEach(amounts, id: \.currency) { amount in
                Text(amount.size).font(.display(24)).foregroundStyle(colour).lineLimit(1).minimumScaleFactor(0.6)
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private func chats(_ chats: [HomeChat]) -> some View {
        KitCard(radius: 24) {
            ForEach(chats, id: \.conversationId) { item in
                if item.conversationId != chats.first?.conversationId { KitSeparator() }
                Button { chat = OpenedChat(id: item.conversationId, title: title(item)) } label: {
                    HStack(spacing: 12) {
                        if let known = model.conversations.first(where: { $0.id == item.conversationId }) { Avatar(chat: known, size: 38, stamp: true) }
                        Text(title(item)).font(.system(size: 16)).foregroundStyle(Palette.text).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                        OwedText(amounts: item.amounts)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .frame(minHeight: 56)
                    .contentShape(Rectangle())
                    .accessibilityElement(children: .combine)
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func title(_ chat: HomeChat) -> String { chat.isGroup ? chat.title : model.name(chat.title) }

    private func inChats(_ person: HomePerson) -> String {
        person.chats.count == 1 ? title(person.chats[0]) : "In \(person.chats.count) chats"
    }
}

extension HomePerson: Identifiable {
    public var id: String { username }
}

/// What's between us and someone, chat by chat, and settling all of it.
private struct PersonSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let first: HomePerson
    @State private var working = false

    var body: some View {
        KitSheet(title: model.name(first.username), close: "Done") {
            KitCard(radius: 24) {
                ForEach(first.chats, id: \.conversationId) { chat in
                    if chat.conversationId != first.chats.first?.conversationId { KitSeparator() }
                    HStack(spacing: 12) {
                        Text(chat.isGroup ? chat.title : "Your 1:1 chat").font(.system(size: 16)).foregroundStyle(Palette.text).frame(maxWidth: .infinity, alignment: .leading)
                        OwedText(amounts: chat.amounts)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .frame(minHeight: 56)
                    .accessibilityElement(children: .combine)
                }
            }
            ForEach(first.amounts, id: \.currency) { amount in
                KitBigButton(label: (amount.amount < 0 ? "I paid " : "I got ") + amount.size, working: working) {
                    working = true
                    Task {
                        if await model.settle(with: first.username, currency: amount.currency) { dismiss() }
                        working = false
                    }
                }
                .padding(.top, 4)
            }
            KitFoot("Records a payment in each of these chats, so all of it is settled. Qchat doesn’t move the money itself.")
        }
    }
}
