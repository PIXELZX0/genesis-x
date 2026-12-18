// What a person picks when they edit a widget: one of their custom widgets, or an agent.
import AppIntents
import GXKit
import WidgetKit

/// One of the signed-in person's custom widgets.
struct CustomWidgetEntity: AppEntity {
    let id: String
    let name: String
    let agent: String?

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Widget"
    static let defaultQuery = CustomWidgetQuery()
    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", subtitle: agent.map { LocalizedStringResource(stringLiteral: $0) })
    }
}

struct CustomWidgetQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [CustomWidgetEntity] {
        try await suggestedEntities().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [CustomWidgetEntity] {
        guard let a = SharedAccount.load() else { return [] }
        return try await a.client.widgets(org: a.orgId).map { CustomWidgetEntity(id: $0.id, name: $0.name, agent: $0.agent?.name) }
    }
}

struct PickWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Custom widget"
    static let description = IntentDescription("A widget an agent made for you.")

    @Parameter(title: "Widget")
    var widget: CustomWidgetEntity?
}

/// An agent of the organization, for the Ask widget.
struct AgentEntity: AppEntity {
    let id: String
    let name: String

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Agent"
    static let defaultQuery = AgentQuery()
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

struct AgentQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [AgentEntity] {
        try await suggestedEntities().filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [AgentEntity] {
        guard let a = SharedAccount.load() else { return [] }
        return try await a.client.widgetHome(org: a.orgId).agents.map { AgentEntity(id: $0.id, name: $0.name) }
    }
}

struct PickAgentIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Ask an agent"
    static let description = IntentDescription("Start a chat with an agent.")

    @Parameter(title: "Agent")
    var agent: AgentEntity?
}
