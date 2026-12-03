// CorralShortcuts.swift
// Corral's actions in Shortcuts, Spotlight and Siri (M7 item 5; Spike S7, decided 2026-12-02):
// Open Corral, Stop all agents and Get an agent's status. None starts a task. Each acts the way
// the corral does: Stop all sends the same intent as the right-click menu's, and Rust stops the
// runs. macOS lists them only for a signed .app whose build extracted their metadata
// (`Support/appintents-metadata.sh`; docs/spikes/S7-app-intents.md).

import AppIntents
import Foundation

/// What the actions say, and the value Get an agent's status passes on. Pure, so `nonisolated`.
public enum CorralShortcutWords {
    /// A sentence about an agent's status. A linked app's is the one you set.
    nonisolated public static func status(of agent: CorralAgentToken) -> String {
        if agent.linkedApp != nil {
            guard let set = agent.linkedStatus else {
                return "\(agent.name) has no status. Corral doesn't manage it."
            }
            return "\(agent.name) is \(set.title.lowercased()), as you set it. Corral doesn't manage it."
        }
        switch agent.status {
        case .available: return "\(agent.name) is in the corral, not working on anything."
        case .working: return "\(agent.name) is working."
        case .paused: return "\(agent.name) is paused."
        case .needsYou: return "\(agent.name) is waiting on you."
        case .done: return "\(agent.name) finished its task."
        case .error: return "\(agent.name)'s task failed."
        }
    }

    /// One short word or phrase, for another shortcut to test with If.
    nonisolated public static func value(of agent: CorralAgentToken) -> String {
        if agent.linkedApp != nil {
            return agent.linkedStatus.map { $0.title.lowercased() } ?? "unknown"
        }
        switch agent.status {
        case .available: return "available"
        case .working: return "working"
        case .paused: return "paused"
        case .needsYou: return "waiting on you"
        case .done: return "done"
        case .error: return "failed"
        }
    }

    /// What Stop all says: how many agents it stops, or that none was working.
    nonisolated public static func stopAll(agents: [CorralAgentToken]) -> String {
        let busy = agents.filter { $0.linkedApp == nil && CorralStopAllMenu.isAvailable(agents: [$0]) }
        switch busy.count {
        case 0: return "No agent was working."
        case 1: return "Stopping \(busy[0].name)."
        default: return "Stopping \(busy.count) agents."
        }
    }

    /// The agent with `id` in the corral now, if it's still there.
    nonisolated public static func find(_ id: String, in agents: [CorralAgentToken]) -> CorralAgentToken? {
        agents.first { $0.id == id }
    }
}

/// An agent in the corral, as Shortcuts offers it.
public struct CorralAgentEntity: AppEntity, Sendable {
    public static let typeDisplayRepresentation: TypeDisplayRepresentation = "Agent"
    public static let defaultQuery = CorralAgentQuery()

    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    public var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)")
    }

    /// Every drop in the corral, in its order.
    nonisolated static func all(in agents: [CorralAgentToken]) -> [CorralAgentEntity] {
        agents.map { CorralAgentEntity(id: $0.id, name: $0.name) }
    }

    /// The ones with these IDs that are still in the corral, in the order asked.
    nonisolated static func matching(_ ids: [String], in agents: [CorralAgentToken]) -> [CorralAgentEntity] {
        ids.compactMap { id in CorralShortcutWords.find(id, in: agents) }
            .map { CorralAgentEntity(id: $0.id, name: $0.name) }
    }

    /// The ones whose name contains `string`, ignoring case; all of them for an empty string.
    nonisolated static func matching(string: String, in agents: [CorralAgentToken]) -> [CorralAgentEntity] {
        let wanted = string.trimmingCharacters(in: .whitespaces)
        return all(in: agents).filter { wanted.isEmpty || $0.name.localizedCaseInsensitiveContains(wanted) }
    }
}

/// Finds the corral's agents for Shortcuts.
public struct CorralAgentQuery: EntityStringQuery, Sendable {
    public init() {}

    public func entities(for identifiers: [String]) async throws -> [CorralAgentEntity] {
        CorralAgentEntity.matching(identifiers, in: try await CorralShortcutBridge.agents())
    }

    public func entities(matching string: String) async throws -> [CorralAgentEntity] {
        CorralAgentEntity.matching(string: string, in: try await CorralShortcutBridge.agents())
    }

    public func suggestedEntities() async throws -> [CorralAgentEntity] {
        CorralAgentEntity.all(in: try await CorralShortcutBridge.agents())
    }
}

/// Why an action couldn't do its job.
public enum CorralShortcutError: Error, CustomLocalizedStringResourceConvertible {
    /// Shortcuts started Corral, but its corral didn't come up in time.
    case notRunning
    /// The agent picked has left the corral.
    case gone(String)

    public var localizedStringResource: LocalizedStringResource {
        switch self {
        case .notRunning: "Corral didn't start in time. Open Corral and try again."
        case .gone(let name): "\(name) isn't in the corral anymore."
        }
    }
}

/// The corral, as the actions reach it. Shortcuts may launch Corral to run an action, so each
/// waits for the corral to come up and get its first roster from Rust.
@MainActor
enum CorralShortcutBridge {
    /// How long an action waits for the corral.
    static let wait: Duration = .seconds(15)

    /// Waits for the corral and its roster; false if it didn't come up in time.
    static func ready() async -> Bool {
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: wait)
        while !CorralBridge.hasRoster {
            guard clock.now < deadline else { return false }
            do {
                try await Task.sleep(for: .milliseconds(100))
            } catch {
                return false // Cancelled: the action was stopped.
            }
        }
        return true
    }

    /// The corral's agents, once it's up.
    static func agents() async throws -> [CorralAgentToken] {
        guard await ready() else { throw CorralShortcutError.notRunning }
        return CorralBridge.model.agents
    }
}

/// Open Corral: shows the corral and opens its prompt bar.
public struct OpenCorralIntent: AppIntent {
    public static let title: LocalizedStringResource = "Open Corral"
    public static let description = IntentDescription("Shows the corral and opens its prompt bar, ready for a task.")
    public static let openAppWhenRun = true

    public init() {}

    @MainActor
    public func perform() async throws -> some IntentResult {
        guard await CorralShortcutBridge.ready() else { throw CorralShortcutError.notRunning }
        CorralBridge.bar?.open()
        return .result()
    }
}

/// Stop all agents: the right-click menu's Stop all. Rust stops the runs.
public struct StopAllAgentsIntent: AppIntent {
    public static let title: LocalizedStringResource = "Stop all agents"
    public static let description = IntentDescription(
        "Stops every agent that's working, paused or waiting on you, as Stop all in the corral does.")

    public init() {}

    @MainActor
    public func perform() async throws -> some IntentResult & ProvidesDialog {
        let agents = try await CorralShortcutBridge.agents()
        let words = CorralShortcutWords.stopAll(agents: agents)
        if CorralStopAllMenu.isAvailable(agents: agents) {
            CorralBridge.emit(.stopAll)
        }
        return .result(dialog: "\(words)")
    }
}

/// Get an agent's status: a sentence to show, and a short value for other shortcuts.
public struct GetAgentStatusIntent: AppIntent {
    public static let title: LocalizedStringResource = "Get an agent's status"
    public static let description = IntentDescription(
        "Says whether an agent is working, waiting on you or done, and passes that on to the next action.")

    @Parameter(title: "Agent")
    public var agent: CorralAgentEntity

    public init() {}

    @MainActor
    public func perform() async throws -> some IntentResult & ReturnsValue<String> & ProvidesDialog {
        let agents = try await CorralShortcutBridge.agents()
        guard let token = CorralShortcutWords.find(agent.id, in: agents) else {
            throw CorralShortcutError.gone(agent.name)
        }
        return .result(value: CorralShortcutWords.value(of: token),
                       dialog: "\(CorralShortcutWords.status(of: token))")
    }
}

/// The phrases Spotlight and Siri know without any setup.
public struct CorralShortcuts: AppShortcutsProvider {
    public static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: OpenCorralIntent(),
            phrases: ["Open \(.applicationName)"],
            shortTitle: "Open Corral",
            systemImageName: "circle.grid.2x2"
        )
        AppShortcut(
            intent: StopAllAgentsIntent(),
            phrases: ["Stop all agents in \(.applicationName)", "Stop \(.applicationName)'s agents"],
            shortTitle: "Stop all agents",
            systemImageName: "stop.circle"
        )
        AppShortcut(
            intent: GetAgentStatusIntent(),
            phrases: ["Check an agent in \(.applicationName)"],
            shortTitle: "Agent status",
            systemImageName: "info.circle"
        )
    }
}
