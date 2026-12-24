// CorralStatusMotionTests.swift: TP-MOTION-15, 16 (docs/04-test-plan.md; docs/07 §7).
// The run card's status line, adapted from transitions.dev: a new state swaps the line in with a
// blur (its "Text states swap"), and a new spend rolls just the digits that changed (its "Number
// pop-in", without the bounce: only the liquid springs, docs/07 §7). Time ticking within a state
// moves nothing. Under Reduce Motion both fade. Pure logic: no window, no clock.
import Testing
@testable import CorralNative

private func card(_ status: CorralRunCard.Status, ms: Int = 12_000, spend: String = "$0.04",
                  plan: CorralRunCard.Plan? = nil) -> CorralCardModel {
    CorralCardModel(agentName: "Scout", card: CorralRunCard(
        status: status, prompt: "Summarize the PR", elapsedMs: ms, spend: spend, actions: [], plan: plan))
}

// MARK: TP-MOTION-15 the line splits into what swaps and what rolls

@Test("TP-MOTION-15 a status line that shows the spend splits it off, and reads the same")
func spendSplitsOff() {
    let working = card(.working)
    #expect(working.status == "Working · 12s · $0.04")
    #expect(working.statusLead == "Working · 12s")
    #expect(working.statusSpend == "$0.04")
    let done = card(.done, ms: 65_000, spend: "$1.20")
    #expect(done.statusLead == "Done in 1m 5s")
    #expect(done.statusSpend == "$1.20")
    #expect(card(.paused).statusSpend == "$0.04")
}

@Test("TP-MOTION-15 a line without the spend has nothing to roll")
func noSpendNoRoll() {
    for status: CorralRunCard.Status in [.queued, .pausing, .needsYou, .error, .stopped] {
        let model = card(status)
        #expect(model.statusSpend == nil, "\(status)")
        #expect(model.statusLead == model.status, "\(status)")
    }
    let planned = card(.working, plan: CorralRunCard.Plan(step: 2, total: 5, now: "Reading", segments: []))
    #expect(planned.statusSpend == nil, "with a plan, the spend is in the progress line")
    let idle = CorralCardModel(agentName: "Scout", card: nil)
    #expect(idle.statusSpend == nil)
    #expect(idle.statusPhase == nil)
}

@Test("TP-MOTION-15 the line swaps when the state changes, not when the time ticks")
func swapsOnStateOnly() {
    #expect(card(.working, ms: 12_000).statusPhase == card(.working, ms: 13_000).statusPhase)
    #expect(card(.working).statusPhase != card(.paused).statusPhase)
    #expect(card(.done).statusPhase == .done)
}

// MARK: TP-MOTION-16 how each part changes, with and without Reduce Motion

@Test("TP-MOTION-16 a new state blurs in and a new spend rolls its digits, both on motion.swap")
func statusMotion() {
    #expect(CorralMotion.statusSwap(reduceMotion: false) == .blurReplace)
    #expect(CorralMotion.spendChange(reduceMotion: false) == .numeric)
    #expect(CorralMotion.statusTiming(reduceMotion: false) == CorralMotion.swap)
    #expect(CorralMotion.swap.duration < 0.3, "UI motion stays under 300 ms (docs/07 §7)")
}

@Test("TP-MOTION-16 under Reduce Motion, both fade on motion.fade")
func statusMotionReduced() {
    #expect(CorralMotion.statusSwap(reduceMotion: true) == .fade)
    #expect(CorralMotion.spendChange(reduceMotion: true) == .fade)
    #expect(CorralMotion.statusTiming(reduceMotion: true) == CorralMotion.fade)
}
