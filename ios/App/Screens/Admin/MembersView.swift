import GXKit
import SwiftUI

/// Members, invitations and teams of the organization.
struct MembersView: View {
    @Environment(AppModel.self) private var app
    @State private var inviting = false
    @State private var newTeam = false
    @State private var tick = 0

    struct Data {
        let members: [Member]
        let teams: [TeamInfo]
        let invites: [Invite]
    }

    var body: some View {
        let org = app.org!
        let admin = app.isAdmin
        Remote(id: "\(org.id)-\(tick)", load: { () async throws -> Data in
            async let m: [Member] = app.api.get("/api/orgs/\(org.id)/members")
            async let tm: [TeamInfo] = app.api.get("/api/orgs/\(org.id)/teams")
            let inv: [Invite] = admin ? try await app.api.get("/api/orgs/\(org.id)/invites") : []
            return try await Data(members: m, teams: tm, invites: inv)
        }) { d, reload in
            List {
                Section {
                    ForEach(d.members) { m in memberRow(m, admin: admin, org: org, reload: reload) }
                } footer: { Text(t("members.subtitle", ["org": org.name])) }
                .listRowBackground(GX.surface)

                if !d.invites.isEmpty {
                    Section(t("members.invites") + " · \(d.invites.count)") {
                        ForEach(d.invites) { i in
                            HStack(spacing: 10) {
                                Image(systemName: "envelope.badge").foregroundStyle(GX.text3)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(i.email).font(.gx(14))
                                    Text(L.tr("role", i.role.rawValue) + " · " + (i.expired ? t("members.inviteExpired") : t("members.inviteExpires", ["in": Fmt.until(i.expires_at)])))
                                        .font(.gx(12)).foregroundStyle(i.expired ? GX.warn : GX.text3)
                                }
                            }
                            .swipeActions {
                                ActionButton(t("members.uninvite"), role: .destructive, confirm: t("members.uninviteConfirm", ["email": i.email])) {
                                    let _: JSONValue = try await app.api.delete("/api/orgs/\(org.id)/invites/\(i.id)")
                                    await reload()
                                }
                            }
                        }
                    }
                    .listRowBackground(GX.surface)
                }

                if d.teams.isEmpty {
                    Section(t("members.teams")) { Text(t("members.noTeams")).font(.gx(13)).foregroundStyle(GX.text2) }
                        .listRowBackground(GX.surface)
                }
                ForEach(d.teams) { tm in teamSection(tm, d: d, admin: admin, org: org, reload: reload) }
            }
            .listStyle(.insetGrouped)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.members"))
        .toolbar {
            if admin {
                ToolbarItem(placement: .primaryAction) {
                    Menu {
                        Button { inviting = true } label: { Label(t("members.add"), systemImage: "person.badge.plus") }
                        Button { newTeam = true } label: { Label(t("members.newTeam"), systemImage: "person.3") }
                    } label: { Image(systemName: "plus") }
                }
            }
        }
        .sheet(isPresented: $inviting, onDismiss: { tick += 1 }) { AddMemberView() }
        .sheet(isPresented: $newTeam, onDismiss: { tick += 1 }) { NewTeamView() }
    }

    @ViewBuilder func memberRow(_ m: Member, admin: Bool, org: Me.Org, reload: @escaping () async -> Void) -> some View {
        let isMe = m.user_id == app.me?.id
        HStack(spacing: 12) {
            Avatar(name: m.name, size: 32)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    Text(m.name).font(.gx(14.5, .medium))
                    if isMe { Text(t("members.you")).font(.gx(13)).foregroundStyle(GX.text3) }
                }
                Text(m.email).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(1)
                if !m.teams.isEmpty {
                    FlowTags(tags: m.teams.map { $0.name + ($0.role == "maintainer" ? " ★" : "") })
                }
            }
            Spacer()
            VStack(alignment: .trailing, spacing: 4) {
                if admin {
                    Menu {
                        ForEach(OrgRole.allCases, id: \.self) { r in
                            Button(t("roleOpt.\(r.rawValue)")) {
                                Task {
                                    let _: JSONValue? = try? await app.api.put("/api/orgs/\(org.id)/members/\(m.user_id)", ["role": .string(r.rawValue)] as JSONValue)
                                    await reload()
                                    await app.reloadMe()
                                }
                            }
                            .disabled(r == .owner && org.role != .owner)
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Text(L.tr("role", m.role.rawValue))
                            Image(systemName: "chevron.up.chevron.down").font(.system(size: 9))
                        }
                        .font(.gx(13)).foregroundStyle(GX.text2)
                    }
                } else {
                    Text(L.tr("role", m.role.rawValue)).font(.gx(13)).foregroundStyle(GX.text2)
                }
                Text(m.last_active.map { Fmt.ago($0) } ?? "—").font(.mono(11)).foregroundStyle(GX.text3)
            }
        }
        .padding(.vertical, 2)
        .swipeActions {
            if admin || isMe {
                ActionButton(isMe ? t("members.leave") : t("members.remove"), role: .destructive,
                             confirm: isMe ? t("members.leaveConfirm") : t("members.removeConfirm", ["name": m.name])) {
                    let _: JSONValue = try await app.api.delete("/api/orgs/\(org.id)/members/\(m.user_id)")
                    if isMe { await app.reloadMe() } else { await reload() }
                }
            }
        }
    }

    @ViewBuilder func teamSection(_ tm: TeamInfo, d: Data, admin: Bool, org: Me.Org, reload: @escaping () async -> Void) -> some View {
        let mine = tm.members.first { $0.user_id == app.me?.id }?.role
        let canEdit = admin || mine == "maintainer"
        let others = d.members.filter { m in !tm.members.contains { $0.user_id == m.user_id } }
        let base = "/api/orgs/\(org.id)/teams/\(tm.id)"
        Section {
            ForEach(tm.members, id: \.user_id) { m in
                HStack {
                    Text(m.name).font(.gx(14))
                    Spacer()
                    if canEdit {
                        Picker("", selection: Binding(get: { m.role }, set: { r in
                            Task {
                                let _: JSONValue? = try? await app.api.put("\(base)/members/\(m.user_id)", ["role": .string(r)] as JSONValue)
                                await reload()
                            }
                        })) {
                            Text(t("roleOpt.maintainer")).tag("maintainer")
                            Text(t("roleOpt.member")).tag("member")
                        }
                        .labelsHidden()
                    } else {
                        Text(L.tr("role", m.role)).font(.gx(13)).foregroundStyle(GX.text2)
                    }
                }
                .swipeActions {
                    if canEdit {
                        ActionButton(t("members.remove"), role: .destructive) {
                            let _: JSONValue = try await app.api.delete("\(base)/members/\(m.user_id)")
                            await reload()
                        }
                    }
                }
            }
            if canEdit && !others.isEmpty {
                Menu {
                    ForEach(others) { m in
                        Button(m.name) {
                            Task {
                                let _: JSONValue? = try? await app.api.put("\(base)/members/\(m.user_id)", ["role": "member"] as JSONValue)
                                await reload()
                            }
                        }
                    }
                } label: { Label(t("members.addToTeam"), systemImage: "plus") }
            }
            if admin { TeamLimitsRow(team: tm, base: base, saved: reload) }
            if admin {
                ActionButton(t("members.deleteTeam"), role: .destructive, confirm: t("members.deleteTeamConfirm", ["name": tm.name])) {
                    let _: JSONValue = try await app.api.delete(base)
                    await reload()
                    await app.reloadMe()
                }
            }
        } header: {
            HStack {
                Text(tm.name)
                Spacer()
                Text(t("members.teamCounts", [
                    "vms": tm.max_vms.map { "\(tm.vm_count)/\($0)" } ?? "\(tm.vm_count)",
                    "agents": tm.max_agents.map { "\(tm.agent_count)/\($0)" } ?? "\(tm.agent_count)",
                ]))
                .font(.mono(11)).textCase(nil)
            }
        }
        .listRowBackground(GX.surface)
    }
}

private struct TeamLimitsRow: View {
    let team: TeamInfo
    let base: String
    let saved: () async -> Void
    @Environment(AppModel.self) private var app
    @State private var vms = ""
    @State private var agents = ""

    var body: some View {
        let dirty = vms != (team.max_vms.map(String.init) ?? "") || agents != (team.max_agents.map(String.init) ?? "")
        HStack(spacing: 10) {
            limit(t("members.maxVms"), $vms)
            limit(t("members.maxAgents"), $agents)
            ActionButton(t("common.save")) {
                let body: JSONValue = vms.isEmpty && agents.isEmpty
                    ? ["clear_limits": true]
                    : ["max_vms": Int(vms).map { .number(Double($0)) } ?? .null, "max_agents": Int(agents).map { .number(Double($0)) } ?? .null]
                let _: JSONValue = try await app.api.patch(base, body)
                await saved()
            }
            .buttonStyle(SmallButtonStyle())
            .disabled(!dirty)
        }
        .onAppear {
            vms = team.max_vms.map(String.init) ?? ""
            agents = team.max_agents.map(String.init) ?? ""
        }
    }

    func limit(_ label: String, _ v: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.gx(11)).foregroundStyle(GX.text3)
            TextField("∞", text: Binding(get: { v.wrappedValue }, set: { v.wrappedValue = $0.filter(\.isNumber) }))
                .font(.mono(13)).keyboardType(.numberPad)
        }
    }
}

private struct AddMemberView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""
    @State private var role = "member"
    @State private var invited: String?

    var body: some View {
        NavigationStack {
            Form {
                if let invited {
                    Section { Label(t("members.invitedBody", ["email": invited]), systemImage: "envelope.badge").foregroundStyle(GX.ok) }
                } else {
                    Section {
                        TextField(t("login.email"), text: $email).keyboardType(.emailAddress).textContentType(.emailAddress).plainInput()
                        Picker(t("members.role"), selection: $role) {
                            Text(t("members.roleMember")).tag("member")
                            Text(t("members.roleAdmin")).tag("admin")
                            if app.org?.role == .owner { Text(t("roleOpt.owner")).tag("owner") }
                        }
                    } footer: { Text(t("members.needAccount")) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(invited == nil ? t("members.add") : t("members.invited"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if invited != nil {
                    ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } }
                } else {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            struct R: Decodable { let invited: Bool?; let email: String? }
                            let r: R = try await app.api.post("/api/orgs/\(app.org!.id)/members", ["email": .string(email), "role": .string(role)] as JSONValue)
                            if r.invited == true { invited = r.email ?? email } else { dismiss() }
                        }) { Text(t("common.add")).bold() }
                        .disabled(email.isEmpty)
                    }
                }
            }
        }
        .presentationDetents([.medium])
    }
}

private struct NewTeamView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""

    var body: some View {
        NavigationStack {
            Form {
                TextField(t("members.teamPh"), text: $name)
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("members.newTeam"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let _: JSONValue = try await app.api.post("/api/orgs/\(app.org!.id)/teams", ["name": .string(name)] as JSONValue)
                        await app.reloadMe()
                        dismiss()
                    }) { Text(t("members.createTeam")).bold() }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .presentationDetents([.medium])
    }
}

/// API keys for scripts and CI.
struct ApiKeysView: View {
    @Environment(AppModel.self) private var app
    @State private var creating = false
    @State private var tick = 0

    var body: some View {
        let org = app.org!
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.get("/api/orgs/\(org.id)/keys") as [ApiKey] }) { keys, reload in
            List {
                if keys.isEmpty { EmptyState(title: t("keys.none"), message: t("keys.noneBody"), systemImage: "key").gxRow() }
                ForEach(keys) { k in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(k.name).font(.gx(15, .medium))
                            ForEach(k.scopes, id: \.self) { TagView(L.tr("scope", $0)) }
                            Spacer()
                            Text("\(k.prefix)…").font(.mono(12)).foregroundStyle(GX.text2)
                        }
                        Text([k.owner, Fmt.clock(k.created_at), k.last_used_at.map { t("time.ago", ["t": Fmt.ago($0)]) } ?? t("time.never"),
                              k.expires_at.map { t("keys.expires", ["when": Fmt.clock($0)]) }].compactMap { $0 }.joined(separator: " · "))
                            .font(.gx(12)).foregroundStyle(GX.text3)
                    }
                    .padding(.vertical, 3)
                    .gxRow()
                    .swipeActions {
                        ActionButton(t("keys.revoke"), role: .destructive, confirm: t("keys.revokeConfirm", ["name": k.name])) {
                            let _: JSONValue = try await app.api.delete("/api/keys/\(k.id)")
                            await reload()
                        }
                    }
                }
                Text(t("keys.subtitle")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.keys"))
        .toolbar { ToolbarItem(placement: .primaryAction) { Button { creating = true } label: { Image(systemName: "plus") } } }
        .sheet(isPresented: $creating, onDismiss: { tick += 1 }) { NewKeyView() }
    }
}

private struct NewKeyView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var scope = "run"
    @State private var expires = "90"
    @State private var key: String?

    var body: some View {
        let base = app.client?.baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) ?? ""
        NavigationStack {
            Form {
                if let key {
                    Section { Text(t("keys.shownOnce")).foregroundStyle(GX.warn) }
                    Section { copyRow(key) }
                    Section(t("keys.startTask")) {
                        copyRow("curl -X POST \(base)/api/agents/AGENT_ID/tasks -H 'Authorization: Bearer \(key)' -H 'content-type: application/json' -d '{\"prompt\":\"\(t("keys.examplePrompt"))\"}'")
                    }
                    Section(t("keys.getResult")) {
                        copyRow("curl \(base)/api/sessions/SESSION_ID -H 'Authorization: Bearer \(key)'")
                    }
                } else {
                    Section { TextField("ci-pipeline", text: $name).plainInput() }
                    Section(t("keys.scope")) {
                        Picker("", selection: $scope) {
                            ForEach([("run", "keys.runSub"), ("read", "keys.readSub"), ("*", "keys.fullSub")], id: \.0) { s, sub in
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(L.tr("scope", s))
                                    Text(t(sub)).font(.gx(12)).foregroundStyle(GX.text3)
                                }
                                .tag(s)
                            }
                        }
                        .pickerStyle(.inline)
                        .labelsHidden()
                    }
                    Section {
                        Picker(t("keys.expiresLabel"), selection: $expires) {
                            Text(t("keys.in30")).tag("30")
                            Text(t("keys.in90")).tag("90")
                            Text(t("keys.inYear")).tag("365")
                            Text(t("keys.neverOpt")).tag("")
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(key == nil ? t("keys.newTitle") : t("keys.copyTitle"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if key != nil {
                    ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } }
                } else {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            struct R: Decodable { let key: String }
                            let r: R = try await app.api.post("/api/orgs/\(app.org!.id)/keys", [
                                "name": .string(name), "scopes": [.string(scope)], "expires_in_days": Int(expires).map { .number(Double($0)) } ?? .null,
                            ] as JSONValue)
                            key = r.key
                        }) { Text(t("keys.create")).bold() }
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
        }
        .interactiveDismissDisabled(key != nil)
    }

    func copyRow(_ s: String) -> some View {
        HStack(alignment: .top) {
            Text(s).font(.mono(12)).textSelection(.enabled)
            Spacer()
            CopyButton(text: s)
        }
    }
}
