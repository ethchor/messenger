import SwiftUI

// What people are called, and what they say about themselves: their name,
// what they do, a status, and what time it is for them. Usernames stay what
// everything is looked up by; these only change what's shown.

extension AppModel {
    /// What to call someone: their name, or their username if they have
    /// none. Both, where the name alone could be someone else we know.
    func name(_ username: String) -> String {
        guard let shown = profiles[username]?.shown, !shown.isEmpty else { return username }
        return shown
    }

    /// The same without the username, for where that stands right below.
    func bareName(_ username: String) -> String {
        guard let name = profiles[username]?.name, !name.isEmpty else { return username }
        return name
    }

    /// A 1:1 chat is called what the other person is.
    func name(of chat: ConversationSummary) -> String {
        chat.kind == .direct ? name(chat.title) : chat.title
    }

    func chatName(_ id: String) -> String? {
        conversations.first { $0.id == id }.map { name(of: $0) }
    }

    /// Whether someone's name or username has `query` in it.
    func isCalled(_ username: String, _ query: String) -> Bool {
        let query = query.hasPrefix("@") ? String(query.dropFirst()) : query
        return query.isEmpty || username.localizedCaseInsensitiveContains(query)
            || bareName(username).localizedStandardContains(query)
    }

    func isCalled(_ chat: ConversationSummary, _ query: String) -> Bool {
        if chat.kind == .direct { return isCalled(chat.title, query) }
        return query.isEmpty || chat.title.localizedStandardContains(query)
    }

    /// "@maya · Designer"
    func handleAndTitle(_ username: String) -> String {
        guard let title = profiles[username]?.title, !title.isEmpty else { return "@\(username)" }
        return "@\(username) · \(title)"
    }

    /// Someone's status, unless its time is over.
    func status(_ username: String, at now: Date = .now) -> PersonStatus? {
        guard let status = profiles[username]?.status else { return nil }
        if let until = status.untilMs, until <= Int64(now.timeIntervalSince1970 * 1000) { return nil }
        return status
    }

    /// Someone's clock, if they show it.
    func timeZone(of username: String) -> TimeZone? {
        guard let zone = profiles[username]?.timeZone, !zone.isEmpty else { return nil }
        return TimeZone(identifier: zone)
    }
}

extension PersonStatus {
    /// "🌴 On leave until 3 Jan"
    func line(now: Date = .now) -> String {
        [emoji, text, untilMs.map { untilWhen($0, now: now) } ?? ""].filter { !$0.isEmpty }.joined(separator: " ")
    }
}

/// "until 2:30 PM", "until tomorrow", "until 3 Jan", "until 3 Jan, 9:00 AM".
func untilWhen(_ ms: Int64, now: Date = .now) -> String {
    let date = Date(timeIntervalSince1970: TimeInterval(ms) / 1000)
    let calendar = Calendar.current
    let time = date.formatted(date: .omitted, time: .shortened)
    if calendar.isDate(date, inSameDayAs: now) { return "until \(time)" }
    let next = calendar.date(byAdding: .day, value: 1, to: now)
    let tomorrow = next.map { calendar.isDate(date, inSameDayAs: $0) } ?? false
    let day = tomorrow ? "tomorrow" : date.formatted(.dateTime.day().month(.abbreviated))
    // Midnight is where a whole day ends: the day says enough.
    return calendar.startOfDay(for: date) == date ? "until \(day)" : "until \(day), \(time)"
}

/// What a clock in another time zone says: "11:40 PM".
func clockIn(_ zone: TimeZone, now: Date = .now) -> String {
    var style = Date.FormatStyle(date: .omitted, time: .shortened)
    style.timeZone = zone
    return now.formatted(style)
}

// MARK: - About someone

/// In a list: someone's status and the time where they are, or nothing.
struct PersonNow: View {
    @Environment(AppModel.self) private var model
    let username: String

    var body: some View {
        TimelineView(.everyMinute) { context in
            let line = said(now: context.date)
            if !line.isEmpty {
                Text(line)
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(1)
            }
        }
    }

    private func said(now: Date) -> String {
        let status = model.status(username, at: now)?.line(now: now)
        let time = model.timeZone(of: username).map { "\(clockIn($0, now: now)) there" }
        return [status, time].compactMap { $0 }.joined(separator: " · ")
    }
}

/// On someone's page: their pronouns, what they do, their status and their time.
struct PersonDetails: View {
    @Environment(AppModel.self) private var model
    let username: String

    private var about: String {
        let person = model.profiles[username]
        return [person?.title ?? "", person?.pronouns ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        TimelineView(.everyMinute) { context in
            VStack(spacing: 6) {
                if !about.isEmpty {
                    Text(about)
                        .font(.system(size: 14.5))
                        .foregroundStyle(Palette.text)
                }
                if let status = model.status(username, at: context.date) {
                    Text(status.line(now: context.date))
                        .font(.system(size: 14.5, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Palette.line, lineWidth: 1))
                }
                if let zone = model.timeZone(of: username) {
                    Text("\(clockIn(zone, now: context.date)) there")
                        .font(.system(size: 13.5))
                        .foregroundStyle(Palette.secondary)
                }
            }
            .multilineTextAlignment(.center)
        }
    }
}

/// Over the composer of a 1:1 chat: "Maya: 🌴 On leave until 3 Jan · 11:40 PM
/// there". Their time only where it isn't ours.
struct WritingToThem: View {
    @Environment(AppModel.self) private var model
    let username: String

    var body: some View {
        TimelineView(.everyMinute) { context in
            let line = said(now: context.date)
            if !line.isEmpty {
                Text(line)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    // Messages scroll by behind it.
                    .background(Palette.surface, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Palette.line, lineWidth: 1))
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 24)
                    .padding(.top, 6)
            }
        }
    }

    private func said(now: Date) -> String {
        let name = model.bareName(username)
        var time: String?
        if let zone = model.timeZone(of: username), zone.secondsFromGMT(for: now) != TimeZone.current.secondsFromGMT(for: now) {
            time = clockIn(zone, now: now)
        }
        guard let status = model.status(username, at: now)?.line(now: now) else {
            return time.map { "It’s \($0) for \(name)" } ?? ""
        }
        return "\(name): \(status)" + (time.map { " · \($0) there" } ?? "")
    }
}

// MARK: - About us

/// Our status on the card at the top of You, or a way to set one.
struct MyStatusStrip: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationLink { StatusPage(back: "You") } label: {
            TimelineView(.everyMinute) { context in
                let line = model.account.flatMap { model.status($0.username, at: context.date) }?.line(now: context.date)
                HStack(spacing: 8) {
                    Text(line ?? "🙂 What are you up to?")
                        .font(.system(size: 14.5, weight: .semibold))
                        .lineLimit(1)
                        .opacity(line == nil ? 0.65 : 1)
                    Spacer(minLength: 8)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .bold))
                        .opacity(0.5)
                }
            }
            .foregroundStyle(Palette.ink)
            .padding(.horizontal, 14)
            .frame(minHeight: 42)
            .background(.white.opacity(0.7), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityHint("Sets your status")
    }
}

/// You → Profile: what others call you, and what you do.
struct AboutYouCard: View {
    @Environment(AppModel.self) private var model
    @State private var typed = About()
    @State private var loaded = false
    @State private var showsTime = false
    @State private var saving = false
    @State private var problem: String?

    private struct About: Equatable {
        var name = ""
        var pronouns = ""
        var title = ""
    }

    private var saved: About {
        let mine = model.myProfile
        return About(name: mine?.name ?? "", pronouns: mine?.pronouns ?? "", title: mine?.title ?? "")
    }

    private var sharesTime: Bool { !(model.myProfile?.timeZone ?? "").isEmpty }

    var body: some View {
        KitLabel("About you")
        KitCard(radius: 24) {
            field("Name", hint: model.account?.username ?? "", text: $typed.name)
            KitSeparator()
            field("What you do", hint: "Designer", text: $typed.title)
            KitSeparator()
            field("Pronouns", hint: "they/them", text: $typed.pronouns)
        }
        .designFields()
        if let problem {
            Text(problem)
                .font(.system(size: 13.5))
                .foregroundStyle(Palette.danger)
                .padding(.horizontal, 6)
        }
        if loaded && typed != saved {
            Button { save() } label: {
                Group {
                    if saving { ProgressView() } else { Text("Save") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.marigold)
            .disabled(saving)
        }
        KitCard(radius: 24) {
            KitLink(label: "Status", hint: status ?? "What you’re up to, for as long as you like") { StatusPage() }
            KitSeparator()
            KitToggle("Show my local time", hint: "Others see what time it is for you, so roughly where you are", isOn: showing)
        }
        .onAppear {
            typed = saved
            showsTime = sharesTime
            loaded = true
        }
        .onChange(of: saved) { old, new in
            // Changed on another of our devices: what's being typed stays.
            if typed.name == old.name { typed.name = new.name }
            if typed.pronouns == old.pronouns { typed.pronouns = new.pronouns }
            if typed.title == old.title { typed.title = new.title }
        }
        .onChange(of: sharesTime) { _, on in showsTime = on }
        KitFoot("All of it is up to you. Everyone you chat with sees it, sealed like your messages, and they still find you by @\(model.account?.username ?? "").")
    }

    private var status: String? {
        guard let me = model.account?.username else { return nil }
        return model.status(me)?.line()
    }

    private var showing: Binding<Bool> {
        Binding(get: { showsTime }, set: { on in
            showsTime = on
            Task {
                await model.showLocalTime(on)
                showsTime = sharesTime
            }
        })
    }

    private func field(_ label: String, hint: String, text: Binding<String>) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 16))
                .foregroundStyle(Palette.text)
                .accessibilityHidden(true)
            TextField(hint, text: text)
                .font(.system(size: 16))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.trailing)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .onSubmit { if typed != saved { save() } }
                .accessibilityLabel(label)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 54)
    }

    private func save() {
        guard !saving else { return }
        saving = true
        let about = typed
        Task {
            problem = await model.setAbout(name: about.name, pronouns: about.pronouns, title: about.title)
            // As it was kept: without spaces around it, say.
            if problem == nil, typed == about { typed = saved }
            saving = false
        }
    }
}

/// How long a status stays.
enum StatusTime: String, CaseIterable, Identifiable {
    case never, halfHour, hour, fourHours, today, week, date

    var id: String { rawValue }

    var title: String {
        switch self {
        case .never: "Until I clear it"
        case .halfHour: "30 minutes"
        case .hour: "1 hour"
        case .fourHours: "4 hours"
        case .today: "Today"
        case .week: "This week"
        case .date: "Pick a day"
        }
    }

    /// When it ends. Nil: when it's cleared.
    func end(picked: Date, now: Date = .now) -> Date? {
        let calendar = Calendar.current
        switch self {
        case .never: return nil
        case .halfHour: return now.addingTimeInterval(30 * 60)
        case .hour: return now.addingTimeInterval(3600)
        case .fourHours: return now.addingTimeInterval(4 * 3600)
        case .today: return calendar.dateInterval(of: .day, for: now)?.end
        case .week: return calendar.dateInterval(of: .weekOfYear, for: now)?.end
        case .date: return picked
        }
    }
}

/// A status to start from.
private struct StatusIdea: Identifiable {
    let emoji: String
    let text: String
    let time: StatusTime

    var id: String { text }

    static let all = [
        StatusIdea(emoji: "📅", text: "In a meeting", time: .hour),
        StatusIdea(emoji: "🎯", text: "Focusing", time: .fourHours),
        StatusIdea(emoji: "🚌", text: "On the way", time: .halfHour),
        StatusIdea(emoji: "🏡", text: "Working from home", time: .today),
        StatusIdea(emoji: "🤒", text: "Out sick", time: .today),
        StatusIdea(emoji: "🌴", text: "On leave", time: .date),
    ]
}

/// A week from now, at the start of the day.
private func inAWeek() -> Date {
    let calendar = Calendar.current
    let day = calendar.startOfDay(for: .now)
    return calendar.date(byAdding: .day, value: 7, to: day) ?? day
}

/// You → Status: an emoji, a few words, and when it goes by itself.
struct StatusPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    var back = "Profile"
    @State private var emoji = ""
    @State private var text = ""
    @State private var time = StatusTime.never
    @State private var picked = inAWeek()
    @State private var pickingEmoji = false
    @State private var saving = false
    @State private var problem: String?

    private var empty: Bool { emoji.isEmpty && text.trimmingCharacters(in: .whitespaces).isEmpty }

    private var hasOne: Bool { model.account.flatMap { model.status($0.username) } != nil }

    var body: some View {
        DesignPage("Status", back: back) {
            KitCard(radius: 24) { what }
            FlowRow(spacing: 6) {
                ForEach(StatusIdea.all) { idea in
                    FilterChip(title: "\(idea.emoji) \(idea.text)", selected: emoji == idea.emoji && text == idea.text) {
                        emoji = idea.emoji
                        text = idea.text
                        time = idea.time
                    }
                }
            }
            .padding(.vertical, 6)
            KitLabel("How long")
            FlowRow(spacing: 6) {
                ForEach(StatusTime.allCases) { choice in
                    FilterChip(title: choice.title, selected: time == choice) { time = choice }
                }
            }
            .padding(.vertical, 2)
            if time == .date {
                KitCard(radius: 24, padding: 14) {
                    DatePicker("Until", selection: $picked, in: Date.now...)
                        .font(.system(size: 16))
                }
                .padding(.top, 4)
            }
            if let problem {
                Text(problem)
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.danger)
                    .padding(.horizontal, 6)
            }
            buttons.padding(.top, 10)
            KitFoot("Everyone you chat with sees it, sealed like your messages. It goes when its time is over, also while your phone is off.")
        }
        .designFields()
        .animation(.easeOut(duration: 0.2), value: time)
        .onAppear(perform: load)
        .sheet(isPresented: $pickingEmoji) {
            EmojiPicker(title: "Status") { emoji = $0 }
        }
    }

    private var what: some View {
        HStack(spacing: 12) {
            Button { pickingEmoji = true } label: {
                Text(emoji.isEmpty ? "🙂" : emoji)
                    .font(.system(size: 24))
                    .opacity(emoji.isEmpty ? 0.4 : 1)
                    .frame(width: 44, height: 44)
                    .background(Palette.ground, in: Circle())
                    .overlay(Circle().strokeBorder(Palette.line, lineWidth: 1))
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(emoji.isEmpty ? "Pick an emoji" : "Emoji \(emoji). Pick another")
            TextField("What are you up to?", text: $text)
                .font(.system(size: 16))
                .foregroundStyle(Palette.text)
                .submitLabel(.done)
            if !empty {
                Button {
                    emoji = ""
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 18))
                        .foregroundStyle(Palette.secondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Empty both")
            }
        }
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .frame(minHeight: 62)
    }

    private var buttons: some View {
        HStack(spacing: 10) {
            if hasOne {
                Button { save(nil) } label: {
                    Text("Clear")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .frame(maxWidth: .infinity, minHeight: 46)
                        .overlay(Capsule().strokeBorder(Palette.text, lineWidth: 1.5))
                        .contentShape(Capsule())
                }
                .buttonStyle(PressScale())
            }
            Button { save(chosen) } label: {
                Group {
                    if saving { ProgressView() } else { Text("Set status") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.marigold)
            .disabled(empty)
        }
        .disabled(saving)
    }

    private var chosen: PersonStatus {
        let end = time.end(picked: picked).map { Int64($0.timeIntervalSince1970 * 1000) }
        return PersonStatus(emoji: emoji, text: text, untilMs: end)
    }

    private func load() {
        guard empty, let me = model.account?.username, let status = model.status(me) else { return }
        emoji = status.emoji
        text = status.text
        if let until = status.untilMs {
            time = .date
            picked = Date(timeIntervalSince1970: TimeInterval(until) / 1000)
        }
    }

    private func save(_ status: PersonStatus?) {
        guard !saving else { return }
        saving = true
        Task {
            problem = await model.setStatus(status)
            saving = false
            if problem == nil { dismiss() }
        }
    }
}
