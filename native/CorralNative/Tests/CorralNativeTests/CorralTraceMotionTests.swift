// CorralTraceMotionTests.swift: TP-MOTION-07..11 (docs/04-test-plan.md; docs/07 §7.2).
// The trace column's choreography: it builds up from the drop when a task starts, the subtask
// stack advances, and it folds down into the drop when the task ends; the other columns fade to
// 28% while a card is open; and the card crossfades between states. Pure logic: no window, no
// clock (time is passed in), so each moment is checked frame by frame.
import Testing
import Foundation
import CoreGraphics
@testable import CorralNative

private typealias Motion = CorralTraceMotion

private func near(_ a: Double, _ b: Double, _ tolerance: Double = 1e-6) -> Bool {
    abs(a - b) <= tolerance
}

private func near(_ a: CGFloat, _ b: CGFloat, _ tolerance: CGFloat = 1e-6) -> Bool {
    abs(a - b) <= tolerance
}

private func column(_ id: String, prompt: String = "Tidy my notes", step: Int? = nil) -> CorralTrace.Column {
    CorralTrace.Column(id: id, status: .working, prompt: prompt, promptTruncated: false,
                       subtask: step.map { CorralTrace.Subtask(step: $0, total: 5, title: "Step \($0)") },
                       next: [])
}

// MARK: TP-MOTION-07 the ease-out and the build-up

@Test("TP-MOTION-07 the brand's ease-out starts fast, settles, and ends exactly")
func easeOutCurve() {
    #expect(CorralMotion.eased(0) == 0)
    #expect(CorralMotion.eased(1) == 1)
    #expect(CorralMotion.eased(-1) == 0)
    #expect(CorralMotion.eased(2) == 1)
    #expect(CorralMotion.eased(0.5) > 0.85, "most of the way there by halfway")
    var last = 0.0
    for i in 1...100 {
        let value = CorralMotion.eased(Double(i) / 100)
        #expect(value >= last, "never goes back")
        #expect(value <= 1, "never overshoots")
        last = value
    }
}

@Test("TP-MOTION-07 a task's column builds up from the drop: wire, pill, card, stack, 50 ms apart, each rising 8 pt")
func buildUpOrder() {
    // At the start nothing shows: the wire isn't drawn, the rest sit 8 pt low, invisible.
    #expect(Motion.buildUp(.wire, at: 0, reduceMotion: false).trim == 0)
    for piece in [Motion.Piece.pill, .card, .stack] {
        let look = Motion.buildUp(piece, at: 0, reduceMotion: false)
        #expect(look.opacity == 0)
        #expect(look.offset == 8)
    }
    // They start 50 ms apart, in order.
    #expect(Motion.delay(.wire) == 0)
    #expect(near(Motion.delay(.pill), 0.05))
    #expect(near(Motion.delay(.card), 0.10))
    #expect(near(Motion.delay(.stack), 0.15))
    let t = 0.12
    let wire = Motion.buildUp(.wire, at: t, reduceMotion: false).trim
    let pill = Motion.buildUp(.pill, at: t, reduceMotion: false).opacity
    let card = Motion.buildUp(.card, at: t, reduceMotion: false).opacity
    let stack = Motion.buildUp(.stack, at: t, reduceMotion: false).opacity
    #expect(Double(wire) > pill && pill > card && card > stack, "\(wire) \(pill) \(card) \(stack)")
    #expect(stack == 0, "the stack hasn't started at 120 ms")
    // Each takes `motion.enter` from its own start, then rests.
    let end = Motion.buildUpLength(reduceMotion: false)
    #expect(near(end, 0.15 + CorralMotion.enter.duration))
    for piece in Motion.Piece.allCases {
        #expect(Motion.buildUp(piece, at: end, reduceMotion: false) == .rest)
        #expect(Motion.buildUp(piece, at: 10, reduceMotion: false) == .rest)
        #expect(Motion.buildUp(piece, at: Motion.delay(piece) + CorralMotion.enter.duration,
                               reduceMotion: false) == .rest, "\(piece) rests after its own 180 ms")
    }
}

@Test("TP-MOTION-07 under Reduce Motion the column fades in as one, without rising or drawing")
func buildUpReduceMotion() {
    for t in [0.0, 0.05, 0.1, 0.149] {
        let looks = Motion.Piece.allCases.map { Motion.buildUp($0, at: t, reduceMotion: true) }
        for look in looks {
            #expect(look.offset == 0)
            #expect(look.trim == 1, "the wire is whole; it fades with the rest")
            #expect(near(look.opacity, looks[0].opacity), "one fade for the whole column")
        }
    }
    #expect(Motion.buildUp(.card, at: 0, reduceMotion: true).opacity == 0)
    #expect(near(Motion.buildUpLength(reduceMotion: true), CorralMotion.fade.duration))
    #expect(Motion.buildUp(.card, at: CorralMotion.fade.duration, reduceMotion: true) == .rest)
}

// MARK: TP-MOTION-08 the subtask advance

@Test("TP-MOTION-08 the finished subtask fades and lifts 6 pt; the next rises from its peek without overshooting")
func subtaskAdvance() {
    #expect(Motion.finished(at: 0, reduceMotion: false) == .rest)
    let gone = Motion.finished(at: CorralMotion.exit.duration, reduceMotion: false)
    #expect(gone.opacity == 0)
    #expect(gone.offset == -6, "lifts, up is negative")
    #expect(Motion.arriving(at: 0, reduceMotion: false).offset == Motion.peek)
    #expect(Motion.peek == 6, "where the next card peeks out below")
    var last = Motion.peek
    for i in 1...60 {
        let offset = Motion.arriving(at: Double(i) * 0.005, reduceMotion: false).offset
        #expect(offset <= last, "rises, never sinks back")
        #expect(offset >= 0, "no bounce past its place")
        last = offset
    }
    let length = Motion.advanceLength(reduceMotion: false)
    #expect(length < 0.3 + 1e-9, "UI motion stays under 300 ms")
    #expect(Motion.arriving(at: length, reduceMotion: false) == .rest)
    #expect(Motion.arriving(at: length / 2, reduceMotion: false).offset < 1, "a spring: mostly there by halfway")
}

@Test("TP-MOTION-08 a fast run of steps retargets from the latest step; nothing queues")
func subtaskAdvanceInterrupts() {
    var clock = CorralTraceClock()
    clock.update([column("a", step: 1)], at: 0)
    clock.settle(at: 1, reduceMotion: false)
    clock.update([column("a", step: 2)], at: 1)
    clock.update([column("a", step: 3)], at: 1.05)
    let advance = clock.advanced["a"]
    #expect(advance?.from.step == 2, "only the step just finished fades out")
    #expect(advance?.at == 1.05, "and the next card starts from its peek again")
    #expect(clock.moving(at: 1.05 + Motion.advanceLength(reduceMotion: false) - 0.01, reduceMotion: false))
    clock.settle(at: 1.05 + Motion.advanceLength(reduceMotion: false), reduceMotion: false)
    #expect(clock.advanced.isEmpty)
}

@Test("TP-MOTION-08 under Reduce Motion the text swaps in place")
func subtaskAdvanceReduceMotion() {
    #expect(Motion.finished(at: 0, reduceMotion: true).opacity == 0, "the old card doesn't linger")
    #expect(Motion.arriving(at: 0, reduceMotion: true) == .rest)
    #expect(Motion.advanceLength(reduceMotion: true) == 0)
}

// MARK: TP-MOTION-09 the fold

@Test("TP-MOTION-09 a finished column folds down into its drop: top first, 30 ms apart, dropping 8 pt, the wire last")
func foldOrder() {
    for piece in Motion.Piece.allCases {
        #expect(Motion.fold(piece, at: 0, reduceMotion: false) == .rest)
    }
    #expect(Motion.foldDelay(.pill) == 0)
    #expect(near(Motion.foldDelay(.card), 0.03))
    #expect(near(Motion.foldDelay(.stack), 0.06))
    #expect(near(Motion.foldDelay(.wire), 0.09), "the wire goes back into the drop after the cards")
    let t = 0.05
    let pill = Motion.fold(.pill, at: t, reduceMotion: false).opacity
    let card = Motion.fold(.card, at: t, reduceMotion: false).opacity
    let stack = Motion.fold(.stack, at: t, reduceMotion: false).opacity
    #expect(pill < card && card < stack, "\(pill) \(card) \(stack)")
    let end = Motion.foldLength(reduceMotion: false)
    #expect(near(end, 0.09 + CorralMotion.exit.duration))
    for piece in [Motion.Piece.pill, .card, .stack] {
        let look = Motion.fold(piece, at: end, reduceMotion: false)
        #expect(look.opacity == 0)
        #expect(look.offset == 8, "drops 8 pt")
    }
    #expect(Motion.fold(.wire, at: end, reduceMotion: false).trim == 0)
}

@Test("TP-MOTION-09 under Reduce Motion the column fades out as one")
func foldReduceMotion() {
    for t in [0.0, 0.07, 0.149] {
        let looks = Motion.Piece.allCases.map { Motion.fold($0, at: t, reduceMotion: true) }
        for look in looks {
            #expect(look.offset == 0)
            #expect(look.trim == 1)
            #expect(near(look.opacity, looks[0].opacity))
        }
    }
    #expect(near(Motion.foldLength(reduceMotion: true), CorralMotion.fade.duration))
    #expect(Motion.fold(.pill, at: CorralMotion.fade.duration, reduceMotion: true).opacity == 0)
}

// MARK: TP-MOTION-10 the clock: which column is doing what

@Test("TP-MOTION-10 a new column builds up; a new task in the same column builds up again")
func clockArrivals() {
    var clock = CorralTraceClock()
    clock.update([column("a")], at: 0)
    #expect(clock.arrived["a"] == 0)
    #expect(clock.look(.card, of: "a", at: 0, reduceMotion: false).opacity == 0)
    clock.settle(at: 5, reduceMotion: false)
    #expect(clock.arrived.isEmpty)
    #expect(clock.look(.card, of: "a", at: 5, reduceMotion: false) == .rest)
    #expect(!clock.moving(at: 5, reduceMotion: false), "an idle tree draws nothing")
    clock.update([column("a")], at: 6)
    #expect(clock.arrived.isEmpty, "the same task doesn't build up twice")
    clock.update([column("a", prompt: "Plan my week")], at: 7)
    #expect(clock.arrived["a"] == 7, "a new task does")
}

@Test("TP-MOTION-10 a column that ends keeps its place while it folds, then leaves")
func clockLeaving() {
    var clock = CorralTraceClock()
    let a = column("a"), b = column("b"), c = column("c")
    clock.update([a, b, c], at: 0)
    clock.settle(at: 1, reduceMotion: false)
    clock.update([a, c], at: 1)
    #expect(clock.leaving["b"]?.column == b)
    #expect(clock.displayed([a, c]).map(\.id) == ["a", "b", "c"], "b folds where it stood")
    #expect(clock.look(.pill, of: "b", at: 1, reduceMotion: false) == .rest)
    #expect(clock.look(.pill, of: "b", at: 1.2, reduceMotion: false).opacity == 0)
    #expect(clock.moving(at: 1.1, reduceMotion: false))
    clock.settle(at: 1 + Motion.foldLength(reduceMotion: false), reduceMotion: false)
    #expect(clock.leaving.isEmpty)
    #expect(clock.displayed([a, c]).map(\.id) == ["a", "c"])
    // Everything ends: all fold, nothing is lost.
    clock.update([], at: 2)
    #expect(clock.displayed([]).map(\.id) == ["a", "c"])
    // A column that comes back while folding builds up again instead.
    clock.update([c], at: 2.05)
    #expect(clock.leaving["c"] == nil)
    #expect(clock.arrived["c"] == 2.05)
    #expect(clock.displayed([c]).map(\.id) == ["a", "c"])
}

@Test("TP-MOTION-10 a repeated ID from the bridge never traps")
func clockDuplicateIDs() {
    var clock = CorralTraceClock()
    clock.update([column("a"), column("a", prompt: "Other")], at: 0)
    clock.update([], at: 1)
    #expect(clock.displayed([]).count <= 2)
}

// MARK: TP-MOTION-11 the other columns dim, and the card crossfades

@Test("TP-MOTION-11 while a card is open the other trace columns fade to 28%")
func columnsDim() {
    #expect(Motion.opacity(of: "a", focused: nil) == 1)
    #expect(Motion.opacity(of: "a", focused: "a") == 1)
    #expect(Motion.opacity(of: "b", focused: "a") == 0.28)
}

@Test("TP-MOTION-11 the card crossfades between states with a 2 pt blur at the midpoint")
func cardSwap() {
    #expect(CorralCardMotion.swapBlur(at: 0, reduceMotion: false) == 0)
    #expect(near(CorralCardMotion.swapBlur(at: 0.5, reduceMotion: false), 2))
    #expect(CorralCardMotion.swapBlur(at: 1, reduceMotion: false) == 0)
    #expect(CorralCardMotion.swapBlur(at: 0.25, reduceMotion: false) < 2)
    #expect(CorralCardMotion.swapBlur(at: 0.5, reduceMotion: true) == 0, "Reduce Motion: no blur")
    #expect(CorralCardMotion.swapPhase(at: 0) == 0)
    #expect(near(CorralCardMotion.swapPhase(at: CorralMotion.swap.duration / 2), 0.5))
    #expect(CorralCardMotion.swapPhase(at: CorralMotion.swap.duration) == 1)
    #expect(CorralCardMotion.swapPhase(at: -1) == 0)

    let working = CorralCardMotion.swapKey(drop: "a", needsYou: false, failed: false, done: false)
    let needsYou = CorralCardMotion.swapKey(drop: "a", needsYou: true, failed: false, done: false)
    let done = CorralCardMotion.swapKey(drop: "a", needsYou: false, failed: false, done: true)
    let failed = CorralCardMotion.swapKey(drop: "a", needsYou: false, failed: true, done: false)
    #expect(Set([working, needsYou, done, failed]).count == 4, "each state change crossfades")
    #expect(working != CorralCardMotion.swapKey(drop: "b", needsYou: false, failed: false, done: false),
            "moving to another drop crossfades too")
    #expect(needsYou == CorralCardMotion.swapKey(drop: "a", needsYou: true, failed: false, done: true),
            "needs you wins: an answer waiting behind a checkpoint is still needs you")
}

@Test("TP-MOTION-11 the dimming takes the card's own enter as it opens, and its exit as it closes")
func columnsDimOverTime() {
    var clock = CorralTraceClock()
    #expect(clock.opacity(of: "b", at: 0) == 1, "no card open")
    clock.focus("a", at: 1)
    #expect(clock.opacity(of: "b", at: 1) == 1)
    let halfway = clock.opacity(of: "b", at: 1 + CorralMotion.enter.duration / 2)
    #expect(halfway < 1 && halfway > 0.28)
    #expect(near(clock.opacity(of: "b", at: 1 + CorralMotion.enter.duration), 0.28))
    #expect(clock.opacity(of: "a", at: 1.05) == 1, "the open card's own column stays")
    #expect(clock.moving(at: 1.1, reduceMotion: false))
    #expect(!clock.moving(at: 1 + CorralMotion.enter.duration, reduceMotion: false))
    clock.focus("a", at: 2)
    #expect(clock.focusing.at == 1, "the same card again changes nothing")
    clock.focus(nil, at: 3)
    #expect(near(clock.opacity(of: "b", at: 3), 0.28))
    #expect(clock.opacity(of: "b", at: 3 + CorralMotion.exit.duration) == 1)
}

// MARK: TP-MOTION-12 the drop settles as its column lands

@Test("TP-MOTION-12 the drop dips to 0.97 as its folded column lands, then settles back to 1")
func dropSettles() {
    let land = Motion.landing
    #expect(near(land, Motion.foldDelay(.stack) + CorralMotion.exit.duration), "when the last card lands")
    #expect(Motion.settle(at: 0, reduceMotion: false) == 1)
    #expect(near(Motion.settle(at: land, reduceMotion: false), 0.97))
    let end = Motion.settleLength(reduceMotion: false)
    #expect(near(end, land + Motion.advanceSettle))
    #expect(Motion.settle(at: end, reduceMotion: false) == 1)
    #expect(Motion.settle(at: 10, reduceMotion: false) == 1)
    #expect(Motion.settle(at: -1, reduceMotion: false) == 1)
    var last: CGFloat = 1
    for i in 1...100 {
        let t = Double(i) / 100 * end
        let scale = Motion.settle(at: t, reduceMotion: false)
        #expect(scale >= 0.97 - 1e-9 && scale <= 1, "between 0.97 and 1: \(scale) at \(t)")
        if t <= land { #expect(scale <= last + 1e-9, "dips while the cards come down") }
        else { #expect(scale >= last - 1e-9, "settles back without bouncing") }
        last = scale
    }
    #expect(Motion.settle(at: land, reduceMotion: true) == 1, "Reduce Motion: no scale")
    #expect(Motion.settleLength(reduceMotion: true) == 0)
}

@Test("TP-MOTION-12 the clock says which columns began folding, once each")
func clockReportsFolds() {
    var clock = CorralTraceClock()
    #expect(clock.update([column("a"), column("b")], at: 0).isEmpty)
    #expect(clock.update([column("a")], at: 1) == ["b"])
    #expect(clock.update([column("a")], at: 1.05).isEmpty, "still folding: not again")
    #expect(Set(clock.update([], at: 2)) == ["a"])
    clock.settle(at: 5, reduceMotion: false)
    clock.update([column("b")], at: 6)
    #expect(clock.update([], at: 7) == ["b"], "a column that came back folds again")
}
