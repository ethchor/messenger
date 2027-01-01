import SwiftUI

// Picking a time that's still to come, as drawn: a black card with the next
// days, the time, and a ruler of the day that slides under a needle. It's under
// the text box for a message that goes out later, and at the bottom of the
// screen for a reminder. The sums are in TimePick.swift. The Android app has
// the same (TimeCard.kt).

/// What a time is picked for.
enum TimeFor {
    case sending, reminding

    /// What the button does: "Send tomorrow at 9:00 am".
    @MainActor
    func words(_ pick: TimePick) -> String { (self == .sending ? "Send " : "Remind me ") + pick.words }
}

/// What's in the card. Whoever shows it gives it its ground, `TimeCardGround`.
struct TimeCard: View {
    let pick: TimePick
    let use: TimeFor
    /// Under the button, if there's something to know about it.
    var note: String?
    var canPick = true
    /// No reminder after all, for what has one.
    var none: (() -> Void)?
    /// For the Mac, where there's no other way to put a sheet away.
    var cancel: (() -> Void)?
    let done: (Date) -> Void

    @Environment(\.verticalSizeClass) private var height
    /// A month to pick another day from, in place of the time.
    @State private var showsMonth = false

    var body: some View {
        // On its side, a phone has no height for a time this big.
        let low = height == .compact
        VStack(spacing: 0) {
            // Beside the time then, to leave the text box in sight.
            if !low || showsMonth { DayChips(pick: pick, showsMonth: $showsMonth) }
            if showsMonth {
                MonthPicker(pick: pick, low: low) { show(month: false) }
                    .frame(height: low ? nil : SlidingTime.height(low: false) + 70)
                    .transition(.opacity)
            } else {
                VStack(spacing: low ? 8 : 16) {
                    SlidingTime(pick: pick, low: low)
                        .padding(.horizontal, -14)
                        .overlay(alignment: .topLeading) {
                            if low { DayChips(pick: pick, showsMonth: $showsMonth, alignment: .leading).padding(.top, 6).padding(.trailing, 150) }
                        }
                    button(use.words(pick), height: low ? 48 : 54)
                }
                .transition(.opacity)
            }
            if let note, !low || !showsMonth {
                Text(note)
                    .font(.system(size: 13))
                    .foregroundStyle(Self.quiet)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 10)
                    .padding(.top, 10)
            }
            if none != nil || cancel != nil {
                HStack(spacing: 0) {
                    if let none { other("No reminder", none) }
                    if let cancel { other("Cancel", cancel).keyboardShortcut(.cancelAction) }
                }
                .padding(.bottom, -8)
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, low ? 12 : 18)
        .environment(\.colorScheme, .dark)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(use == .sending ? "Send later" : "Remind me")
        .task {
            while !Task.isCancelled {
                pick.passes(to: .now)
                try? await Task.sleep(for: .seconds(10))
            }
        }
    }

    static let text = Color(rgb: 0xF3F2EE)
    static let quiet = Color(rgb: 0xA3A1A9)
    static let corner: CGFloat = 36

    private func show(month: Bool) {
        withAnimation(.smooth(duration: 0.28)) { showsMonth = month }
    }

    private func button(_ words: String, height: CGFloat) -> some View {
        Button {
            if let at = pick.moment() { done(at) }
        } label: {
            Text(words)
                .font(.system(size: 17, weight: .semibold))
                .tracking(-0.17)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 18)
                .frame(maxWidth: .infinity, minHeight: height, maxHeight: height)
                .background(Palette.marigold, in: Capsule())
        }
        .buttonStyle(PressScale())
        .opacity(canPick ? 1 : 0.45)
        .disabled(!canPick)
        .keyboardShortcut(.defaultAction)
    }

    private func other(_ words: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(words)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(Self.quiet)
                .frame(maxWidth: .infinity, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
    }
}

/// The card's black, in light mode too, with a little light on its upper edge.
struct TimeCardGround: View {
    static let black = LinearGradient(
        stops: [.init(color: Color(rgb: 0x1F1F23), location: 0), .init(color: Color(rgb: 0x0E0E10), location: 0.7)],
        startPoint: .top, endPoint: .bottom
    )

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: TimeCard.corner, style: .continuous)
        shape
            .fill(Self.black)
            .overlay {
                shape.strokeBorder(
                    LinearGradient(
                        stops: [.init(color: .white.opacity(0.17), location: 0), .init(color: .white.opacity(0.05), location: 0.14)],
                        startPoint: .top, endPoint: .bottom
                    ),
                    lineWidth: 1
                )
            }
    }
}

// MARK: - The day

/// The next days, and the way to all others.
private struct DayChips: View {
    let pick: TimePick
    @Binding var showsMonth: Bool
    var alignment: Alignment = .center

    var body: some View {
        // As many as there's room for: four on most phones.
        ViewThatFits(in: .horizontal) {
            row(4)
            row(3)
            row(2)
            row(1)
        }
        .frame(maxWidth: .infinity, alignment: alignment)
        .sensoryFeedback(.selection, trigger: pick.day)
    }

    private func row(_ most: Int) -> some View {
        var days = pick.nextDays(most)
        // One from the month has a chip too, in place of the last.
        if !days.contains(pick.day) { days[most - 1] = pick.day }
        return HStack(spacing: 7) {
            ForEach(days, id: \.self) { day in
                let on = day == pick.day
                Button {
                    show(month: false)
                    pick.choose(day)
                } label: {
                    Text(pick.name(of: day))
                        .font(.system(size: 15, weight: on ? .semibold : .medium))
                        .fixedSize()
                        .foregroundStyle(on ? Palette.ink : TimeCard.text)
                        .modifier(Chip(on: on))
                }
                .buttonStyle(PressScale())
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            Button { show(month: !showsMonth) } label: {
                Image(systemName: "chevron.down")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(TimeCard.text)
                    .rotationEffect(.degrees(showsMonth ? 180 : 0))
                    .frame(width: 16)
                    .modifier(Chip(on: false, side: 10))
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(showsMonth ? "Back to the time" : "Another day")
        }
    }

    private func show(month: Bool) {
        withAnimation(.smooth(duration: 0.28)) { showsMonth = month }
    }

    private struct Chip: ViewModifier {
        let on: Bool
        var side: CGFloat = 13

        func body(content: Content) -> some View {
            content
                .padding(.horizontal, side)
                .frame(height: 34)
                .background(on ? TimeCard.text : .white.opacity(0.08), in: Capsule())
                // Easier to hit than it's tall.
                .contentShape(Rectangle().inset(by: -5))
        }
    }
}

/// A month in the card, to pick any day from: a year ahead is the furthest.
private struct MonthPicker: View {
    let pick: TimePick
    /// Without the height for six weeks as they are.
    let low: Bool
    /// A day was picked.
    let picked: () -> Void
    @State private var month: Date
    /// The way it was turned, which is where the next one comes from.
    @State private var onward = true

    init(pick: TimePick, low: Bool, picked: @escaping () -> Void) {
        self.pick = pick
        self.low = low
        self.picked = picked
        _month = State(initialValue: pick.month(of: pick.day))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 7) {
                Text(month.formatted(.dateTime.month(.wide).year()))
                    .font(.display(19))
                    .displayTracking(19)
                    .foregroundStyle(TimeCard.text)
                    .padding(.leading, 9)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                turn("chevron.left", "The month before", by: -1)
                turn("chevron.right", "The next month", by: 1)
            }
            .frame(height: low ? 30 : 34)
            .padding(.top, low ? 4 : 10)
            HStack(spacing: 0) {
                ForEach(Array(pick.weekdays.enumerated()), id: \.offset) { _, name in
                    Text(name)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(TimeCard.quiet)
                        .frame(maxWidth: .infinity)
                }
            }
            .frame(height: low ? 16 : 22)
            .accessibilityHidden(true)
            VStack(spacing: 0) {
                ForEach(Array(pick.weeks(of: month).enumerated()), id: \.offset) { _, week in
                    HStack(spacing: 0) {
                        ForEach(Array(week.enumerated()), id: \.offset) { _, day in
                            if let day { self.day(day) } else { Color.clear.frame(maxWidth: .infinity) }
                        }
                    }
                    .frame(height: low ? 23 : 33)
                }
            }
            .id(month)
            .transition(.asymmetric(
                insertion: .offset(x: onward ? 30 : -30).combined(with: .opacity),
                removal: .offset(x: onward ? -30 : 30).combined(with: .opacity)
            ))
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .highPriorityGesture(
            DragGesture(minimumDistance: 16).onEnded { value in
                let across = value.translation.width
                if abs(across) > 36, abs(across) > abs(value.translation.height) { go(by: across < 0 ? 1 : -1) }
            }
        )
    }

    private func day(_ day: Date) -> some View {
        let (can, on) = (pick.has(day), day == pick.day)
        return Button {
            pick.choose(day)
            picked()
        } label: {
            Text(String(pick.number(of: day)))
                .font(.system(size: low ? 14 : 16, weight: on ? .semibold : .medium).monospacedDigit())
                .foregroundStyle(on ? Palette.ink : day == pick.today ? Palette.marigold : TimeCard.text)
                .frame(width: 42, height: low ? 22 : 31)
                .background { if on { Capsule().fill(TimeCard.text) } }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .opacity(can ? 1 : 0.28)
        .disabled(!can)
        .accessibilityLabel(day.formatted(.dateTime.weekday(.wide).day().month(.wide)))
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func turn(_ symbol: String, _ label: String, by months: Int) -> some View {
        let can = pick.month(months, from: month) != nil
        return Button { go(by: months) } label: {
            Image(systemName: symbol)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(TimeCard.text)
                .frame(width: 34, height: low ? 28 : 34)
                .background(.white.opacity(0.08), in: Capsule())
                .contentShape(Rectangle().inset(by: -5))
        }
        .buttonStyle(PressScale())
        .opacity(can ? 1 : 0.35)
        .disabled(!can)
        .accessibilityLabel(label)
    }

    private func go(by months: Int) {
        guard let other = pick.month(months, from: month) else { return }
        onward = months > 0
        withAnimation(.smooth(duration: 0.28)) { month = other }
    }
}

// MARK: - The time

/// The time, and the day's ruler under it. Dragging anywhere on them slides it.
private struct SlidingTime: View {
    let pick: TimePick
    /// Without the height for a big one.
    let low: Bool

    @State private var glide: Glide
    @State private var drag: Drag?
    /// It slides under a finger, or on from one: then it ticks.
    @State private var byHand = false
    @State private var width: CGFloat = 0
    @GestureState private var touched = false
    #if os(macOS)
    @FocusState private var focused: Bool
    #endif

    private struct Drag {
        /// Where the needle was as the finger came down.
        let from: Double
        /// It was still moving then, and the touch only stops it.
        let caught: Bool
        /// How far across the finger was once it was clear that it slides.
        var start: CGFloat?
        /// Up or down: that's for the card, or the page.
        var isOther = false
    }

    init(pick: TimePick, low: Bool) {
        self.pick = pick
        self.low = low
        _glide = State(initialValue: Glide(at: Double(pick.minute)))
    }

    static func height(low: Bool) -> CGFloat { (low ? 46 + 4 : 22 + 88 + 14) + 70 }

    var body: some View {
        withKeys(sliding)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Time")
            .accessibilityValue(pick.words)
            .accessibilityAdjustableAction { step(by: $0 == .increment ? 15 : -15) }
            .accessibilityAction(named: "An hour later") { step(by: 60) }
            .accessibilityAction(named: "An hour earlier") { step(by: -60) }
            .accessibilityAction(named: "Five minutes later") { step(by: 5) }
            .accessibilityAction(named: "Five minutes earlier") { step(by: -5) }
    }

    private var sliding: some View {
        TimelineView(.animation(paused: glide.rests)) { frame in
            let position = glide.position(at: frame.date)
            VStack(spacing: 0) {
                BigTime(pick: pick, minute: shown(at: position), size: low ? 46 : 88, alignment: low ? .trailing : .center)
                    .padding(.trailing, low ? 20 : 0)
                    .padding(.top, low ? 0 : 22)
                    .padding(.bottom, low ? 4 : 14)
                DayRuler(position: position, first: pick.first(on: pick.day) ?? 0)
                    .sensoryFeedback(trigger: Int((position / 10).rounded(.down))) { before, line in
                        // For a line that goes by, and a little more for an hour.
                        // Going back, that's the one it was past.
                        guard byHand else { return nil }
                        return max(before, line) % 6 == 0 ? .impact(weight: .light, intensity: 0.8) : .selection
                    }
            }
            .onChange(of: glide.isOver(at: frame.date)) { _, over in
                if over, drag == nil { glide = Glide(at: glide.to) }
            }
        }
        .contentShape(Rectangle())
        .gesture(slides)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .onChange(of: touched) { _, touched in
            // When the system takes the touch away: otherwise it has ended by now.
            if !touched, let drag { ended(drag, speed: 0) }
        }
        // Another day may have had to change it, or time did.
        .onChange(of: pick.minute) { _, minute in
            if drag == nil, glide.to != Double(minute) { go(to: minute) }
        }
    }

    /// On a Mac it slides with two fingers, a wheel and the arrow keys too.
    private func withKeys(_ time: some View) -> some View {
        #if os(macOS)
        time
            .background { ScrollCatcher(moved: { roll(by: $0) }, ended: { letGo(speed: 0) }) }
            .focusable()
            .focusEffectDisabled()
            .focused($focused)
            .onKeyPress(keys: [.leftArrow, .rightArrow], action: pressed)
            .onAppear { focused = true }
        #else
        time
        #endif
    }

    #if os(macOS)
    private func pressed(_ key: KeyPress) -> KeyPress.Result {
        let hours = key.modifiers.contains(.shift) || key.modifiers.contains(.option)
        let by = hours ? 60 : TimePick.step
        step(by: key.key == .leftArrow ? -by : by)
        return .handled
    }
    #endif

    /// The time at the needle as it goes by. At rest, the very one that's picked.
    private func shown(at position: Double) -> Int {
        glide.rests && drag == nil ? pick.minute : pick.step(at: position)
    }

    private var first: Double { Double(pick.first(on: pick.day) ?? 0) }

    private var slides: some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($touched) { _, touched, _ in touched = true }
            .onChanged { value in
                if drag == nil {
                    let now = Date.now
                    let from = glide.position(at: now)
                    drag = Drag(from: from, caught: !glide.isOver(at: now))
                    glide = Glide(at: from)
                }
                guard let drag, !drag.isOther else { return }
                let (across, down) = (value.translation.width, value.translation.height)
                guard let start = drag.start else {
                    // Which way it goes is clear after a little.
                    guard max(abs(across), abs(down)) > 5 else { return }
                    if abs(across) >= abs(down) { self.drag?.start = across } else { self.drag?.isOther = true }
                    return
                }
                byHand = true
                let to = drag.from - (across - start) / DayRuler.hour * 60
                glide = Glide(at: Glide.held(to, from: first, to: Double(TimePick.last)))
                pick.slide(to: pick.step(at: to))
            }
            .onEnded { value in
                guard let drag else { return }
                ended(drag, speed: -value.velocity.width / DayRuler.hour * 60)
                // A tap on the ruler: to what's there.
                if drag.start == nil, !drag.isOther, !drag.caught, value.location.y > Self.height(low: low) - 76 {
                    byHand = false
                    go(to: pick.step(at: glide.to + (value.location.x - width / 2) / DayRuler.hour * 60))
                }
            }
    }

    private func ended(_ drag: Drag, speed: Double) {
        self.drag = nil
        // A time that isn't on a step stays as it is until it slides.
        if drag.start != nil { letGo(speed: speed) } else if drag.caught { letGo(speed: 0) }
    }

    /// It rolls on, and comes to rest at a time there is to pick.
    private func letGo(speed: Double) {
        let rolls = abs(speed) > 60
        go(to: pick.step(at: Glide.rest(from: glide.to, speed: rolls ? speed : 0)), pace: rolls ? Glide.rolling : Glide.quick)
    }

    private func go(to minute: Int, pace: Double = Glide.quick) {
        let now = Date.now
        glide = Glide(from: glide.position(at: now), to: Double(minute), pace: pace, since: now)
        pick.slide(to: minute)
    }

    private func step(by minutes: Int) {
        byHand = false
        go(to: pick.step(at: Double(pick.minute + minutes)))
    }

    #if os(macOS)
    private func roll(by points: CGFloat) {
        let to = glide.position(at: .now) - points / DayRuler.hour * 60
        glide = Glide(at: min(max(to, first), Double(TimePick.last)))
        pick.slide(to: pick.step(at: to))
    }
    #endif
}

/// "9:00", large, with a small "am" beside it.
private struct BigTime: View {
    let pick: TimePick
    let minute: Int
    let size: CGFloat
    let alignment: Alignment

    var body: some View {
        let (before, time, after) = pick.parts(of: minute)
        HStack(alignment: .firstTextBaseline, spacing: size * 0.1) {
            if before != nil { small(before, other: pick.parts(of: (minute + 720) % 1440).before) }
            Text(time)
                // Digits of one width: it doesn't shake as it slides.
                .font(.display(size).monospacedDigit())
                .tracking(-0.055 * size)
                .foregroundStyle(TimeCard.text)
            if after != nil { small(after, other: pick.parts(of: (minute + 720) % 1440).after) }
        }
        .lineLimit(1)
        .fixedSize()
        .frame(height: size)
        .frame(maxWidth: .infinity, alignment: alignment)
    }

    /// As wide as the other half of the day's, for the time to stay in place.
    private func small(_ words: String?, other: String?) -> some View {
        ZStack(alignment: .leading) {
            Text(other ?? "").hidden()
            Text(words ?? "").foregroundStyle(TimeCard.quiet)
        }
        .font(.display(size * 0.295))
        .tracking(-0.006 * size)
    }
}

/// A day from midnight to midnight, `position` at the needle in the middle.
/// What's before `first` has passed.
private struct DayRuler: View {
    let position: Double
    let first: Int

    /// The width of an hour.
    static let hour: CGFloat = 35.82
    private static let twelve = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .current)?.contains("a") == true

    var body: some View {
        Canvas { context, size in
            let middle = size.width / 2
            let around = Double(middle / Self.hour) * 60 + 30
            let from = max(0, Int(((position - around) / 10).rounded(.up)))
            let to = min(24 * 6, Int(((position + around) / 10).rounded(.down)))
            guard from <= to else { return }
            for line in from...to {
                let x = middle + (Double(line * 10) - position) / 60 * Self.hour
                let light = line * 10 < first ? 0.35 : 1
                let height: CGFloat = line % 6 == 0 ? 26 : line % 3 == 0 ? 18 : 11
                let color = line % 6 == 0 ? TimeCard.text : Color(rgb: 0x6D6B73)
                context.fill(Path(roundedRect: CGRect(x: x - 1, y: 10, width: 2, height: height), cornerRadius: 1), with: .color(color.opacity(light)))
                guard line % 6 == 0 else { continue }
                let label = Text(Self.name(line / 6)).font(.system(size: 14, weight: .medium))
                let place = CGPoint(x: x, y: 57)
                context.draw(label.foregroundStyle(Color(rgb: 0x8B8991).opacity(light)), at: place)
                // Brighter the nearer it is to the needle.
                let near = max(0, 1 - abs(x - middle) / (Self.hour / 2))
                if near > 0 { context.draw(label.foregroundStyle(TimeCard.text.opacity(near)), at: place) }
            }
        }
        .mask {
            LinearGradient(
                stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.22), .init(color: .black, location: 0.78), .init(color: .clear, location: 1)],
                startPoint: .leading, endPoint: .trailing
            )
        }
        .overlay(alignment: .top) {
            Capsule()
                .fill(Palette.marigold)
                .frame(width: 4, height: 44)
                .shadow(color: Palette.marigold.opacity(0.6), radius: 9)
        }
        .frame(height: 70)
    }

    private static func name(_ hour: Int) -> String { String(twelve ? (hour + 11) % 12 + 1 : hour % 24) }
}

#if os(macOS)
/// Two fingers on the trackpad, or a mouse's wheel, slide it too. All else
/// goes past this.
private struct ScrollCatcher: NSViewRepresentable {
    let moved: (CGFloat) -> Void
    let ended: () -> Void

    func makeNSView(context: Context) -> Catcher { Catcher() }
    func updateNSView(_ view: Catcher, context: Context) { (view.moved, view.ended) = (moved, ended) }

    static func dismantleNSView(_ view: Catcher, coordinator: ()) { view.stop() }

    final class Catcher: NSView {
        var moved: (CGFloat) -> Void = { _ in }
        var ended: () -> Void = {}
        private var watching: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stop()
            guard window != nil else { return }
            watching = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
                guard let self, event.window == window, bounds.contains(convert(event.locationInWindow, from: nil)) else { return event }
                scrolled(event)
                return nil
            }
        }

        func stop() {
            if let watching { NSEvent.removeMonitor(watching) }
            watching = nil
        }

        private func scrolled(_ event: NSEvent) {
            if event.hasPreciseScrollingDeltas {
                moved(event.scrollingDeltaX)
                // It rolls on by itself, and then settles on a time.
                let over: NSEvent.Phase = [.ended, .cancelled]
                if !event.momentumPhase.isDisjoint(with: over) || !event.phase.isDisjoint(with: over) { ended() }
            } else {
                // A wheel: one step for a notch, whichever way it turns.
                let by = event.scrollingDeltaX != 0 ? event.scrollingDeltaX : event.scrollingDeltaY
                if by != 0 { moved((by > 0 ? 1 : -1) * DayRuler.hour / 60 * CGFloat(TimePick.step)) }
                ended()
            }
        }
    }
}
#endif

// MARK: - Where it is

/// Sets the composer on the card while there's a time to pick, the way it sits
/// on the keyboard.
struct OnTimeCard: ViewModifier {
    let tray: AttachmentTray?
    let canSend: Bool
    let done: (Date) -> Void

    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height
    #endif
    /// Said until it has been used once.
    @AppStorage("sendLater.used") private var used = false
    /// How tall the card was last, for its room to close without it.
    @State private var last = CardRoom.Last()
    /// How far it's pulled down, on its way to being put away. The text box
    /// goes along.
    @State private var pulled: CGFloat = 0
    @State private var pulls: Bool?

    /// What's under the screen's safe part: the home bar, where the card is at
    /// the very bottom.
    private var under: CGFloat {
        #if os(iOS)
        // Not in an iPad's sheet, or beside another app.
        width == .compact && height == .regular ? TypingField.window?.safeAreaInsets.bottom ?? 0 : 0
        #else
        0
        #endif
    }

    /// A low one is wider, with the days beside the time.
    private var widest: CGFloat {
        #if os(iOS)
        height == .compact ? 560 : 440
        #else
        440
        #endif
    }

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            content
            CardRoom(open: tray?.showsTime == true ? 1 : 0, pulled: pulled, instead: tray?.instead ?? 0, last: last) {
                if let tray, tray.showsTime || tray.givesWay, let pick = tray.time { card(pick, tray) }
            }
            .transaction(value: tray?.showsTime) { change in
                // The keyboard has room of its own.
                if tray?.givesWay == true { change.animation = nil }
            }
        }
        .geometryGroup()
        .animation(.smooth(duration: 0.3), value: tray?.showsTime)
    }

    private func card(_ pick: TimePick, _ tray: AttachmentTray) -> some View {
        TimeCard(pick: pick, use: .sending, note: used ? nil : Self.note, canPick: canSend) { at in
            used = true
            done(at)
        }
        // What's in it stays clear of the home bar; the card itself is under that.
        .padding(.bottom, max(14, under - 8))
        .frame(maxWidth: widest)
        .background { TimeCardGround() }
        .padding(.horizontal, 8)
        .padding(.top, 4)
        .padding(.bottom, 8 - under)
        .simultaneousGesture(pull)
        #if os(macOS)
        .onExitCommand { tray.close() }
        #endif
        // It hangs on the text box, and comes and goes with that. What goes
        // has to change a little, or it's gone at once.
        .transition(.asymmetric(insertion: .identity, removal: .offset(y: 1)))
    }

    /// An iPhone can't wake up for it. All others have to be on.
    static var note: String {
        #if os(iOS)
        "If Qchat is closed then, it goes out once you open it."
        #else
        "One of your devices has to be on then, and online."
        #endif
    }

    private var pull: some Gesture {
        // By the screen: the card itself moves.
        DragGesture(minimumDistance: 10, coordinateSpace: .global)
            .onChanged { value in
                if pulls == nil { pulls = value.translation.height > abs(value.translation.width) }
                if pulls == true { pulled = max(0, value.translation.height) }
            }
            .onEnded { value in
                let goes = pulls == true && (pulled > 90 || value.predictedEndTranslation.height > 260)
                pulls = nil
                if goes { tray?.close() }
                withAnimation(.smooth(duration: 0.3)) { pulled = 0 }
            }
    }
}

/// The room for the card, which opens and closes step by step: the messages
/// over it go along. From the keyboard's room, when it comes `instead` of that.
private struct CardRoom: Layout {
    final class Last { var height: CGFloat = 0 }

    var open: Double
    var pulled: CGFloat
    let instead: CGFloat
    let last: Last

    var animatableData: AnimatablePair<Double, CGFloat> {
        get { AnimatablePair(open, pulled) }
        set { (open, pulled) = (newValue.first, newValue.second) }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let card = subviews.first?.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        if let card { last.height = card.height }
        return CGSize(width: proposal.width ?? card?.width ?? 0, height: max(0, instead + (last.height - instead) * open - pulled))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: CGPoint(x: bounds.midX, y: bounds.minY), anchor: .top, proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}

/// The same card in a sheet, for a reminder, or another time for a message.
struct TimeSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let use: TimeFor
    /// No reminder after all, for what has one.
    var none: (() -> Void)?
    let done: (Int64) -> Void
    @State private var pick: TimePick
    @State private var height: CGFloat = 342

    init(use: TimeFor, picked: Int64? = nil, none: (() -> Void)? = nil, done: @escaping (Int64) -> Void) {
        self.use = use
        self.none = none
        self.done = done
        _pick = State(initialValue: TimePick(at: picked))
    }

    var body: some View {
        TimeCard(pick: pick, use: use, note: note, none: none.map { none in { leave(none) } }, cancel: cancel) { at in
            leave { done(at.ms) }
        }
        .padding(.bottom, Self.end)
        .onGeometryChange(for: CGFloat.self) { $0.size.height.rounded(.up) } action: { height = $0 }
        .frame(maxHeight: .infinity, alignment: .top)
        .presentationBackground(TimeCardGround.black)
        #if os(iOS)
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.hidden)
        .presentationCornerRadius(TimeCard.corner)
        #else
        .frame(width: 400, height: height)
        #endif
        .task { await model.notifications.refreshAuthorization() }
    }

    /// An iPhone adds the room for its home bar, if it has one.
    private static var end: CGFloat {
        #if os(iOS)
        max(0, 14 - (TypingField.window?.safeAreaInsets.bottom ?? 0))
        #else
        14
        #endif
    }

    private var note: String? {
        use == .reminding && !model.notifications.canShow
            ? "Notifications are off for Qchat. It only goes to the top of your saved messages then."
            : nil
    }

    private var cancel: (() -> Void)? {
        #if os(macOS)
        { dismiss() }
        #else
        nil
        #endif
    }

    private func leave(_ then: () -> Void) {
        dismiss()
        then()
    }
}
