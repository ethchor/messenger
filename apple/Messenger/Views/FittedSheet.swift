import SwiftUI

extension View {
    /// Makes a sheet as tall as what's in it, and no taller: what doesn't fit
    /// on the screen scrolls, if it's in a `ScrollView`. Goes around all of the
    /// sheet, its title and buttons too, and gives it the sheets' look.
    ///
    /// - `keepsTallest`: it doesn't shrink, for a list that a search shortens.
    /// - `width`: the Mac's, where a sheet doesn't take the window's.
    func fittedSheet(keepsTallest: Bool = false, width: CGFloat = 420) -> some View {
        modifier(FittedSheet(keepsTallest: keepsTallest, width: width))
    }
}

extension Kit {
    /// Under the last thing in a sheet. An iPhone adds the room for its home bar.
    #if os(iOS)
    static let sheetEnd: CGFloat = 8
    #else
    static let sheetEnd: CGFloat = 20
    #endif
}

private struct FittedSheet: ViewModifier {
    let keepsTallest: Bool
    let width: CGFloat
    @State private var height: CGFloat = 0

    func body(content: Content) -> some View {
        NaturalHeight {
            content
            Color.clear
                .onGeometryChange(for: CGFloat.self) { $0.size.height.rounded(.up) } action: { new in
                    height = keepsTallest ? max(height, new) : new
                }
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.home.ignoresSafeArea())
        #if os(iOS)
        .presentationDetents([.height(max(height, 120))])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(width: width, height: min(max(height, 120), 720))
        #endif
    }
}

/// Lays out its first view in the room there is, and gives the second one the
/// height that the first would like: a `ScrollView` would like all it holds.
private struct NaturalHeight: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let size = subviews.first?.sizeThatFits(proposal) ?? .zero
        return CGSize(width: proposal.width ?? size.width, height: proposal.height ?? size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
        let natural = subviews[0].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil)).height
        subviews[1].place(at: bounds.origin, proposal: ProposedViewSize(width: 1, height: natural))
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
