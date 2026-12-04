// CorralMotionTests.swift: TP-MOTION-01, 03, 06 (docs/04-test-plan.md; docs/07 §7, §9).
// The motion polish pass (M7 item 2): the tokens are the brand spec's, needs-you pulses three
// times and holds, a press scales, the card enters, leaves and retargets, and Reduce Motion takes
// each moment's own column. Pure logic: no window, no clock (time is passed in).
import Testing
import Foundation
@testable import CorralNative

// MARK: TP-MOTION-06 the tokens

@Test("TP-MOTION-06 the motion tokens are the brand spec's (docs/07 §9)")
func motionTokensAreTheSpec() {
    #expect(CorralMotion.enter.duration == 0.18)
    #expect(CorralMotion.exit.duration == 0.12)
    #expect(CorralMotion.swap.duration == 0.16)
    #expect(CorralMotion.fade.duration == 0.15)
    #expect(CorralMotion.pressIn.duration == 0.12)
    #expect(CorralMotion.pressOut.duration == 0.16)
    #expect(CorralMotion.easeOut == [0.23, 1, 0.32, 1])
    #expect(CorralMotion.pressedScale == 0.96)
    #expect(CorralMotion.enterRise == 8)
    #expect(CorralMotion.retargetResponse == 0.25)
    #expect(CorralMotion.liquidStiffness == 190)
    #expect(CorralMotion.liquidDamping == 24)
    #expect(CorralMotion.spinPeriod == 2.4)
    #expect(CorralMotion.pulsePeriod == 1.2)
    #expect(CorralMotion.pulseCount == 3)
    #expect(CorralMotion.pulseScale == 1.06)
}

@Test("TP-MOTION-06 UI motion stays under 300 ms; only the liquid and the spin run longer")
func uiMotionIsShort() {
    let timings = [CorralMotion.enter, CorralMotion.exit, CorralMotion.swap, CorralMotion.fade,
                   CorralMotion.pressIn, CorralMotion.pressOut]
    for timing in timings {
        #expect(timing.duration < 0.3)
    }
    #expect(CorralMotion.retargetResponse < 0.3)
}

// MARK: TP-MOTION-03 needs you pulses three times, then holds

@Test("TP-MOTION-03 needs-you pulses three times, 1.2 s each, peaking at 1.06, then holds steady")
func pulsesThreeTimes() {
    #expect(CorralPulse.scale(at: 0) == 1)
    for peak in [0.6, 1.8, 3.0] {
        #expect(abs(CorralPulse.scale(at: peak) - 1.06) < 1e-9, "peak at \(peak) s")
    }
    for rest in [1.2, 2.4] {
        #expect(abs(CorralPulse.scale(at: rest) - 1) < 1e-9, "between pulses at \(rest) s")
    }
    #expect(CorralPulse.scale(at: 0.3) > 1 && CorralPulse.scale(at: 0.3) < 1.06)
    #expect(CorralPulse.length == 3.6)
    #expect(!CorralPulse.isSettled(at: 3.59))
    #expect(CorralPulse.isSettled(at: 3.6))
    #expect(CorralPulse.scale(at: 3.6) == 1)
    #expect(CorralPulse.scale(at: 60) == 1)
    #expect(CorralPulse.scale(at: -1) == 1, "a clock that went back doesn't pulse")
}

@Test("TP-MOTION-03 a drop pulses again only when it newly needs you")
func pulsesOnlyWhenNew() {
    var clock = CorralPulseClock()
    clock.update(needsYou: ["a"], at: 10)
    #expect(clock.started("a") == 10)
    clock.update(needsYou: ["a"], at: 12)
    #expect(clock.started("a") == 10, "still waiting on the same thing: no second pulse")
    clock.update(needsYou: ["a", "b"], at: 13)
    #expect(clock.started("a") == 10)
    #expect(clock.started("b") == 13)
    clock.update(needsYou: ["b"], at: 14)
    #expect(clock.started("a") == nil)
    clock.update(needsYou: ["a", "b"], at: 20)
    #expect(clock.started("a") == 20, "it needs you again: it pulses again")
    #expect(clock.started("b") == 13)
}

// MARK: TP-MOTION-01 each moment, and its Reduce Motion column

@Test("TP-MOTION-01 pressing a drop scales it to 0.96; under Reduce Motion it doesn't scale")
func pressScales() {
    #expect(CorralMotion.pressScale(pressed: true, reduceMotion: false) == 0.96)
    #expect(CorralMotion.pressScale(pressed: false, reduceMotion: false) == 1)
    #expect(CorralMotion.pressScale(pressed: true, reduceMotion: true) == 1)
}

@Test("TP-MOTION-01 Reduce Motion: no pulse, and the ring is steady at once")
func reduceMotionHoldsThePulse() {
    #expect(CorralPulse.scale(at: 0.6, reduceMotion: true) == 1)
    #expect(CorralPulse.isSettled(at: 0, reduceMotion: true))
}

@Test("TP-MOTION-01 the card rises 8 pt as it opens, fades as it closes, and retargets to another drop")
func cardMoves() {
    #expect(CorralCardMotion.plan(from: nil, to: "a", reduceMotion: false) == .enter(rise: 8))
    #expect(CorralCardMotion.plan(from: "a", to: nil, reduceMotion: false) == .exit)
    #expect(CorralCardMotion.plan(from: "a", to: "b", reduceMotion: false) == .retarget(animated: true))
    #expect(CorralCardMotion.plan(from: "a", to: "a", reduceMotion: false) == CorralCardMotion.Move.none)
    #expect(CorralCardMotion.plan(from: nil, to: nil, reduceMotion: false) == CorralCardMotion.Move.none)
}

@Test("TP-MOTION-01 Reduce Motion: the card opens and closes with opacity only, and jumps to another drop")
func cardUnderReduceMotion() {
    #expect(CorralCardMotion.plan(from: nil, to: "a", reduceMotion: true) == .enter(rise: 0))
    #expect(CorralCardMotion.plan(from: "a", to: nil, reduceMotion: true) == .exit)
    #expect(CorralCardMotion.plan(from: "a", to: "b", reduceMotion: true) == .retarget(animated: false))
}

@Test("TP-MOTION-01 a done or error badge pops in from 0.9; under Reduce Motion it fades in")
func badgePops() {
    #expect(CorralMotion.badgeEntryScale(reduceMotion: false) == 0.9)
    #expect(CorralMotion.badgeEntryScale(reduceMotion: true) == 1)
}

// MARK: TP-MOTION-05 a removed drop pinches off in place

@MainActor
@Test("TP-MOTION-05 a removed drop pinches off in place: its center travels no more than 2 pt")
func removedDropPinchesOffInPlace() throws {
    let morph = CorralMorph()
    let before = CorralLayout.layout(rankedIDs: ["a", "b", "c", "d"]).blobs
    morph.setTarget(before, reduceMotion: true)
    let start = try #require(before.first { $0.id == "d" }).offset
    morph.setTarget(CorralLayout.layout(rankedIDs: ["a", "b", "c"]).blobs, reduceMotion: false)
    var now = Date(timeIntervalSinceReferenceDate: 0)
    morph.advance(to: now)
    var frames = 0
    for _ in 0..<180 {
        now += 1.0 / 60
        morph.advance(to: now)
        guard let leaving = morph.blobs.first(where: { $0.id == "d" }) else { break }
        frames += 1
        #expect(hypot(leaving.offset.x - start.x, leaving.offset.y - start.y) <= 2)
    }
    #expect(frames > 3, "it shrinks over several frames, not at once")
    #expect(!morph.blobs.contains { $0.id == "d" }, "it's gone once it has pinched off")
}
