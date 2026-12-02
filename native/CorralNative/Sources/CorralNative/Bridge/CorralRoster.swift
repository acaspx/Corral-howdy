// CorralRoster.swift
// The wire contract with the Rust core over the C ABI (ADR-001, docs/01 §2): the roster snapshot
// Rust sends, and the intents Swift sends back. Pure Foundation, so it is unit-tested
// (Tests/CorralNativeTests/CorralBridgeTests.swift) against the shared Fixtures/bridge files.
//
// Everything from Rust is untrusted (AGENTS.md, rules learned 2026-11-07): dedupe it, bound it,
// strip control characters, and never trap on it (TP-BRIDGE-03). A roster that can't be read is
// rejected whole and the corral keeps showing the previous one.

import Foundation

public struct CorralRoster: Equatable, Sendable {
    public static let wireVersion = 1
    /// Largest roster accepted, checked before the bytes are copied or parsed. Room for 8 run
    /// cards with full-length answers.
    public static let maxBytes = 256 * 1024
    /// The corral never shows more than an octagon (docs/07 §3).
    public static let maxShown = 8
    public static let maxIDLength = 64
    public static let maxNameLength = 64
    public static let maxMonogramLength = 3
    public static let maxLinkedAppLength = 32
    public static let maxLookLength = 32
    public static let maxHidden = 9_999

    /// Agents to show, most used first, at most `maxShown`.
    public var agents: [CorralAgentToken]
    /// Agents that exist but aren't shown. Spoken by VoiceOver only.
    public var hiddenCount: Int
    /// Run cards by agent ID, for shown agents only (SK-6, `roster-cards-v1.json`).
    public var cards: [String: CorralRunCard] = [:]
    /// Which linked apps show, for the right-click menu (`roster-linked-v1.json`).
    public var links = CorralLinks(muse: false, dot: nil)
    /// The trace tree above the corral (`roster-trace-v1.json`); empty when nothing is running.
    public var trace = CorralTrace.empty

    public enum DecodeError: Error, Equatable, Sendable {
        case empty
        case tooLarge(Int)
        case malformed
        case unsupportedVersion(Int)
        case unknownStatus(String)
    }

    public static func decode(_ data: Data) -> Result<CorralRoster, DecodeError> {
        guard !data.isEmpty else { return .failure(.empty) }
        guard data.count <= maxBytes else { return .failure(.tooLarge(data.count)) }
        let wire: Wire
        do { wire = try JSONDecoder().decode(Wire.self, from: data) } catch { return .failure(.malformed) }
        guard wire.v == wireVersion else { return .failure(.unsupportedVersion(wire.v)) }

        // A status this build doesn't know is no status; the roster still shows.
        let dot: String? = wire.links?.dot
        let links = CorralLinks(muse: wire.links?.muse ?? false,
                                dot: dot.flatMap(nonEmpty(max: maxLookLength)),
                                museStatus: wire.links?.museStatus.flatMap(CorralLinkedStatus.init(rawValue:)),
                                dotStatus: wire.links?.dotStatus.flatMap(CorralLinkedStatus.init(rawValue:)))

        var seen = Set<String>()
        var shown: [CorralAgentToken] = []
        var overflow = 0
        for agent in wire.agents {
            guard let status = Self.status(agent.status) else {
                return .failure(.unknownStatus(sanitize(agent.status, max: 32)))
            }
            // IDs are identity, so a bad one drops the agent rather than being rewritten:
            // truncating could make two different agents collide.
            guard isValidID(agent.id), seen.insert(agent.id).inserted else { continue }
            guard shown.count < maxShown else { overflow += 1; continue }
            let name = sanitize(agent.name, max: maxNameLength)
            var monogram = sanitize(agent.monogram, max: maxMonogramLength)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if monogram.isEmpty { monogram = name.first.map { String($0).uppercased() } ?? "?" }
            // A logo path that isn't a logo in a logos folder is dropped; the drop still shows.
            let logoPath = agent.logo.flatMap { CorralLogo.isValidPath($0) ? $0 : nil }
            let linkedApp = agent.linked.flatMap(nonEmpty(max: maxLinkedAppLength))
            // Only a linked drop takes the status you set for its app (TP-LINK-08).
            let linkedStatus = linkedApp == nil ? nil : links.status(for: agent.id)
            shown.append(CorralAgentToken(id: agent.id, name: name, monogram: monogram, status: status,
                                          logoPath: logoPath, linkedApp: linkedApp, linkedStatus: linkedStatus))
        }
        let hidden = min(max(wire.hidden, 0), maxHidden) + overflow

        // A card belongs to a shown drop; the first card for each drop wins, and a card with a
        // status this build doesn't know is dropped (the drop still shows).
        let shownIDs = Set(shown.map(\.id))
        var cards: [String: CorralRunCard] = [:]
        for card in wire.cards ?? [] {
            guard shownIDs.contains(card.id), cards[card.id] == nil,
                  let decoded = CorralRunCard(card) else { continue }
            cards[card.id] = decoded
        }
        return .success(CorralRoster(agents: shown, hiddenCount: min(hidden, maxHidden), cards: cards,
                                     links: links, trace: wire.trace.map { CorralTrace($0) } ?? .empty))
    }

    /// Cleaned and bounded, or nil when nothing is left.
    private static func nonEmpty(max: Int) -> (String) -> String? {
        { text in
            let clean = sanitize(text, max: max).trimmingCharacters(in: .whitespacesAndNewlines)
            return clean.isEmpty ? nil : clean
        }
    }

    static func status(_ s: String) -> CorralAgentToken.Status? {
        switch s {
        case "available": .available
        case "working": .working
        case "paused": .paused
        case "needsYou": .needsYou
        case "done": .done
        case "error": .error
        default: nil
        }
    }

    static func isValidID(_ id: String) -> Bool {
        !id.isEmpty && id.count <= maxIDLength
            && !id.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) || CharacterSet.whitespacesAndNewlines.contains($0) }
    }

    /// Removes control and format characters (including bidi overrides) and keeps at most `max` characters.
    static func sanitize(_ s: String, max: Int) -> String {
        var scalars = String.UnicodeScalarView()
        scalars.append(contentsOf: s.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) })
        return String(String(scalars).prefix(max))
    }

    // MARK: Wire format (Fixtures/bridge/roster-v1.json; logos: roster-logos-v1.json). Unknown keys
    // are rejected, like Rust's `deny_unknown_fields`, so the two sides can't silently drift apart.

    private struct Wire: Decodable {
        let v: Int
        let agents: [Agent]
        let hidden: Int
        let cards: [CorralRunCard.Wire]?
        let links: Links?
        let trace: CorralTrace.Wire?

        struct Links: Decodable {
            let muse: Bool?
            let dot: String?
            let museStatus: String?
            let dotStatus: String?
            init(from decoder: Decoder) throws {
                try rejectUnknownKeys(decoder, allowed: ["muse", "dot", "museStatus", "dotStatus"])
                let c = try decoder.container(keyedBy: AnyKey.self)
                muse = try c.decodeIfPresent(Bool.self, forKey: AnyKey("muse"))
                dot = try c.decodeIfPresent(String.self, forKey: AnyKey("dot"))
                museStatus = try c.decodeIfPresent(String.self, forKey: AnyKey("museStatus"))
                dotStatus = try c.decodeIfPresent(String.self, forKey: AnyKey("dotStatus"))
            }
        }

        struct Agent: Decodable {
            let id: String, name: String, monogram: String, status: String
            let logo: String?
            let linked: String?
            init(from decoder: Decoder) throws {
                try rejectUnknownKeys(decoder, allowed: ["id", "name", "monogram", "status", "logo", "linked"])
                let c = try decoder.container(keyedBy: AnyKey.self)
                id = try c.decode(String.self, forKey: AnyKey("id"))
                name = try c.decode(String.self, forKey: AnyKey("name"))
                monogram = try c.decode(String.self, forKey: AnyKey("monogram"))
                status = try c.decode(String.self, forKey: AnyKey("status"))
                logo = try c.decodeIfPresent(String.self, forKey: AnyKey("logo"))
                linked = try c.decodeIfPresent(String.self, forKey: AnyKey("linked"))
            }
        }

        init(from decoder: Decoder) throws {
            try rejectUnknownKeys(decoder, allowed: ["v", "agents", "hidden", "cards", "links", "trace"])
            let c = try decoder.container(keyedBy: AnyKey.self)
            v = try c.decode(Int.self, forKey: AnyKey("v"))
            agents = try c.decode([Agent].self, forKey: AnyKey("agents"))
            hidden = try c.decode(Int.self, forKey: AnyKey("hidden"))
            cards = try c.decodeIfPresent([CorralRunCard.Wire].self, forKey: AnyKey("cards"))
            links = try c.decodeIfPresent(Links.self, forKey: AnyKey("links"))
            trace = try c.decodeIfPresent(CorralTrace.Wire.self, forKey: AnyKey("trace"))
        }
    }
}

/// Which linked apps show (ADR-005). `dot` is your dot's look, as Rust named it. Each status is
/// the one you set, while it lasts and the app's drop shows (TP-LINK-08).
public struct CorralLinks: Equatable, Sendable {
    public var muse: Bool
    public var dot: String?
    public var museStatus: CorralLinkedStatus?
    public var dotStatus: CorralLinkedStatus?

    public init(muse: Bool, dot: String?, museStatus: CorralLinkedStatus? = nil,
                dotStatus: CorralLinkedStatus? = nil) {
        self.muse = muse
        self.dot = dot
        self.museStatus = museStatus
        self.dotStatus = dotStatus
    }

    /// The status for a linked drop's ID (`muse` or `dot`), if it has one.
    public func status(for id: String) -> CorralLinkedStatus? {
        switch id {
        case "muse": museStatus
        case "dot": dotStatus
        default: nil
        }
    }
}

/// What a linked app is doing, as you set it from the right-click menu (TP-LINK-08). Corral can't
/// see it, so everything about it says it's yours. Raw values are Rust's
/// (`corral_adapters::linked::LinkedStatus`).
public enum CorralLinkedStatus: String, CaseIterable, Equatable, Sendable {
    case working
    case waitingOnYou
    case done

    /// The menu wording.
    public var title: String {
        switch self {
        case .working: "Working"
        case .waitingOnYou: "Waiting on you"
        case .done: "Done"
        }
    }

    /// What VoiceOver says.
    public var spoken: String { "\(title.lowercased()), as you set it" }

    /// The drop's mark for it, drawn like an agent Corral runs.
    public var shownStatus: CorralAgentToken.Status {
        switch self {
        case .working: .working
        case .waitingOnYou: .needsYou
        case .done: .done
        }
    }
}

/// The intents Swift sends to Rust through the callback (Fixtures/bridge/intent-*-v1.json).
/// Swift only reports what the user did; Rust decides what happens (AGENTS.md rule 3).
public enum CorralIntentWire {
    public static let wireVersion = 1

    private struct Envelope: Encodable {
        let v: Int
        let intent: Body
    }

    private struct Body: Encodable {
        let kind: String
        var id: String? = nil
        var ids: [String]? = nil
        var prompt: String? = nil
        var look: String? = nil
        var checkpoint: String? = nil
        var scope: String? = nil
        var how: String? = nil
        var note: String? = nil
        var changes: [String: String]? = nil
        var idle: Bool? = nil
        var seq: UInt32? = nil
        var text: String? = nil
        var cursor: Int? = nil
        var selection: [String]? = nil
        var all: Bool? = nil
        var status: String? = nil
    }

    public static func encode(_ intent: CorralIntent) -> Data? {
        let body: Body
        switch intent {
        case .openAgent(let id): body = Body(kind: "openAgent", id: id)
        case .deploy(let ids): body = Body(kind: "deploy", ids: ids)
        case .summonPromptBar: body = Body(kind: "summonPromptBar")
        case .deployTask(let id, let prompt): body = Body(kind: "deployTask", id: id, prompt: prompt)
        case .stop(let id): body = Body(kind: "stop", id: id)
        case .sendBack(let id): body = Body(kind: "sendBack", id: id)
        case .retry(let id): body = Body(kind: "retry", id: id)
        case .pause(let id): body = Body(kind: "pause", id: id)
        case .resume(let id): body = Body(kind: "resume", id: id)
        case .showLinked(let id, let look): body = Body(kind: "showLinked", id: id, look: look)
        case .hideLinked(let id): body = Body(kind: "hideLinked", id: id)
        case .openLinked(let id): body = Body(kind: "openLinked", id: id)
        case .setLinkedStatus(let id, let status): body = Body(kind: "setLinkedStatus", id: id, status: status)
        case .stopAll: body = Body(kind: "stopAll")
        case .corralIdle(let idle): body = Body(kind: "corralIdle", idle: idle)
        case .approveCheckpoint(let id, let checkpoint, let forRun):
            // A card only ever reports a click; Touch ID and voice never come this way.
            body = Body(kind: "approveCheckpoint", id: id, checkpoint: checkpoint,
                        scope: forRun ? "forRun" : "once", how: "click")
        case .denyCheckpoint(let id, let checkpoint, let note):
            body = Body(kind: "denyCheckpoint", id: id, checkpoint: checkpoint, note: note)
        case .editCheckpoint(let id, let checkpoint, let changes):
            body = Body(kind: "editCheckpoint", id: id, checkpoint: checkpoint, how: "click", changes: changes)
        case .approveWithTouchId(let id, let checkpoint):
            body = Body(kind: "approveWithTouchId", id: id, checkpoint: checkpoint)
        case .openTrace(let id):
            body = Body(kind: "openTrace", id: id)
        case .promptBarEdited(let seq, let text, let cursor, let selection):
            body = Body(kind: "promptBarEdited", seq: seq, text: text, cursor: cursor, selection: selection)
        case .promptBarSend(let seq, let text, let selection, let all):
            body = Body(kind: "promptBarSend", seq: seq, text: text, selection: selection, all: all)
        case .voiceHeard(let text):
            body = Body(kind: "voiceHeard", text: text)
        }
        // Encoding plain strings can't fail in practice; if it ever does, the tap is dropped
        // rather than sending Rust something malformed.
        return try? JSONEncoder().encode(Envelope(v: wireVersion, intent: body))
    }
}

struct AnyKey: CodingKey {
    var stringValue: String
    var intValue: Int? { nil }
    init(_ s: String) { stringValue = s }
    init?(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { return nil }
}

func rejectUnknownKeys(_ decoder: Decoder, allowed: Set<String>) throws {
    let c = try decoder.container(keyedBy: AnyKey.self)
    if let extra = c.allKeys.first(where: { !allowed.contains($0.stringValue) }) {
        throw DecodingError.dataCorruptedError(forKey: extra, in: c, debugDescription: "unknown key")
    }
}
