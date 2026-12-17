// The drops that left the corral but whose glass is still pinching off (docs/07 §7.1, #29).
// Their logos stay, shrinking and fading with the glass, so the two halves of one change happen
// together instead of the logo vanishing first. Pure logic; the view prunes it as blobs go.

import Foundation

/// Tokens of drops that left, kept while their glass pinches off (TP-MOTION-13).
struct CorralLeavers: Equatable {
    /// The most leavers kept. More than a corral can show twice over, so only bad input reaches it.
    static let limit = CorralMetrics.maxShown * 2

    private var tokens: [String: CorralAgentToken] = [:]

    /// How many leavers are kept.
    var count: Int { tokens.count }

    /// The shown agents changed from `old` to `new`: remembers the ones that left, and forgets any
    /// that came back. The IDs cross the C ABI, so duplicates and size are handled, never trapped on.
    mutating func update(old: [CorralAgentToken], new: [CorralAgentToken]) {
        let shown = Set(new.map(\.id))
        for agent in old where !shown.contains(agent.id) && tokens[agent.id] == nil {
            guard tokens.count < Self.limit else { break }
            tokens[agent.id] = agent
        }
        for id in shown { tokens[id] = nil }
    }

    /// Forgets the leavers whose glass is gone.
    mutating func prune(blobIDs: Set<String>) {
        tokens = tokens.filter { blobIDs.contains($0.key) }
    }

    /// The token of a drop that left and is still pinching off.
    func token(_ id: String) -> CorralAgentToken? { tokens[id] }
}
