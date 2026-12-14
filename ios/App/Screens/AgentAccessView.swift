#if os(iOS)
import GXKit
import SwiftUI
import UIKit

/// Account › Agent access: what agents working for this person may use on this iPhone.
struct AgentAccessView: View {
    @Environment(AppModel.self) private var app
    @State private var busy: DeviceService?
    @State private var error: String?
    private var bridge: DeviceBridge { DeviceBridge.shared }

    static let rows: [(service: DeviceService, icon: String)] = [
        (.calendar, "calendar"),
        (.reminders, "checklist"),
        (.location, "location"),
        (.contacts, "person.crop.circle"),
        (.music, "music.note"),
        (.health, "heart"),
    ]

    var body: some View {
        List {
            Section {
                Text(t("ios.device.body")).font(.gx(13.5)).foregroundStyle(GX.text2)
                HStack(spacing: 8) {
                    StatusDot(color: statusColor)
                    Text(statusText).font(.gx(14)).foregroundStyle(GX.text1)
                    Spacer()
                }
            }
            .listRowBackground(GX.surface)

            Section {
                ForEach(Self.rows, id: \.service) { row in
                    Toggle(isOn: Binding(get: { bridge.services.contains(row.service) }, set: { on in toggle(row.service, on) })) {
                        HStack(spacing: 12) {
                            IconTile(systemName: row.icon, size: 32)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(t("ios.device.\(row.service.rawValue)")).font(.gx(15)).foregroundStyle(GX.text1)
                                Text(t("ios.device.\(row.service.rawValue).sub")).font(.gx(12.5)).foregroundStyle(GX.text3)
                            }
                            if busy == row.service { Spacer(); ProgressView().controlSize(.small) }
                        }
                    }
                    .disabled(busy != nil)
                }
            } header: {
                SectionLabel(t("ios.device.share"))
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    if let error {
                        ErrorText(error)
                        Button(t("ios.device.openSettings")) {
                            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                        }
                        .font(.gx(13, .medium))
                    }
                    Text(t("ios.device.footer")).font(.gx(12.5)).foregroundStyle(GX.text3)
                }
                .padding(.top, 4)
            }
            .listRowBackground(GX.surface)

            if !bridge.recent.isEmpty {
                Section {
                    ForEach(Array(bridge.recent.enumerated()), id: \.offset) { _, r in
                        HStack {
                            Image(systemName: r.ok ? "checkmark" : "xmark").font(.system(size: 11)).foregroundStyle(r.ok ? GX.ok : GX.err)
                            Text("\(r.tool) · \(r.action)").font(.mono(12.5)).foregroundStyle(GX.text1)
                            Spacer()
                            Text(r.at.formatted(date: .omitted, time: .shortened)).font(.mono(11.5)).foregroundStyle(GX.text3)
                        }
                    }
                } header: {
                    SectionLabel(t("ios.device.recent"))
                }
                .listRowBackground(GX.surface)
            }
        }
        .groupedList()
        .gxBackground()
        .navigationTitle(t("ios.device.title"))
    }

    private func toggle(_ s: DeviceService, _ on: Bool) {
        busy = s
        error = nil
        Task {
            do {
                try await bridge.set(s, on: on)
            } catch {
                self.error = error.localizedDescription
            }
            busy = nil
        }
    }

    private var statusColor: Color {
        switch bridge.status {
        case .connected: GX.ok
        case .connecting: GX.warn
        case .failed, .unsupported: GX.err
        case .off: GX.idle
        }
    }

    private var statusText: String {
        switch bridge.status {
        case .off: t("ios.device.status.off")
        case .connecting: t("ios.device.status.connecting")
        case .connected: t("ios.device.status.connected", ["org": app.org?.name ?? ""])
        case .unsupported: t("ios.device.status.old")
        case .failed(let why): why
        }
    }
}
#endif
