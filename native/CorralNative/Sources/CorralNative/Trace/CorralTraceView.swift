// CorralTraceView.swift
// The trace tree (docs/07 §8.3): a column per running task, each a prompt pill on dark glass, a
// hairline stem, the task card, another stem and the subtask stack, with a 1 pt wire into the
// agent's drop that turns maroon while it waits on you. "+N more running" sits beside them.
// Columns build up, advance and fold (docs/07 §7.2): each piece's look comes from the trace clock,
// drawn on a timeline that runs only while something moves.

import SwiftUI

@MainActor
final class CorralTraceModel: ObservableObject {
    @Published var trace = CorralTrace.empty
    /// Each column's wire end, in the view's own x.
    @Published var anchors: [String: CGFloat] = [:]
    @Published var width: CGFloat = 0
    @Published var wires = true
    /// The columns whose subtask stack is fanned out.
    @Published var fanned = Set<String>()
    /// A task card was clicked.
    var onOpen: (String) -> Void = { _ in }
    /// A subtask stack was clicked.
    var onFan: (String) -> Void = { _ in }
    /// Which column is building up, advancing, folding or dimmed, and since when.
    @Published var clock = CorralTraceClock()
    /// Whether anything is moving, so the timeline runs; set by the controller.
    @Published var moving = false
    @Published var reduceMotion = false
}

struct CorralTraceRoot: View {
    @ObservedObject var model: CorralTraceModel

    static let ink = CorralCardView.ink
    static let maroon = CorralCardView.maroon

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: !model.moving)) { context in
            tree(at: context.date.timeIntervalSinceReferenceDate)
        }
        .transaction { $0.animation = nil }
    }

    private func tree(at now: TimeInterval) -> some View {
        let columns = model.trace.columns
        return VStack(spacing: 0) {
            HStack(alignment: .bottom, spacing: CorralTraceLayout.columnGap) {
                ForEach(columns, id: \.id) { column in
                    CorralTraceColumnView(column: column, fanned: model.fanned.contains(column.id),
                                          onOpen: { model.onOpen(column.id) },
                                          onFan: { model.onFan(column.id) },
                                          looks: looks(column, at: now))
                        .opacity(model.clock.opacity(of: column.id, at: now))
                }
            }
            .overlay(alignment: .topTrailing) {
                if model.trace.more > 0 {
                    Text("+\(model.trace.more) more running")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Capsule().fill(Color.black.opacity(0.55)))
                        .offset(x: 12, y: -10)
                }
            }
            .frame(width: model.width)
            if model.wires {
                wires(columns, at: now)
                    .frame(width: model.width, height: CorralTraceLayout.wireHeight)
            }
        }
    }

    /// How each piece of `column` looks at `now`.
    private func looks(_ column: CorralTrace.Column, at now: TimeInterval) -> CorralTraceColumnView.Looks {
        let clock = model.clock
        let reduce = model.reduceMotion
        var looks = CorralTraceColumnView.Looks(
            pill: clock.look(.pill, of: column.id, at: now, reduceMotion: reduce),
            card: clock.look(.card, of: column.id, at: now, reduceMotion: reduce),
            stack: clock.look(.stack, of: column.id, at: now, reduceMotion: reduce),
            leaving: clock.leaving[column.id] != nil)
        if let advance = clock.advanced[column.id] {
            let elapsed = now - advance.at
            looks.finished = (advance.from, CorralTraceMotion.finished(at: elapsed, reduceMotion: reduce))
            looks.arriving = CorralTraceMotion.arriving(at: elapsed, reduceMotion: reduce)
        }
        return looks
    }

    private func wires(_ columns: [CorralTrace.Column], at now: TimeInterval) -> some View {
        let centers = CorralTraceLayout.columnCenters(count: columns.count, width: model.width)
        return ZStack {
            ForEach(Array(zip(columns, centers)), id: \.0.id) { column, x in
                let end = model.anchors[column.id] ?? x
                let look = model.clock.look(.wire, of: column.id, at: now, reduceMotion: model.reduceMotion)
                // The wire runs from the column down to the drop and draws from the drop up.
                Self.path(CorralTraceLayout.wire(from: CGPoint(x: x, y: 0),
                                                 to: CGPoint(x: end, y: CorralTraceLayout.wireHeight)))
                    .trim(from: 1 - look.trim, to: 1)
                    .stroke(column.status == .needsYou ? Self.maroon : Self.ink.opacity(0.45), lineWidth: 1)
                    .opacity(look.opacity * model.clock.opacity(of: column.id, at: now))
            }
        }
        .accessibilityHidden(true)
    }

    /// The wire through its corners, rounded with 12 pt elbows.
    static func path(_ corners: [CGPoint]) -> Path {
        Path { path in
            guard let first = corners.first else { return }
            path.move(to: first)
            for i in corners.indices.dropFirst() {
                if i < corners.count - 1 {
                    path.addArc(tangent1End: corners[i], tangent2End: corners[i + 1],
                                radius: CorralTraceLayout.elbow)
                } else {
                    path.addLine(to: corners[i])
                }
            }
        }
    }
}

struct CorralTraceColumnView: View {
    /// How each piece looks at this moment (docs/07 §7.2).
    struct Looks {
        var pill = CorralTraceMotion.Look.rest
        var card = CorralTraceMotion.Look.rest
        var stack = CorralTraceMotion.Look.rest
        /// The column is folding: it no longer takes clicks or reads to VoiceOver.
        var leaving = false
        /// The subtask that just finished, fading and lifting over the current one.
        var finished: (CorralTrace.Subtask, CorralTraceMotion.Look)?
        /// The current subtask, rising from its peek.
        var arriving = CorralTraceMotion.Look.rest
    }

    let column: CorralTrace.Column
    /// The subtask stack is fanned out: what's left shows in full.
    var fanned = false
    var onOpen: () -> Void = {}
    var onFan: () -> Void = {}
    var looks = Looks()

    static let ink = CorralCardView.ink
    static let maroon = CorralCardView.maroon

    var body: some View {
        VStack(spacing: 0) {
            promptPill
                .accessibilityHidden(true)
                .corralLook(looks.pill)
            stem
                .corralLook(looks.card)
            Button(action: onOpen) { taskCard }
                .buttonStyle(.plain)
                .accessibilityLabel(Self.label(column))
                .accessibilityHint("Opens this run's trace")
                .help("Open the trace")
                .corralLook(looks.card)
            if let subtask = column.subtask {
                stem
                    .corralLook(looks.stack)
                Button(action: onFan) { subtaskStack(subtask) }
                    .buttonStyle(.plain)
                    .disabled(column.next.isEmpty)
                    .accessibilityLabel(Self.stackLabel(column, subtask: subtask))
                    .accessibilityHint(column.next.isEmpty ? "" : fanned ? "Folds what's left" : "Shows what's left")
                    .corralLook(looks.stack)
            }
        }
        .frame(width: CorralTraceLayout.columnWidth)
        .accessibilityElement(children: .contain)
        .allowsHitTesting(!looks.leaving)
        .accessibilityHidden(looks.leaving)
    }

    private var promptPill: some View {
        Text("“\(column.prompt)\(column.promptTruncated ? "…" : "")”")
            .font(.system(size: 12))
            .foregroundStyle(.white)
            .lineLimit(2)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .glassEffect(.regular.tint(Color.black.opacity(0.45)), in: .capsule)
    }

    private var stem: some View {
        Rectangle().fill(Self.ink.opacity(0.3)).frame(width: 1, height: 10)
    }

    private var taskCard: some View {
        HStack(spacing: 8) {
            logo
            VStack(alignment: .leading, spacing: 2) {
                Text(column.name ?? "Agent")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Self.ink)
                    .lineLimit(1)
                Text(Self.statusText(column.status))
                    .font(.caption)
                    .foregroundStyle(column.status == .needsYou ? Self.maroon : Self.ink.opacity(0.6))
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity)
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    @ViewBuilder
    private var logo: some View {
        if let path = column.logoPath, let image = CorralLogoCache.shared.image(at: path) {
            Image(decorative: image, scale: 1)
                .resizable()
                .interpolation(.high)
                .frame(width: 22, height: 22)
                .clipShape(RoundedRectangle(cornerRadius: 5))
        } else {
            Text(String((column.name ?? column.id).prefix(1)).uppercased())
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(Self.ink)
                .frame(width: 22, height: 22)
                .background(RoundedRectangle(cornerRadius: 5).fill(Self.ink.opacity(0.08)))
        }
    }

    /// The current subtask on top; up to 2 more peek out below it, or show in full when fanned.
    @ViewBuilder
    private func subtaskStack(_ subtask: CorralTrace.Subtask) -> some View {
        if fanned {
            VStack(spacing: 4) {
                current(subtask)
                ForEach(Array(column.next.enumerated()), id: \.offset) { index, title in
                    subtaskCard(header: "NEXT · \(subtask.step + index + 1) OF \(subtask.total)", title: title)
                        .opacity(0.75)
                }
            }
        } else {
            peekingStack(subtask)
        }
    }

    private func subtaskCard(header: String, title: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(header)
                .font(.caption2.weight(.semibold))
                .tracking(1.1)
                .foregroundStyle(Self.maroon)
            Text(title)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Self.ink)
                .lineLimit(1)
        }
        .padding(10)
        .frame(maxWidth: .infinity, minHeight: 54, alignment: .leading)
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func peekingStack(_ subtask: CorralTrace.Subtask) -> some View {
        ZStack(alignment: .top) {
            ForEach(Array(column.next.enumerated().reversed()), id: \.offset) { index, _ in
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(Color.white.opacity(0.35))
                    .frame(height: 54)
                    .padding(.horizontal, CGFloat(index + 1) * 6)
                    .offset(y: CGFloat(index + 1) * 6)
            }
            current(subtask)
        }
        .padding(.bottom, CGFloat(column.next.count) * 6)
    }

    /// The current subtask's card, rising from its peek while the one just finished fades and
    /// lifts over it. Offsets don't move the layout, so the stack keeps its size throughout.
    private func current(_ subtask: CorralTrace.Subtask) -> some View {
        subtaskCard(header: Self.header(subtask), title: subtask.title)
            .offset(y: looks.arriving.offset)
            .overlay(alignment: .top) {
                if let finished = looks.finished, finished.1.opacity > 0 {
                    subtaskCard(header: Self.header(finished.0), title: finished.0.title)
                        .corralLook(finished.1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
    }

    nonisolated static func header(_ subtask: CorralTrace.Subtask) -> String {
        "SUBTASK \(subtask.step) OF \(subtask.total)"
    }

    nonisolated static func statusText(_ status: CorralTrace.Status) -> String {
        switch status {
        case .queued: "Waiting to start"
        case .working: "Working"
        case .pausing: "Pausing"
        case .paused: "Paused"
        case .needsYou: "Needs you"
        }
    }

    /// What VoiceOver reads for a subtask stack.
    nonisolated static func stackLabel(_ column: CorralTrace.Column, subtask: CorralTrace.Subtask) -> String {
        let next = column.next.isEmpty ? "" : " Next: \(column.next.joined(separator: ", "))."
        return "Subtask \(subtask.step) of \(subtask.total): \(subtask.title).\(next)"
    }

    /// What VoiceOver reads for a column.
    nonisolated static func label(_ column: CorralTrace.Column) -> String {
        var label = "\(column.name ?? "Agent"), \(statusText(column.status)): \(column.prompt)."
        if let subtask = column.subtask {
            label += " Subtask \(subtask.step) of \(subtask.total): \(subtask.title)."
        }
        return label
    }
}

extension View {
    /// A piece of the trace column at one moment of its choreography: faded and moved, never
    /// resized, so the column's layout stays put.
    func corralLook(_ look: CorralTraceMotion.Look) -> some View {
        opacity(look.opacity).offset(y: look.offset)
    }
}
