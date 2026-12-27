import GXKit
import SwiftUI

/// Tool calls waiting for a person, and past decisions (design: 10-iphone-approvals).
struct ApprovalsView: View {
    enum Tab: String { case pending, decided }

    @Environment(AppModel.self) private var app
    @State private var tab: Tab = .pending

    var body: some View {
        let org = app.screenOrg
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
                        ForEach(rows) { a in
                            if tab == .decided {
                                DecidedCard(a: a)
                            } else {
                                ApprovalCard(a: a) { yes in
                                    try await Approvals.decide(app.api, a, approve: yes)
                                    await reload()
                                    await app.refreshApprovalCount()
                                }
                            }
                        }
                        Text(t("approvals.who")).font(.gx(13)).foregroundStyle(GX.text2).frame(maxWidth: .infinity, alignment: .leading)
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

/// A call someone decided: what it was, by whom, and the way to its chat.
private struct DecidedCard: View {
    let a: Approval

    var body: some View {
        let summary = toolSummary(a.tool, a.input)
        NavigationLink(value: Route.session(a.session.id)) {
            HStack(alignment: .top, spacing: 12) {
                AgentAvatar(id: a.agent.id, name: a.agent.name, size: 34)
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("\(a.agent.name) · \(a.tool)").font(.gx(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                        Spacer(minLength: 8)
                        Text(Fmt.ago(a.decided_at)).font(.gx(12.5)).foregroundStyle(GX.text3)
                    }
                    Text(summary.isEmpty ? JSONValue.object(a.input).compactText : summary).font(.mono(12.5)).foregroundStyle(GX.text2).lineLimit(2)
                    if let n = a.note { Text(n).font(.gx(13)).foregroundStyle(GX.text2) }
                    TagView(Approvals.decision(a), tone: a.status == "approved" ? .ok : a.status == "denied" ? .err : .warn)
                }
            }
            .padding(14)
            .background(RoundedRectangle(cornerRadius: 16).fill(GX.surface))
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.plain)
        .accessibilityHint(t("ios.approvals.openChat"))
    }
}
