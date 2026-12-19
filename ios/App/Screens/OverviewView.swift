import GXKit
import SwiftUI

/// Counts, recent runs and token use (design: 03-iphone-overview).
struct OverviewView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.isWide) private var wide
    @State private var sheet: Sheet?

    enum Sheet: String, Identifiable {
        case agent, computer
        var id: String { rawValue }
    }

    var body: some View {
        let org = app.org!
        Remote(id: org.id, every: .seconds(5), load: { try await app.api.get("/api/orgs/\(org.id)/overview") as Overview }) { d, reload in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(t(org.role == .member ? "overview.yourTeams" : "overview.allTeams", ["org": org.name]))
                        .font(.mono(13)).foregroundStyle(GX.text3).padding(.horizontal, 20).padding(.bottom, 12)
                    stats(d)
                    if wide {
                        HStack(alignment: .top, spacing: 20) {
                            runs(d).frame(maxWidth: .infinity)
                            usage(d).frame(width: 340)
                        }
                    } else {
                        runs(d)
                        usage(d)
                    }
                }
                .padding(.bottom, 24)
            }
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.overview"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button(t("common.newAgent"), systemImage: "cpu") { sheet = .agent }
                    Button(t("common.newVm"), systemImage: "server.rack") { sheet = .computer }
                } label: {
                    Image(systemName: "plus")
                }
                .accessibilityLabel(t("ios.create"))
            }
        }
        .sheet(item: $sheet) { s in
            switch s {
            case .agent: NewAgentView()
            case .computer: NewComputerView()
            }
        }
    }

    func stats(_ d: Overview) -> some View {
        let items: [(String, String)] = [
            ("\(d.agents)", t("overview.agents")),
            ("\(d.vms_running)/\(d.vms_total)", t("overview.vmsRunning")),
            ("\(d.runs_today)", t("overview.runsToday")),
            (Fmt.compact(d.tokens_today), t("overview.tokensToday")),
        ]
        let cols = Array(repeating: GridItem(.flexible(), spacing: 10), count: wide ? 4 : 2)
        return LazyVGrid(columns: cols, spacing: 10) {
            ForEach(items.indices, id: \.self) { i in
                Card {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(items[i].0).font(.mono(24)).foregroundStyle(GX.text1).lineLimit(1).minimumScaleFactor(0.6)
                        Text(items[i].1).font(.gx(12.5)).foregroundStyle(GX.text2).lineLimit(1)
                    }
                }
            }
        }
        .padding(.horizontal, 20)
    }

    func runs(_ d: Overview) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(t("overview.recentRuns")).padding(.horizontal, 20).padding(.top, 22).padding(.bottom, 8)
            if d.runs.isEmpty {
                EmptyState(title: t("overview.noRuns"), message: t("overview.noRunsBody"), systemImage: "bubble.left")
            }
            ForEach(d.runs) { r in
                NavigationLink(value: Route.session(r.session_id)) {
                    HStack(alignment: .top, spacing: 12) {
                        StatusDot(color: GX.session(r.status)).padding(.top, 7)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 8) {
                                Text(r.agent).font(.gx(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                                TagView(L.tr("trigger", r.kind))
                                Spacer()
                                Text(Fmt.ago(r.updated_at)).font(.mono(12)).foregroundStyle(GX.text3)
                            }
                            Text(r.title.isEmpty ? t("common.untitled") : r.title).font(.gx(13.5)).foregroundStyle(GX.text2).lineLimit(2)
                        }
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                Divider().overlay(GX.border)
            }
        }
    }

    func usage(_ d: Overview) -> some View {
        let max = Swift.max(1, d.usage.map(\.tokens).max() ?? 1)
        return VStack(alignment: .leading, spacing: 12) {
            SectionLabel(t("overview.tokens7d")).padding(.top, 22)
            HStack(alignment: .bottom, spacing: 8) {
                ForEach(d.usage, id: \.date) { u in
                    VStack(spacing: 6) {
                        RoundedRectangle(cornerRadius: 3).fill(u.date == d.usage.last?.date ? GX.text2 : GX.borderStrong)
                            .frame(height: Swift.max(2, CGFloat(u.tokens) / CGFloat(max) * 110))
                        Text(weekday(u.date)).font(.mono(11)).foregroundStyle(GX.text3)
                    }
                    .frame(maxWidth: .infinity)
                    .accessibilityLabel(t("overview.tokensTitle", ["date": u.date, "n": Fmt.number(u.tokens)]))
                }
            }
            .frame(height: 140, alignment: .bottom)
        }
        .padding(.horizontal, 20)
    }

    func weekday(_ date: String) -> String {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd"
        guard let d = f.date(from: date) else { return "" }
        f.locale = L.locale
        f.dateFormat = "EEEEE"
        return f.string(from: d)
    }
}
