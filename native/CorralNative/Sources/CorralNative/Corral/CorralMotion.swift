// CorralMotion.swift
// The corral's motion (docs/07 §7, §9; M7 item 2, TP-MOTION-01, 03, 06): one place for every
// duration, curve and scale, so the glass, the drops and the cards move by the same rules. UI
// motion stays under 300 ms with one strong ease-out; only the liquid uses springs; the working
// ring's spin and the needs-you pulse are the only motion that runs on its own. Reduce Motion
// takes each moment's own column: no springs, no scale or travel, fades only.

import CoreGraphics
import Foundation
import QuartzCore
import SwiftUI

public enum CorralMotion {
    /// A duration on the brand's ease-out.
    public struct Timing: Equatable, Sendable {
        public let duration: TimeInterval

        /// As a SwiftUI animation.
        public var animation: Animation {
            .timingCurve(easeOut[0], easeOut[1], easeOut[2], easeOut[3], duration: duration)
        }
    }

    /// `cubic-bezier(0.23, 1, 0.32, 1)`: enters and exits start fast and settle.
    public static let easeOut: [Double] = [0.23, 1, 0.32, 1]

    /// `motion.enter`: a card, a badge or a column coming in.
    public static let enter = Timing(duration: 0.18)
    /// `motion.exit`: going out.
    public static let exit = Timing(duration: 0.12)
    /// `motion.swap`: a card's content crossfading to another state.
    public static let swap = Timing(duration: 0.16)
    /// `motion.fade`: Reduce Motion's stand-in for movement.
    public static let fade = Timing(duration: 0.15)
    /// `motion.press`: a drop going down, then back up.
    public static let pressIn = Timing(duration: 0.12)
    public static let pressOut = Timing(duration: 0.16)

    /// How small a pressed drop gets.
    public static let pressedScale: CGFloat = 0.96
    /// How far a card rises as it opens, in points.
    public static let enterRise: CGFloat = 8
    /// `motion.retarget`: the card moving to another drop (a spring with no bounce, as a curve).
    public static let retargetResponse: TimeInterval = 0.25
    /// `motion.liquid`: the drops' spring (response 0.45 s, about 0.1 bounce).
    public static let liquidStiffness: CGFloat = 190
    public static let liquidDamping: CGFloat = 24
    /// `motion.spin`: one turn of the working ring.
    public static let spinPeriod: TimeInterval = 2.4
    /// `motion.pulse`: one needs-you pulse, how many, and how big.
    public static let pulsePeriod: TimeInterval = 1.2
    public static let pulseCount = 3
    public static let pulseScale: CGFloat = 1.06
    /// A done or error badge pops in from this scale.
    public static let badgeScale: CGFloat = 0.9

    /// How the card's status line changes to a new state (TP-MOTION-16).
    public enum StatusSwap: Equatable, Sendable {
        /// transitions.dev "Text states swap": the new line blurs in as the old one blurs out.
        case blurReplace
        /// Reduce Motion: a crossfade.
        case fade
    }

    /// How the status line's spend changes (TP-MOTION-16).
    public enum SpendChange: Equatable, Sendable {
        /// transitions.dev "Number pop-in", without the bounce: only the digits that changed roll.
        case numeric
        /// Reduce Motion: a crossfade.
        case fade
    }

    public static func statusSwap(reduceMotion: Bool) -> StatusSwap {
        reduceMotion ? .fade : .blurReplace
    }

    public static func spendChange(reduceMotion: Bool) -> SpendChange {
        reduceMotion ? .fade : .numeric
    }

    /// Both run on `motion.swap`, or `motion.fade` under Reduce Motion. No spring: only the
    /// liquid springs (docs/07 §7).
    public static func statusTiming(reduceMotion: Bool) -> Timing {
        reduceMotion ? fade : swap
    }

    /// The brand's ease-out at `t` (0 to 1, clamped): `cubic-bezier(0.23, 1, 0.32, 1)`, solved for
    /// x by bisection, for motion drawn frame by frame (the trace column, TP-MOTION-07).
    public static func eased(_ t: Double) -> Double {
        let x = min(max(t, 0), 1)
        if x == 0 || x == 1 { return x }
        func bezier(_ s: Double, _ p1: Double, _ p2: Double) -> Double {
            let u = 1 - s
            return 3 * p1 * s * u * u + 3 * p2 * s * s * u + s * s * s
        }
        var low = 0.0
        var high = 1.0
        for _ in 0..<48 {
            let mid = (low + high) / 2
            if bezier(mid, easeOut[0], easeOut[2]) < x { low = mid } else { high = mid }
        }
        return min(bezier((low + high) / 2, easeOut[1], easeOut[3]), 1)
    }

    /// The ease-out for AppKit and Core Animation.
    public static var easeOutTiming: CAMediaTimingFunction {
        CAMediaTimingFunction(controlPoints: Float(easeOut[0]), Float(easeOut[1]),
                              Float(easeOut[2]), Float(easeOut[3]))
    }

    /// A drop's scale while pressed, or not.
    public static func pressScale(pressed: Bool, reduceMotion: Bool) -> CGFloat {
        pressed && !reduceMotion ? pressedScale : 1
    }

    /// The scale a badge starts from as it appears.
    public static func badgeEntryScale(reduceMotion: Bool) -> CGFloat {
        reduceMotion ? 1 : badgeScale
    }

    /// How much to scale a drop's face, laid out once at `base`, so it matches its glass at
    /// `radius` (TP-MOTION-14). A scale is a GPU transform; a font size lays text out again.
    /// Between 0 and 2, and 1 when `base` isn't a size.
    public static func dropScale(radius: CGFloat, base: CGFloat) -> CGFloat {
        guard base > 0 else { return 1 }
        return min(max(radius / base, 0), 2)
    }

    /// A leaving drop's logo fades as its glass shrinks, and is gone with it (TP-MOTION-14).
    public static func leavingOpacity(radius: CGFloat, base: CGFloat) -> Double {
        guard base > 0 else { return 0 }
        return Double(min(max(radius / base, 0), 1))
    }
}

/// The needs-you pulse (docs/07 §7.3): the ring grows to 1.06 and back, three times, 1.2 s each,
/// then holds steady with its badge, so a drop asks for attention without nagging.
public enum CorralPulse {
    /// How long the three pulses take: 3.6 s, rounded to the millisecond so 3 × 1.2 is exactly
    /// 3.6 and not 3.5999999999999996.
    public static var length: TimeInterval {
        (CorralMotion.pulsePeriod * Double(CorralMotion.pulseCount) * 1000).rounded() / 1000
    }

    /// The ring's scale `elapsed` seconds after the drop started needing you.
    public static func scale(at elapsed: TimeInterval, reduceMotion: Bool = false) -> CGFloat {
        guard !reduceMotion, elapsed > 0, elapsed < length else { return 1 }
        let phase = elapsed.truncatingRemainder(dividingBy: CorralMotion.pulsePeriod)
            / CorralMotion.pulsePeriod
        // Ease in and out: 0 at the start and end of each pulse, 1 halfway.
        let amount = 0.5 - 0.5 * cos(2 * Double.pi * phase)
        return 1 + (CorralMotion.pulseScale - 1) * CGFloat(amount)
    }

    /// Whether the pulses are over, so nothing needs drawing.
    public static func isSettled(at elapsed: TimeInterval, reduceMotion: Bool = false) -> Bool {
        reduceMotion || elapsed >= length
    }
}

/// When each drop started needing you: a drop pulses when it newly needs you, not again while it
/// keeps waiting.
public struct CorralPulseClock: Equatable, Sendable {
    private var starts: [String: TimeInterval] = [:]

    public init() {}

    /// The drops that need you now, at `time` (seconds on any steady clock).
    public mutating func update(needsYou ids: Set<String>, at time: TimeInterval) {
        starts = starts.filter { ids.contains($0.key) }
        for id in ids where starts[id] == nil {
            starts[id] = time
        }
    }

    /// When drop `id` started needing you, if it does.
    public func started(_ id: String) -> TimeInterval? {
        starts[id]
    }
}

/// How the card's window moves (docs/07 §7.2).
public enum CorralCardMotion {
    public enum Move: Equatable, Sendable {
        /// Nothing to animate.
        case none
        /// Opening: fade in, rising this far (`motion.enter`).
        case enter(rise: CGFloat)
        /// Closing: fade out (`motion.exit`).
        case exit
        /// Moving to another drop with the card open: glide there, or jump under Reduce Motion.
        case retarget(animated: Bool)
    }

    /// How far through a state crossfade `elapsed` seconds in, from 0 to 1 (`motion.swap`).
    public static func swapPhase(at elapsed: TimeInterval) -> Double {
        CorralTraceMotion.progress(elapsed, after: 0, over: CorralMotion.swap.duration)
    }

    /// The outgoing state's blur at `phase`: none at either end, 2 pt at the midpoint. None under
    /// Reduce Motion.
    public static func swapBlur(at phase: Double, reduceMotion: Bool) -> CGFloat {
        guard !reduceMotion else { return 0 }
        let p = min(max(phase, 0), 1)
        return CGFloat(8 * p * (1 - p))
    }

    /// What a crossfade is keyed on: the drop and the card's state (working, needs you, done,
    /// failed). Stepping between checkpoints or a ticking status line isn't a new state.
    public static func swapKey(drop: String, needsYou: Bool, failed: Bool, done: Bool) -> String {
        let state = needsYou ? "needs-you" : failed ? "failed" : done ? "done" : "working"
        return "\(drop) \(state)"
    }

    /// The move from the card showing for `shown` to one for `next`.
    public static func plan(from shown: String?, to next: String?, reduceMotion: Bool) -> Move {
        switch (shown, next) {
        case (nil, nil):
            return .none
        case (nil, .some):
            return .enter(rise: reduceMotion ? 0 : CorralMotion.enterRise)
        case (.some, nil):
            return .exit
        case let (.some(a), .some(b)):
            return a == b ? .none : .retarget(animated: !reduceMotion)
        }
    }
}

/// A drop's press (`motion.press`): down to 0.96 as it's pressed, back on release. No motion on
/// hover, and none under Reduce Motion.
struct CorralDropPressStyle: ButtonStyle {
    var reduceMotion: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(CorralMotion.pressScale(pressed: configuration.isPressed, reduceMotion: reduceMotion))
            .animation((configuration.isPressed ? CorralMotion.pressIn : CorralMotion.pressOut).animation,
                       value: configuration.isPressed)
    }
}

/// A drop settling as its folded trace column lands: a dip to 0.97 and back (docs/07 §7.2). It
/// draws frames only while it settles.
struct CorralDropSettle: ViewModifier {
    /// When the drop's column began to fold, in seconds since the reference date.
    let folded: TimeInterval?
    let reduceMotion: Bool

    @State private var settled = false

    func body(content: Content) -> some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: reduceMotion || settled || folded == nil)) { context in
            let elapsed = folded.map { context.date.timeIntervalSinceReferenceDate - $0 }
                ?? CorralTraceMotion.settleLength(reduceMotion: false)
            content.scaleEffect(CorralTraceMotion.settle(at: elapsed, reduceMotion: reduceMotion))
        }
        .task(id: folded) {
            settled = false
            guard let folded else {
                settled = true
                return
            }
            let left = folded + CorralTraceMotion.settleLength(reduceMotion: reduceMotion)
                - Date().timeIntervalSinceReferenceDate
            if left > 0 {
                do {
                    try await Task.sleep(for: .seconds(left))
                } catch {
                    return // The drop folded again; that settle took over.
                }
            }
            settled = true
        }
    }
}

/// The needs-you ring: three pulses from `started`, then steady. It draws frames only while it
/// pulses, so a corral waiting on you costs nothing once the pulses are over.
struct CorralPulseRing: View {
    /// When the drop started needing you, in seconds since the reference date.
    let started: TimeInterval?
    let reduceMotion: Bool
    let color: Color

    @State private var settled = false

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: reduceMotion || settled || started == nil)) { context in
            let elapsed = started.map { context.date.timeIntervalSinceReferenceDate - $0 } ?? CorralPulse.length
            Circle()
                .inset(by: 2)
                .stroke(color, lineWidth: 2.5)
                .scaleEffect(CorralPulse.scale(at: elapsed, reduceMotion: reduceMotion))
        }
        .task(id: started) {
            settled = false
            guard let started else {
                settled = true
                return
            }
            let left = CorralPulse.length - (Date().timeIntervalSinceReferenceDate - started)
            if left > 0 {
                do {
                    try await Task.sleep(for: .seconds(left))
                } catch {
                    return // A newer pulse took over.
                }
            }
            settled = true
        }
    }
}
