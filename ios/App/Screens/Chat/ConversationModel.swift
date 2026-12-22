import GXKit
import SwiftUI

/// One open conversation: the stored session plus its live event stream.
@Observable @MainActor
final class ConversationModel {
    let id: String
    private(set) var state = ConversationState()
    private(set) var detail: SessionDetail?
    private(set) var agent: Agent?
    private(set) var loadError: Error?
    /// Approvals by tool call id.
    private(set) var approvals: [String: Approval] = [:]
    /// Subagent runs by the delegate_task call that started them.
    private(set) var children: [String: SubagentRun] = [:]
    /// Where its message calls went, by call.
    private(set) var messaged: [String: AgentMessageCall] = [:]
    private(set) var connected = false
    /// The session's artifacts by the agent's name for them.
    private(set) var artifacts: [String: Artifact] = [:]
    /// The artifact shown full screen; set when the agent makes or changes one.
    var openArtifact: ArtifactRef?
    private weak var app: AppModel?

    init(id: String) {
        self.id = id
    }

    func start(_ app: AppModel) async {
        await prepare(app)
        await listen()
    }

    /// Loads the session without following it: for an earlier session of the conversation.
    func prepare(_ app: AppModel) async {
        self.app = app
        await reload()
    }

    /// Follows the session's events until cancelled.
    func follow() async {
        await listen()
    }

    func reload() async {
        guard let api = app?.client else { return }
        do {
            let d: SessionDetail = try await api.get("/api/sessions/\(id)")
            detail = d
            state.load(d)
            approvals = Dictionary((d.approvals ?? []).map { ($0.tool_call_id, $0) }, uniquingKeysWith: { _, b in b })
            children = Dictionary((d.children ?? []).map { ($0.tool_call_id ?? $0.id, $0) }, uniquingKeysWith: { _, b in b })
            messaged = Dictionary((d.agent_messages ?? []).map { ($0.tool_call_id, $0) }, uniquingKeysWith: { _, b in b })
            loadError = nil
            if agent?.id != d.agent.id { agent = try? await api.get("/api/agents/\(d.agent.id)") }
            await loadArtifacts()
        } catch is CancellationError {
        } catch {
            app?.check(error)
            if detail == nil { loadError = error }
        }
    }

    /// Follows `/api/sessions/{id}/events`, reconnecting after drops, until cancelled.
    private func listen() async {
        while !Task.isCancelled {
            guard let api = app?.client else { return }
            let socket = api.socket("/api/sessions/\(id)/events")
            do {
                for try await msg in socket.messages() {
                    connected = true
                    guard case .text(let s) = msg, let ev = try? JSONDecoder().decode(JSONValue.self, from: Data(s.utf8)) else { continue }
                    switch state.apply(ev) {
                    case .reload: await reload()
                    case .artifact(let aid):
                        await loadArtifacts()
                        openArtifact = ArtifactRef(id: aid, version: nil)
                    case .none: break
                    }
                }
            } catch {}
            socket.close()
            connected = false
            if Task.isCancelled { return }
            try? await Task.sleep(for: .seconds(2))
            // Catch up on anything missed while disconnected.
            await reload()
        }
    }

    func loadArtifacts() async {
        guard let api = app?.client, let list = try? await api.artifacts(session: id) else { return }
        artifacts = Dictionary(list.map { ($0.slug, $0) }, uniquingKeysWith: { _, b in b })
    }

    /// Sends a message. `/new` starts the next session instead of a run; its id comes back.
    @discardableResult
    func send(_ text: String, images: [ImageData], attachments: [String] = [], interrupt: Bool, replyTo: Int? = nil) async throws -> String? {
        struct Body: Encodable { let text: String; let images: [ImageData]; let attachments: [String]; let interrupt: Bool; let reply_to: Int? }
        struct Sent: Decodable { let status: String?; let session: String? }
        let r: Sent = try await app!.api.post("/api/sessions/\(id)/messages", Body(text: text, images: images, attachments: attachments, interrupt: interrupt, reply_to: replyTo))
        return r.status == "new" ? r.session : nil
    }

    /// Uploads a file for the next message; sending it places it on the agent's computer.
    func upload(name: String, data: Data, type: String) async throws -> Uploaded {
        try await app!.api.upload("/api/sessions/\(id)/attachments", query: ["name": name], data: data, contentType: type)
    }

    /// Uploads a file from disk, so a large one never sits in memory.
    func upload(name: String, file: URL, type: String) async throws -> Uploaded {
        try await app!.api.upload("/api/sessions/\(id)/attachments", query: ["name": name], file: file, contentType: type)
    }

    func cancel() async throws {
        let _: JSONValue = try await app!.api.post("/api/sessions/\(id)/cancel")
    }

    func interrupt() async throws {
        let _: JSONValue = try await app!.api.post("/api/sessions/\(id)/interrupt")
    }

    /// A new conversation with the messages up to `messageId`; returns its id.
    func fork(at messageId: Int) async throws -> String {
        struct Body: Encodable { let message_id: Int }
        let r: Created = try await app!.api.post("/api/sessions/\(id)/fork", Body(message_id: messageId))
        return r.id
    }

    func decide(_ a: Approval, _ reply: ApprovalReply) async throws {
        try await app!.api.answer(a, reply)
        await reload()
    }
}

enum Approvals {
    static func decision(_ a: Approval) -> String {
        if a.isQuestion {
            switch a.status {
            case "approved": return t("human.question.answered", ["by": a.decided_by ?? "—"])
            case "denied": return t("human.question.skipped", ["by": a.decided_by ?? "—"])
            default: return t("human.expired")
            }
        }
        switch a.status {
        case "approved": return t("approval.approved", ["by": a.decided_by ?? "—"])
        case "denied": return t("approval.denied", ["by": a.decided_by ?? "—"])
        default: return t("approval.expired")
        }
    }
}
