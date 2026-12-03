// CorralShortcutsTests.swift: TP-INT-01..04, Corral's actions in Shortcuts (M7 item 5; Spike S7,
// decided 2026-12-02). Three actions: Open Corral, Stop all agents and Get an agent's status.
// None starts a task. What they say and which agents they offer is pure and tested here; that
// macOS lists them is checked by hand on a signed build (docs/spikes/S7-app-intents.md).
import Testing
@testable import CorralNative

private func agent(_ id: String, _ name: String, _ status: CorralAgentToken.Status = .available,
                   linked: String? = nil, linkedStatus: CorralLinkedStatus? = nil) -> CorralAgentToken {
    CorralAgentToken(id: id, name: name, monogram: String(name.prefix(2)), status: status,
                     linkedApp: linked, linkedStatus: linkedStatus)
}

@Test("TP-INT-01 an agent's status, in words Shortcuts can say and pass on")
func statusWords() {
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok")) == "Grok is in the corral, not working on anything.")
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok", .working)) == "Grok is working.")
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok", .paused)) == "Grok is paused.")
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok", .needsYou)) == "Grok is waiting on you.")
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok", .done)) == "Grok finished its task.")
    #expect(CorralShortcutWords.status(of: agent("grok", "Grok", .error)) == "Grok's task failed.")
}

@Test("TP-INT-01 a linked app's status is the one you set, and says so")
func linkedStatusWords() {
    #expect(CorralShortcutWords.status(of: agent("muse", "Muse", linked: "Muse", linkedStatus: .waitingOnYou))
            == "Muse is waiting on you, as you set it. Corral doesn't manage it.")
    #expect(CorralShortcutWords.status(of: agent("muse", "Muse", linked: "Muse"))
            == "Muse has no status. Corral doesn't manage it.")
}

@Test("TP-INT-01 the status value is a short word for other shortcuts to test")
func statusValue() {
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok")) == "available")
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok", .working)) == "working")
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok", .paused)) == "paused")
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok", .needsYou)) == "waiting on you")
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok", .done)) == "done")
    #expect(CorralShortcutWords.value(of: agent("grok", "Grok", .error)) == "failed")
    #expect(CorralShortcutWords.value(of: agent("muse", "Muse", linked: "Muse", linkedStatus: .working)) == "working")
    #expect(CorralShortcutWords.value(of: agent("muse", "Muse", linked: "Muse")) == "unknown")
}

@Test("TP-INT-02 Stop all says how many agents it stopped, or that none were working")
func stopAllWords() {
    let busy = [agent("grok", "Grok", .working), agent("claude", "Claude", .needsYou),
                agent("muse", "Muse", .available), agent("gpt", "GPT", .paused)]
    #expect(CorralShortcutWords.stopAll(agents: busy) == "Stopping 3 agents.")
    #expect(CorralShortcutWords.stopAll(agents: [agent("grok", "Grok", .working)]) == "Stopping Grok.")
    #expect(CorralShortcutWords.stopAll(agents: [agent("grok", "Grok", .done)]) == "No agent was working.")
    #expect(CorralShortcutWords.stopAll(agents: []) == "No agent was working.")
}

@Test("TP-INT-03 the agents offered are the corral's, in its order, found by ID")
func agentEntities() {
    let corral = [agent("grok", "Grok"), agent("claude", "Claude"), agent("muse", "Muse", linked: "Muse")]
    #expect(CorralAgentEntity.all(in: corral).map(\.id) == ["grok", "claude", "muse"])
    #expect(CorralAgentEntity.all(in: corral).map(\.name) == ["Grok", "Claude", "Muse"])
    #expect(CorralAgentEntity.matching(["muse", "gone", "grok"], in: corral).map(\.id) == ["muse", "grok"],
            "an agent no longer in the corral is dropped")
    #expect(CorralAgentEntity.matching(string: "cla", in: corral).map(\.id) == ["claude"])
    #expect(CorralAgentEntity.matching(string: "", in: corral).count == 3)
}

@Test("TP-INT-04 an agent that left the corral is an error, not a guess")
func goneAgent() {
    #expect(CorralShortcutWords.find("grok", in: [agent("grok", "Grok", .working)])?.status == .working)
    #expect(CorralShortcutWords.find("grok", in: []) == nil)
}
