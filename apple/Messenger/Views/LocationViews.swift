import MapKit
import SwiftUI

extension SharedLocation {
    var coordinate: CLLocationCoordinate2D {
        CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
    }

    var measuredAt: Date {
        Date(timeIntervalSince1970: TimeInterval(measuredAtMs) / 1000)
    }

    /// Older than ten minutes: probably not where they are now.
    func isStale(at now: Date = Date()) -> Bool {
        now.timeIntervalSince(measuredAt) > 600
    }
}

/// "Until 17:30", "Until you stop".
func sharingUntilText(_ untilMs: Int64?) -> String {
    guard let untilMs else { return "Until you stop" }
    let date = Date(timeIntervalSince1970: TimeInterval(untilMs) / 1000)
    if Calendar.current.isDateInToday(date) {
        return "Until \(date.formatted(date: .omitted, time: .shortened))"
    }
    return "Until \(date.formatted(date: .abbreviated, time: .shortened))"
}

// MARK: - Chat info

/// Share my location (and see who shares theirs) in a chat's info.
struct ChatLocationSection: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    @State private var working = false
    @State private var error: String?
    @State private var showMap = false

    private var share: LocationShare? { model.locationShare(in: conversationId) }

    private var theirs: [SharedLocation] {
        model.sharedLocations.filter { $0.conversationId == conversationId }
    }

    var body: some View {
        Section {
            if let share {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Sharing your location")
                        Text(sharingUntilText(share.untilMs))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: "location.fill").foregroundStyle(.tint)
                }
                Button("Stop sharing my location", role: .destructive) {
                    Task { await stop() }
                }
                .disabled(working)
            } else {
                Menu {
                    Button("For 1 hour") { Task { await start(until: Date().addingTimeInterval(3600)) } }
                    Button("Until end of day") { Task { await start(until: endOfToday) } }
                    Button("Until I stop") { Task { await start(until: nil) } }
                } label: {
                    Label("Share my location", systemImage: "location")
                }
                .disabled(working)
            }
            if !theirs.isEmpty {
                Button {
                    showMap = true
                } label: {
                    Label(
                        theirs.count == 1
                            ? "\(model.name(theirs[0].username)) is sharing their location"
                            : "\(theirs.count) people are sharing their location",
                        systemImage: "map"
                    )
                }
            }
            if model.location.isDenied {
                Text("Location access is off for Messenger. Turn it on in System Settings to share your location.")
                    .font(.footnote)
                    .foregroundStyle(.orange)
            } else if share != nil && !model.location.sharesInBackground {
                Button("Keep sharing when Messenger is closed") { model.location.requestAccess() }
            }
            if let error {
                Text(error).font(.footnote).foregroundStyle(.red)
            }
        } header: {
            Text("Location")
        } footer: {
            Text("Your location is end-to-end encrypted. Only the people in this chat see it, only while you share, and you can stop at any time.")
        }
        .sheet(isPresented: $showMap) {
            PeopleMapView()
        }
    }

    private var endOfToday: Date {
        let calendar = Calendar.current
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: Date())) ?? Date()
        return tomorrow.addingTimeInterval(-60)
    }

    private func start(until: Date?) async {
        working = true
        defer { working = false }
        do {
            try await model.startSharingLocation(in: conversationId, until: until)
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }

    private func stop() async {
        working = true
        defer { working = false }
        do {
            try await model.stopSharingLocation(in: conversationId)
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }
}

// MARK: - Map

/// Everyone sharing their location with you, on one map.
struct PeopleMapView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isPresented) private var isPresented
    @State private var position: MapCameraPosition = .userLocation(fallback: .automatic)
    @State private var selection: String?

    var body: some View {
        NavigationStack {
            Map(position: $position, selection: $selection) {
                // You: your own sticker on a pin with a blue ground dot.
                if let me = lastKnownLocation(model.location), let mine = model.account?.username {
                    Annotation("You", coordinate: me.coordinate, anchor: .bottom) {
                        BalloonPin(size: 40, ink: model.ink(for: mine).color, isMe: true) {
                            Avatar(title: mine, size: 40)
                        }
                        .accessibilityLabel("Your location")
                    }
                    .annotationTitles(.hidden)
                } else {
                    UserAnnotation()
                }
                ForEach(model.sharedLocations, id: \.username) { person in
                    MapCircle(center: person.coordinate, radius: CLLocationDistance(max(person.accuracyM, 5)))
                        .foregroundStyle(model.ink(for: person.username).color.opacity(0.12))
                        .stroke(model.ink(for: person.username).color.opacity(0.4), lineWidth: 1)
                    Annotation(model.name(person.username), coordinate: person.coordinate, anchor: .bottom) {
                        PersonPin(person: person, me: lastKnownLocation(model.location), selected: selection == person.username)
                    }
                    .annotationTitles(.hidden)
                    .tag(person.username)
                }
            }
            .mapControls {
                MapUserLocationButton()
                MapCompass()
                MapScaleView()
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if model.sharedLocations.isEmpty && model.locationShares.isEmpty {
                    // As designed: the card floats on the map, above the tabs.
                    EmptyMapCard()
                        .padding(.horizontal, 16)
                        .padding(.bottom, isPresented ? 16 : 96)
                } else {
                    panel
                }
            }
            #if os(iOS)
            // As the Map tab: the big title and a reassurance, over the map.
            .safeAreaInset(edge: .top, spacing: 0) {
                if !isPresented {
                    // The promise as a line under the title, so neither
                    // wraps at large text sizes.
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Map").font(.display(30)).displayTracking(30).foregroundStyle(Palette.text).lineLimit(1)
                        Text("Only the people you share with see where you are")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(Palette.text.opacity(0.8))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.top, 6)
                    .padding(.bottom, 14)
                    // Blurred behind the words, so that the names on the map
                    // don't run through them, and clear just below.
                    .background {
                        Rectangle()
                            .fill(.regularMaterial)
                            .overlay(Palette.home.opacity(0.4))
                            .mask {
                                VStack(spacing: 0) {
                                    Color.black
                                    LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: 32)
                                }
                            }
                            .padding(.bottom, -20)
                            .ignoresSafeArea()
                            .allowsHitTesting(false)
                    }
                }
            }
            .toolbar(isPresented ? .visible : .hidden, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .navigationTitle("Map")
            .toolbar {
                // In a sheet on the Mac; as the iPhone's Map tab there's nothing to close.
                if isPresented {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { dismiss() }
                    }
                }
            }
            .onChange(of: selection) { _, name in
                guard let name, let person = model.sharedLocations.first(where: { $0.username == name }) else { return }
                withAnimation {
                    position = .region(MKCoordinateRegion(center: person.coordinate, latitudinalMeters: 1500, longitudinalMeters: 1500))
                }
            }
            // Shows everyone (and us) when the map opens and when someone
            // starts or stops sharing, unless the map was moved by hand.
            .onChange(of: model.sharedLocations.map(\.username), initial: true) {
                guard !position.positionedByUser, selection == nil else { return }
                frameEveryone()
            }
            // Keeps "updated … ago" honest and notices shares that ended.
            .task {
                while !Task.isCancelled {
                    await model.refreshLocations()
                    try? await Task.sleep(nanoseconds: 15_000_000_000)
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 720, minHeight: 560)
        #endif
    }

    private var panel: some View {
        VStack(alignment: .leading, spacing: 10) {
            Capsule().fill(Palette.line).frame(width: 38, height: 5).frame(maxWidth: .infinity)
            if !model.sharedLocations.isEmpty {
                Text("Sharing with you")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .padding(.horizontal, 4)
            }

            ForEach(model.sharedLocations, id: \.username) { person in
                PersonRow(person: person, me: model.location.current) {
                    selection = person.username
                } directions: {
                    openDirections(to: person)
                }
            }
            // Each of ours on a light card of its own (no rule above).
            ForEach(model.locationShares, id: \.conversationId) { share in
                HStack(spacing: 12) {
                    Image(systemName: "location.fill")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .frame(width: 36, height: 36)
                        .background(Palette.marigold, in: Circle())
                    VStack(alignment: .leading, spacing: 2) {
                        Text("You're sharing with \(model.chatName(share.conversationId) ?? share.title)")
                            .font(.system(size: 15, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                        Text(sharingUntilText(share.untilMs)).font(.system(size: 13)).foregroundStyle(Palette.secondary)
                    }
                    Spacer(minLength: 8)
                    Button {
                        Task { try? await model.stopSharingLocation(in: share.conversationId) }
                    } label: {
                        Text("Stop")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundStyle(Palette.danger)
                            .padding(.horizontal, 14)
                            .frame(height: 34)
                            .overlay(Capsule().strokeBorder(Palette.line, lineWidth: 1.5))
                    }
                    .buttonStyle(PressScale())
                }
                .foregroundStyle(Palette.text)
                .padding(12)
                .background(Palette.home, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 10)
        // Clear of the floating tabs (as the empty card is); the sheet's
        // colour still runs to the bottom of the screen.
        .padding(.bottom, isPresented ? 16 : 96)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            UnevenRoundedRectangle(topLeadingRadius: 26, topTrailingRadius: 26, style: .continuous)
                .fill(Palette.surface)
                .ignoresSafeArea(edges: .bottom)
        }
    }

    private func frameEveryone() {
        var points = model.sharedLocations.map(\.coordinate)
        guard !points.isEmpty else {
            position = .userLocation(fallback: .automatic)
            return
        }
        if let me = model.location.current?.coordinate {
            points.append(me)
        }
        withAnimation {
            position = .region(Self.region(fitting: points))
        }
    }

    /// A region around all the points, with room at the edges, and at least
    /// a kilometre or so across so one person isn't shown at street level.
    static func region(fitting points: [CLLocationCoordinate2D]) -> MKCoordinateRegion {
        let latitudes = points.map(\.latitude)
        let longitudes = points.map(\.longitude)
        let (south, north) = (latitudes.min() ?? 0, latitudes.max() ?? 0)
        let (west, east) = (longitudes.min() ?? 0, longitudes.max() ?? 0)
        return MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: (south + north) / 2, longitude: (west + east) / 2),
            span: MKCoordinateSpan(
                latitudeDelta: min(max((north - south) * 1.6, 0.012), 170),
                longitudeDelta: min(max((east - west) * 1.6, 0.012), 360)
            )
        )
    }

    private func openDirections(to person: SharedLocation) {
        let item = MKMapItem(placemark: MKPlacemark(coordinate: person.coordinate))
        item.name = model.name(person.username)
        item.openInMaps(launchOptions: [MKLaunchOptionsDirectionsModeKey: MKLaunchOptionsDirectionsModeDefault])
    }
}

/// An avatar on the map. Greyed out when the position is old.
/// Someone sharing with you: their sticker on a balloon pin, a halo while
/// live, and their name and distance under it.
private struct PersonPin: View {
    @Environment(AppModel.self) private var model
    let person: SharedLocation
    let me: CLLocation?
    let selected: Bool

    private var label: String {
        guard let me else { return model.name(person.username) }
        let metres = me.distance(from: CLLocation(latitude: person.latitude, longitude: person.longitude))
        let away = metres < 1000 ? "\(Int((metres / 10).rounded()) * 10) m" : String(format: "%.1f km", metres / 1000)
        return "\(model.name(person.username)) · \(away)"
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 60)) { context in
            let stale = person.isStale(at: context.date)
            BalloonPin(size: selected ? 54 : 46, ink: model.ink(for: person.username).color, live: !stale, label: label, pressed: selected) {
                Avatar(title: person.username, size: selected ? 54 : 46)
            }
            .saturation(stale ? 0 : 1)
            .opacity(stale ? 0.75 : 1)
            .animation(.spring(duration: 0.25), value: selected)
        }
        .accessibilityLabel("\(model.name(person.username))'s location")
    }
}

private struct PersonRow: View {
    @Environment(AppModel.self) private var model
    let person: SharedLocation
    let me: CLLocation?
    let focus: () -> Void
    let directions: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Avatar(title: person.username, size: 36)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.name(person.username)).font(.headline)
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    Text(detail(now: context.date))
                        .font(.caption)
                        .foregroundStyle(person.isStale(at: context.date) ? Color.orange : Color.secondary)
                }
            }
            Spacer(minLength: 8)
            if let battery = person.batteryPercent {
                Label("\(battery)%", systemImage: batterySymbol(battery))
                    .font(.caption)
                    .foregroundStyle(battery <= 15 ? Color.red : Color.secondary)
            }
            Button(action: directions) {
                Image(systemName: "arrow.triangle.turn.up.right.circle.fill")
                    .font(.title2)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.tint)
            .accessibilityLabel("Directions to \(model.name(person.username))")
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: focus)
    }

    private func detail(now: Date) -> String {
        var parts: [String] = []
        if now.timeIntervalSince(person.measuredAt) < 60 {
            parts.append("Updated just now")
        } else {
            let formatter = RelativeDateTimeFormatter()
            formatter.unitsStyle = .abbreviated
            parts.append("Updated \(formatter.localizedString(for: person.measuredAt, relativeTo: now))")
        }
        if let me {
            let metres = me.distance(from: CLLocation(latitude: person.latitude, longitude: person.longitude))
            parts.append(distanceAway(metres))
        }
        if let speed = person.speedMps, speed > 1.5 {
            let measurement = Measurement(value: Double(speed), unit: UnitSpeed.metersPerSecond)
            parts.append(measurement.formatted(.measurement(width: .abbreviated, usage: .general, numberFormatStyle: .number.precision(.fractionLength(0)))))
        }
        return parts.joined(separator: " · ")
    }

    private func batterySymbol(_ level: UInt8) -> String {
        switch level {
        case ..<13: return "battery.0percent"
        case ..<38: return "battery.25percent"
        case ..<63: return "battery.50percent"
        case ..<88: return "battery.75percent"
        default: return "battery.100percent"
        }
    }
}

/// "350 m away", "2.4 km away": straight-line, the same on every platform.
func distanceAway(_ metres: Double) -> String {
    if metres < 1000 { return "\(Int((metres / 10).rounded()) * 10) m away" }
    return String(format: "%.1f km away", metres / 1000)
}

/// Where this device last was, if location is allowed: the live fix while
/// sharing, else the system's cached one. Nothing is asked for.
@MainActor
func lastKnownLocation(_ service: LocationService) -> CLLocation? {
    if let current = service.current { return current }
    guard !service.isDenied, service.authorization != .notDetermined else { return nil }
    return LastKnown.manager.location
}

@MainActor
private enum LastKnown {
    static let manager = CLLocationManager()
}

/// Sharing live location with a chat, as designed: who sees it, a little map
/// with you on it, how long, a note about "Always", and Share.
struct LiveLocationSetup: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    let done: () -> Void
    @State private var choice = 0
    @State private var working = false
    @State private var error: String?

    private var name: String { model.chatName(conversationId) ?? "them" }

    private var choices: [(String, String, Date?)] {
        let hour = Date().addingTimeInterval(3600)
        let night = Calendar.current.date(bySettingHour: 23, minute: 59, second: 0, of: .now)
        return [
            ("For 1 hour", "Until " + hour.formatted(date: .omitted, time: .shortened), hour),
            ("Until end of day", "Until " + (night ?? hour).formatted(date: .omitted, time: .shortened), night),
            ("Until you stop", "You decide when", nil),
        ]
    }

    private var needsAlways: Bool {
        #if os(iOS)
        choice > 0 && model.location.authorization != .authorizedAlways
        #else
        false
        #endif
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Share live location with \(name)").font(.display(22))
                Text("Only \(name) sees it, encrypted like a message. The server never sees a place.")
                    .font(.system(size: 14))
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 20)
            MiniMap(label: "You")
                .frame(height: 130)
                .padding(.horizontal, 16)
            KitCard(radius: 24) {
                ForEach(Array(choices.enumerated()), id: \.offset) { i, item in
                    if i > 0 { KitSeparator() }
                    Button { choice = i } label: {
                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 1) {
                                Text(item.0).font(.system(size: 16, weight: .semibold))
                                Text(item.1).font(.system(size: 12.5)).foregroundStyle(Palette.secondary)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            PickTick(on: choice == i)
                        }
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 14)
                        .frame(height: 54)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(choice == i ? .isSelected : [])
                }
            }
            .padding(.horizontal, 16)
            if needsAlways {
                HStack(alignment: .top, spacing: 10) {
                    Text("📍").font(.system(size: 16))
                    Text("To keep sharing when Messenger is closed, allow location **Always** next. Otherwise it pauses while the app is in the background.")
                        .font(.system(size: 13.5))
                        .fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(Color(rgb: 0x5A3E00))
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .background(Color(rgb: 0xFFF1C7), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .padding(.horizontal, 16)
                .transition(.opacity)
            }
            if let error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger).padding(.horizontal, 20)
            }
            Button { Task { await share() } } label: {
                Group {
                    if working { ProgressView() } else { Text("Share") }
                }
                .font(.system(size: 17, weight: .bold))
                .foregroundStyle(Palette.ink)
                .frame(maxWidth: .infinity, minHeight: 56)
                .background(Palette.marigold, in: Capsule())
            }
            .buttonStyle(PressScale())
            .disabled(working)
            .padding(.horizontal, 16)
        }
        .animation(.easeOut(duration: 0.2), value: needsAlways)
    }

    private func share() async {
        working = true
        defer { working = false }
        do {
            try await model.startSharingLocation(in: conversationId, until: choices[choice].2)
            let until = choices[choice].2 == nil ? "until you stop" : choices[choice].1.lowercased()
            model.showToast("Sharing with \(name) \(until)")
            done()
        } catch {
            self.error = error.userMessage
        }
    }
}

/// A drawn street grid with a blue dot and a label: the setup's little map.
struct MiniMap: View {
    @Environment(AppModel.self) private var model
    let label: String

    var body: some View {
        Canvas { context, size in
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Color(light: 0xECEEE6, dark: 0x16181B)))
            var roads = Path()
            for x in stride(from: CGFloat(0), through: size.width, by: 54) { roads.addRect(CGRect(x: x, y: 0, width: 4, height: size.height)) }
            for y in stride(from: CGFloat(0), through: size.height, by: 54) { roads.addRect(CGRect(x: 0, y: y, width: size.width, height: 4)) }
            context.fill(roads, with: .color(Color(light: 0xFFFFFF, dark: 0x24272C)))
        }
        .overlay {
            // You, as on the map: your sticker on a pin with a blue ground dot.
            if let mine = model.account?.username {
                BalloonPin(size: 42, ink: model.ink(for: mine).color, isMe: true) {
                    Avatar(title: mine, size: 42)
                }
                .offset(y: -28)
            }
        }
        .overlay(alignment: .bottomLeading) {
            Text(label)
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 10)
                .frame(height: 26)
                .background(Palette.surface, in: Capsule())
                .padding(10)
        }
        .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
        .accessibilityHidden(true)
    }
}

/// Friends on map pins, bobbing gently: the empty map card's stickers, a
/// hint of what the map looks like once someone shares.
struct FloatingPins: View {
    private struct Pin {
        let drawing: AvatarDrawing
        let colour: UInt32
        let ink: UInt32
        let x: CGFloat, y: CGFloat
        let size: CGFloat
        let delay: Double
        var live = false
    }

    private let pins = [
        Pin(drawing: .fox, colour: 0xFFE3C7, ink: 0xE8743B, x: 0.28, y: 0.62, size: 38, delay: 0),
        Pin(drawing: .dinosaur, colour: 0xD9F2DF, ink: 0x2E9E5B, x: 0.50, y: 0.5, size: 46, delay: 0.7, live: true),
        Pin(drawing: .panda, colour: 0xE6E1F7, ink: 0x7A6BD6, x: 0.72, y: 0.64, size: 38, delay: 1.3),
    ]

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var start = Date()

    var body: some View {
        GeometryReader { geo in
            TimelineView(.animation(paused: reduceMotion)) { context in
                let t = context.date.timeIntervalSince(start)
                ForEach(pins.indices, id: \.self) { i in
                    let pin = pins[i]
                    let bob = reduceMotion ? 0 : sin((t + pin.delay) * 1.6) * 6
                    let tilt = reduceMotion ? 0 : sin((t + pin.delay) * 1.1) * 4
                    BalloonPin(size: pin.size, ink: Color(rgb: pin.ink), live: pin.live) {
                        AvatarArt(drawing: pin.drawing, background: Color(rgb: pin.colour))
                    }
                    .rotationEffect(.degrees(tilt), anchor: .bottom)
                        .position(x: geo.size.width * pin.x, y: geo.size.height * pin.y + bob)
                }
            }
        }
        .accessibilityHidden(true)
    }
}
