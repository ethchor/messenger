import Foundation
import Observation

// A time that's still to come, picked by sliding along its day: the sums and
// the words of it, without what's drawn (TimeCard.swift). The Android app has
// the same (TimePick.kt).

/// The day and the time that are picked. The card draws itself from this, and
/// whoever opened the card only reads it once it's asked for: nothing around
/// the card is drawn again as it slides.
@MainActor
@Observable
final class TimePick {
    /// It slides in steps of this many minutes.
    static let step = 5
    /// The last one of a day.
    static let last = 24 * 60 - step
    /// As many days ahead as the core takes.
    static let furthest = 365

    /// The day, at its start.
    private(set) var day: Date
    /// Minutes since midnight, by the clock. Only a time that was there before
    /// can be off the steps.
    private(set) var minute: Int
    /// The time of day to go back to, on a day where it's still to come.
    private var kept: Int?
    private(set) var now: Date
    @ObservationIgnored private let calendar: Calendar

    /// Starts at `picked`, or at nine on the morning that comes next.
    init(at picked: Int64? = nil, now: Date = .now, calendar: Calendar = .current) {
        self.now = now
        self.calendar = calendar
        if let picked = picked.map({ Date(ms: $0) }), picked > now {
            day = calendar.startOfDay(for: picked)
            minute = Self.minutes(of: picked, calendar)
        } else {
            let today = calendar.startOfDay(for: now)
            // After midnight, that's still today.
            day = Self.minutes(of: now, calendar) < 5 * 60 ? today : Self.day(1, after: today, calendar)
            minute = 9 * 60
        }
    }

    private static func minutes(of date: Date, _ calendar: Calendar) -> Int {
        calendar.component(.hour, from: date) * 60 + calendar.component(.minute, from: date)
    }

    private static func day(_ days: Int, after day: Date, _ calendar: Calendar) -> Date {
        calendar.date(byAdding: .day, value: days, to: day).map { calendar.startOfDay(for: $0) } ?? day
    }

    // MARK: - Days

    var today: Date { calendar.startOfDay(for: now) }
    /// The last day there is to pick.
    var lastDay: Date { Self.day(Self.furthest, after: today, calendar) }

    /// The next days that have some time left, today included.
    func nextDays(_ count: Int) -> [Date] {
        let skipped = first(on: today) == nil ? 1 : 0
        return (0..<count).map { Self.day($0 + skipped, after: today, calendar) }
    }

    /// Whether any of it is still to come, and not too far away.
    func has(_ day: Date) -> Bool { first(on: day) != nil && day <= lastDay }

    /// Another day, at the same time. Where that has passed, an hour from now.
    func choose(_ day: Date) {
        guard let first = first(on: day) else { return }
        let wanted = kept ?? minute
        self.day = calendar.startOfDay(for: day)
        if wanted >= first {
            (minute, kept) = (wanted, nil)
        } else {
            (minute, kept) = (min(Self.up(Self.minutes(of: now, calendar) + 60), Self.last), wanted)
        }
    }

    // MARK: - Times

    /// The first time there is to pick on a day. Nil once it's over.
    func first(on day: Date) -> Int? {
        if day > today { return 0 }
        guard day == today else { return nil }
        let next = Self.up(Self.minutes(of: now, calendar) + 1)
        return next <= Self.last ? next : nil
    }

    private static func up(_ minute: Int) -> Int { (minute + step - 1) / step * step }

    /// The step nearest to where the needle is, out of those there are.
    func step(at position: Double) -> Int {
        let nearest = Int((position / Double(Self.step)).rounded()) * Self.step
        return min(max(nearest, first(on: day) ?? 0), Self.last)
    }

    /// It was slid here.
    func slide(to minute: Int) {
        guard minute != self.minute || kept != nil else { return }
        (self.minute, kept) = (minute, nil)
    }

    /// Time goes by while the card is open: what has passed can't stay picked.
    func passes(to now: Date) {
        self.now = now
        if let first = first(on: day) {
            if minute < first { minute = first }
        } else {
            let wanted = kept ?? 9 * 60
            (day, minute, kept) = (Self.day(1, after: today, calendar), wanted, nil)
        }
    }

    /// The moment itself. Nil if it has just passed: then the next one is
    /// picked, to be looked at before anything goes.
    func moment(now: Date = .now) -> Date? {
        let at = date(of: minute)
        if at > now { return at }
        passes(to: now)
        return nil
    }

    func date(of minute: Int) -> Date {
        let at = date(of: minute, .first)
        // A time that comes twice, as the clocks go back, can be over once.
        return at > now ? at : date(of: minute, .last)
    }

    private func date(of minute: Int, _ which: Calendar.RepeatedTimePolicy) -> Date {
        let at = calendar.date(bySettingHour: minute / 60, minute: minute % 60, second: 0, of: day, repeatedTimePolicy: which)
        // A time that the clocks skip is the next one there is. Where they skip
        // only half an hour, the calendar finds that on another day.
        if let at, calendar.isDate(at, inSameDayAs: day) { return at }
        return calendar.timeZone.nextDaylightSavingTimeTransition(after: day) ?? day.addingTimeInterval(Double(minute) * 60)
    }

    // MARK: - Words

    /// How many days on from today it is. Not by full days: one is an hour
    /// short where the clocks change, and then starts at 1:00 in some places.
    private func daysOn(_ day: Date) -> Int { Int((day.timeIntervalSince(today) / 86_400).rounded()) }

    /// "tomorrow at 9:00 am", "on Sunday at 9:00 am", "on 14 January at 9:00 am".
    var words: String {
        let on: String = switch daysOn(day) {
        case 0: "today"
        case 1: "tomorrow"
        case ..<7: "on " + day.formatted(.dateTime.weekday(.wide))
        default: "on " + (calendar.isDate(day, equalTo: now, toGranularity: .year)
            ? day.formatted(.dateTime.day().month(.wide))
            : day.formatted(.dateTime.day().month(.wide).year()))
        }
        return on + " at " + clockTime(date(of: minute))
    }

    /// The time in its parts, for "am" to be smaller than the rest. It comes
    /// before the time in some languages, and with 24 hours there's none.
    func parts(of minute: Int) -> (before: String?, time: String, after: String?) {
        let whole = date(of: minute).formatted(Date.FormatStyle(date: .omitted, time: .shortened).attributed)
        var (before, time, after): (String?, String, String?) = (nil, "", nil)
        for run in whole.runs {
            let words = String(whole[run.range].characters)
            if run.dateField != .amPM {
                time += words
            } else if time.isEmpty {
                before = words.lowercased()
            } else {
                after = words.lowercased()
            }
        }
        return (before, time.trimmingCharacters(in: .whitespaces), after)
    }

    /// Whether a day goes by in two halves of twelve hours here.
    @ObservationIgnored private(set) lazy var hasHalves: Bool = {
        let noon = parts(of: 12 * 60)
        return noon.before != nil || noon.after != nil
    }()

    /// For a chip: "Today", "Tomorrow", "Sun", "14 Jan".
    func name(of day: Date) -> String {
        switch daysOn(day) {
        case 0: "Today"
        case 1: "Tomorrow"
        case ..<7: day.formatted(.dateTime.weekday(.abbreviated))
        default: day.formatted(.dateTime.day().month(.abbreviated))
        }
    }

    // MARK: - A month

    func month(of day: Date) -> Date { calendar.dateInterval(of: .month, for: day)?.start ?? day }

    /// So many months on. Nil where there's no day left to pick.
    func month(_ months: Int, from month: Date) -> Date? {
        guard let other = calendar.date(byAdding: .month, value: months, to: month) else { return nil }
        return other >= self.month(of: today) && other <= lastDay ? other : nil
    }

    /// Its weeks, from the day they start on here. Nil for a day of another month.
    func weeks(of month: Date) -> [[Date?]] {
        let count = calendar.range(of: .day, in: .month, for: month)?.count ?? 0
        let skipped = (calendar.component(.weekday, from: month) - calendar.firstWeekday + 7) % 7
        let days = Array(repeating: nil, count: skipped) + (0..<count).map { Self.day($0, after: month, calendar) as Date? }
        return stride(from: 0, to: days.count, by: 7).map { from in
            (from..<from + 7).map { days.indices.contains($0) ? days[$0] : nil }
        }
    }

    /// "M", "T", "W" and so on, over the weeks.
    var weekdays: [String] {
        let all = calendar.veryShortStandaloneWeekdaySymbols
        return (0..<all.count).map { all[($0 + calendar.firstWeekday - 1) % all.count] }
    }

    func number(of day: Date) -> Int { calendar.component(.day, from: day) }
}

// MARK: - How times are written

extension Date {
    init(ms: Int64) { self.init(timeIntervalSince1970: TimeInterval(ms) / 1000) }

    var ms: Int64 { Int64(timeIntervalSince1970 * 1000) }
}

/// "9:00 am" or "21:00", whichever the phone shows, always in small letters.
func clockTime(_ date: Date) -> String {
    date.formatted(date: .omitted, time: .shortened).lowercased().replacingOccurrences(of: "\u{202F}", with: "\u{A0}")
}

/// "Today, 2:05 pm", "Tomorrow, 9:00 am", "Mon 4 Jan, 9:00 am". `within` a
/// sentence it's "today, 2:05 pm".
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
    return day + ", " + clockTime(date)
}

/// How many days on from `today` it is, and less than nothing for one that's
/// over. Not by full days: one is an hour short where the clocks change, and
/// then starts at 1:00 in some places.
private func daysOn(_ date: Date, from today: Date) -> Int {
    let calendar = Calendar.current
    return Int((calendar.startOfDay(for: date).timeIntervalSince(calendar.startOfDay(for: today)) / 86_400).rounded())
}

/// A day that's said without its year could be taken for another one's.
private let farAway = 330

/// Beside something in a list: "7:42 pm" today, "Yesterday", "12 Dec", and
/// "12 Dec 2025" for what's long ago. What stays on screen passes the model's
/// `today`, to be drawn again when that's over.
func listTime(_ ms: Int64, today: Date = .now) -> String {
    let date = Date(ms: ms)
    let days = daysOn(date, from: today)
    if days == 0 { return clockTime(date) }
    if days == -1 { return "Yesterday" }
    let day = Date.FormatStyle.dateTime.day().month(.abbreviated)
    return date.formatted(abs(days) < farAway ? day : day.year())
}

/// Over what's due on a day: "Today", "Tomorrow", "Sunday", "14 January".
func dueDay(_ date: Date, today: Date = .now) -> String {
    let days = daysOn(date, from: today)
    if days <= 0 { return "Today" }
    if days == 1 { return "Tomorrow" }
    if days < 7 { return date.formatted(.dateTime.weekday(.wide)) }
    let day = Date.FormatStyle.dateTime.day().month(.wide)
    return date.formatted(days < farAway ? day : day.year())
}

/// When something became due: "since 6:00 pm", "since yesterday", "since
/// Friday", "since 12 December".
func dueSince(_ ms: Int64, today: Date = .now) -> String {
    let date = Date(ms: ms)
    let days = daysOn(date, from: today)
    let when: String = switch days {
    case 0...: clockTime(date)
    case -1: "yesterday"
    case (-6)...: date.formatted(.dateTime.weekday(.wide))
    default: date.formatted(days > -farAway ? .dateTime.day().month(.wide) : .dateTime.day().month(.wide).year())
    }
    return "since " + when
}

/// A month by its name, "December". Its year only where it would be taken for
/// a later one.
func monthName(_ month: Date, today: Date = .now) -> (name: String, year: String?) {
    let calendar = Calendar.current
    let start = { (date: Date) in calendar.dateInterval(of: .month, for: date)?.start ?? date }
    let ago = calendar.dateComponents([.month], from: start(month), to: start(today)).month ?? 0
    return (month.formatted(.dateTime.month(.wide)), ago < 12 ? nil : month.formatted(.dateTime.year()))
}

// MARK: - Sliding

/// Where a ruler is that's slid and let go: it nears where it comes to rest by
/// the same part of what's left in every moment. In minutes of the day.
struct Glide: Equatable {
    /// How long it takes for two thirds of the way, in seconds: rolling on
    /// after a flick, and going somewhere by itself.
    static let rolling = 0.325
    static let quick = 0.11
    /// Too little to see.
    private static let nothing = 0.15

    let from: Double
    let to: Double
    let since: Date
    let pace: Double
    let rests: Bool

    /// At rest.
    init(at position: Double) {
        (from, to, since, pace, rests) = (position, position, .distantPast, Self.quick, true)
    }

    /// Let go, or sent there.
    init(from: Double, to: Double, pace: Double = Self.quick, since: Date = .now) {
        (self.from, self.to, self.since, self.pace) = (from, to, since, pace)
        rests = abs(from - to) < Self.nothing
    }

    /// Where it would come to rest by itself, let go at `speed` (a second).
    static func rest(from position: Double, speed: Double) -> Double { position + speed * rolling }

    func position(at now: Date) -> Double {
        guard !rests else { return to }
        return to + (from - to) * exp(-max(0, now.timeIntervalSince(since)) / pace)
    }

    func isOver(at now: Date) -> Bool { rests || abs(position(at: now) - to) < Self.nothing }

    /// Dragged past the end it follows less and less.
    static func held(_ position: Double, from first: Double, to last: Double) -> Double {
        func past(_ by: Double) -> Double { 60 * (1 - 1 / (by * 0.55 / 60 + 1)) }
        if position < first { return first - past(first - position) }
        if position > last { return last + past(position - last) }
        return position
    }
}
