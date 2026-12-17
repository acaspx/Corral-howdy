// CorralLeaversTests.swift: TP-MOTION-13, 14 (docs/04-test-plan.md; docs/07 §7.1; issue #29).
// A drop that leaves keeps its logo until its glass has pinched off, and the logo shrinks and fades
// with the glass. The drop's face is drawn at one size and scaled, so text isn't laid out again on
// every morph frame. Pure logic: no window, no clock.
import Testing
import CoreGraphics
@testable import CorralNative

private func token(_ id: String, _ status: CorralAgentToken.Status = .available) -> CorralAgentToken {
    CorralAgentToken(id: id, name: id.capitalized, monogram: String(id.prefix(1)).uppercased(), status: status)
}

// MARK: TP-MOTION-13 a leaving drop keeps its logo until its glass is gone

@Test("TP-MOTION-13 a drop that leaves keeps its token while its glass pinches off")
func leaverKeepsItsToken() {
    var leavers = CorralLeavers()
    leavers.update(old: [token("grok"), token("claude", .done)], new: [token("grok")])
    #expect(leavers.token("claude") == token("claude", .done))
    #expect(leavers.token("grok") == nil)
}

@Test("TP-MOTION-13 a leaver is forgotten once its glass is gone")
func leaverForgottenWhenBlobGone() {
    var leavers = CorralLeavers()
    leavers.update(old: [token("grok"), token("claude")], new: [token("grok")])
    leavers.prune(blobIDs: ["grok", "claude"])
    #expect(leavers.token("claude") != nil)
    leavers.prune(blobIDs: ["grok"])
    #expect(leavers.token("claude") == nil)
}

@Test("TP-MOTION-13 a drop that comes back before it's gone is a drop again, not a leaver")
func returningDropIsNotALeaver() {
    var leavers = CorralLeavers()
    leavers.update(old: [token("grok"), token("claude")], new: [token("grok")])
    leavers.update(old: [token("grok")], new: [token("grok"), token("claude")])
    #expect(leavers.token("claude") == nil)
}

@Test("TP-MOTION-13 leavers are bounded and duplicate IDs never trap")
func leaversAreBounded() {
    var leavers = CorralLeavers()
    let many = (0..<100).map { token("agent\($0)") }
    leavers.update(old: many + many, new: [])
    #expect(leavers.count <= CorralLeavers.limit)
    leavers.update(old: [token("a"), token("a")], new: [token("a")])
    #expect(leavers.token("a") == nil)
}

// MARK: TP-MOTION-14 the face scales with the glass instead of being laid out again

@Test("TP-MOTION-14 a drop's face scales with its glass, from one layout size")
func faceScalesWithGlass() {
    #expect(CorralMotion.dropScale(radius: 34, base: 34) == 1)
    #expect(CorralMotion.dropScale(radius: 17, base: 34) == 0.5)
    #expect(CorralMotion.dropScale(radius: -3, base: 34) == 0)
    #expect(CorralMotion.dropScale(radius: 500, base: 34) == 2)
    #expect(CorralMotion.dropScale(radius: 20, base: 0) == 1)
}

@Test("TP-MOTION-14 a leaving logo fades as its glass shrinks, and is gone when the glass is")
func leavingLogoFades() {
    #expect(CorralMotion.leavingOpacity(radius: 34, base: 34) == 1)
    #expect(CorralMotion.leavingOpacity(radius: 40, base: 34) == 1)
    #expect(abs(CorralMotion.leavingOpacity(radius: 17, base: 34) - 0.5) < 1e-9)
    #expect(CorralMotion.leavingOpacity(radius: 0.01, base: 34) < 0.001)
    #expect(CorralMotion.leavingOpacity(radius: 10, base: 0) == 0)
}
