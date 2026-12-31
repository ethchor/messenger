import SwiftUI

// Picking a time that's still to come: for a message that goes out later, and
// for a reminder. The Android app has the same (WhenSheet.kt).

/// What a time is picked for.
enum TimeFor { case sending, reminding }

/// A time to pick with one tap.
struct TimeIdea: Identifiable {
    let title: String
    let at: Date

    var id: String { title }

    /// Times worth offering at `now`: soon, this evening, and the next mornings.
    static func all(for use: TimeFor, now: Date = .now) -> [TimeIdea] {
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: now)
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: today) ?? today.addingTimeInterval(24 * 3600)
        func at(_ hour: Int, on day: Date) -> Date {
            calendar.date(bySettingHour: hour, minute: 0, second: 0, of: day) ?? day.addingTimeInterval(Double(hour) * 3600)
        }
        let hour = calendar.component(.hour, from: now)
        var ideas: [TimeIdea] = []
        if use == .reminding { ideas.append(TimeIdea(title: "In 20 minutes", at: now.addingTimeInterval(20 * 60))) }
        ideas.append(TimeIdea(title: "In an hour", at: now.addingTimeInterval(3600)))
        if use == .reminding { ideas.append(TimeIdea(title: "In 3 hours", at: now.addingTimeInterval(3 * 3600))) }
        if hour < 17 { ideas.append(TimeIdea(title: "This evening", at: at(18, on: today))) }
        // After midnight, "tomorrow" is still the morning that comes.
        if hour < 5 {
            ideas.append(TimeIdea(title: "This morning", at: at(9, on: today)))
        } else {
            ideas.append(TimeIdea(title: "Tomorrow morning", at: at(9, on: tomorrow)))
        }
        // Sunday is 1. Its tomorrow is Monday already.
        let monday = calendar.nextDate(after: tomorrow.addingTimeInterval(-1), matching: DateComponents(weekday: 2), matchingPolicy: .nextTime)
        if calendar.component(.weekday, from: now) != 1, let monday {
            ideas.append(TimeIdea(title: "Monday morning", at: at(9, on: monday)))
        }
        return ideas.sorted { $0.at < $1.at }
    }
}

extension Date {
    init(ms: Int64) { self.init(timeIntervalSince1970: TimeInterval(ms) / 1000) }

    var ms: Int64 { Int64(timeIntervalSince1970 * 1000) }
}

/// "Today, 14:05", "Tomorrow, 9:00", "Mon 4 Jan, 9:00". `within` a sentence
/// it's "today, 14:05".
func dayAndTime(_ ms: Int64, within: Bool = false) -> String {
    let date = Date(ms: ms)
    let calendar = Calendar.current
    let day: String
    if calendar.isDateInToday(date) {
        day = within ? "today" : "Today"
    } else if calendar.isDateInTomorrow(date) {
        day = within ? "tomorrow" : "Tomorrow"
    } else if calendar.isDateInYesterday(date) {
        day = within ? "yesterday" : "Yesterday"
    } else if calendar.isDate(date, equalTo: .now, toGranularity: .year) {
        day = date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
    } else {
        day = date.formatted(.dateTime.day().month(.abbreviated).year())
    }
    return day + ", " + date.formatted(date: .omitted, time: .shortened)
}

/// Asks when: a few times to tap, or a day and a time of one's own.
struct WhenSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let title: String
    let use: TimeFor
    /// No reminder after all, for one that has one.
    let noReminder: (() -> Void)?
    let pick: (Int64) -> Void
    private let ideas: [TimeIdea]
    @State private var own: Bool
    @State private var at: Date
    @State private var now = Date.now

    init(title: String, use: TimeFor, picked: Int64? = nil, noReminder: (() -> Void)? = nil, pick: @escaping (Int64) -> Void) {
        self.title = title
        self.use = use
        self.noReminder = noReminder
        self.pick = pick
        ideas = TimeIdea.all(for: use)
        _own = State(initialValue: picked != nil)
        let before = picked.map { Date(ms: $0) }.flatMap { $0 > .now ? $0 : nil }
        _at = State(initialValue: before ?? .now.addingTimeInterval(3600))
    }

    private var problem: String? {
        if at <= now { return "Pick a time that's still to come." }
        if at > now.addingTimeInterval(365 * 24 * 3600) { return "A year ahead is the furthest." }
        return nil
    }

    var body: some View {
        KitSheet(title: title) {
            KitCard(radius: 24) {
                ForEach(ideas) { idea in
                    if idea.id != ideas.first?.id { KitSeparator() }
                    row(idea.title, value: dayAndTime(idea.at.ms)) { choose(idea.at) }
                }
                if let noReminder {
                    KitSeparator()
                    row("No reminder") {
                        dismiss()
                        noReminder()
                    }
                }
                if !own {
                    KitSeparator()
                    row("Pick a day and time") {
                        withAnimation(.easeOut(duration: 0.2)) { own = true }
                    }
                }
            }
            if own { ownTime }
            KitFoot(foot)
        }
        .task {
            await model.notifications.refreshAuthorization()
            while !Task.isCancelled {
                now = .now
                try? await Task.sleep(for: .seconds(20))
            }
        }
    }

    @ViewBuilder private var ownTime: some View {
        KitLabel("Your own time")
        KitCard(radius: 24) {
            DatePicker("At", selection: $at)
                .font(.system(size: 16))
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 14)
                .frame(minHeight: 54)
        }
        if let problem {
            Text(problem)
                .font(.system(size: 13.5))
                .foregroundStyle(Palette.danger)
                .padding(.horizontal, 6)
        }
        Button { choose(at) } label: {
            Text(use == .sending ? "Send then" : "Remind me then")
                .font(.system(size: 17, weight: .bold))
                .foregroundStyle(problem == nil ? Palette.ink : Palette.secondary)
                .frame(maxWidth: .infinity, minHeight: 56)
                .background(problem == nil ? Palette.marigold : Palette.line, in: Capsule())
        }
        .buttonStyle(PressScale())
        .disabled(problem != nil)
        .keyboardShortcut(.return, modifiers: .command)
        .padding(.top, 4)
    }

    private var foot: String {
        switch use {
        case .sending:
            let server = "The server can't keep a message for you, as it can't read it."
            #if os(iOS)
            return "An iPhone can't send by itself while Qchat is closed: it tells you then, and sends once you open it. A Mac or an Android phone of yours sends on time. " + server
            #else
            return "One of your devices has to be on then, and online. " + server
            #endif
        case .reminding:
            return model.notifications.canShow
                ? "Only you see this. It's the same on all your devices."
                : "Notifications are off for Qchat. The message still goes to the top of your saved ones then."
        }
    }

    private func choose(_ date: Date) {
        guard date > .now else {
            now = .now
            return
        }
        dismiss()
        pick(date.ms)
    }

    private func row(_ label: String, value: String? = nil, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Text(label).font(.system(size: 16)).foregroundStyle(Palette.text)
                Spacer(minLength: 8)
                if let value { Text(value).font(.system(size: 14.5)).foregroundStyle(Palette.secondary) }
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 54)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
    }
}

/// A sheet with a title and something to close it with, as tall as what's in it.
struct KitSheet<Content: View>: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    var close = "Cancel"
    /// While something is being done that closing it wouldn't stop.
    var locked = false
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text(title).font(.display(22)).foregroundStyle(Palette.text).accessibilityAddTraits(.isHeader)
                Spacer()
                Button(close) { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
                    .disabled(locked)
            }
            .padding(.horizontal, 20)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) { content }
                    .padding(.horizontal, 16)
                    .padding(.bottom, Kit.sheetEnd)
            }
        }
        .padding(.top, 20)
        .interactiveDismissDisabled(locked)
        .fittedSheet()
    }
}

/// The button at the end of a sheet for something that can't be undone.
struct KitDanger: View {
    let label: String
    let working: Bool
    let disabled: Bool
    let action: () -> Void

    init(_ label: String, working: Bool, disabled: Bool, action: @escaping () -> Void) {
        (self.label, self.working, self.disabled, self.action) = (label, working, disabled, action)
    }

    var body: some View {
        Button(role: .destructive, action: action) {
            Group {
                if working { ProgressView() } else { Text(label) }
            }
            .font(.system(size: 17, weight: .bold))
            .foregroundStyle(disabled ? Palette.secondary : .white)
            .frame(maxWidth: .infinity, minHeight: 56)
            .background(disabled ? Palette.line : Color(rgb: 0xC8322B), in: Capsule())
        }
        .buttonStyle(PressScale())
        .disabled(disabled || working)
        .padding(.top, 4)
    }
}
