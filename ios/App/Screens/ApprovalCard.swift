import GXKit
import SwiftUI

/// Everything a call would do, none of it cut off: people approve only what they can
/// read. Long ones scroll in place.
struct CallPreview: View {
    let tool: String
    let input: [String: JSONValue]

    var body: some View {
        let code = callCode(tool, input)
        let fields = code == nil ? callFields(input) : []
        if code != nil || !fields.isEmpty {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let code {
                        Text(code).font(.mono(13.5)).lineSpacing(3).foregroundStyle(GX.text1)
                            .padding(.horizontal, 14).padding(.vertical, 12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    ForEach(fields.indices, id: \.self) { i in
                        if i > 0 { Divider().overlay(GX.border) }
                        field(fields[i].name, fields[i].value)
                    }
                }
                .textSelection(.enabled)
            }
            .frame(maxHeight: 280)
            .fixedSize(horizontal: false, vertical: true)
            .background(RoundedRectangle(cornerRadius: 12).fill(GX.bg))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.border, lineWidth: 1))
        }
    }

    func field(_ name: String, _ value: String) -> some View {
        // Short values sit beside their name; long ones, those of several lines, and large
        // type go under it, where every line shows.
        Group {
            if value.contains(where: \.isNewline) {
                stacked(name, value)
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        label(name)
                        Text(value).font(.gx(14.5)).foregroundStyle(GX.text1).lineLimit(1).fixedSize()
                        Spacer(minLength: 0)
                    }
                    stacked(name, value)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        // Read as one: "To, minseo@example.com".
        .accessibilityElement(children: .combine)
    }

    func stacked(_ name: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            label(name)
            Text(value).font(.gx(14.5)).lineSpacing(3).foregroundStyle(GX.text1).fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    func label(_ name: String) -> some View {
        Text(L.tr("approval.field", name)).font(.gx(13)).foregroundStyle(GX.text3)
    }
}

/// One thing an agent waits for: what it asks, all of what it would do, and the answer
/// (design: 10-iphone-approvals). In the chat (`inChat`) the agent and the conversation
/// are already around it.
struct ApprovalCard: View {
    let a: Approval
    var inChat = false
    /// Answers and brings the screen up to date; nil where the call cannot be decided.
    let decide: ((ApprovalReply) async throws -> Void)?
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
        // With large type the time goes under the question, which then has the whole width.
        let large = type.isAccessibilitySize
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .center, spacing: 12) {
                if !inChat { AgentAvatar(id: a.agent.id, name: a.agent.name, size: 42) }
                VStack(alignment: .leading, spacing: 2) {
                    Text(approvalQuestion(a)).font(.gx(17, .semibold, relativeTo: .headline)).foregroundStyle(GX.text1)
                        .accessibilityAddTraits(.isHeader)
                    if !inChat {
                        NavigationLink(value: Route.session(a.session.id)) {
                            Text("\(a.agent.name) · \(a.session.title.isEmpty ? t("chat.new") : a.session.title)")
                                .font(.gx(13.5)).foregroundStyle(GX.text2).lineLimit(1)
                        }
                        .buttonStyle(.plain)
                        .accessibilityHint(t("ios.approvals.openChat"))
                    }
                    if large { asked }
                }
                Spacer(minLength: 4)
                if !large { asked }
            }
            if a.isQuestion {
                if a.can_decide, let decide {
                    QuestionForm(a: a) { reply in
                        try await decide(reply)
                        if case .answers = reply { AccessibilityNotification.Announcement(t("human.question.sent", ["agent": a.agent.name])).post() }
                    }
                    .id(a.id)
                } else {
                    ForEach(a.questions, id: \.self) { Text($0.question).font(.gx(15)).foregroundStyle(GX.text1) }
                }
            } else if a.asksPerson {
                if let reason = a.input["reason"]?.string, !reason.isEmpty { Text(reason).font(.gx(15)).foregroundStyle(GX.text1) }
            } else {
                CallPreview(tool: a.tool, input: a.input)
            }
            Text(a.isQuestion ? t("human.question.until", ["when": Fmt.until(a.expires_at)]) : t("approval.rule", ["rule": a.rule, "when": Fmt.until(a.expires_at)]))
                .font(.gx(12.5)).foregroundStyle(GX.text3)
            if a.isQuestion && a.can_decide && decide != nil {
                EmptyView()
            } else if a.asksPerson {
                Text(t("ios.human.inPanel")).font(.gx(13.5)).foregroundStyle(GX.text2)
            } else if a.can_decide, let decide {
                DecideButtons { yes in
                    try await decide(yes ? .approve : .deny)
                    AccessibilityNotification.Announcement(t(yes ? "approval.saidYes" : "approval.saidNo", ["agent": a.agent.name])).post()
                }
            } else {
                Text(t("approval.waitManager")).font(.gx(13.5)).foregroundStyle(GX.text2)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 20).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 20).stroke(inChat ? GX.warn.opacity(0.7) : GX.borderStrong, lineWidth: 1))
    }

    var asked: some View {
        Text(t("time.ago", ["t": Fmt.ago(a.created_at)])).font(.gx(12.5)).foregroundStyle(GX.text3)
    }
}

/// Deny and Approve, for a call waiting on a person. Both are the same size, so neither
/// is pressed for being bigger; with large type they stack.
struct DecideButtons: View {
    let decide: (Bool) async throws -> Void
    @Environment(\.dynamicTypeSize) private var type
    @State private var answered = 0

    var body: some View {
        let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
        layout {
            ActionButton(action: { try await answer(false) }) { Text(t("approval.deny")) }
                .buttonStyle(SecondaryButtonStyle(full: true))
                .accessibilityIdentifier("deny")
            ActionButton(action: { try await answer(true) }) { Text(t("approval.approve")) }
                .buttonStyle(PrimaryButtonStyle(full: true))
                .accessibilityIdentifier("approve")
        }
        .sensoryFeedback(.success, trigger: answered)
    }

    func answer(_ yes: Bool) async throws {
        try await decide(yes)
        answered += 1
    }
}
