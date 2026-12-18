import CoreGraphics
import GXKit
import SwiftUI

/// A character, in its own color unless given another. It blinks now and then, and bobs while `working`.
struct CharacterView: View {
    let character: String?
    var color: String?
    var size: CGFloat = 32
    var working = false
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var blink = false
    @State private var up = false

    var body: some View {
        let bobs = working && !still
        Characters.picture(character, color: color, blink: blink)
            .resizable()
            .interpolation(.high)
            .scaledToFit()
            .frame(width: size, height: size)
            .offset(y: bobs ? (up ? -size * 0.06 : size * 0.03) : 0)
            .animation(bobs ? .easeInOut(duration: 0.9).repeatForever(autoreverses: true) : .default, value: up)
            .onAppear { up = bobs }
            .onChange(of: bobs) { up = bobs }
            .task(id: still) {
                guard !still else { blink = false; return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(Double.random(in: 3...7)))
                    if Task.isCancelled { break }
                    blink = true
                    try? await Task.sleep(for: .milliseconds(160))
                    blink = false
                }
            }
            .accessibilityHidden(true)
    }
}

/// The character of an agent known by its id; its initial until the character is known
/// (and on servers that have no characters).
struct AgentAvatar: View {
    let id: ID
    let name: String
    var size: CGFloat = 32
    var working = false
    @Environment(AppModel.self) private var app

    var body: some View {
        if let c = app.characters[id] {
            CharacterView(character: c.id, color: c.color, size: size, working: working)
        } else {
            Avatar(name: name, size: size)
        }
    }
}

/// Picks one of the characters.
struct CharacterPicker: View {
    @Binding var selection: String
    var color: String?

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 4), spacing: 10) {
            ForEach(Characters.all, id: \.self) { c in
                let on = c == selection
                Button { selection = c } label: {
                    CharacterView(character: c, color: color, size: 52)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(RoundedRectangle(cornerRadius: 9).fill(on ? GX.raised : .clear))
                        .overlay(RoundedRectangle(cornerRadius: 9).stroke(on ? GX.ink : GX.border, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Characters.name(c))
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .padding(.vertical, 4)
    }
}

/// The character's color: its own, one of ours, or any other.
struct CharacterColorPicker: View {
    let character: String
    @Binding var selection: String?

    var body: some View {
        let own = Characters.own[Characters.known(character)]!
        let now = selection == own ? nil : selection
        let others = Characters.colors.filter { $0.hex != own }
        let custom = now != nil && !others.contains { $0.hex == now }
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 7), spacing: 12) {
            swatch(t("color.own"), own, on: now == nil) { selection = nil }
            ForEach(others, id: \.hex) { c in
                swatch(t("color.\(c.name)"), c.hex, on: now == c.hex) { selection = c.hex }
            }
            ColorPicker(t("color.custom"), selection: Binding(
                get: { Characters.color(selection ?? own) },
                set: { selection = Characters.hex($0) }
            ), supportsOpacity: false)
                .labelsHidden()
                .overlay(Circle().stroke(custom ? GX.ink : .clear, lineWidth: 2).padding(-4).allowsHitTesting(false))
        }
        .padding(.vertical, 6)
    }

    func swatch(_ name: String, _ hex: String, on: Bool, pick: @escaping () -> Void) -> some View {
        Button(action: pick) {
            Circle()
                .fill(Characters.color(hex))
                .frame(width: 28, height: 28)
                .overlay(Circle().stroke(on ? GX.ink : .clear, lineWidth: 2).padding(-4))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
