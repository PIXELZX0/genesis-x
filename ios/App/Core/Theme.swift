import SwiftUI

/// The panel's design tokens (design/ios-app.pen, design/web-panel.pen).
enum GX {
    static let bg = Color(hex: 0x0A0A0A)
    static let surface = Color(hex: 0x161616)
    static let raised = Color(hex: 0x1F1F1F)
    static let border = Color(hex: 0x262626)
    static let borderStrong = Color(hex: 0x404040)
    static let ink = Color(hex: 0xFAFAFA)
    static let onInk = Color(hex: 0x0A0A0A)
    static let text1 = Color(hex: 0xFAFAFA)
    static let text2 = Color(hex: 0xA3A3A3)
    static let text3 = Color(hex: 0x6B6B6B)
    static let ok = Color(hex: 0x22C55E)
    static let run = Color(hex: 0x3B82F6)
    static let warn = Color(hex: 0xF59E0B)
    static let err = Color(hex: 0xEF4444)
    static let idle = Color(hex: 0x6B6B6B)
    static let brand = Color(hex: 0xF5402C)
    static let terminal = Color(hex: 0x050505)

    static let radius: CGFloat = 10

    /// Status dots, as in the panel's `statusColor`.
    static func status(_ s: String) -> Color {
        switch s {
        case "running", "online": return ok
        case "active", "queued": return run
        case "creating", "pending", "waiting": return warn
        case "error", "failed": return err
        default: return idle
        }
    }

    /// A conversation's dot: running sessions show as active.
    static func session(_ s: String) -> Color {
        s == "running" || s == "queued" ? run : status(s)
    }
}

extension Color {
    init(hex: UInt32, alpha: Double = 1) {
        self.init(.sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255, opacity: alpha)
    }
}

extension Font {
    /// Geist, scaled with Dynamic Type relative to `style`.
    static func gx(_ size: CGFloat, _ weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(weight.geistName("Geist"), size: size, relativeTo: style)
    }

    /// Geist Mono, for ids, models, commands and numbers.
    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(weight.geistName("GeistMono"), size: size, relativeTo: style)
    }
}

private extension Font.Weight {
    func geistName(_ family: String) -> String {
        switch self {
        case .semibold, .bold, .heavy, .black: return "\(family)-SemiBold"
        case .medium: return "\(family)-Medium"
        default: return "\(family)-Regular"
        }
    }
}

extension UIFont {
    static func geistMono(_ size: CGFloat) -> UIFont {
        UIFont(name: "GeistMono-Regular", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
    }
}

/// Dark navigation and tab bars matching the panel.
enum Appearance {
    static func apply() {
        let nav = UINavigationBarAppearance()
        nav.configureWithOpaqueBackground()
        nav.backgroundColor = UIColor(GX.bg)
        nav.shadowColor = UIColor(GX.border)
        nav.titleTextAttributes = [.foregroundColor: UIColor(GX.text1), .font: UIFont(name: "Geist-SemiBold", size: 17) ?? .systemFont(ofSize: 17, weight: .semibold)]
        nav.largeTitleTextAttributes = [.foregroundColor: UIColor(GX.text1), .font: UIFont(name: "Geist-SemiBold", size: 30) ?? .systemFont(ofSize: 30, weight: .semibold)]
        UINavigationBar.appearance().standardAppearance = nav
        UINavigationBar.appearance().compactAppearance = nav
        let scroll = nav.copy()
        scroll.configureWithTransparentBackground()
        scroll.backgroundColor = UIColor(GX.bg)
        scroll.titleTextAttributes = nav.titleTextAttributes
        scroll.largeTitleTextAttributes = nav.largeTitleTextAttributes
        UINavigationBar.appearance().scrollEdgeAppearance = scroll
        UINavigationBar.appearance().tintColor = UIColor(GX.text1)

        let tab = UITabBarAppearance()
        tab.configureWithOpaqueBackground()
        tab.backgroundColor = UIColor(GX.bg).withAlphaComponent(0.95)
        tab.shadowColor = UIColor(GX.border)
        for item in [tab.stackedLayoutAppearance, tab.inlineLayoutAppearance, tab.compactInlineLayoutAppearance] {
            item.normal.iconColor = UIColor(GX.text3)
            item.normal.titleTextAttributes = [.foregroundColor: UIColor(GX.text3)]
            item.selected.iconColor = UIColor(GX.text1)
            item.selected.titleTextAttributes = [.foregroundColor: UIColor(GX.text1)]
        }
        UITabBar.appearance().standardAppearance = tab
        UITabBar.appearance().scrollEdgeAppearance = tab

        UITableView.appearance().backgroundColor = UIColor(GX.bg)
        UISegmentedControl.appearance().selectedSegmentTintColor = UIColor(GX.raised)
        UISegmentedControl.appearance().backgroundColor = UIColor(GX.surface)
        UISegmentedControl.appearance().setTitleTextAttributes([.foregroundColor: UIColor(GX.text1), .font: UIFont(name: "Geist-Medium", size: 13) ?? .systemFont(ofSize: 13)], for: .selected)
        UISegmentedControl.appearance().setTitleTextAttributes([.foregroundColor: UIColor(GX.text2), .font: UIFont(name: "Geist-Medium", size: 13) ?? .systemFont(ofSize: 13)], for: .normal)
    }
}
