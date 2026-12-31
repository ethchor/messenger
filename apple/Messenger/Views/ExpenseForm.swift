import CoreImage.CIFilterBuiltins
import SwiftUI

// Adding or changing an expense, and settling up. The Android app has the
// same (ExpenseForm.kt).

/// Someone who can be in an expense.
private struct Sharer: Identifiable, Equatable {
    let username: String
    /// They're in it, for an equal split and with something on top.
    var isIn = true
    /// What was typed for them: an amount, a percentage, shares, or extra.
    var typed = ""
    /// What they paid, when several did.
    var paid = ""

    var id: String { username }
}

private extension SplitKind {
    static let all: [SplitKind] = [.equal, .exact, .percent, .shares, .extra]

    var title: String {
        switch self {
        case .equal: "Equally"
        case .exact: "Amounts"
        case .percent: "Percent"
        case .shares: "Shares"
        case .extra: "Extra"
        }
    }

    var hint: String {
        switch self {
        case .equal: "Tap whoever isn’t in it."
        case .exact: "What each has to bear."
        case .percent: "They add up to 100%."
        case .shares: "A couple counts as 2, a child as 0.5."
        case .extra: "Equal, and something on top for some."
        }
    }
}

/// An expense as it's written.
struct ExpenseForm: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let conversationId: String
    /// The one to change.
    let editing: ExpenseView?
    /// Once it's added.
    var done: () -> Void = {}

    @State private var what: String
    @State private var amount: String
    @State private var currency: String
    @State private var category: ExpenseKind
    @State private var refund: Bool
    @State private var day: Date
    @State private var note: String
    @State private var kind: SplitKind
    @State private var people: [Sharer] = []
    /// Who paid; nil when several did.
    @State private var payer: String?
    @State private var several: Bool
    @State private var more: Bool
    @State private var working = false
    @FocusState private var focus: Field?

    private enum Field: Hashable { case what, amount, note, paid(String), part(String) }

    private static let lastCurrency = "expense.currency"
    private static let currencies = ["INR", "USD", "EUR", "GBP", "AED", "AUD", "CAD", "CHF", "IDR", "JPY", "KWD", "LKR", "MYR", "NPR", "SGD", "THB", "VND"]

    init(conversationId: String, editing: ExpenseView? = nil, done: @escaping () -> Void = {}) {
        self.conversationId = conversationId
        self.editing = editing
        self.done = done
        let currency = editing?.currency ?? UserDefaults.standard.string(forKey: Self.lastCurrency) ?? "INR"
        _what = State(initialValue: editing?.what ?? "")
        _amount = State(initialValue: editing.map { typed($0.amount, currency) } ?? "")
        _currency = State(initialValue: currency)
        _category = State(initialValue: ExpenseKind(editing?.category ?? "food"))
        _refund = State(initialValue: editing?.refund ?? false)
        _day = State(initialValue: editing.map { Date(ms: $0.dayMs) } ?? .now)
        _note = State(initialValue: editing?.note ?? "")
        _kind = State(initialValue: editing?.split.kind ?? .equal)
        _payer = State(initialValue: editing?.paid.count == 1 ? editing?.paid.first?.username : nil)
        _several = State(initialValue: (editing?.paid.count ?? 1) > 1)
        _more = State(initialValue: editing.map { !$0.note.isEmpty || $0.refund } ?? false)
    }

    private var total: UInt64? { parseMoney(typed: amount, currency: currency).flatMap { $0 > 0 ? $0 : nil } }

    /// What was typed for someone, as the split takes it.
    private func value(of person: Sharer) -> UInt64? {
        let text = person.typed.trimmingCharacters(in: .whitespaces)
        switch kind {
        case .equal: return 0
        case .exact, .extra: return text.isEmpty ? 0 : parseMoney(typed: text, currency: currency)
        // Hundredths of a percent, and of a share.
        case .percent, .shares: return text.isEmpty ? 0 : parseMoney(typed: text, currency: "USD")
        }
    }

    private var split: ExpenseSplit? {
        var parts: [ExpensePart] = []
        for person in people where person.isIn || (kind != .equal && kind != .extra) {
            guard let value = value(of: person) else { return nil }
            if value > 0 || kind == .equal || kind == .extra { parts.append(ExpensePart(username: person.username, amount: value)) }
        }
        return ExpenseSplit(kind: kind, parts: parts)
    }

    private var paid: [ExpensePart]? {
        guard let total else { return nil }
        if !several { return payer.map { [ExpensePart(username: $0, amount: total)] } }
        var parts: [ExpensePart] = []
        for person in people where !person.paid.isEmpty {
            guard let value = parseMoney(typed: person.paid, currency: currency) else { return nil }
            if value > 0 { parts.append(ExpensePart(username: person.username, amount: value)) }
        }
        return parts.reduce(0) { $0 + $1.amount } == total ? parts : nil
    }

    private var shares: [String: UInt64]? {
        guard let total, let split, !split.parts.isEmpty, let parts = splitExpense(amount: total, split: split) else { return nil }
        return Dictionary(parts.map { ($0.username, $0.amount) }) { first, _ in first }
    }

    /// What's still wrong, once there's an amount.
    private var problem: String? {
        guard let total else { return amount.isEmpty ? nil : "That isn’t an amount." }
        if several, paid == nil {
            let sum = people.compactMap { parseMoney(typed: $0.paid, currency: currency) }.reduce(0, +)
            return left(total, sum, "to say who paid it")
        }
        guard shares == nil else { return nil }
        guard let split else { return "One of the parts isn’t a number." }
        let sum = split.parts.reduce(0) { $0 + $1.amount }
        switch kind {
        case .equal, .shares: return "Say who it’s for."
        case .exact: return left(total, sum, "to split")
        case .percent: return sum < 10_000 ? "\(hundredths(10_000 - sum))% left to split." : "That’s \(hundredths(sum - 10_000))% too much."
        case .extra: return split.parts.isEmpty ? "Say who it’s for." : "What’s on top is more than the amount."
        }
    }

    private func left(_ total: UInt64, _ sum: UInt64, _ what: String) -> String {
        sum < total ? "\(amountText(total - sum, currency)) left \(what)." : "That’s \(amountText(sum - total, currency)) too much."
    }

    private var ready: NewExpense? {
        let name = what.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, let total, let paid, let split, shares != nil else { return nil }
        return NewExpense(
            what: name, currency: currency, amount: total, paid: paid, split: split,
            dayMs: day.ms, refund: refund, category: category.rawValue, note: note
        )
    }

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text(editing == nil ? "New expense" : "Change expense").font(.display(22)).foregroundStyle(Palette.text).accessibilityAddTraits(.isHeader)
                Spacer()
                Button("Cancel") { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 20)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    main
                    kinds
                    payers
                    parts
                    extras
                }
                .padding(.horizontal, 16)
            }
            .scrollDismissesKeyboard(.interactively)
            if let problem {
                Text(problem).font(.system(size: 13.5)).foregroundStyle(Palette.danger).padding(.horizontal, 20)
            }
            KitBigButton(label: editing == nil ? (refund ? "Add refund" : "Add expense") : "Save", enabled: ready != nil, working: working, action: save)
                .keyboardShortcut(.return, modifiers: .command)
                .padding(.horizontal, 16)
        }
        .padding(.top, 20)
        .padding(.bottom, Kit.sheetEnd)
        .designFields()
        .task { await load() }
        // What was typed isn’t lost to a swipe.
        .interactiveDismissDisabled(working || !what.isEmpty || !amount.isEmpty)
        .fittedSheet()
    }

    private var main: some View {
        KitCard(radius: 24) {
            TextField("What was it for?", text: $what)
                .font(.system(size: 17, weight: .medium))
                .focused($focus, equals: .what)
                .submitLabel(.next)
                .onSubmit { focus = .amount }
                .onChange(of: what) { if what.count > 100 { what = String(what.prefix(100)) } }
                .padding(.horizontal, 14)
                .frame(minHeight: 54)
            KitSeparator()
            HStack(spacing: 10) {
                Menu {
                    Picker("Currency", selection: $currency) {
                        ForEach(known, id: \.self) { code in
                            Text("\(code)  \(Locale.current.localizedString(forCurrencyCode: code) ?? "")").tag(code)
                        }
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text(currency).font(.system(size: 15, weight: .semibold))
                        Image(systemName: "chevron.down").font(.system(size: 10, weight: .bold))
                    }
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 36)
                    .background(Palette.ground, in: Capsule())
                    .contentShape(Rectangle())
                }
                .fixedSize()
                .accessibilityLabel("Currency")
                .accessibilityValue(currency)
                NumberField("0", text: $amount, size: 26, weight: .bold)
                    .focused($focus, equals: .amount)
                    .accessibilityLabel("Amount")
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 62)
        }
        .foregroundStyle(Palette.text)
    }

    private var known: [String] { Self.currencies.contains(currency) ? Self.currencies : [currency] + Self.currencies }

    private var kinds: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(ExpenseKind.allCases, id: \.self) { item in
                    ChoiceChip(title: "\(item.emoji) \(item.title)", on: category == item) {
                        category = item
                        focus = nil
                    }
                }
            }
            .padding(.horizontal, 16)
        }
        .padding(.horizontal, -16)
        .padding(.top, 4)
    }

    @ViewBuilder private var payers: some View {
        KitLabel(refund ? "Who got it back" : "Who paid")
        KitCard {
            if several {
                ForEach(people) { person in
                    if person != people.first { KitSeparator() }
                    MemberRow(username: person.username, title: model.who(person.username)) {
                        NumberField("0", text: binding(person, \.paid))
                            .focused($focus, equals: .paid(person.username))
                            .accessibilityLabel("Paid by \(model.whom(person.username))")
                            .frame(width: 100)
                    }
                }
            } else {
                Menu {
                    ForEach(people) { person in
                        Button(model.who(person.username)) { payer = person.username }
                    }
                    if people.count > 1 {
                        Divider()
                        Button("Several people") { several = true }
                    }
                } label: {
                    if let payer {
                        MemberRow(username: payer, title: model.who(payer)) {
                            Image(systemName: "chevron.up.chevron.down").font(.system(size: 12, weight: .semibold)).foregroundStyle(Palette.secondary)
                        }
                    } else {
                        Color.clear.frame(height: 54)
                    }
                }
                .buttonStyle(.plain)
            }
        }
        if several {
            Button("One person paid") {
                several = false
                payer = payer ?? model.account?.username
            }
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(Palette.text)
            .buttonStyle(.plain)
            .padding(.horizontal, 6)
            .frame(minHeight: 36)
        }
    }

    @ViewBuilder private var parts: some View {
        KitLabel("Split")
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(SplitKind.all, id: \.self) { item in
                    ChoiceChip(title: item.title, on: kind == item) {
                        // Out of the way of the people.
                        focus = nil
                        guard kind != item else { return }
                        kind = item
                        for i in people.indices { people[i].typed = item == .shares ? "1" : "" }
                    }
                }
            }
            .padding(.horizontal, 16)
        }
        .padding(.horizontal, -16)
        KitCard {
            ForEach(people) { person in
                if person != people.first { KitSeparator() }
                sharer(person)
            }
        }
        KitFoot(kind.hint)
    }

    @ViewBuilder private func sharer(_ person: Sharer) -> some View {
        let toggles = kind == .equal || kind == .extra
        let share = shares?[person.username]
        let row = MemberRow(
            username: person.username,
            title: model.who(person.username),
            hint: toggles && !person.isIn ? "Not in it" : share.map { amountText($0, currency) }
        ) {
            if kind != .equal, person.isIn || !toggles {
                HStack(spacing: 4) {
                    if kind == .extra { Text("+").foregroundStyle(Palette.secondary) }
                    NumberField("0", text: binding(person, \.typed))
                        .focused($focus, equals: .part(person.username))
                        .accessibilityLabel("\(kind.title) of \(model.whom(person.username))")
                        .frame(width: kind == .percent || kind == .shares ? 64 : 100)
                    if kind == .percent { Text("%").foregroundStyle(Palette.secondary) }
                }
                .font(.system(size: 16))
            }
            if toggles { PickTick(on: person.isIn) }
        }
        if toggles {
            row.onTapGesture { change(person) { $0.isIn.toggle() } }
                .accessibilityElement(children: kind == .equal ? .combine : .contain)
                .accessibilityAddTraits(person.isIn ? [.isButton, .isSelected] : .isButton)
                .accessibilityAction { change(person) { $0.isIn.toggle() } }
        } else {
            row
        }
    }

    @ViewBuilder private var extras: some View {
        if more {
            KitLabel("More")
            KitCard {
                DatePicker("Date", selection: $day, displayedComponents: .date)
                    .font(.system(size: 16))
                    .padding(.horizontal, 14)
                    .frame(minHeight: 54)
                KitSeparator()
                KitToggle("Refund", hint: "Money that came back. It counts the other way.", isOn: $refund)
                    .toggleStyle(.switch)
                KitSeparator()
                TextField("Note", text: $note, axis: .vertical)
                    .font(.system(size: 16))
                    .lineLimit(1...5)
                    .focused($focus, equals: .note)
                    .onChange(of: note) { if note.count > 500 { note = String(note.prefix(500)) } }
                    .padding(14)
            }
            .foregroundStyle(Palette.text)
        } else {
            KitCard { KitButton(label: "Date, note or refund") { withAnimation(.easeOut(duration: 0.2)) { more = true } } }
        }
        if model.conversations.first(where: { $0.id == conversationId })?.disappearAfterS ?? 0 > 0 {
            KitFoot("Messages disappear in this chat. The expense stays in its list.")
        }
    }

    private func binding(_ person: Sharer, _ path: WritableKeyPath<Sharer, String>) -> Binding<String> {
        Binding(
            get: { people.first { $0.id == person.id }?[keyPath: path] ?? "" },
            set: { new in change(person) { $0[keyPath: path] = new } }
        )
    }

    private func change(_ person: Sharer, _ how: (inout Sharer) -> Void) {
        if let i = people.firstIndex(where: { $0.id == person.id }) { how(&people[i]) }
    }

    private func load() async {
        guard people.isEmpty else { return }
        let members = (try? await model.members(of: conversationId)) ?? []
        let me = model.account?.username ?? ""
        var names = members.map(\.username).filter { $0 != me }.sorted { model.name($0).localizedCompare(model.name($1)) == .orderedAscending }
        names.insert(me, at: 0)
        // Someone who left stays in what they were in.
        for part in (editing?.paid ?? []) + (editing?.owed ?? []) where !names.contains(part.username) { names.append(part.username) }
        people = names.map { name in
            var one = Sharer(username: name)
            guard let editing else { return one }
            let part = editing.split.parts.first { $0.username == name }
            one.isIn = part != nil
            if let part, part.amount > 0 { one.typed = kind == .percent || kind == .shares ? hundredths(part.amount) : typed(part.amount, currency) }
            if several, let paid = editing.paid.first(where: { $0.username == name }) { one.paid = typed(paid.amount, currency) }
            return one
        }
        if payer == nil, !several { payer = me }
        if editing == nil { focus = .what }
    }

    private func same(_ one: [ExpensePart], _ other: [ExpensePart]) -> Bool {
        one.sorted { $0.username < $1.username } == other.sorted { $0.username < $1.username }
    }

    private func save() {
        guard let ready else { return }
        // Nothing to tell anyone about.
        if let was = editing, ready == NewExpense(
            what: was.what, currency: was.currency, amount: was.amount, paid: ready.paid, split: ready.split,
            dayMs: was.dayMs, refund: was.refund, category: ExpenseKind(was.category).rawValue, note: was.note
        ), same(ready.paid, was.paid), ready.split.kind == was.split.kind, same(ready.split.parts, was.split.parts) {
            return dismiss()
        }
        working = true
        Task {
            let went: Bool
            if let editing {
                went = await model.changeExpense(editing.id, in: conversationId, to: ready)
            } else {
                went = await model.addExpense(ready, to: conversationId)
                UserDefaults.standard.set(currency, forKey: Self.lastCurrency)
            }
            working = false
            if went {
                dismiss()
                done()
            }
        }
    }
}

/// An amount as one would type it.
private func typed(_ amount: UInt64, _ currency: String) -> String {
    let digits = Int(currencyDigits(currency: currency))
    var unit: UInt64 = 1
    for _ in 0..<digits { unit *= 10 }
    if amount % unit == 0 { return "\(amount / unit)" }
    let rest = "\(amount % unit)"
    return "\(amount / unit)." + String(repeating: "0", count: digits - rest.count) + rest
}

private func hundredths(_ value: UInt64) -> String { typed(value, "USD") }

/// A number to type, on the right.
private struct NumberField: View {
    let hint: String
    @Binding var text: String
    var size: CGFloat = 16
    var weight: Font.Weight = .semibold

    init(_ hint: String, text: Binding<String>, size: CGFloat = 16, weight: Font.Weight = .semibold) {
        (self.hint, _text, self.size, self.weight) = (hint, text, size, weight)
    }

    var body: some View {
        TextField(hint, text: $text)
            .font(.system(size: size, weight: weight))
            .monospacedDigit()
            .multilineTextAlignment(.trailing)
            .foregroundStyle(Palette.text)
            #if os(iOS)
            .keyboardType(.decimalPad)
            // Typing replaces what's there, instead of adding to it.
            .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidBeginEditingNotification)) { note in
                guard let field = note.object as? UITextField, field.keyboardType == .decimalPad, field.text == text else { return }
                DispatchQueue.main.async { field.selectAll(nil) }
            }
            #endif
            .frame(minHeight: 44)
    }
}

private struct ChoiceChip: View {
    let title: String
    let on: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 14.5, weight: .medium))
                .foregroundStyle(on ? Palette.home : Palette.text)
                .padding(.horizontal, 14)
                .frame(minHeight: 40)
                .background(Capsule().fill(on ? Palette.text : Palette.surface))
                .overlay(Capsule().strokeBorder(on ? Palette.text : Palette.line, lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// Paying someone back, or saying that they paid us.
struct PaySheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let due: Due
    /// Where they said they can be paid.
    let upi: String?
    @State private var amount: String
    @State private var working = false
    /// What came of a tap. A toast would be behind the sheet.
    @State private var said: String?

    init(due: Due, upi: String?) {
        self.due = due
        self.upi = due.iPay && due.currency == "INR" ? upi : nil
        _amount = State(initialValue: typed(due.amount, due.currency))
    }

    private var value: UInt64? { parseMoney(typed: amount, currency: due.currency).flatMap { $0 > 0 ? $0 : nil } }

    private var link: URL? {
        guard let upi, let value else { return nil }
        var parts = URLComponents()
        parts.scheme = "upi"
        parts.host = "pay"
        parts.queryItems = [
            URLQueryItem(name: "pa", value: upi),
            URLQueryItem(name: "pn", value: model.name(due.other)),
            URLQueryItem(name: "am", value: typed(value, "INR")),
            URLQueryItem(name: "cu", value: "INR"),
        ]
        return parts.url
    }

    var body: some View {
        let name = model.name(due.other)
        KitSheet(title: due.iPay ? "Pay \(name)" : "\(name) paid you") {
            KitCard(radius: 24) {
                HStack(spacing: 10) {
                    Text(due.currency).font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.secondary)
                    NumberField("0", text: $amount, size: 26, weight: .bold).accessibilityLabel("Amount")
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 62)
            }
            .designFields()
            if let upi {
                KitLabel("With UPI")
                KitCard(radius: 24) {
                    #if os(macOS)
                    if let link, let image = qrCode(link.absoluteString) {
                        Image(decorative: image, scale: 2)
                            .interpolation(.none)
                            .resizable()
                            .frame(width: 180, height: 180)
                            .padding(16)
                            .frame(maxWidth: .infinity)
                            .accessibilityLabel("A code to pay \(name)")
                    }
                    #else
                    KitButton(label: "Open a payment app", weight: .semibold) {
                        guard let link else { return }
                        openURL(link) { if !$0 { said = "No app here can pay by UPI. Copy the ID instead." } }
                    }
                    .disabled(link == nil)
                    #endif
                    KitSeparator()
                    Button {
                        Clipboard.copy(upi)
                        said = "Copied"
                    } label: {
                        KitValue("Copy the UPI ID", value: upi)
                    }
                    .buttonStyle(.plain)
                }
                if let said { KitFoot(said) }
            }
            KitBigButton(label: due.iPay ? "I paid \(value.map { amountText($0, due.currency) } ?? "")" : "I got \(value.map { amountText($0, due.currency) } ?? "")", enabled: value != nil, working: working) {
                guard let value else { return }
                working = true
                Task {
                    if await model.recordPayment(with: due.other, iPaid: due.iPay, value, due.currency, in: due.conversationId) { dismiss() }
                    working = false
                }
            }
            .padding(.top, 6)
            KitFoot(due.iPay
                ? "This only writes it down, once you’ve paid. \(name) can say whether it arrived."
                : "This writes down that you got it. It counts as arrived.")
        }
    }
}

/// Where we can be paid, for the people in a chat.
struct UpiSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let conversationId: String
    let now: String
    @State private var upi: String
    @State private var working = false

    init(conversationId: String, now: String) {
        (self.conversationId, self.now) = (conversationId, now)
        _upi = State(initialValue: now)
    }

    var body: some View {
        KitSheet(title: "Your UPI ID") {
            KitCard(padding: 14) {
                TextField("name@bank", text: $upi)
                    .font(.system(size: 16))
                    .foregroundStyle(Palette.text)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.emailAddress)
                    #endif
            }
            .designFields()
            KitFoot("Everyone in this chat sees it, and keeps it. It often has your phone number in it.")
            KitBigButton(label: upi.isEmpty && !now.isEmpty ? "Stop sharing" : "Share in this chat", enabled: upi != now, working: working) {
                working = true
                Task {
                    if await model.shareUpi(upi, in: conversationId) { dismiss() }
                    working = false
                }
            }
        }
        .task { if now.isEmpty, let last = await model.lastUpi(), upi.isEmpty { upi = last } }
    }
}

#if os(macOS)
private func qrCode(_ payload: String) -> CGImage? {
    let filter = CIFilter.qrCodeGenerator()
    filter.message = Data(payload.utf8)
    filter.correctionLevel = "M"
    guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)) else { return nil }
    return CIContext().createCGImage(output, from: output.extent)
}
#endif

// MARK: - Doing it

extension AppModel {
    /// Vanish mode keeps nothing, so there are no expenses in it.
    func canAddExpense(in conversationId: String) -> Bool {
        guard let chat = conversations.first(where: { $0.id == conversationId }) else { return false }
        return chat.active && !chat.leaving && !chat.blocked && !chat.vanishMode && chat.mayPost
    }

    func canSettle(in conversationId: String) -> Bool {
        conversations.first { $0.id == conversationId }.map { $0.active && !$0.leaving && !$0.vanishMode } ?? false
    }

    func addExpense(_ expense: NewExpense, to id: String) async -> Bool {
        await changeMoney(in: id, sound: true) { _ = try $0.addExpense(conversationId: id, expense: expense) }
    }

    @discardableResult
    func changeExpense(_ expense: String, in id: String, to now: NewExpense?) async -> Bool {
        await changeMoney(in: id) { try $0.changeExpense(conversationId: id, expenseId: expense, now: now) }
    }

    func restoreExpense(_ expense: String, in id: String) async {
        await changeMoney(in: id) { try $0.restoreExpense(conversationId: id, expenseId: expense) }
    }

    func recordPayment(with other: String, iPaid: Bool, _ amount: UInt64, _ currency: String, in id: String) async -> Bool {
        await changeMoney(in: id, sound: true) {
            _ = try $0.recordPayment(conversationId: id, other: other, iPaid: iPaid, currency: currency, amount: amount)
        }
    }

    func settle(with other: String, currency: String) async -> Bool {
        await changeMoney(in: selectedConversationId, sound: true) { _ = try $0.settleWith(other: other, currency: currency) }
    }

    func confirmPayment(_ payment: String, in id: String, arrived: Bool) async {
        await changeMoney(in: id) { try $0.confirmPayment(conversationId: id, paymentId: payment, arrived: arrived) }
    }

    func takeBackPayment(_ payment: String, in id: String) async {
        await changeMoney(in: id) { try $0.takeBackPayment(conversationId: id, paymentId: payment) }
    }

    func shareUpi(_ upi: String, in id: String) async -> Bool {
        await changeMoney(in: id) { try $0.shareUpi(conversationId: id, upi: upi) }
    }

    func sendBalances(in id: String) async {
        await changeMoney(in: id) { try $0.sendBalances(conversationId: id) }
    }

    func askForBalances(of username: String, in id: String) async {
        await changeMoney(in: id) { try $0.askForBalances(conversationId: id, username: username) }
    }
}
