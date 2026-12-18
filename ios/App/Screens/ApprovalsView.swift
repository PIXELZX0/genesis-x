import GXKit
import SwiftUI

/// Tool calls waiting for a person, and past decisions (design: 10-iphone-approvals).
struct ApprovalsView: View {
    enum Tab: String { case pending, decided }

    @Environment(AppModel.self) private var app
    @State private var tab: Tab = .pending

    var body: some View {
        let org = app.org!
        VStack(spacing: 0) {
            Picker("", selection: $tab) {
                Text(app.pendingApprovals > 0 ? "\(t("approvals.pending")) · \(app.pendingApprovals)" : t("approvals.pending")).tag(Tab.pending)
                Text(t("approvals.decided")).tag(Tab.decided)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 16)
            .padding(.bottom, 10)

            Remote(id: "\(org.id)-\(tab.rawValue)", every: tab == .pending ? .seconds(10) : nil, load: {
                try await app.api.get("/api/orgs/\(org.id)/approvals", query: ["status": tab == .decided ? "decided" : nil]) as [Approval]
            }) { rows, reload in
                ScrollView {
                    LazyVStack(spacing: 12) {
                        if rows.isEmpty {
                            EmptyState(title: tab == .pending ? t("approvals.none") : t("approvals.noneDecided"), systemImage: "checkmark.shield")
                        }
                        ForEach(rows) { a in ApprovalCard(a: a, decided: tab == .decided) { await reload() } }
                        Text(t("approvals.who")).font(.gx(12.5)).foregroundStyle(GX.text3).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(.horizontal, 16)
                    .padding(.bottom, 20)
                    .frame(maxWidth: 780)
                    .frame(maxWidth: .infinity)
                }
                .refreshable { await reload() }
            }
        }
        .gxBackground()
        .task { await app.reloadCharacters() }
        .navigationTitle(t("approvals.title"))
    }
}

private struct ApprovalCard: View {
    let a: Approval
    let decided: Bool
    let changed: () async -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: toolIcon(a.tool)).font(.system(size: 13)).foregroundStyle(GX.text2)
                Text(a.tool).font(.mono(13)).foregroundStyle(GX.text1)
                Spacer()
                if decided {
                    TagView(Approvals.decision(a), tone: a.status == "approved" ? .ok : a.status == "denied" ? .err : .warn)
                } else {
                    Text(t("ios.approvals.deniedIn", ["when": Fmt.until(a.expires_at)])).font(.mono(11)).foregroundStyle(GX.warn)
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .background(GX.surface)

            VStack(alignment: .leading, spacing: 6) {
                let summary = toolSummary(a.tool, a.input)
                Text(summary.isEmpty ? JSONValue.object(a.input).prettyText : summary).font(.mono(12.5)).foregroundStyle(GX.text1).textSelection(.enabled)
                HStack(spacing: 6) {
                    AgentAvatar(id: a.agent.id, name: a.agent.name, size: 20)
                    Text("\(a.agent.name) · \(a.rule)")
                }
                .font(.mono(11.5)).foregroundStyle(GX.text3)
                Text([a.session.title.isEmpty ? t("chat.new") : a.session.title, L.tr("trigger", a.session.kind), a.session.started_by, Fmt.ago(decided ? a.decided_at : a.created_at)].compactMap { $0 }.joined(separator: " · "))
                    .font(.gx(12)).foregroundStyle(GX.text3)
                if let n = a.note { Text(n).font(.gx(12.5)).foregroundStyle(GX.text2) }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)

            HStack(spacing: 8) {
                NavigationLink(value: Route.session(a.session.id)) {
                    Label(t("ios.approvals.openChat"), systemImage: "arrow.up.right").font(.gx(14)).foregroundStyle(GX.text2)
                }
                Spacer()
                if !decided {
                    if a.asksPerson {
                        Text(t("ios.human.inPanel")).font(.gx(12)).foregroundStyle(GX.text3)
                    } else if a.can_decide {
                        DecideButtons { approve in
                            try await Approvals.decide(app.api, a, approve: approve)
                            await changed()
                            await app.refreshApprovalCount()
                        }
                    } else {
                        Text(t("approval.waitManager")).font(.gx(12)).foregroundStyle(GX.text3)
                    }
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
        }
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(decided ? GX.border : GX.warn.opacity(0.5), lineWidth: 1))
    }
}
