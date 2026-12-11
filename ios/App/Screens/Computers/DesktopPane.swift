import GXKit
import SwiftUI
import WebKit

/// The computer's live desktop through the bundled noVNC (MPL-2.0).
///
/// noVNC runs in a web view, but its connection is a native socket: the page gets a
/// WebSocket-like channel whose bytes cross the bridge. That way the request carries
/// the app's session cookie or API key, and no Origin header, like every other call.
struct DesktopPane: View {
    let vmId: String
    let label: String
    @Environment(AppModel.self) private var app
    @State private var state: VNCBridge.State = .connecting
    @State private var nonce = 0
    @State private var typing = ""
    @State private var bridge: VNCBridge?
    @FocusState private var keyboard: Bool

    var body: some View {
        VStack(spacing: 0) {
            ZStack {
                VNCHost(client: app.client!, vmId: vmId, state: $state, bridge: $bridge).id(nonce)
                if state != .open {
                    VStack(spacing: 8) {
                        Image(systemName: "display").font(.system(size: 20)).foregroundStyle(GX.text3)
                        Text(state == .connecting ? t("vnc.connecting", ["label": label]) : state == .clean ? t("vnc.disconnected") : t("vnc.noDesktop"))
                            .font(.mono(12)).foregroundStyle(GX.text3).multilineTextAlignment(.center)
                        if state != .connecting {
                            Button(t("term.reconnect")) {
                                state = .connecting
                                nonce += 1
                            }
                            .buttonStyle(SmallButtonStyle())
                        }
                    }
                    .padding(24)
                    .allowsHitTesting(state != .connecting)
                }
            }
            .background(GX.terminal)
            if state == .open { keys }
        }
    }

    /// Keys a touch screen lacks, and a field to type text into the desktop.
    var keys: some View {
        HStack(spacing: 6) {
            key("esc", 0xFF1B)
            key("tab", 0xFF09)
            key("⌫", 0xFF08)
            key("⏎", 0xFF0D)
            Button { bridge?.ctrlAltDel() } label: { Text("ctrl·alt·del").font(.mono(11)) }.buttonStyle(SmallButtonStyle())
            TextField(t("ios.vnc.type"), text: $typing)
                .font(.mono(13))
                .plainInput()
                .focused($keyboard)
                .submitLabel(.send)
                .onSubmit {
                    bridge?.type(typing + "\n")
                    typing = ""
                    keyboard = true
                }
                .padding(.horizontal, 8).padding(.vertical, 6)
                .background(RoundedRectangle(cornerRadius: 6).fill(GX.surface))
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(GX.bg)
        .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
    }

    func key(_ title: String, _ sym: Int) -> some View {
        Button { bridge?.key(sym) } label: { Text(title).font(.mono(12)) }.buttonStyle(SmallButtonStyle())
    }
}

/// Carries bytes between noVNC in the page and a native socket.
@MainActor
final class VNCBridge: NSObject, WKScriptMessageHandler {
    enum State { case connecting, open, clean, failed }

    let client: GXClient
    let vmId: String
    weak var web: WKWebView?
    var socket: GXSocket?
    var reader: Task<Void, Never>?
    var onState: (State) -> Void = { _ in }

    init(client: GXClient, vmId: String) {
        self.client = client
        self.vmId = vmId
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any], let op = body["op"] as? String else { return }
        handle(op, data: body["data"] as? String, clean: body["clean"] as? Bool ?? false)
    }

    func handle(_ op: String, data: String?, clean: Bool) {
        switch op {
        case "open": open()
        case "send":
            if let data, let bytes = Data(base64Encoded: data) {
                Task { try? await socket?.send(data: bytes) }
            }
        case "close": close()
        case "connected": onState(.open)
        case "disconnected": onState(clean ? .clean : .failed)
        default: break
        }
    }

    func open() {
        guard socket == nil else { return }
        let s = client.socket("/api/vms/\(vmId)/vnc", protocols: ["binary"])
        socket = s
        reader = Task { [weak self] in
            var opened = false
            do {
                for try await m in s.messages() {
                    guard let self else { return }
                    if !opened {
                        opened = true
                        self.js("__gxOpen()")
                    }
                    let bytes: Data
                    switch m {
                    case .data(let d): bytes = d
                    case .text(let t): bytes = Data(t.utf8)
                    }
                    self.js("__gxRecv('\(bytes.base64EncodedString())')")
                }
            } catch {}
            guard let self else { return }
            let reason = (s.closeReason ?? "").replacingOccurrences(of: "'", with: "")
            self.js("__gxClosed('\(reason)')")
        }
    }

    func close() {
        reader?.cancel()
        socket?.close()
        socket = nil
    }

    func key(_ sym: Int) { js("__gxKey(\(sym))") }
    func ctrlAltDel() { js("__gxCtrlAltDel()") }

    func type(_ text: String) {
        guard let d = try? JSONEncoder().encode(text), let s = String(data: d, encoding: .utf8) else { return }
        js("__gxType(\(s))")
    }

    func js(_ code: String) {
        web?.evaluateJavaScript(code, completionHandler: nil)
    }

    /// The page: noVNC inlined as a module, plus the channel shim.
    static func page() -> String {
        let novnc = Bundle.main.url(forResource: "novnc", withExtension: "js", subdirectory: "VNC").flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""
        return """
        <!doctype html>
        <html><head>
        <meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no">
        <style>html,body,#screen{margin:0;padding:0;width:100%;height:100%;background:#050505;overflow:hidden;-webkit-user-select:none}</style>
        </head><body><div id="screen"></div>
        <script type="module">
        \(novnc)
        const post = (m) => window.webkit.messageHandlers.vnc.postMessage(m)
        class NativeChannel {
          constructor() {
            this.readyState = 0
            this.binaryType = 'arraybuffer'
            this.protocol = 'binary'
            this.onopen = null
            this.onmessage = null
            this.onclose = null
            this.onerror = null
          }
          send(data) {
            const u8 = data instanceof Uint8Array ? data : new Uint8Array(data)
            let s = ''
            for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000))
            post({ op: 'send', data: btoa(s) })
          }
          close() {
            this.readyState = 2
            post({ op: 'close' })
          }
        }
        const ch = new NativeChannel()
        const queue = []
        const flush = () => {
          while (queue.length && ch.onmessage && ch.readyState === 1) ch.onmessage({ data: queue.shift() })
        }
        window.__gxOpen = () => {
          ch.readyState = 1
          if (ch.onopen) ch.onopen({})
          flush()
        }
        window.__gxRecv = (b64) => {
          const s = atob(b64)
          const u = new Uint8Array(s.length)
          for (let i = 0; i < s.length; i++) u[i] = s.charCodeAt(i)
          queue.push(u.buffer)
          flush()
        }
        window.__gxClosed = (reason) => {
          ch.readyState = 3
          if (ch.onclose) ch.onclose({ code: reason ? 1000 : 1006, reason, wasClean: !!reason })
        }
        const rfb = new window.RFB(document.getElementById('screen'), ch, { shared: true })
        rfb.scaleViewport = true
        rfb.background = '#050505'
        rfb.addEventListener('connect', () => post({ op: 'connected' }))
        rfb.addEventListener('disconnect', (e) => post({ op: 'disconnected', clean: !!(e.detail && e.detail.clean) }))
        window.__gxKey = (sym) => rfb.sendKey(sym)
        window.__gxCtrlAltDel = () => rfb.sendCtrlAltDel()
        window.__gxType = (text) => {
          for (const c of text) {
            const cp = c.codePointAt(0)
            const sym = c === '\\n' ? 0xff0d : cp < 0x100 ? cp : 0x01000000 + cp
            rfb.sendKey(sym)
          }
        }
        setTimeout(() => post({ op: 'open' }), 0)
        </script>
        </body></html>
        """
    }
}

#if os(iOS)
private typealias WebRepresentable = UIViewRepresentable
#else
private typealias WebRepresentable = NSViewRepresentable
#endif

private struct VNCHost: WebRepresentable {
    let client: GXClient
    let vmId: String
    @Binding var state: VNCBridge.State
    @Binding var bridge: VNCBridge?

    func makeCoordinator() -> VNCBridge { VNCBridge(client: client, vmId: vmId) }

    func make(context: Context) -> WKWebView {
        let b = context.coordinator
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.add(b, name: "vnc")
        let web = WKWebView(frame: .zero, configuration: config)
        #if os(iOS)
        web.isOpaque = false
        web.backgroundColor = UIColor(GX.terminal)
        web.scrollView.isScrollEnabled = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        #else
        web.underPageBackgroundColor = NSColor(GX.terminal)
        web.setValue(false, forKey: "drawsBackground")
        #endif
        b.web = web
        b.onState = { s in DispatchQueue.main.async { state = s } }
        DispatchQueue.main.async { bridge = b }
        web.loadHTMLString(VNCBridge.page(), baseURL: nil)
        return web
    }

    static func dismantle(_ web: WKWebView, coordinator: VNCBridge) {
        coordinator.close()
        web.configuration.userContentController.removeScriptMessageHandler(forName: "vnc")
    }

    #if os(iOS)
    func makeUIView(context: Context) -> WKWebView { make(context: context) }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
    static func dismantleUIView(_ uiView: WKWebView, coordinator: VNCBridge) { dismantle(uiView, coordinator: coordinator) }
    #else
    func makeNSView(context: Context) -> WKWebView { make(context: context) }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
    static func dismantleNSView(_ nsView: WKWebView, coordinator: VNCBridge) { dismantle(nsView, coordinator: coordinator) }
    #endif
}
