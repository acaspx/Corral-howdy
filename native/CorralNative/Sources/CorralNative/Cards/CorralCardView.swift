// CorralCardView.swift
// A drop's card on paper (docs/07 §8.2, §8.4).
//
// Top to bottom: the agent's name in maroon small caps (and × when pinned), the task in New York
// serif, the status line, the approval box while a checkpoint waits, the answer or the error, the
// buttons, and the task field (which takes a Deny note while a checkpoint waits). Paper stays
// light in dark mode, like a sheet of paper on the desk. Everything shown comes from
// `CorralCardModel`; this view decides nothing.
//
// Edit… swaps the approval box for the edit sheet: one labeled field per argument, read-only ones
// greyed, then Approve edited and Cancel. It only keeps the draft; the model says what to send.

import AppKit
import SwiftUI

public struct CorralCardView: View {
    public static let width: CGFloat = 340
    static let paper = Color(red: 0xFB / 255, green: 0xFA / 255, blue: 0xF8 / 255)
    static let maroon = Color(red: 0.48, green: 0.12, blue: 0.16)
    static let coral = Color(red: 0.91, green: 0.42, blue: 0.33)
    static let ink = Color(red: 0.11, green: 0.10, blue: 0.10)

    let model: CorralCardModel
    let pinned: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Bumped by the controller once the card's window is key, to put the cursor in the field.
    let focusRequest: Int
    let onButton: (CorralCardModel.Button) -> Void
    let onTask: (String) -> Void
    let onClose: () -> Void
    let onPointerInside: (Bool) -> Void
    /// "2 of 3" when several checkpoints wait (TP-CHK-21).
    let step: String?
    /// An arrow: -1 back, +1 on.
    let onStep: (Int) -> Void

    @State private var text = ""
    /// Whether the approval box shows the whole detail. Starts collapsed for every checkpoint.
    @State private var expanded = false
    /// Whether the edit sheet is open, and what's typed in it, by key.
    @State private var editing = false
    @State private var draft: [String: String] = [:]
    @State private var guardrail = CorralInputGuard(shownAt: ProcessInfo.processInfo.systemUptime)
    /// Keyboard focus: the task field or a button (TP-HOVER-07).
    @FocusState private var focus: CorralCardModel.Focus?

    public init(model: CorralCardModel, pinned: Bool, focusRequest: Int = 0,
                onButton: @escaping (CorralCardModel.Button) -> Void,
                onTask: @escaping (String) -> Void,
                onClose: @escaping () -> Void,
                onPointerInside: @escaping (Bool) -> Void,
                step: String? = nil,
                onStep: @escaping (Int) -> Void = { _ in }) {
        self.model = model
        self.pinned = pinned
        self.focusRequest = focusRequest
        self.onButton = onButton
        self.onTask = onTask
        self.onClose = onClose
        self.onPointerInside = onPointerInside
        self.step = step
        self.onStep = onStep
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text(model.label)
                    .font(.caption.weight(.semibold))
                    .tracking(1.4)
                    .foregroundStyle(Self.maroon)
                Spacer(minLength: 8)
                if pinned {
                    Button(action: onClose) {
                        Image(systemName: "xmark")
                            .font(.system(size: 11, weight: .bold))
                            .frame(width: 22, height: 22)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(Self.ink.opacity(0.5))
                    .accessibilityLabel("Close")
                    .help("Close (Esc)")
                }
            }
            Text(model.headline)
                .font(.system(.title3, design: .serif))
                .foregroundStyle(Self.ink)
                .lineLimit(3)
                .fixedSize(horizontal: false, vertical: true)
            statusLine
                .font(.callout.monospacedDigit())
                .foregroundStyle(Self.ink.opacity(0.6))
            if let progress = model.progress {
                progressView(progress)
            }

            if let approval = model.approval {
                if editing {
                    editSheet(approval)
                } else {
                    approvalBox(approval)
                }
            }

            if let answer = model.answer {
                answerBox(answer)
            }
            if let error = model.error {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(Self.maroon)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if editing, let approval = model.approval {
                editButtons(approval)
            } else if !model.buttons.isEmpty {
                HStack(spacing: 8) {
                    ForEach(Array(model.buttons.enumerated()), id: \.element) { index, button in
                        cardButton(button, primary: index == 0 && button.isPrimary,
                                   enabled: isEnabled(button))
                    }
                    // Critical actions wait for Touch ID, edited or not.
                    if let approval = model.approval, approval.editable, approval.risk != .critical {
                        editButton(approval)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.top, 2)
                if let approval = model.approval, let title = approval.forRunTitle {
                    forRunButton(title, approval: approval)
                }
                if let hint = model.approval?.approveHint(pinned: pinned, expanded: expanded) {
                    Text(hint)
                        .font(.caption)
                        .foregroundStyle(Self.ink.opacity(0.6))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let placeholder = model.fieldPlaceholder, !editing {
                taskField(placeholder)
            }
        }
        .padding(18)
        .frame(width: Self.width, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 23, style: .continuous).fill(Self.paper))
        .padding(7)
        .background(RoundedRectangle(cornerRadius: 30, style: .continuous).fill(.ultraThinMaterial))
        .environment(\.colorScheme, .light)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(model.dialogLabel)
        .onHover(perform: onPointerInside)
        .onAppear {
            guardrail = CorralInputGuard(shownAt: ProcessInfo.processInfo.systemUptime)
            focus = model.firstFocus(pinned: pinned, expanded: expanded)
        }
        .onChange(of: focusRequest) { _, _ in
            focus = model.firstFocus(pinned: pinned, expanded: expanded)
        }
        .onChange(of: model.approval?.checkpointID) { _, _ in
            // A new checkpoint under the pointer: start collapsed and re-arm the 300 ms guard,
            // so a click meant for the old one can't approve the new one.
            expanded = false
            editing = false
            draft = [:]
            guardrail = CorralInputGuard(shownAt: ProcessInfo.processInfo.systemUptime)
        }
    }

    /// "‹ 2 of 3 ›": steps through the checkpoints waiting on the card. A step shows another
    /// checkpoint, so the box starts collapsed and the 300 ms guard re-arms (TP-CHK-21).
    private func stepper(_ step: String) -> some View {
        HStack(spacing: 4) {
            Button { onStep(-1) } label: {
                Image(systemName: "chevron.left").font(.system(size: 10, weight: .bold))
                    .frame(width: 18, height: 18).contentShape(Rectangle())
            }
            .accessibilityLabel("Previous checkpoint")
            Text(step)
                .font(.caption2.weight(.semibold).monospacedDigit())
                .foregroundStyle(Self.ink.opacity(0.6))
                .accessibilityLabel("Checkpoint \(step)")
            Button { onStep(1) } label: {
                Image(systemName: "chevron.right").font(.system(size: 10, weight: .bold))
                    .frame(width: 18, height: 18).contentShape(Rectangle())
            }
            .accessibilityLabel("Next checkpoint")
        }
        .buttonStyle(.plain)
        .foregroundStyle(Self.ink.opacity(0.6))
    }

    /// The status line (TP-MOTION-15, 16), adapted from transitions.dev: a new state blurs the
    /// line in ("Text states swap"), and a new spend rolls only the digits that changed ("Number
    /// pop-in", without the bounce). Time ticking within a state moves nothing. Read as one line.
    private var statusLine: some View {
        let timing = CorralMotion.statusTiming(reduceMotion: reduceMotion).animation
        return ZStack(alignment: .leading) {
            HStack(spacing: 0) {
                Text(model.statusLead)
                if let spend = model.statusSpend {
                    Text(" · ")
                    Text(spend)
                        .contentTransition(spendTransition)
                        .animation(timing, value: spend)
                }
            }
            .id(model.statusPhase)
            .transition(statusTransition)
        }
        .animation(timing, value: model.statusPhase)
        // One static text with the whole line, as before the split (the e2e journeys read it).
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(model.status)
        .accessibilityAddTraits(.isStaticText)
    }

    private var statusTransition: AnyTransition {
        switch CorralMotion.statusSwap(reduceMotion: reduceMotion) {
        case .blurReplace: AnyTransition(.blurReplace)
        case .fade: .opacity
        }
    }

    private var spendTransition: ContentTransition {
        switch CorralMotion.spendChange(reduceMotion: reduceMotion) {
        case .numeric: .numericText()
        case .fade: .opacity
        }
    }

    /// A segment per subtask, then the "Now:" line (docs/07 §8.2 item 4, TP-HOVER-03).
    private func progressView(_ progress: CorralCardModel.Progress) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: progress.segments.count > 24 ? 0 : 2) {
                ForEach(Array(progress.segments.enumerated()), id: \.offset) { _, segment in
                    Capsule()
                        .fill(Self.segmentColor(segment))
                        .frame(maxWidth: .infinity)
                        .frame(height: 4)
                }
            }
            if let now = progress.now {
                Text(now)
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(Self.ink.opacity(0.6))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(progress.accessibilityLabel)
    }

    static func segmentColor(_ segment: CorralRunCard.Plan.Segment) -> Color {
        switch segment {
        case .done: ink.opacity(0.7)
        case .current: maroon
        case .pending: ink.opacity(0.12)
        case .skipped: ink.opacity(0.05)
        case .failed: maroon.opacity(0.35)
        }
    }

    /// "Edit…" in the button row, under Approve's rules and guard: a high-risk call needs a
    /// pinned card and the whole detail shown first.
    private func editButton(_ approval: CorralCardModel.Approval) -> some View {
        let enabled = approval.canApprove(pinned: pinned, expanded: expanded)
        return Button {
            guard enabled, guardrail.accepts(at: ProcessInfo.processInfo.systemUptime) else { return }
            // Start from the agent's values. Keys are unique (the decoder drops repeats), but
            // keep the first rather than trap if one ever slips through.
            draft = Dictionary(approval.fields.filter { $0.kind != .fixed }.map { ($0.key, $0.value) },
                               uniquingKeysWith: { first, _ in first })
            editing = true
        } label: {
            Text("Edit…")
                .font(.callout.weight(.semibold))
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .foregroundStyle(Self.ink)
                .background(Capsule().fill(Self.ink.opacity(0.07)))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.45)
        .accessibilityHint("Change the action before approving it")
    }

    /// The edit sheet: the core's title, then one row per argument. Text and numbers are fields;
    /// read-only values are shown greyed, as the core cleaned and cut them.
    private func editSheet(_ approval: CorralCardModel.Approval) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text("NEEDS YOUR APPROVAL · EDIT")
                .font(.caption2.weight(.semibold))
                .tracking(1.1)
                .foregroundStyle(Self.maroon)
            Text(approval.title)
                .font(.callout.weight(.semibold))
                .foregroundStyle(Self.ink)
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(approval.fields, id: \.key) { field in
                        fieldRow(field)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: Self.sheetHeight(approval.fields))
            HStack(spacing: 6) {
                chip(approval.classLabel)
                chip(approval.riskLabel)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.white))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Self.maroon.opacity(0.3)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Edit before approving: \(approval.title), \(approval.riskLabel)")
    }

    private func fieldRow(_ field: CorralRunCard.Field) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(field.label)
                .font(.caption.weight(.semibold))
                .foregroundStyle(Self.ink.opacity(0.6))
            switch field.kind {
            case .fixed:
                Text(field.value)
                    .font(.system(.callout, design: .monospaced))
                    .foregroundStyle(Self.ink.opacity(0.45))
                    .lineLimit(3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityLabel("\(field.label), can't be changed: \(field.value)")
            case .text, .number:
                TextField(field.label, text: $draft[field: field.key], axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(field.kind == .number ? Font.body.monospacedDigit() : Font.body)
                    .foregroundStyle(Self.ink)
                    .lineLimit(1...6)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Self.ink.opacity(0.04)))
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(Self.ink.opacity(0.1)))
            }
        }
    }

    /// Approve edited and Cancel, with why Approve edited can't be pressed yet.
    @ViewBuilder
    private func editButtons(_ approval: CorralCardModel.Approval) -> some View {
        let hint = approval.editHint(draft, pinned: pinned)
        HStack(spacing: 8) {
            Button {
                guard hint == nil, guardrail.accepts(at: ProcessInfo.processInfo.systemUptime),
                      let button = approval.approveEdited(draft) else { return }
                editing = false
                onButton(button)
            } label: {
                Text("Approve edited")
                    .font(.callout.weight(.semibold))
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .foregroundStyle(Color.white)
                    .background(Capsule().fill(Self.maroon))
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .disabled(hint != nil)
            .opacity(hint == nil ? 1 : 0.45)
            Button("Cancel") {
                editing = false
                draft = [:]
            }
            .buttonStyle(.plain)
            .font(.callout.weight(.semibold))
            .foregroundStyle(Self.ink.opacity(0.7))
            Spacer(minLength: 0)
        }
        .padding(.top, 2)
        if let hint {
            Text(hint)
                .font(.caption)
                .foregroundStyle(Self.ink.opacity(0.6))
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// A rough height for the sheet's fields: they fit up to 300 pt, then scroll.
    static func sheetHeight(_ fields: [CorralRunCard.Field]) -> CGFloat {
        let rows = fields.reduce(CGFloat(0)) { total, field in
            let lines = field.value.split(separator: "\n", omittingEmptySubsequences: false)
                .reduce(0) { $0 + max(1, ($1.count + 37) / 38) }
            let shown = field.kind == .fixed ? min(lines, 3) : min(lines, 6)
            return total + 18 + CGFloat(shown) * 20 + 14
        }
        return min(300, rows)
    }

    /// "Allow for this run": a quiet link under the buttons, under the same rules and guard as
    /// Approve.
    private func forRunButton(_ title: String, approval: CorralCardModel.Approval) -> some View {
        let enabled = approval.canApprove(pinned: pinned, expanded: expanded)
        return Button(title) {
            guard enabled, guardrail.accepts(at: ProcessInfo.processInfo.systemUptime) else { return }
            onButton(.allowForRun(checkpoint: approval.checkpointID))
        }
        .buttonStyle(.plain)
        .font(.caption.weight(.semibold))
        .foregroundStyle(Self.maroon)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.45)
    }

    private func isEnabled(_ button: CorralCardModel.Button) -> Bool {
        guard case .approve = button, let approval = model.approval else { return true }
        return approval.canApprove(pinned: pinned, expanded: expanded)
    }

    /// "NEEDS YOUR APPROVAL", the core's title, the exact detail (monospaced, verbatim) and chips
    /// for the class and the risk. Drawn only from the core's checkpoint.
    private func approvalBox(_ approval: CorralCardModel.Approval) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                Text("NEEDS YOUR APPROVAL")
                    .font(.caption2.weight(.semibold))
                    .tracking(1.1)
                    .foregroundStyle(Self.maroon)
                if let step {
                    Spacer(minLength: 6)
                    stepper(step)
                }
            }
            Text(approval.title)
                .font(.callout.weight(.semibold))
                .foregroundStyle(Self.ink)
                .fixedSize(horizontal: false, vertical: true)
            if expanded {
                ScrollView {
                    detailText(approval.detail)
                }
                .frame(height: Self.answerHeight(approval.detail))
            } else {
                detailText(approval.detail)
                    .lineLimit(approval.needsExpanding ? CorralCardModel.Approval.collapsedLines : nil)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if approval.needsExpanding {
                Button(expanded ? "Show less" : "Show the whole action") { expanded.toggle() }
                    .buttonStyle(.plain)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Self.maroon)
            }
            if approval.detailCut {
                Text("Cut to fit. The full arguments are in the trace.")
                    .font(.caption)
                    .foregroundStyle(Self.ink.opacity(0.5))
            }
            HStack(spacing: 6) {
                chip(approval.classLabel)
                chip(approval.riskLabel)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.white))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Self.maroon.opacity(0.3)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Needs your approval: \(approval.title), \(approval.riskLabel)")
    }

    private func detailText(_ detail: String) -> some View {
        Text(detail)
            .font(.system(.callout, design: .monospaced))
            .foregroundStyle(Self.ink)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func chip(_ label: String) -> some View {
        Text(label)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .foregroundStyle(Self.ink.opacity(0.7))
            .background(Capsule().fill(Self.ink.opacity(0.06)))
    }

    private func answerBox(_ answer: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("ANSWER FROM \(model.label)")
                .font(.caption2.weight(.semibold))
                .tracking(1.1)
                .foregroundStyle(Self.ink.opacity(0.5))
            ScrollView {
                Text(answer)
                    .font(.body)
                    .foregroundStyle(Self.ink)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: Self.answerHeight(answer))
            if model.answerTruncated {
                Text("Showing the first part of a long answer.")
                    .font(.caption)
                    .foregroundStyle(Self.ink.opacity(0.5))
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.white))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(Self.ink.opacity(0.08)))
    }

    /// A rough height for the answer box: short answers fit, long ones scroll within 220 pt.
    static func answerHeight(_ answer: String) -> CGFloat {
        let lines = answer.split(separator: "\n", omittingEmptySubsequences: false)
            .reduce(0) { $0 + max(1, ($1.count + 41) / 42) }
        return min(220, CGFloat(lines) * 20 + 4)
    }

    private func cardButton(_ button: CorralCardModel.Button, primary: Bool, enabled: Bool) -> some View {
        Button {
            guard enabled, guardrail.accepts(at: ProcessInfo.processInfo.systemUptime) else { return }
            onButton(button)
        } label: {
            Text(button.title)
                .font(.callout.weight(.semibold))
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .foregroundStyle(primary ? Color.white : Self.ink)
                .background(Capsule().fill(primary ? Self.maroon : Self.ink.opacity(0.07)))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.45)
        .focusable(interactions: .activate)
        .focused($focus, equals: .button(button))
    }

    private func taskField(_ placeholder: String) -> some View {
        HStack(spacing: 8) {
            TextField(placeholder, text: $text)
                .textFieldStyle(.plain)
                .font(.body)
                .foregroundStyle(Self.ink)
                .focused($focus, equals: .task)
                .onSubmit(send)
            Button(action: send) {
                Image(systemName: "arrow.up.circle.fill")
                    .font(.system(size: 20))
                    .foregroundStyle(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                     ? Self.ink.opacity(0.2) : Self.coral)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Send task")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.white))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous)
            .stroke(focus == .task ? Self.coral.opacity(0.6) : Self.ink.opacity(0.1)))
    }

    private func send() {
        let task = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty else { return }
        text = ""
        onTask(task)
    }
}

private extension Dictionary where Key == String, Value == String {
    /// A field's text in the edit sheet's draft, for a `TextField` binding. The draft starts with
    /// every editable field, so a missing key reads as empty.
    subscript(field key: String) -> String {
        get { self[key] ?? "" }
        set { self[key] = newValue }
    }
}

/// The card's crossfade between states (`motion.swap`, docs/07 §7.2): the live card fades in
/// while the state before fades out over it, blurring up to 2 pt at the midpoint. The live card
/// keeps its identity, so what's typed in it survives. Frames run only while a crossfade does.
struct CorralCardSwap<Live: View>: View {
    let ghost: AnyView?
    let since: TimeInterval
    let reduceMotion: Bool
    let live: Live

    init(ghost: AnyView?, since: TimeInterval, reduceMotion: Bool, @ViewBuilder live: () -> Live) {
        self.ghost = ghost
        self.since = since
        self.reduceMotion = reduceMotion
        self.live = live()
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: ghost == nil)) { context in
            let phase = ghost == nil
                ? 1
                : CorralCardMotion.swapPhase(at: context.date.timeIntervalSinceReferenceDate - since)
            live
                .opacity(phase)
                .overlay(alignment: .top) {
                    if let ghost, phase < 1 {
                        ghost
                            .opacity(1 - phase)
                            .blur(radius: CorralCardMotion.swapBlur(at: phase, reduceMotion: reduceMotion))
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
        }
    }
}
