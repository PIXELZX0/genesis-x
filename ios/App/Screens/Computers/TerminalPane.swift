import GXKit
import SwiftTerm
import SwiftUI

/// An interactive shell on the computer over /api/vms/{id}/terminal.
struct TerminalPane: View {
    let vmId: String
    let name: String
    @Environment(AppModel.self) private var app
    @State private var state: TerminalBridge.State = .connecting
    @State private var size = ""
    @State private var nonce = 0

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Label(name, systemImage: "terminal").font(.mono(11.5))
                Spacer()
                Text("xterm" + (size.isEmpty ? "" : " · \(size)")).font(.mono(11.5))
                if state == .closed {
                    Button(t("term.reconnect")) { nonce += 1 }.font(.mono(11.5, .medium)).foregroundStyle(GX.text1)
                } else if state == .connecting {
                    ProgressView().controlSize(.mini)
                }
            }
            .foregroundStyle(GX.text3)
            .padding(.horizontal, 12)
            .frame(height: 30)
            .background(GX.surface.opacity(0.6))
            .overlay(alignment: .bottom) { Rectangle().fill(GX.border).frame(height: 1) }
            TerminalHost(client: app.client!, vmId: vmId, state: $state, size: $size)
                .id(nonce)
                .background(GX.terminal)
        }
        .background(GX.terminal)
    }
}

/// Holds the socket for one terminal view.
@MainActor
final class TerminalBridge: NSObject, TerminalViewDelegate {
    enum State { case connecting, open, closed }

    let client: GXClient
    let vmId: String
    var socket: GXSocket?
    var reader: Task<Void, Never>?
    var onState: (State) -> Void = { _ in }
    var onSize: (String) -> Void = { _ in }
    weak var view: SwiftTerm.TerminalView?

    init(client: GXClient, vmId: String) {
        self.client = client
        self.vmId = vmId
    }

    func connect(cols: Int, rows: Int) {
        guard socket == nil else { return }
        let s = client.socket("/api/vms/\(vmId)/terminal", query: ["cols": "\(cols)", "rows": "\(rows)"])
        socket = s
        onState(.connecting)
        reader = Task { [weak self] in
            var opened = false
            do {
                for try await m in s.messages() {
                    guard let self else { return }
                    if !opened {
                        opened = true
                        self.onState(.open)
                    }
                    switch m {
                    case .data(let d): self.view?.feed(byteArray: ArraySlice(d))
                    case .text(let t): self.view?.feed(text: t)
                    }
                }
            } catch {}
            guard let self else { return }
            let reason = s.closeReason.map { ": \($0)" } ?? ""
            self.view?.feed(text: "\r\n\u{1b}[90m[\(t("term.disconnected"))\(reason)]\u{1b}[0m\r\n")
            self.onState(.closed)
        }
    }

    func close() {
        reader?.cancel()
        socket?.close()
    }

    // MARK: TerminalViewDelegate

    nonisolated func send(source: SwiftTerm.TerminalView, data: ArraySlice<UInt8>) {
        let bytes = Data(data)
        Task { @MainActor in try? await self.socket?.send(data: bytes) }
    }

    nonisolated func sizeChanged(source: SwiftTerm.TerminalView, newCols: Int, newRows: Int) {
        Task { @MainActor in
            self.onSize("\(newCols)×\(newRows)")
            if self.socket == nil {
                self.connect(cols: newCols, rows: newRows)
            } else {
                try? await self.socket?.send(text: #"{"type":"resize","cols":\#(newCols),"rows":\#(newRows)}"#)
            }
        }
    }

    nonisolated func setTerminalTitle(source: SwiftTerm.TerminalView, title: String) {}
    nonisolated func hostCurrentDirectoryUpdate(source: SwiftTerm.TerminalView, directory: String?) {}
    nonisolated func scrolled(source: SwiftTerm.TerminalView, position: Double) {}
    nonisolated func rangeChanged(source: SwiftTerm.TerminalView, startY: Int, endY: Int) {}

    nonisolated func requestOpenLink(source: SwiftTerm.TerminalView, link: String, params: [String: String]) {
        guard let url = URL(string: link) else { return }
        Task { @MainActor in openExternal(url) }
    }

    nonisolated func bell(source: SwiftTerm.TerminalView) {}

    nonisolated func clipboardCopy(source: SwiftTerm.TerminalView, content: Data) {
        let s = String(data: content, encoding: .utf8)
        Task { @MainActor in Clipboard.copy(s) }
    }
}

#if os(iOS)
private typealias ViewRepresentable = UIViewRepresentable
#else
private typealias ViewRepresentable = NSViewRepresentable
#endif

private struct TerminalHost: ViewRepresentable {
    let client: GXClient
    let vmId: String
    @Binding var state: TerminalBridge.State
    @Binding var size: String

    func makeCoordinator() -> TerminalBridge { TerminalBridge(client: client, vmId: vmId) }

    func make(context: Context) -> SwiftTerm.TerminalView {
        let v = SwiftTerm.TerminalView(frame: .zero)
        let bridge = context.coordinator
        bridge.view = v
        bridge.onState = { s in DispatchQueue.main.async { state = s } }
        bridge.onSize = { s in DispatchQueue.main.async { size = s } }
        v.terminalDelegate = bridge
        v.font = PlatformFont.geistMono(13)
        v.nativeBackgroundColor = PlatformColor(GX.terminal)
        v.nativeForegroundColor = PlatformColor(Color(hex: 0xE5E5E5))
        v.caretColor = PlatformColor(Color(hex: 0xFAFAFA))
        v.selectedTextBackgroundColor = PlatformColor(Color(hex: 0x3B82F6).opacity(0.35))
        #if os(iOS)
        v.backgroundColor = PlatformColor(GX.terminal)
        #endif
        // If no layout pass reports a size soon, connect with what there is.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
            let term = v.getTerminal()
            bridge.connect(cols: max(term.cols, 20), rows: max(term.rows, 5))
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
            #if os(iOS)
            _ = v.becomeFirstResponder()
            #else
            v.window?.makeFirstResponder(v)
            #endif
        }
        return v
    }

    #if os(iOS)
    func makeUIView(context: Context) -> SwiftTerm.TerminalView { make(context: context) }
    func updateUIView(_ uiView: SwiftTerm.TerminalView, context: Context) {}
    static func dismantleUIView(_ uiView: SwiftTerm.TerminalView, coordinator: TerminalBridge) {
        coordinator.close()
    }
    #else
    func makeNSView(context: Context) -> SwiftTerm.TerminalView { make(context: context) }
    func updateNSView(_ nsView: SwiftTerm.TerminalView, context: Context) {}
    static func dismantleNSView(_ nsView: SwiftTerm.TerminalView, coordinator: TerminalBridge) {
        coordinator.close()
    }
    #endif
}
