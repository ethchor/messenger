import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// The box under a chat or a thread: text, the files going with it, and a
/// button to hold for a voice message.
struct MessageComposer: View {
    @Binding var text: String
    let placeholder: String
    /// Files for the next message; nil where none can be added.
    var tray: AttachmentTray?
    /// The chat, so the attach sheet can share a live location. Nil in a thread.
    var conversationId: String?
    /// Whom "@" can mention here, asked once it's typed. Nil in a 1:1 chat.
    var mentionable: (() async -> Mentionable)?
    /// The link in the text, and what will go along with it.
    let links: LinkTyping
    let onSend: () -> Void
    /// A voice message was recorded: send it.
    var onVoiceNote: ((VoiceNote) -> Void)?
    /// A poll was made: send it.
    var onPoll: ((NewPoll) -> Void)?
    /// What holding the send button offers.
    var more: SendMenu?

    @Environment(AppModel.self) private var model
    @State private var recorder = VoiceRecorder()
    @GestureState private var holding = false
    @State private var cancelling = false
    @State private var hint: String?
    @State private var lineHeight: CGFloat = 46
    @State private var mentions = MentionTyping()
    @FocusState private var typing: Bool
    /// Where the text field is, in the window.
    @State private var place = Place()
    /// Words are selected in the text.
    @State private var selecting = false

    private var hasText: Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var canSend: Bool {
        (hasText || tray?.hasFiles == true) && tray?.isPreparing != true
    }

    /// The microphone takes the send button's place while there's nothing to send.
    private var showsMicrophone: Bool {
        onVoiceNote != nil && !hasText && (tray?.isEmpty ?? true)
    }

    private func textChanged(from old: String, to new: String) {
        if let mentionable { mentions.textChanged(from: old, to: new, whoIsHere: mentionable) }
        guard model.linkPreviews else { return }
        // Files go without a preview, so nothing is read then.
        let alone = tray?.isEmpty ?? true
        links.textChanged(from: old, to: new, read: alone ? { await model.readLink($0) } : nil)
    }

    var body: some View {
        VStack(spacing: 0) {
            if let tray, !tray.isEmpty {
                TrayStrip(tray: tray)
            } else {
                // Files go without: the message shows them already.
                LinkTypingBar(typing: links)
            }
            if let hint {
                Text(hint)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.top, 6)
                    .transition(.opacity)
            }
            if !mentions.matches.isEmpty {
                MentionPicker(typing: mentions) { text = mentions.pick($0, in: text) }
                    .padding(.horizontal, 10)
                    .padding(.top, 6)
                    .transition(.opacity)
            }
            HStack(alignment: .bottom, spacing: 8) {
                if selecting, !recorder.isRecording {
                    FormatMenu()
                        .frame(height: lineHeight)
                } else if let tray, !recorder.isRecording {
                    AttachMenu(tray: tray, conversationId: conversationId, onPoll: onPoll, type: type)
                        .frame(height: lineHeight)
                }
                if recorder.isRecording {
                    RecordingBar(recorder: recorder, cancelling: cancelling)
                } else {
                    // A light field with dark text, in both modes.
                    TextField(text: $text, prompt: Text(tray?.isEmpty == false ? "Add a caption" : Self.hint(placeholder)).foregroundStyle(Color(rgb: 0x6B6960)), axis: .vertical) {
                        Text(placeholder)
                    }
                        .lineLimit(1...6)
                        .textFieldStyle(.plain)
                        .foregroundStyle(Palette.ink)
                        .tint(Color(rgb: 0x7A5600))
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                        .background(Palette.field, in: RoundedRectangle(cornerRadius: 23, style: .continuous))
                        // On the light chat a hairline keeps the white field visible.
                        .overlay(RoundedRectangle(cornerRadius: 23, style: .continuous).strokeBorder(Palette.fieldLine, lineWidth: 1))
                        .environment(\.colorScheme, .light)
                        .background {
                            // One line of the field, measured: the buttons
                            // beside it are this tall, so they sit centred on
                            // its last line however many lines it grows to.
                            Text(" ")
                                .padding(.vertical, 12)
                                .hidden()
                                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { lineHeight = $0 }
                        }
                        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { place.frame = $0 }
                        .selectsWords($selecting)
                        .onSubmit { if !pickSelected() { send() } }
                        // On a keyboard, the list of people is worked with
                        // the arrows, Return or Tab, and Escape.
                        .onKeyPress(.upArrow) { mentions.move(-1) ? .handled : .ignored }
                        .onKeyPress(.downArrow) { mentions.move(1) ? .handled : .ignored }
                        .onKeyPress(.escape) { mentions.close() || tray?.close() == true ? .handled : .ignored }
                        .onKeyPress(.return) { pickSelected() ? .handled : .ignored }
                        .onKeyPress(.tab) { pickSelected(orFirst: true) ? .handled : .ignored }
                        .onChange(of: text) { old, new in textChanged(from: old, to: new) }
                        .focused($typing)
                        #if os(iOS)
                        .overlay {
                            if tray?.isOpen == true {
                                Color.clear
                                    .contentShape(Rectangle())
                                    .onTapGesture(perform: type)
                                    .accessibilityHidden(true)
                            }
                        }
                        #endif
                }
                if showsMicrophone {
                    microphone
                        .frame(height: lineHeight)
                } else {
                    SendButton(tray: tray, canSend: canSend, more: more, send: send, pickTime: { tray?.pickTime() }, sendNow: sendNow)
                        .frame(height: lineHeight)
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        }
        .animation(.easeInOut(duration: 0.15), value: hint)
        .animation(.easeOut(duration: 0.12), value: mentions.matches)
        .animation(.easeOut(duration: 0.15), value: links.link)
        .animation(.timingCurve(0.25, 1.25, 0.4, 1, duration: 0.42), value: tray?.isEmpty)
        .animation(.spring(duration: 0.3, bounce: 0.3), value: showsMicrophone)
        .onChange(of: holding) { _, held in
            if held { startRecording() } else { stopRecording() }
        }
        .onChange(of: tray?.isOpen == true) { _, open in if open { typing = false } }
        // Once there's something in the message that can't wait, or nothing at all.
        .onChange(of: more?.later == nil) { _, never in if never { tray?.sendsNow() } }
        .onChange(of: hasText) { _, has in if !has, tray?.isOpen != true { tray?.sendsNow() } }
        .modifier(OnTimeCard(tray: tray, canSend: canSend, done: sendLater))
        #if os(iOS)
        .modifier(OnMediaSheet(tray: tray, conversationId: conversationId, onPoll: onPoll, type: type))
        #endif
        .onDisappear {
            if recorder.isRecording { recorder.cancel() }
        }
    }

    /// The Mac says how to send.
    private static func hint(_ placeholder: String) -> String {
        #if os(macOS)
        placeholder == "Message" ? "Message  ·  ⏎ sends" : placeholder
        #else
        placeholder
        #endif
    }

    /// Back to the text: the keyboard takes the place of the card.
    private func type() {
        #if os(iOS)
        tray?.awaitKeyboard()
        TypingField.type(in: place.frame)
        #endif
        typing = true
    }

    /// Changes while things move, and nothing is drawn from it.
    private final class Place { var frame = CGRect.zero }

    private func send() {
        guard canSend else { return }
        guard let tray, let time = tray.time else { return sendNow() }
        // The clock: to the card, or at the time that's picked there.
        guard tray.showsTime else { return tray.pickTime() }
        if let at = time.moment() { sendLater(at) }
    }

    private func sendNow() {
        tray?.sendsNow()
        tray?.close()
        onSend()
    }

    private func sendLater(_ at: Date) {
        guard canSend, let later = more?.later else { return }
        tray?.close()
        later(at.ms)
    }

    /// Takes the highlighted person in the list, if it's open.
    private func pickSelected(orFirst: Bool = false) -> Bool {
        guard let i = mentions.selected ?? (orFirst ? 0 : nil), mentions.matches.indices.contains(i) else { return false }
        text = mentions.pick(mentions.matches[i], in: text)
        return true
    }

    // MARK: - Voice messages

    private var microphone: some View {
        Image(systemName: "mic.fill")
            .font(.system(size: 18, weight: .semibold))
            .foregroundStyle(Palette.ink)
            .frame(width: 46, height: 46)
            .background(Circle().fill(recorder.isRecording ? (cancelling ? Color(rgb: 0xFF6B5E) : Palette.marigold) : Palette.green))
            .scaleEffect(recorder.isRecording ? 1.35 : 1)
            .animation(.spring(duration: 0.3, bounce: 0.35), value: recorder.isRecording)
            .contentShape(Circle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .updating($holding) { _, state, _ in state = true }
                    .onChanged { value in cancelling = value.translation.width < -80 }
            )
            .accessibilityElement()
            .accessibilityLabel(recorder.isRecording ? "Stop and send the voice message" : "Record a voice message")
            .accessibilityHint("Hold to record, and let go to send.")
            .accessibilityAddTraits(.isButton)
            // Holding isn't possible with VoiceOver: a tap starts, the next sends.
            .accessibilityAction {
                if recorder.isRecording { stopRecording() } else { startRecording() }
            }
    }

    private func startRecording() {
        cancelling = false
        switch VoiceRecorder.access {
        case .allowed:
            do {
                try recorder.start()
            } catch {
                show(error.userMessage)
            }
        case .notAsked:
            // Once allowed, they hold the button again.
            Task { _ = await VoiceRecorder.requestAccess() }
        case .denied:
            #if os(iOS)
            show("To record voice messages, allow Qchat to use the microphone in Settings.")
            #else
            show("To record voice messages, allow Qchat in System Settings → Privacy & Security → Microphone.")
            #endif
        }
    }

    private func stopRecording() {
        guard recorder.isRecording else { return }
        if cancelling {
            recorder.cancel()
            cancelling = false
        } else if let note = recorder.finish() {
            onVoiceNote?(note)
        } else {
            show("Hold to record, and let go to send.")
        }
    }

    private func show(_ message: String) {
        hint = message
        Task {
            try? await Task.sleep(for: .seconds(3))
            if hint == message { hint = nil }
        }
    }
}

/// Over the box in a thread, once the reply is to show in the chat too.
struct AlsoInChatBar: View {
    let stop: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "bubble.left.and.bubble.right").foregroundStyle(Palette.marigold)
            Text("Shows in the chat too").font(.caption.bold())
            Spacer()
            Button(action: stop) { Image(systemName: "xmark.circle.fill") }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .accessibilityLabel("Only in the thread")
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 12)
        .background(Color.incomingBubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 10)
        .padding(.top, 6)
    }
}

/// While a voice message records: how long so far, how loud, and how to
/// cancel it.
private struct RecordingBar: View {
    let recorder: VoiceRecorder
    let cancelling: Bool

    var body: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(.red)
                .frame(width: 8, height: 8)
                .opacity(Int(recorder.elapsed * 2) % 2 == 0 ? 1 : 0.3)
            Text(durationText(seconds: recorder.elapsed))
                .font(.body.monospacedDigit())
            Waveform(levels: Data(recorder.levels.suffix(40).map { UInt8($0 * 255) }), progress: 1)
                .frame(height: 20)
                .foregroundStyle(.secondary)
            Text(cancelling ? "Let go to cancel" : "‹ Slide to cancel")
                .font(.caption)
                .foregroundStyle(cancelling ? Color.red : Color.secondary)
                .fixedSize()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 46)
        .background(Color.incomingBubble, in: RoundedRectangle(cornerRadius: 23, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Recording, \(durationText(seconds: recorder.elapsed))")
    }
}

// MARK: - Files for the next message

/// What the card under the composer shows: what there is to add, the camera,
/// or the photos and videos there are.
enum MediaSide { case choices, camera, photos }

/// Files picked for the next message, made ready to send as soon as they're
/// picked. They go with the message, its text as their caption. And what's
/// open around the composer meanwhile.
@MainActor
@Observable
final class AttachmentTray {
    struct Item: Identifiable {
        let id = UUID()
        var state: State
        /// Which of the phone's photos it is, if it's from there.
        var asset: String?
    }

    enum State {
        case preparing
        case ready(PreparedFile)
        case failed(String)

        var file: PreparedFile? {
            if case .ready(let file) = self { return file }
            return nil
        }
    }

    private(set) var items: [Item] = []

    /// What's open under the composer to add to it. iPhone and iPad only.
    var panel: MediaSide?
    /// When the message goes, if that's later. It stays picked while one goes
    /// back to the text.
    private(set) var time: TimePick?
    /// The card to pick it is open under the composer.
    private(set) var showsTime = false
    /// What the keyboard takes of the page.
    @ObservationIgnored var keyboard: CGFloat = 0
    /// What it took as the card came in its place.
    private(set) var instead: CGFloat = 0
    /// The keyboard is taking the card's place, and isn't over all of it yet.
    private(set) var givesWay = false
    /// The menu of the held send button.
    let choices = SendChoices()

    /// One of the cards is there.
    var isOpen: Bool { panel != nil || showsTime }

    func open(_ side: MediaSide) {
        instead = 0
        showsTime = false
        panel = side
    }

    /// The card with the time that's picked, or to start with.
    func pickTime() {
        if time == nil { time = TimePick() }
        panel = nil
        (instead, givesWay) = (keyboard, false)
        showsTime = true
    }

    /// Puts away what's open. Without the card, the message goes at once again.
    @discardableResult
    func close() -> Bool {
        guard isOpen else { return false }
        if showsTime { time = nil }
        instead = 0
        showsTime = false
        panel = nil
        return true
    }

    /// The message doesn't wait after all.
    func sendsNow() {
        instead = 0
        showsTime = false
        time = nil
    }

    #if os(iOS)
    /// The card has given way to the keyboard, which isn't there yet.
    private(set) var awaitsKeyboard = false
    /// A card is where the keyboard would be, or was until the keyboard is.
    var holdsBottom: Bool { isOpen || awaitsKeyboard }

    /// The composer stays up meanwhile, instead of going down and up again:
    /// the card with the time stays until the keyboard is over it.
    func awaitKeyboard() {
        panel = nil
        awaitsKeyboard = true
        Task {
            // With a keyboard on the desk, none comes.
            try? await Task.sleep(for: .milliseconds(600))
            stopAwaiting(it: false)
        }
    }

    func keyboardCame() { stopAwaiting(it: true) }

    private func stopAwaiting(it came: Bool) {
        guard awaitsKeyboard else { return }
        (instead, givesWay) = (0, came && showsTime)
        withAnimation(.smooth(duration: 0.3)) {
            awaitsKeyboard = false
            showsTime = false
        }
        guard givesWay else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(350))
            givesWay = false
        }
    }
    #endif

    var isEmpty: Bool { items.isEmpty }
    var hasFiles: Bool { items.contains { $0.state.file != nil } }

    var isPreparing: Bool {
        items.contains { if case .preparing = $0.state { return true } else { return false } }
    }

    /// How many more fit in one message.
    var room: Int { max(0, MediaLimits.files - items.count) }

    func add(_ picked: [PhotosPickerItem]) {
        for item in picked.prefix(room) {
            prepare { try await Self.load(item) }
        }
    }

    #if os(iOS)
    /// What's in it from the phone's photos, in order.
    var picked: [String] { items.compactMap(\.asset) }

    /// One of the phone's photos or videos: in if it wasn't, out if it was.
    func toggle(_ asset: PHAsset) {
        if let item = items.first(where: { $0.asset == asset.localIdentifier }) { return remove(item.id) }
        guard room > 0 else { return }
        prepare(asset.localIdentifier) {
            guard asset.mediaType == .video else {
                let data = try await RecentMedia.photo(asset)
                return try await Task.detached(priority: .userInitiated) { try MediaPreparation.photo(data) }.value
            }
            let file = try await RecentMedia.video(asset)
            defer { AppFiles.delete(file) }
            return try await Task.detached(priority: .userInitiated) { try await MediaPreparation.video(at: file) }.value
        }
    }
    #endif

    func add(files urls: [URL]) {
        for url in urls.prefix(room) {
            prepare { try await Task.detached(priority: .userInitiated) { try MediaPreparation.file(at: url) }.value }
        }
    }

    func remove(_ id: UUID) {
        guard let index = items.firstIndex(where: { $0.id == id }) else { return }
        if let file = items[index].state.file {
            AppFiles.remove([file.attachment])
        }
        items.remove(at: index)
    }

    /// Hands the prepared files over for sending and empties the tray.
    func take() -> [NewAttachment] {
        let files = items.compactMap { $0.state.file?.attachment }
        items = []
        return files
    }

    /// Empties the tray, deleting what was prepared.
    func clear() {
        AppFiles.remove(take())
    }

    private func prepare(_ asset: String? = nil, _ work: @escaping () async throws -> PreparedFile) {
        let item = Item(state: .preparing, asset: asset)
        items.append(item)
        Task {
            let state: State
            do {
                state = .ready(try await work())
            } catch {
                state = .failed(error.userMessage)
            }
            if let index = items.firstIndex(where: { $0.id == item.id }) {
                items[index].state = state
            } else if let file = state.file {
                // Taken out while it was being prepared.
                AppFiles.remove([file.attachment])
            }
        }
    }

    private static func load(_ item: PhotosPickerItem) async throws -> PreparedFile {
        if item.supportedContentTypes.contains(where: { $0.conforms(to: .movie) }) {
            guard let movie = try await item.loadTransferable(type: PickedMovie.self) else { throw MediaError.unreadable }
            defer { try? FileManager.default.removeItem(at: movie.url) }
            return try await Task.detached(priority: .userInitiated) { try await MediaPreparation.video(at: movie.url) }.value
        }
        guard let image = try await item.loadTransferable(type: PickedImage.self) else { throw MediaError.unreadable }
        return try await Task.detached(priority: .userInitiated) { try MediaPreparation.photo(image.data) }.value
    }
}

/// A picture from the photo library, in whatever format it's kept in.
private struct PickedImage: Transferable {
    let data: Data

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(importedContentType: .image) { PickedImage(data: $0) }
    }
}

/// A video from the photo library, copied to a file of our own.
private struct PickedMovie: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { received in
            let ext = received.file.pathExtension
            let copy = AppFiles.outgoingFile(extension: ext.isEmpty ? "mov" : ext)
            try FileManager.default.copyItem(at: received.file, to: copy)
            return PickedMovie(url: copy)
        }
    }
}

/// The round +: what there is to add. On iPhone and iPad that comes in a card
/// where the keyboard would be. While it's open, this is the keyboard: the way
/// back to the text. From the camera or the photos in there, + leads back to
/// the card.
private struct AttachMenu: View {
    let tray: AttachmentTray
    /// The chat, for sharing a live location from here. Nil in a thread.
    var conversationId: String?
    let onPoll: ((NewPoll) -> Void)?
    /// Back to the text, with the keyboard.
    let type: () -> Void
    #if os(macOS)
    @Environment(AppModel.self) private var model
    @State private var open = false
    /// Picked on the sheet, for once that has gone.
    @State private var chosen: AttachSheet.Choice?
    @State private var makingPoll = false
    @State private var addingExpense = false
    @State private var choosingFiles = false
    @State private var choosingPhotos = false
    @State private var picked: [PhotosPickerItem] = []
    #endif

    var body: some View {
        Button(action: tapped) {
            Image(systemName: leadsToText ? "keyboard" : "plus")
                .font(.system(size: leadsToText ? 17 : 19, weight: .semibold))
                .contentTransition(.symbolEffect(.replace))
                .besideField()
        }
        .buttonStyle(PressScale())
        .animation(.smooth(duration: 0.25), value: leadsToText)
        .accessibilityLabel(leadsToText ? "Keyboard" : "Attach")
        #if os(macOS)
        .disabled(tray.room == 0)
        .sheet(isPresented: $open, onDismiss: goOn) {
            AttachSheet(conversationId: conversationId, polls: onPoll != nil) { choice in
                chosen = choice
                open = false
            }
            .environment(model)
        }
        .sheet(isPresented: $makingPoll) {
            NewPollSheet { onPoll?($0) }
        }
        .sheet(isPresented: $addingExpense) {
            if let conversationId { ExpenseForm(conversationId: conversationId) }
        }
        .photosPicker(
            isPresented: $choosingPhotos,
            selection: $picked,
            maxSelectionCount: max(1, tray.room),
            matching: .any(of: [.images, .videos]),
            preferredItemEncoding: .current
        )
        .onChange(of: picked) { _, items in
            guard !items.isEmpty else { return }
            tray.add(items)
            picked = []
        }
        .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { tray.add(files: urls) }
        }
        #endif
    }

    /// The card with what there is to add is open.
    private var leadsToText: Bool { tray.panel == .choices }

    private func tapped() {
        #if os(iOS)
        if leadsToText { type() } else { withAnimation(.smooth(duration: 0.3)) { tray.open(.choices) } }
        #else
        open = true
        #endif
    }

    #if os(macOS)
    /// The sheet has gone: on to what was picked on it.
    private func goOn() {
        let choice = chosen
        chosen = nil
        switch choice {
        case .files: choosingFiles = true
        case .photos: choosingPhotos = true
        case .poll: makingPoll = true
        case .expense: addingExpense = true
        case .camera, nil: break
        }
    }
    #endif
}

/// The attach sheet: Photos, Camera, File, Location, Poll and Expense in two
/// columns, and live location's durations one step in.
struct AttachSheet: View {
    enum Choice { case photos, camera, files, poll, expense }
    let conversationId: String?
    /// Polls can be made here.
    let polls: Bool
    /// It needs more room, for how long to share a location.
    var onTime: () -> Void = {}
    let pick: (Choice) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var choosingTime = false
    @State private var error: String?

    /// On a small phone they're a little lower, so that all six are in sight.
    private var isLow: Bool {
        #if os(iOS)
        UIScreen.main.bounds.height < 700
        #else
        false
        #endif
    }

    /// In a chat, not in a thread.
    private var canExpense: Bool { polls && conversationId.map { model.canAddExpense(in: $0) } == true }

    private var hasCamera: Bool {
        #if os(iOS)
        SnapCamera.exists
        #else
        false
        #endif
    }

    var body: some View {
        VStack(spacing: 14) {
            if choosingTime, let conversationId {
                LiveLocationSetup(conversationId: conversationId) { dismiss() }
                    .padding(.horizontal, -16)
                    .transition(.opacity)
            } else {
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 2), spacing: isLow ? 8 : 10) {
                    row("Photos", "photo.on.rectangle", 0xFFD9E6) { pick(.photos) }
                    if hasCamera { row("Camera", "camera", 0xFFE58A) { pick(.camera) } }
                    row("File", "doc", 0xD9D2FF) { pick(.files) }
                    if conversationId != nil {
                        row("Location", "location", 0xBDEBCB) {
                            withAnimation { choosingTime = true }
                            onTime()
                        }
                    }
                    if polls { row("Poll", "chart.bar.xaxis", 0xB9D3FF) { pick(.poll) } }
                    if canExpense { row("Expense", "indianrupeesign", 0xFFD0A8) { pick(.expense) } }
                }
                Text("Up to 10 at once. Photos and videos lose where, when and on what they were taken.")
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 12)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, isLow ? 8 : 22)
        .padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Palette.surface)
        #if os(macOS)
        .frame(width: 380)
        #endif
    }

    private func row(_ label: String, _ symbol: String, _ color: UInt32, action: @escaping () -> Void) -> some View {
        let high: CGFloat = isLow ? 52 : 60
        return Button(action: action) {
            HStack(spacing: 11) {
                Image(systemName: symbol)
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Palette.ink)
                    .frame(width: high - 16, height: high - 16)
                    .background(Color(rgb: color), in: Circle())
                Text(label).font(.system(size: 16, weight: .medium)).foregroundStyle(Palette.text).lineLimit(1)
            }
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, minHeight: high, maxHeight: high, alignment: .leading)
            .background(Palette.choice, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }

    private func duration(_ label: String, until: Date?, in conversationId: String) -> some View {
        Button {
            Task {
                do {
                    try await model.startSharingLocation(in: conversationId, until: until)
                    dismiss()
                } catch {
                    self.error = error.userMessage
                }
            }
        } label: {
            HStack {
                Text(label).font(.system(size: 16, weight: .semibold))
                Spacer()
                Text(until.map { "until " + $0.formatted(date: .omitted, time: .shortened) } ?? "you decide")
                    .font(.system(size: 13.5)).foregroundStyle(Palette.secondary)
            }
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 16)
            .frame(height: 54)
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Palette.line, lineWidth: 1.5))
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(PressScale())
    }
}

/// What's going with the next message, as designed: a card over the
/// composer with a count, Clear all, a tile for each file with ×, a dashed
/// + for more, and a line on what's stripped. It rises 30 pt from 0.96.
private struct TrayStrip: View {
    let tray: AttachmentTray
    #if os(macOS)
    @State private var picking = false
    @State private var picked: [PhotosPickerItem] = []
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("\(tray.items.count) of \(MediaLimits.files)")
                    .font(.system(size: 14, weight: .bold))
                Spacer()
                Button("Clear all") { withAnimation(.easeOut(duration: 0.25)) { tray.clear() } }
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Color(rgb: 0xA3A1A9))
                    .buttonStyle(.plain)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(tray.items) { item in
                        TrayTile(item: item)
                            .overlay(alignment: .topTrailing) {
                                Button { withAnimation(.easeOut(duration: 0.2)) { tray.remove(item.id) } } label: {
                                    Text("×")
                                        .font(.system(size: 15, weight: .bold))
                                        .foregroundStyle(.white)
                                        .frame(width: 24, height: 24)
                                        .background(Color(rgb: 0x141414).opacity(0.75), in: Circle())
                                }
                                .buttonStyle(.plain)
                                .padding(4)
                                .accessibilityLabel("Remove")
                            }
                            .transition(.scale(scale: 0.6).combined(with: .opacity))
                    }
                    if tray.room > 0 {
                        Button {
                            #if os(iOS)
                            tray.panel = .photos
                            #else
                            picking = true
                            #endif
                        } label: {
                            Text("+")
                                .font(.system(size: 28))
                                .foregroundStyle(Color(rgb: 0xA3A1A9))
                                .frame(width: 76, height: 92)
                                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous)
                                    .strokeBorder(Color(rgb: 0xA3A1A9), style: StrokeStyle(lineWidth: 1.5, dash: [5, 4])))
                        }
                        .buttonStyle(PressScale())
                        .accessibilityLabel("Add more")
                    }
                }
            }
            Label("Location, date and camera details are stripped before sending", systemImage: "lock.fill")
                .font(.system(size: 12))
                .foregroundStyle(Color(rgb: 0xA3A1A9))
        }
        .foregroundStyle(Color(rgb: 0xF3F2EE))
        .padding(12)
        .background(Color(rgb: 0x2A2A2E), in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .padding(.horizontal, 10)
        .padding(.top, 10)
        .transition(.asymmetric(
            insertion: .modifier(active: TrayRise(progress: 0), identity: TrayRise(progress: 1)),
            removal: .opacity.animation(.easeIn(duration: 0.25))
        ))
        #if os(macOS)
        .photosPicker(isPresented: $picking, selection: $picked, maxSelectionCount: tray.room, matching: .any(of: [.images, .videos]))
        .onChange(of: picked) { _, items in
            guard !items.isEmpty else { return }
            tray.add(items)
            picked = []
        }
        #endif
    }
}

/// The tray's way in: up 30 pt, from 0.96, fading in.
private struct TrayRise: ViewModifier {
    let progress: CGFloat
    func body(content: Content) -> some View {
        content
            .opacity(progress)
            .scaleEffect(0.96 + 0.04 * progress, anchor: .bottom)
            .offset(y: 30 * (1 - progress))
    }
}

private struct TrayTile: View {
    let item: AttachmentTray.Item

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            Color.incomingBubble
            switch item.state {
            case .preparing:
                ProgressView().tint(.white).frame(maxWidth: .infinity, maxHeight: .infinity)
            case .ready(let file):
                if let preview = file.preview {
                    Image(decorative: preview, scale: 1)
                        .resizable()
                        .scaledToFill()
                        .frame(width: 76, height: 92)
                        .clipped()
                    if file.attachment.kind == .video {
                        Text("▶ " + durationText(milliseconds: file.attachment.durationMs))
                            .font(.system(size: 10.5, weight: .bold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 6)
                            .frame(height: 18)
                            .background(.black.opacity(0.55), in: Capsule())
                            .padding(6)
                    }
                } else {
                    VStack(spacing: 4) {
                        Image(systemName: "doc.text")
                            .font(.system(size: 22, weight: .semibold))
                        Text(fileBadge(file.attachment.fileName))
                            .font(.system(size: 10.5, weight: .bold))
                    }
                    .foregroundStyle(Color(rgb: 0x141414))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Palette.cream)
                }
            case .failed(let message):
                Text(message)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(Color(rgb: 0xFF8A7A))
                    .padding(6)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(width: 76, height: 92)
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    /// "PDF", "ZIP": what kind of file, from its name.
    private func fileBadge(_ name: String) -> String {
        let ext = (name as NSString).pathExtension.uppercased()
        return ext.isEmpty ? "FILE" : String(ext.prefix(4))
    }
}

#if os(iOS)
/// The whole screen's camera, for a profile photo. For what's sent it's in a
/// card: see MediaSheet.swift.
struct CameraPicker: UIViewControllerRepresentable {
    let onPhoto: (UIImage) -> Void
    @Environment(\.dismiss) private var dismiss

    static var isAvailable: Bool {
        UIImagePickerController.isSourceTypeAvailable(.camera)
    }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.mediaTypes = [UTType.image.identifier]
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        private let parent: CameraPicker

        init(_ parent: CameraPicker) {
            self.parent = parent
        }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            if let image = info[.originalImage] as? UIImage { parent.onPhoto(image) }
            parent.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            parent.dismiss()
        }
    }
}
#endif

/// Photos and videos from the chats' camera button, on their way to the chat
/// they're for.
struct PendingCapture {
    enum Source {
        #if os(iOS)
        /// A video just taken, in a file of ours.
        case video(URL)
        /// Picked in the card, and in Apple's own picker.
        case recents([PHAsset])
        case library([PhotosPickerItem])
        #endif
        /// A photo just taken, as JPEG. The Mac's can be an iPhone's, through
        /// Continuity Camera.
        case photo(Data)
    }

    let conversationId: String
    let source: Source
}

extension AttachmentTray {
    func add(_ source: PendingCapture.Source) {
        switch source {
        #if os(iOS)
        case .video(let file):
            guard room > 0 else { return AppFiles.delete(file) }
            prepare {
                defer { AppFiles.delete(file) }
                return try await MediaPreparation.video(at: file)
            }
        case .recents(let assets): assets.forEach(toggle)
        case .library(let items): add(items)
        #endif
        case .photo(let data):
            guard room > 0 else { return }
            prepare { try await Task.detached(priority: .userInitiated) { try MediaPreparation.photo(data) }.value }
        }
    }
}

extension View {
    /// A round button beside the text field: solid like it, so the messages
    /// going by behind don't show through.
    func besideField() -> some View {
        foregroundStyle(Palette.ink)
            .frame(width: 46, height: 46)
            .background(Palette.field, in: Circle())
            .overlay(Circle().strokeBorder(Palette.fieldLine, lineWidth: 1))
            .contentShape(Circle())
    }

    /// For what sits at the foot of a chat: the messages fade out on their way
    /// under it, instead of showing between its buttons.
    func messagesFadeBehind(into ground: Color) -> some View {
        background {
            VStack(spacing: 0) {
                LinearGradient(colors: [ground.opacity(0), ground.opacity(0.94)], startPoint: .top, endPoint: .bottom)
                    .frame(height: 36)
                ground.opacity(0.94)
            }
            .padding(.top, -16)
            .ignoresSafeArea(edges: .bottom)
            .allowsHitTesting(false)
        }
    }
}
