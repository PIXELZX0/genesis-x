import GXKit
import ImageIO
import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

// The app builds for iOS and iPadOS and, natively, for macOS. The screens are shared;
// this file holds what differs, so a screen says what it means (an inline title, a
// grouped list, a URL field) and each platform does its own version or nothing.

#if os(iOS)
typealias PlatformImage = UIImage
typealias PlatformFont = UIFont
typealias PlatformColor = UIColor
#else
typealias PlatformImage = NSImage
typealias PlatformFont = NSFont
typealias PlatformColor = NSColor
#endif

extension Image {
    init(platformImage img: PlatformImage) {
        #if os(iOS)
        self.init(uiImage: img)
        #else
        self.init(nsImage: img)
        #endif
    }
}

extension PlatformFont {
    static func geistMono(_ size: CGFloat) -> PlatformFont {
        PlatformFont(name: "GeistMono-Regular", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
    }
}

enum Clipboard {
    static func copy(_ text: String?) {
        guard let text else { return }
        #if os(iOS)
        UIPasteboard.general.string = text
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }
}

/// Opens a link in the default browser.
@MainActor func openExternal(_ url: URL) {
    #if os(iOS)
    UIApplication.shared.open(url)
    #else
    NSWorkspace.shared.open(url)
    #endif
}

/// The software keyboard a field wants. Macs have a hardware keyboard: nothing to pick.
enum KeyboardKind {
    case url, email, number, decimal
    /// Digits and a minus sign.
    case signedNumber
}

/// What a field holds, for autofill.
enum ContentKind {
    case name, username, email, password, newPassword
}

extension EnvironmentValues {
    /// Room for a sidebar and side-by-side panels: iPad at full width, and every Mac window.
    var isWide: Bool {
        #if os(iOS)
        horizontalSizeClass == .regular
        #else
        true
        #endif
    }
}

extension View {
    /// A small title in the navigation bar. Mac windows have no large titles.
    @ViewBuilder func inlineTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }

    /// Settings-style sections on cards.
    @ViewBuilder func groupedList() -> some View {
        #if os(iOS)
        listStyle(.insetGrouped)
        #else
        listStyle(.inset)
        #endif
    }

    @ViewBuilder func keyboard(_ kind: KeyboardKind) -> some View {
        #if os(iOS)
        switch kind {
        case .url: keyboardType(.URL)
        case .email: keyboardType(.emailAddress)
        case .number: keyboardType(.numberPad)
        case .decimal: keyboardType(.decimalPad)
        case .signedNumber: keyboardType(.numbersAndPunctuation)
        }
        #else
        self
        #endif
    }

    /// No automatic capitals: emails, ids, commands.
    @ViewBuilder func noCapitalization() -> some View {
        #if os(iOS)
        textInputAutocapitalization(.never)
        #else
        self
        #endif
    }

    @ViewBuilder func contentKind(_ kind: ContentKind) -> some View {
        #if os(iOS)
        switch kind {
        case .name: textContentType(.name)
        case .username: textContentType(.username)
        case .email: textContentType(.emailAddress)
        case .password: textContentType(.password)
        case .newPassword: textContentType(.newPassword)
        }
        #else
        switch kind {
        case .username: textContentType(.username)
        case .password, .newPassword: textContentType(.password)
        default: self
        }
        #endif
    }

    /// A search field that stays visible: under the title on iOS, in the toolbar on a Mac.
    func searchBar(text: Binding<String>, prompt: String) -> some View {
        #if os(iOS)
        searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
        #else
        searchable(text: text, placement: .toolbar, prompt: prompt)
        #endif
    }

    /// Rows deleted by swiping on iOS get a Delete item in their context menu on a Mac,
    /// which has no swipe to delete.
    @ViewBuilder func deleteMenu(_ action: @escaping () -> Void) -> some View {
        #if os(iOS)
        self
        #else
        contextMenu { Button(t("common.delete"), role: .destructive, action: action) }
        #endif
    }

    /// Sheets on a Mac size themselves to their content, and a list has none of its
    /// own: give them a window-like size there.
    @ViewBuilder func sheetFrame() -> some View {
        #if os(iOS)
        self
        #else
        frame(minWidth: 520, idealWidth: 580, minHeight: 440, idealHeight: 640)
        #endif
    }
}

/// A navigation stack presented as a sheet.
struct SheetStack<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        NavigationStack { content }.sheetFrame()
    }
}

/// Shrinks a picture to JPEG, at most `maxSide` pixels on its long side, upright.
/// ImageIO works the same on both platforms and reads HEIC as well.
func jpegData(from data: Data, maxSide: CGFloat, quality: CGFloat) -> Data? {
    guard let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
    let options: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: Int(maxSide),
    ]
    guard let image = CGImageSourceCreateThumbnailAtIndex(src, 0, options as CFDictionary) else { return nil }
    let out = NSMutableData()
    guard let dest = CGImageDestinationCreateWithData(out as CFMutableData, "public.jpeg" as CFString, 1, nil) else { return nil }
    CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
    guard CGImageDestinationFinalize(dest) else { return nil }
    return out as Data
}
