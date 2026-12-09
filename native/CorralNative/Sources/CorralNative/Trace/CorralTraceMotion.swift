// CorralTraceMotion.swift
// The trace column's choreography (docs/07 §7.2; M8, TP-MOTION-07..11). A task's column builds up
// from its drop, its subtask stack advances, and it folds back down into the drop when the task
// ends; the other columns fade to 28% while a card is open. Each moment is a pure function of the
// time since it began, so tests check it frame by frame and an idle tree draws nothing: the view
// runs a timeline only while the clock says something is moving.

import CoreGraphics
import Foundation

public enum CorralTraceMotion {
    /// The parts of a column, bottom to top: the wire into the drop, then (from the top) the
    /// prompt pill, the task card and the subtask stack.
    public enum Piece: Int, CaseIterable, Sendable {
        case wire, pill, card, stack
    }

    /// How a piece looks at one moment.
    public struct Look: Equatable, Sendable {
        public var opacity: Double
        /// How far below its place it sits, in points (negative is above).
        public var offset: CGFloat
        /// How much of the wire is drawn, from the drop up.
        public var trim: CGFloat

        public static let rest = Look(opacity: 1, offset: 0, trim: 1)
    }

    /// The build-up's pieces start this far apart.
    public static let stagger: TimeInterval = 0.05
    /// The fold's pieces start this far apart, top first.
    public static let foldStagger: TimeInterval = 0.03
    /// How far a piece rises as it enters, and drops as it folds.
    public static let rise: CGFloat = CorralMotion.enterRise
    /// How far a finished subtask lifts as it fades.
    public static let lift: CGFloat = 6
    /// Where the next subtask peeks out below the current one.
    public static let peek: CGFloat = 6
    /// The other columns while a card is open.
    public static let dimmed: Double = 0.28
    /// How long the next subtask's spring (`motion.retarget`, no bounce) takes to come within half
    /// a percent of its place.
    public static let advanceSettle: TimeInterval = 0.3

    /// When a piece starts building up: the wire first, then the pill, the card and the stack.
    public static func delay(_ piece: Piece) -> TimeInterval {
        Double(piece.rawValue) * stagger
    }

    /// When a piece starts folding: the pill first, then the card, the stack, and the wire last.
    public static func foldDelay(_ piece: Piece) -> TimeInterval {
        let order: Int = switch piece {
        case .pill: 0
        case .card: 1
        case .stack: 2
        case .wire: 3
        }
        return Double(order) * foldStagger
    }

    /// A piece `elapsed` seconds after its column appeared.
    public static func buildUp(_ piece: Piece, at elapsed: TimeInterval, reduceMotion: Bool) -> Look {
        if reduceMotion {
            // The column fades in as one.
            let p = CorralMotion.eased(progress(elapsed, after: 0, over: CorralMotion.fade.duration))
            return Look(opacity: p, offset: 0, trim: 1)
        }
        let p = CorralMotion.eased(progress(elapsed, after: delay(piece), over: CorralMotion.enter.duration))
        switch piece {
        case .wire:
            return Look(opacity: 1, offset: 0, trim: CGFloat(p))
        case .pill, .card, .stack:
            return Look(opacity: p, offset: rise * CGFloat(1 - p), trim: 1)
        }
    }

    /// How long a column takes to build up.
    public static func buildUpLength(reduceMotion: Bool) -> TimeInterval {
        reduceMotion ? CorralMotion.fade.duration : delay(.stack) + CorralMotion.enter.duration
    }

    /// A piece `elapsed` seconds after its column's task ended.
    public static func fold(_ piece: Piece, at elapsed: TimeInterval, reduceMotion: Bool) -> Look {
        if reduceMotion {
            // The column fades out as one.
            let p = CorralMotion.eased(progress(elapsed, after: 0, over: CorralMotion.fade.duration))
            return Look(opacity: 1 - p, offset: 0, trim: 1)
        }
        let p = CorralMotion.eased(progress(elapsed, after: foldDelay(piece), over: CorralMotion.exit.duration))
        switch piece {
        case .wire:
            return Look(opacity: 1, offset: 0, trim: CGFloat(1 - p))
        case .pill, .card, .stack:
            return Look(opacity: 1 - p, offset: rise * CGFloat(p), trim: 1)
        }
    }

    /// How long a column takes to fold.
    public static func foldLength(reduceMotion: Bool) -> TimeInterval {
        reduceMotion ? CorralMotion.fade.duration : foldDelay(.wire) + CorralMotion.exit.duration
    }

    /// The subtask just finished, `elapsed` seconds after the next one took over: it fades and
    /// lifts (`motion.exit`). Under Reduce Motion it's already gone: the text swaps in place.
    public static func finished(at elapsed: TimeInterval, reduceMotion: Bool) -> Look {
        if reduceMotion { return Look(opacity: 0, offset: 0, trim: 1) }
        let p = CorralMotion.eased(progress(elapsed, after: 0, over: CorralMotion.exit.duration))
        return Look(opacity: 1 - p, offset: -lift * CGFloat(p), trim: 1)
    }

    /// The subtask now current, `elapsed` seconds after it took over: it rises from its peek on a
    /// spring with no bounce (`motion.retarget`), critically damped so it never overshoots.
    public static func arriving(at elapsed: TimeInterval, reduceMotion: Bool) -> Look {
        guard !reduceMotion, elapsed < advanceSettle else { return .rest }
        let t = max(elapsed, 0)
        let omega = 2 * Double.pi / CorralMotion.retargetResponse
        let left = (1 + omega * t) * exp(-omega * t)
        return Look(opacity: 1, offset: peek * CGFloat(left), trim: 1)
    }

    /// How long a subtask advance takes.
    public static func advanceLength(reduceMotion: Bool) -> TimeInterval {
        reduceMotion ? 0 : advanceSettle
    }

    /// When a folding column's last card lands in its drop, from the start of the fold.
    public static var landing: TimeInterval { foldDelay(.stack) + CorralMotion.exit.duration }
    /// How far the drop dips as its column lands.
    public static let settleDip: CGFloat = 0.97

    /// The drop's scale `elapsed` seconds after its column began to fold (docs/07 §7.2): it dips
    /// toward 0.97 as the cards come down, then settles back to 1 on the same no-bounce spring as
    /// the subtask advance. Under Reduce Motion it doesn't scale.
    public static func settle(at elapsed: TimeInterval, reduceMotion: Bool) -> CGFloat {
        guard !reduceMotion, elapsed > 0, elapsed < settleLength(reduceMotion: false) - 1e-9 else { return 1 }
        let depth = 1 - settleDip
        if elapsed <= landing {
            return 1 - depth * CGFloat(CorralMotion.eased(elapsed / landing))
        }
        let t = elapsed - landing
        let omega = 2 * Double.pi / CorralMotion.retargetResponse
        return 1 - depth * CGFloat((1 + omega * t) * exp(-omega * t))
    }

    /// How long the drop takes to settle after its column begins to fold.
    public static func settleLength(reduceMotion: Bool) -> TimeInterval {
        reduceMotion ? 0 : landing + advanceSettle
    }

    /// A column's opacity while the card for `focused` is open: the others fade to 28%.
    public static func opacity(of id: String, focused: String?) -> Double {
        guard let focused, focused != id else { return 1 }
        return dimmed
    }

    /// How far through a step that starts `after` seconds in and lasts `over`, from 0 to 1. Ends
    /// at exactly 1, so a settled piece is exactly at rest.
    static func progress(_ elapsed: TimeInterval, after delay: TimeInterval, over duration: TimeInterval) -> Double {
        let t = elapsed - delay
        if t >= duration - 1e-9 { return 1 }
        return max(t, 0) / duration
    }
}

/// Which column is doing what, and since when: a column that just appeared builds up, one whose
/// subtask moved on advances, one that ended folds (and keeps its place meanwhile), and the card
/// that's open dims the others. The trace controller feeds it every tree it shows.
public struct CorralTraceClock: Equatable, Sendable {
    /// A subtask advance: the subtask that finished, and when.
    public struct Advance: Equatable, Sendable {
        public var from: CorralTrace.Subtask
        public var at: TimeInterval
    }

    /// A column folding: how it last looked, where it stood, and when its task ended.
    public struct Leaving: Equatable, Sendable {
        public var column: CorralTrace.Column
        public var index: Int
        public var at: TimeInterval
    }

    /// Which card is open, which was before, and when that changed.
    public struct Focus: Equatable, Sendable {
        public var from: String?
        public var to: String?
        public var at: TimeInterval
    }

    public private(set) var arrived: [String: TimeInterval] = [:]
    public private(set) var advanced: [String: Advance] = [:]
    public private(set) var leaving: [String: Leaving] = [:]
    public private(set) var focusing = Focus(from: nil, to: nil, at: -.infinity)
    private var last: [CorralTrace.Column] = []

    public init() {}

    /// The columns the core sent at `now`. Returns the IDs of the columns that began to fold, so
    /// their drops can settle as they land.
    @discardableResult
    public mutating func update(_ columns: [CorralTrace.Column], at now: TimeInterval) -> [String] {
        var folding: [String] = []
        let ids = Set(columns.map(\.id))
        // IDs arrive deduped; keep the first rather than trap if one ever repeats.
        let before = Dictionary(last.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        for (index, old) in last.enumerated() where !ids.contains(old.id) && leaving[old.id] == nil {
            leaving[old.id] = Leaving(column: old, index: index, at: now)
            folding.append(old.id)
            arrived[old.id] = nil
            advanced[old.id] = nil
        }
        for column in columns {
            leaving[column.id] = nil
            guard let old = before[column.id], old.prompt == column.prompt else {
                // A new column, or a new task in it: it builds up.
                arrived[column.id] = now
                advanced[column.id] = nil
                continue
            }
            if let was = old.subtask, let next = column.subtask, was.step != next.step {
                advanced[column.id] = Advance(from: was, at: now)
            }
        }
        last = columns
        return folding
    }

    /// The card for `id` opened (or, with `nil`, the card closed) at `now`.
    public mutating func focus(_ id: String?, at now: TimeInterval) {
        guard id != focusing.to else { return }
        focusing = Focus(from: focusing.to, to: id, at: now)
    }

    /// Forgets the moments that are over at `now`.
    public mutating func settle(at now: TimeInterval, reduceMotion: Bool) {
        let build = CorralTraceMotion.buildUpLength(reduceMotion: reduceMotion)
        let advance = CorralTraceMotion.advanceLength(reduceMotion: reduceMotion)
        let fold = CorralTraceMotion.foldLength(reduceMotion: reduceMotion)
        arrived = arrived.filter { now - $0.value < build - 1e-9 }
        advanced = advanced.filter { now - $0.value.at < advance - 1e-9 }
        leaving = leaving.filter { now - $0.value.at < fold - 1e-9 }
    }

    /// When the last moment in progress ends, if any is still to end.
    public func settles(reduceMotion: Bool) -> TimeInterval? {
        let build = CorralTraceMotion.buildUpLength(reduceMotion: reduceMotion)
        let advance = CorralTraceMotion.advanceLength(reduceMotion: reduceMotion)
        let fold = CorralTraceMotion.foldLength(reduceMotion: reduceMotion)
        let ends = arrived.values.map { $0 + build }
            + advanced.values.map { $0.at + advance }
            + leaving.values.map { $0.at + fold }
            + [focusing.at + focusLength]
        return ends.max()
    }

    /// Whether anything is moving at `now`, so the view needs frames.
    public func moving(at now: TimeInterval, reduceMotion: Bool) -> Bool {
        settles(reduceMotion: reduceMotion).map { now < $0 - 1e-9 } ?? false
    }

    /// The columns to draw: `columns`, with each folding column back where it stood.
    public func displayed(_ columns: [CorralTrace.Column]) -> [CorralTrace.Column] {
        let ids = Set(columns.map(\.id))
        var shown = columns
        let folding = leaving.values
            .filter { !ids.contains($0.column.id) }
            .sorted { ($0.index, $0.column.id) < ($1.index, $1.column.id) }
        for fold in folding {
            shown.insert(fold.column, at: min(max(fold.index, 0), shown.count))
        }
        return shown
    }

    /// How piece `piece` of column `id` looks at `now`.
    public func look(_ piece: CorralTraceMotion.Piece, of id: String, at now: TimeInterval,
                     reduceMotion: Bool) -> CorralTraceMotion.Look {
        if let fold = leaving[id] {
            return CorralTraceMotion.fold(piece, at: now - fold.at, reduceMotion: reduceMotion)
        }
        if let start = arrived[id] {
            return CorralTraceMotion.buildUp(piece, at: now - start, reduceMotion: reduceMotion)
        }
        return .rest
    }

    /// Column `id`'s opacity at `now`: fading toward 28% while another column's card is open
    /// (`motion.enter`), and back to full as the card closes (`motion.exit`).
    public func opacity(of id: String, at now: TimeInterval) -> Double {
        let from = CorralTraceMotion.opacity(of: id, focused: focusing.from)
        let to = CorralTraceMotion.opacity(of: id, focused: focusing.to)
        let p = CorralMotion.eased(CorralTraceMotion.progress(now - focusing.at, after: 0, over: focusLength))
        return from + (to - from) * p
    }

    /// How long the dimming takes: the card's own enter or exit.
    private var focusLength: TimeInterval {
        focusing.to == nil ? CorralMotion.exit.duration : CorralMotion.enter.duration
    }
}
