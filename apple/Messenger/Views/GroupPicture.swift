import SwiftUI

// A group's picture, the same to everyone in it: one of the avatars, one of
// the small drawings or any emoji, or a photo, on the group's colour. It's
// tried out on a page of its own, and only sent when someone saves it.

/// What a group shows for a face.
enum GroupFace: Hashable {
    case initials
    case avatar(AvatarDrawing)
    case icon(CardIcon)
    /// A JPEG on this device.
    case photo(String)
}

struct GroupLook: Equatable {
    /// Nil for a group from before colours.
    var colour: GroupColour?
    var face = GroupFace.initials
}

extension AppModel {
    /// Shows initials while a photo isn't here yet, and for a drawing from a
    /// newer version of the app.
    func look(of group: ConversationSummary) -> GroupLook {
        let face: GroupFace? = switch group.picture {
        case .avatar(let name): AvatarDrawing(named: name).map(GroupFace.avatar)
        case .icon(let name): CardIcon(picked: name).map(GroupFace.icon)
        case .photo(let id): groupPhotos[id].map(GroupFace.photo)
        case nil: nil
        }
        return GroupLook(colour: group.groupColour, face: face ?? .initials)
    }
}

extension NewGroupPicture {
    init(_ face: GroupFace) {
        self = switch face {
        case .initials: .initials
        case .avatar(let drawing): .avatar(name: drawing.rawValue)
        case .icon(.drawing(let kind)): .icon(name: kind.rawValue)
        case .icon(.emoji(let emoji)): .icon(name: emoji)
        case .photo(let path): .photo(path: path)
        }
    }
}

/// A group's stamp: its picture, or its initials, on its colour's tint.
struct GroupStamp: View {
    @Environment(AppModel.self) private var model
    let title: String
    let look: GroupLook
    let size: CGFloat
    var stamp = true
    /// A drawing moves, as on a pinned chat's card.
    var moves = false

    var body: some View {
        let ink = model.ink(for: title)
        let shape = RoundedRectangle(cornerRadius: stamp ? size / 3 : size / 2, style: .continuous)
        Group {
            switch look.face {
            case .avatar(let drawing):
                AvatarArt(drawing: drawing, background: .clear, stamp: stamp)
            case .icon(let icon):
                CardSticker(icon: icon, size: size * 0.62).id(icon).transformEnvironment(\.holdStill) { if !moves { $0 = true } }
            case .photo(let path):
                if let photo = ProfilePhotoCache.image(at: path) { photo.resizable().scaledToFill() } else { initials(ink) }
            case .initials:
                initials(ink)
            }
        }
        .frame(width: size, height: size)
        .background(look.colour?.tint ?? ink.pastel)
        .clipShape(shape)
        .overlay(shape.strokeBorder(Palette.stampLine, lineWidth: stamp ? 1.5 : 0))
        .accessibilityHidden(true)
    }

    private func initials(_ ink: Ink) -> some View {
        Text(groupInitials(title))
            .font(.display(size * 0.36, weight: 700))
            .foregroundStyle(look.colour?.deep ?? ink.color)
            .minimumScaleFactor(0.5)
    }
}

/// The same, big and lifted off the page.
struct GroupTile: View {
    let title: String
    let look: GroupLook
    let size: CGFloat
    /// A pencil at its corner: a tap changes it.
    var editable = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size / 3, style: .continuous)
        GroupStamp(title: title, look: look, size: size, moves: true)
            .overlay(shape.strokeBorder(Palette.ink, lineWidth: 2))
            .background(shape.fill(Palette.ink).offset(y: size * 0.07))
            .overlay(alignment: .bottomTrailing) {
                if editable {
                    Image(systemName: "pencil")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(Palette.cream)
                        .frame(width: 34, height: 34)
                        .background(Palette.ink, in: Circle())
                        .overlay(Circle().strokeBorder(.white, lineWidth: 2))
                        .offset(x: 9, y: 9)
                }
            }
    }
}

/// Picking a group's picture and colour, with a preview.
struct GroupPicturePage: View {
    private enum Tab: Int, CaseIterable {
        case avatars, icons, photo, initials
        var title: String {
            switch self {
            case .avatars: "Avatars"
            case .icons: "Icons"
            case .photo: "Photo"
            case .initials: "Initials"
            }
        }
    }

    @Environment(\.dismiss) private var dismiss
    let title: String
    /// Hands over what was picked, and whether the picture is another one or
    /// only the colour is. Returns what went wrong, if anything did.
    let save: (GroupLook, _ newFace: Bool) async -> String?
    /// How it looked when the page opened: its photo may still come in.
    @State private var before: GroupLook
    @State private var look: GroupLook
    @State private var tab: Tab
    @State private var saving = false
    @State private var problem: String?
    @State private var emojiOpen = false
    @State private var viewing = false

    init(title: String, now: GroupLook, save: @escaping (GroupLook, _ newFace: Bool) async -> String?) {
        (self.title, self.save) = (title, save)
        _before = State(initialValue: now)
        _look = State(initialValue: now)
        let tab: Tab = switch now.face {
        case .avatar, .initials: .avatars
        case .icon: .icons
        case .photo: .photo
        }
        _tab = State(initialValue: tab)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 12) {
                    preview
                    if let problem {
                        Text(problem).font(.system(size: 13.5)).foregroundStyle(Palette.danger)
                    }
                    KitCard(radius: 22, padding: 10) { colours }
                    KitSegmented(
                        labels: Tab.allCases.map(\.title),
                        selection: Binding(get: { tab.rawValue }, set: { tab = Tab(rawValue: $0) ?? .avatars })
                    )
                    choices
                    KitFoot("Everyone in the group sees it, sealed like your messages. Anyone in it can change it.")
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 28)
            }
            .background { HomeGround().ignoresSafeArea() }
            .foregroundStyle(Palette.text)
            .disabled(saving)
            .navigationTitle("Group picture")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if saving { ProgressView() } else { Button("Save", action: done).disabled(look == before) }
                }
            }
            .sheet(isPresented: $emojiOpen) {
                EmojiPicker(title: "Group picture") { look.face = .icon(.emoji($0)) }
            }
        }
        .animation(.easeOut(duration: 0.2), value: look)
        .animation(.easeInOut(duration: 0.2), value: tab)
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 640)
        #endif
    }

    /// As on the group's own page. A tap shows it full size.
    private var preview: some View {
        VStack(spacing: 16) {
            Button { viewing = true } label: { GroupTile(title: title, look: look, size: 128) }
                .buttonStyle(PressScale())
                .accessibilityLabel("Show the picture full size")
            Text(title).font(.display(24)).displayTracking(24).multilineTextAlignment(.center)
        }
        .foregroundStyle(Palette.ink)
        .padding(.horizontal, 18)
        .padding(.top, 24)
        .padding(.bottom, 16)
        .frame(maxWidth: .infinity)
        .background { Color(rgb: (look.colour ?? .green).card).overlay(DotTexture()) }
        .clipShape(RoundedRectangle(cornerRadius: 30, style: .continuous))
        .avatarViewer($viewing) { GroupPictureViewer(title: title, look: look) }
    }

    private var colours: some View {
        HStack(spacing: 4) {
            ForEach(GroupColour.allCases) { colour in
                let on = look.colour == colour
                Button { look.colour = colour } label: {
                    Circle()
                        .fill(Color(rgb: colour.card))
                        .frame(width: 34, height: 34)
                        .padding(5)
                        .overlay(Circle().strokeBorder(on ? Palette.text : .clear, lineWidth: 2))
                        .frame(maxWidth: .infinity, minHeight: 46)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressScale())
                .accessibilityLabel(colour.title)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }

    @ViewBuilder private var choices: some View {
        switch tab {
        case .avatars:
            KitCard(radius: 24, padding: 14) {
                AvatarGrid(picked: { if case .avatar(let drawing) = look.face { drawing } else { nil } }()) { look.face = .avatar($0) }
            }
        case .icons:
            let picked: CardIcon? = if case .icon(let icon) = look.face { icon } else { nil }
            KitCard(radius: 22, padding: 10) {
                IconGrid(picked: picked) { look.face = .icon(.drawing($0)) }
            }
            KitCard(radius: 22) {
                Button { emojiOpen = true } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "face.smiling").font(.system(size: 18)).frame(width: 26)
                        Text("Any emoji").font(.system(size: 16, weight: .medium)).frame(maxWidth: .infinity, alignment: .leading)
                        if case .emoji(let emoji) = picked { Text(emoji).font(.system(size: 26)) }
                    }
                    .padding(.horizontal, 14)
                    .frame(minHeight: 54)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        case .photo:
            KitCard(radius: 24, padding: 14) {
                VStack(alignment: .leading, spacing: 10) {
                    ProfilePhotoButtons(working: .constant(false)) { jpeg in
                        let file = AppFiles.outgoingFile(extension: "jpg")
                        if (try? jpeg.write(to: file)) != nil { look.face = .photo(file.path) }
                    }
                    note("The photo is encrypted like a message. Where and when it was taken is stripped before it leaves your device.")
                }
            }
        case .initials:
            KitCard(radius: 24, padding: 14) {
                VStack(alignment: .leading, spacing: 10) {
                    note("The first letters of its name, on its colour.")
                    if look.face != .initials {
                        Button("Use its initials") { look.face = .initials }.buttonStyle(.marigold)
                    }
                }
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 13))
            .foregroundStyle(Palette.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func done() {
        guard !saving else { return }
        saving = true
        Task {
            problem = await save(look, look.face != before.face)
            saving = false
            if problem == nil { dismiss() }
        }
    }
}

/// A group's picture full size.
struct GroupPictureViewer: View {
    let title: String
    let look: GroupLook

    var body: some View {
        let photo: String? = if case .photo(let path) = look.face { path } else { nil }
        AvatarViewer(name: title, photo: photo) { side in GroupStamp(title: title, look: look, size: side, moves: true) }
    }
}

/// The avatars, four to a row, in a box that scrolls. The picked one lifts.
struct AvatarGrid: View {
    let picked: AvatarDrawing?
    let pick: (AvatarDrawing) -> Void

    /// The tile behind the picked one, as on the design: four colours in turn.
    private static let tileColours = [Color(rgb: 0xFFD23F), Color(rgb: 0xF4A6D0), Color(rgb: 0xC3B5FF), Color(rgb: 0x5DC584)]
    private static let tileGround = Color(light: 0xF7F5EE, dark: 0x1F1F23)

    var body: some View {
        ScrollView {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 4), spacing: 8) {
                ForEach(Array(AvatarDrawing.allCases.enumerated()), id: \.element) { index, drawing in
                    let on = picked == drawing
                    Button { pick(drawing) } label: {
                        AvatarArt(drawing: drawing, background: .clear)
                            .padding(10)
                            .aspectRatio(1, contentMode: .fit)
                            .background(on ? Self.tileColours[index % 4] : Self.tileGround, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous)
                                .strokeBorder(on ? Palette.text : Palette.line, lineWidth: on ? 2 : 1.5))
                            .offset(y: on ? -3 : 0)
                            .animation(.spring(response: 0.25, dampingFraction: 0.55), value: on)
                    }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(drawing.title)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(.top, 4)
            .padding(.bottom, 6)
        }
        .frame(height: 300)
        .scrollIndicators(.visible)
    }
}

/// The small drawings, six to a row. Only the picked one moves.
struct IconGrid: View {
    let picked: CardIcon?
    let pick: (ShapeKind) -> Void

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 6), spacing: 4) {
            ForEach(ShapeKind.picks, id: \.self) { kind in
                let on = picked == .drawing(kind)
                Button { pick(kind) } label: {
                    CardSticker(icon: .drawing(kind), size: 38)
                        .environment(\.holdStill, !on)
                        .frame(maxWidth: .infinity, minHeight: 52)
                        .background(on ? Palette.marigold.opacity(0.28) : .clear, in: RoundedRectangle(cornerRadius: 15, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous).strokeBorder(on ? Palette.text : .clear, lineWidth: 1.5))
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressScale())
                .accessibilityLabel(kind.title)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}
