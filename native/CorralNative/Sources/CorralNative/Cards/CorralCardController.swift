// CorralCardController.swift
// Shows a drop's card in its own panel above the corral (docs/07 §8.2).
//
// - Hover a drop: its card appears after 120 ms, without taking focus from the app in front.
// - Click a drop: its card is pinned and its window becomes key, so the cursor goes straight into
//   the task field. The app in front isn't deactivated and no other Corral window comes forward
//   (the panel is non-activating, like Spotlight).
// - ×, Esc or a click anywhere else closes a pinned card.
//
// Hover comes from one of two sources: SwiftUI's `onHover` on the drops and the card, or polling
// the pointer position 30 times a second. Spike S6 asks whether SwiftUI hover tracking works in a
// non-activating panel while another app is in front; `hoverSource` picks the one that does, and
// the playground logs both.

import AppKit
import SwiftUI

/// The card's window: borderless, non-activating, above app windows like the corral.
@MainActor
public final class CorralCardPanel: NSPanel {
    public init() {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                   backing: .buffered, defer: false)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        level = .floating
        hidesOnDeactivate = false
        isMovableByWindowBackground = false
        collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle, .fullScreenAuxiliary]
        // VoiceOver announces the card as a dialog (docs/07 §10, TP-A11Y-03).
        setAccessibilitySubrole(.dialog)
    }

    /// The task field needs keyboard focus once the card is pinned.
    public override var canBecomeKey: Bool { true }
    public override var canBecomeMain: Bool { false }
}

public enum CorralHoverSource: String, CaseIterable, Sendable {
    case swiftUI = "SwiftUI hover"
    case pointerPolling = "Pointer polling"
}

@MainActor
public final class CorralCardController {
    /// Buttons and the task field send these, for the core to decide.
    public var onIntent: (CorralIntent) -> Void
    /// What happened, for the playground's log.
    public var onLog: (String) -> Void = { _ in }
    /// Esc closed a card opened from the keyboard: focus goes back to its drop (TP-HOVER-07).
    public var onKeyboardReturn: (String) -> Void = { _ in }
    /// The drop whose card was opened from the keyboard, while it's open.
    private var keyboardDrop: String?
    /// Whether the card showing was opened from the keyboard.
    public var openedFromKeyboard: Bool { keyboardDrop != nil }
    /// The card closed.
    public var onDismiss: () -> Void = {}
    /// The card for this drop is showing now, or (with `nil`) none is: the trace dims the other
    /// columns meanwhile (docs/07 §7.2).
    public var onShown: (String?) -> Void = { _ in }
    /// Which hover detector drives the card.
    public var hoverSource: CorralHoverSource = .swiftUI {
        didSet { updatePolling() }
    }

    private let corralPanel: CorralPanel
    private let panel: CorralCardPanel
    private let host: NSHostingView<AnyView>
    private var state = CorralHoverState()
    private var idleReporter = CorralIdleReporter()
    private var agents: [CorralAgentToken] = []
    private var cards: [String: CorralRunCard] = [:]
    private var deadlineTimer: Timer?
    private var pollTimer: Timer?
    private var monitors: [Any] = []
    private var swiftUIDrop: String?
    private var polledDrop: String?
    private var polledCard = false
    private var focusRequest = 0
    /// The checkpoint each card was stepped to, by ID, so a step survives others being answered.
    private var steps: [String: String] = [:]
    /// The drop whose card is showing, for how the next change moves (docs/07 §7.2).
    private var shownID: String? {
        didSet {
            if shownID != oldValue { onShown(shownID) }
        }
    }
    /// The state the card last showed, and the model it showed it with, so a change of state
    /// crossfades (`motion.swap`).
    private var swapKey: String?
    private var swapModel: CorralCardModel?
    /// The previous state, fading out over the live card, and when that began.
    private var swapGhost: CorralCardModel?
    private var swapAt: TimeInterval = -.infinity
    private var swapTimer: Timer?
    /// The card is fading out; it leaves the screen when the fade ends, unless it reopens first.
    private var closing = false

    public init(corralPanel: CorralPanel, onIntent: @escaping (CorralIntent) -> Void) {
        self.corralPanel = corralPanel
        self.onIntent = onIntent
        panel = CorralCardPanel()
        host = CorralHostingView(rootView: AnyView(EmptyView()))
        host.sizingOptions = []
        panel.contentView = host
        installMonitors()
        updatePolling()
    }

    /// Stops the monitors and timers (the app is quitting).
    public func stop() {
        for monitor in monitors { NSEvent.removeMonitor(monitor) }
        monitors.removeAll()
        deadlineTimer?.invalidate()
        pollTimer?.invalidate()
        swapTimer?.invalidate()
        closing = false
        shownID = nil
        panel.orderOut(nil)
    }

    /// The shown drops, most used first, and their run cards, as the core sent them.
    public func update(agents: [CorralAgentToken], cards: [String: CorralRunCard]) {
        self.agents = agents
        self.cards = cards
        if let shown = state.shown, !agents.contains(where: { $0.id == shown }) {
            state.dismiss()
        }
        render()
    }

    /// From `CorralGlassView`'s SwiftUI hover on drop `id`.
    public func swiftUIHover(drop id: String, inside: Bool) {
        if inside {
            swiftUIDrop = id
        } else if swiftUIDrop == id {
            swiftUIDrop = nil
        }
        let front = NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "none"
        onLog("hover (SwiftUI) \(inside ? "on" : "off"): \(name(of: id)), \(front) in front")
        guard hoverSource == .swiftUI else { return }
        state.pointer(overDrop: swiftUIDrop, at: now)
        changed()
    }

    /// A click on drop `id`: pin its card and put the cursor in its field.
    /// A click on a drop, or Space on a focused one (`fromKeyboard`): the card is pinned. A card
    /// opened from the keyboard puts focus back on its drop when Esc closes it (TP-HOVER-07).
    public func dropClicked(_ id: String, fromKeyboard: Bool = false) {
        state.click(drop: id)
        keyboardDrop = fromKeyboard ? id : nil
        onLog("pinned \(name(of: id))\(fromKeyboard ? " from the keyboard" : "")")
        changed()
    }

    /// Open on a checkpoint notification: pin the card that checkpoint waits on, stepped to it
    /// (TP-CHK-25). A checkpoint on no card (answered since) opens nothing. The core decides
    /// everything about the answer; this only shows the card it sent.
    public func openCard(forCheckpoint checkpoint: String) {
        guard let id = Self.agent(waitingOn: checkpoint, in: cards) else {
            onLog("notification: that checkpoint waits on no card")
            return
        }
        steps[id] = checkpoint
        dropClicked(id)
    }

    /// The agent whose card has `checkpoint` waiting, shown or queued.
    nonisolated static func agent(waitingOn checkpoint: String, in cards: [String: CorralRunCard]) -> String? {
        guard !checkpoint.isEmpty else { return nil }
        return cards.keys.sorted().first { id in
            guard let card = cards[id] else { return false }
            return card.checkpoint?.id == checkpoint || card.queue.contains { $0.id == checkpoint }
        }
    }

    /// ×, Esc or a click elsewhere.
    public func dismiss() {
        guard state.shown != nil else { return }
        keyboardDrop = nil
        state.dismiss()
        changed()
        onDismiss()
    }

    // MARK: Drawing

    private var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    private func changed() {
        render()
        scheduleTick()
    }

    private func scheduleTick() {
        deadlineTimer?.invalidate()
        guard let deadline = state.deadline else { return }
        deadlineTimer = Timer.scheduledTimer(withTimeInterval: max(0, deadline - now) + 0.001,
                                             repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.state.tick(at: self.now)
                self.changed()
            }
        }
    }

    private func render() {
        // Every change to the hover state ends here, so the idle report is never stale.
        if let idle = idleReporter.report(state.isIdle) {
            send(.corralIdle(idle))
        }
        guard let id = state.shown, let agent = agents.first(where: { $0.id == id }),
              let drop = dropFrame(id) else {
            if panel.isVisible, !closing {
                close()
            }
            return
        }
        let base = CorralCardModel(agentName: agent.name, card: cards[id], linkedApp: agent.linkedApp,
                                    linkedStatus: agent.linkedStatus)
        let model = base.showing(base.index(of: steps[id]))
        crossfade(to: model, drop: id)
        let ghost = swapGhost.map { old in
            // The state before, drawn once more to fade out over the live card. It takes no
            // focus (never pinned), no clicks and no VoiceOver.
            AnyView(CorralCardView(model: old, pinned: false, onButton: { _ in }, onTask: { _ in },
                                   onClose: {}, onPointerInside: { _ in }, step: old.step)
                .disabled(true))
        }
        host.rootView = AnyView(CorralCardSwap(ghost: ghost, since: swapAt, reduceMotion: Self.reduceMotion) {
            CorralCardView(
                model: model,
                pinned: state.pinned,
                focusRequest: focusRequest,
                onButton: { [weak self] button in
                    MainActor.assumeIsolated {
                        self?.send(CorralCardModel.intent(for: button, agentID: id))
                    }
                },
                onTask: { [weak self] text in
                    MainActor.assumeIsolated {
                        if let intent = model.fieldIntent(text, agentID: id) { self?.send(intent) }
                    }
                },
                onClose: { [weak self] in
                    MainActor.assumeIsolated { self?.dismiss() }
                },
                onPointerInside: { [weak self] inside in
                    MainActor.assumeIsolated { self?.swiftUICardHover(inside) }
                },
                step: model.step,
                onStep: { [weak self] delta in
                    MainActor.assumeIsolated {
                        let next = model.showing(model.stepped(from: model.shownIndex, by: delta))
                        self?.steps[id] = next.approval?.checkpointID
                        self?.render()
                    }
                }
            )
            .id(id)
        })
        let size = Self.measure(host.rootView)
        let target = frame(for: size, above: drop)
        let wasShowing = panel.isVisible && !closing ? shownID : nil
        closing = false
        shownID = id
        switch CorralCardMotion.plan(from: wasShowing, to: id, reduceMotion: Self.reduceMotion) {
        case .enter(let rise):
            // Fades in, rising from just below where it settles (`motion.enter`).
            panel.alphaValue = 0
            panel.setFrame(target.offsetBy(dx: 0, dy: -rise), display: true)
            if !panel.isVisible {
                panel.orderFrontRegardless()
            }
            onLog("card opened: \(agent.name)\(state.pinned ? " (pinned)" : "")")
            animate(CorralMotion.enter.duration) { panel in
                panel.animator().setFrame(target, display: true)
                panel.animator().alphaValue = 1
            }
        case .retarget(animated: true):
            // Glides to the other drop (`motion.retarget`); no second intent delay.
            animate(CorralMotion.retargetResponse) { panel in
                panel.animator().setFrame(target, display: true)
            }
        case .retarget(animated: false), .none, .exit:
            panel.alphaValue = 1
            panel.setFrame(target, display: true)
            if !panel.isVisible {
                panel.orderFrontRegardless()
                onLog("card opened: \(agent.name)\(state.pinned ? " (pinned)" : "")")
            }
        }
        if state.pinned, !panel.isKeyWindow {
            panel.makeKey()
            focusRequest += 1
            // Re-render once the window is key so the field takes the cursor.
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated { self?.render() }
            }
        }
    }

    /// Starts a crossfade if the card showing changes state or drop (`motion.swap`): the live card
    /// fades in while the state before fades out over it, so what's typed in the live card stays.
    private func crossfade(to model: CorralCardModel, drop id: String) {
        let key = CorralCardMotion.swapKey(drop: id, needsYou: model.approval != nil,
                                           failed: model.error != nil, done: model.answer != nil)
        let showing = panel.isVisible && !closing
        if showing, let before = swapKey, before != key, let old = swapModel {
            swapGhost = old
            swapAt = Date().timeIntervalSinceReferenceDate
            swapTimer?.invalidate()
            swapTimer = Timer.scheduledTimer(withTimeInterval: CorralMotion.swap.duration + 0.001,
                                             repeats: false) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.swapGhost = nil
                    self.render()
                }
            }
        }
        swapKey = key
        swapModel = model
    }

    /// Whether macOS's Reduce Motion is on: the card then fades without rising, and jumps between
    /// drops (docs/07 §7.2).
    static var reduceMotion: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    /// Runs `changes` on the panel's animator over `duration`, on the brand's ease-out.
    private func animate(_ duration: TimeInterval, _ changes: (CorralCardPanel) -> Void) {
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = CorralMotion.easeOutTiming
            changes(panel)
        }
    }

    /// Fades the card out (`motion.exit`, opacity only), then takes it off the screen. If it
    /// reopens while fading, the reopening wins.
    private func close() {
        closing = true
        shownID = nil
        // A card that opens again starts fresh, not crossfading from what it showed before.
        swapKey = nil
        swapModel = nil
        swapGhost = nil
        swapTimer?.invalidate()
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = CorralMotion.exit.duration
            context.timingFunction = CorralMotion.easeOutTiming
            panel.animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.closing else { return }
                self.closing = false
                self.panel.orderOut(nil)
                self.panel.alphaValue = 1
                self.onLog("card closed")
            }
        })
    }

    /// The size SwiftUI gives the card. Not `host.fittingSize`: the hosting view doesn't size its
    /// window (`sizingOptions = []`), and then it reports 0×0, which opened the card invisible
    /// (TP-HOVER-11).
    static func measure(_ view: AnyView) -> CGSize {
        NSHostingController(rootView: view).sizeThatFits(in: CGSize(width: 10_000, height: 10_000))
    }

    private func send(_ intent: CorralIntent) {
        onLog(Self.logLine(sent: intent))
        onIntent(intent)
    }

    /// What the log says about a sent intent: its kind, never its contents (a task's prompt, a
    /// deny note or edited arguments are what the user typed; TP-LOG-01).
    nonisolated static func logLine(sent intent: CorralIntent) -> String {
        let kind = String(describing: intent).prefix { $0 != "(" }
        return "card sent \(kind)"
    }

    /// Above the drop, centered on it and clamped to the screen, never covering the drop.
    private func frame(for size: CGSize, above drop: CGRect) -> CGRect {
        let screen = corralPanel.screen ?? CorralPanel.defaultScreen()
        let bounds = screen?.visibleFrame ?? .infinite
        var x = drop.midX - size.width / 2
        x = min(max(x, bounds.minX + 8), bounds.maxX - size.width - 8)
        let y = min(drop.maxY + 10, bounds.maxY - size.height - 8)
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    /// Drop `id`'s circle in screen coordinates, from the same layout the corral draws.
    private func dropFrame(_ id: String) -> CGRect? {
        let layout = CorralLayout.layout(rankedIDs: agents.map(\.id))
        guard let blob = layout.blobs.first(where: { $0.id == id }) else { return nil }
        let origin = corralPanel.frame.origin
        let height = corralPanel.frame.height
        let cx = origin.x + layout.pivot.x + blob.offset.x
        let cy = origin.y + height - (layout.pivot.y + blob.offset.y)
        return CGRect(x: cx - blob.radius, y: cy - blob.radius,
                      width: blob.radius * 2, height: blob.radius * 2)
    }

    private func name(of id: String) -> String {
        agents.first(where: { $0.id == id })?.name ?? id
    }

    // MARK: Hover sources

    private func swiftUICardHover(_ inside: Bool) {
        if inside { onLog("hover (SwiftUI): card") }
        guard hoverSource == .swiftUI else { return }
        state.pointer(overCard: inside, at: now)
        changed()
    }

    private func updatePolling() {
        pollTimer?.invalidate()
        pollTimer = nil
        polledDrop = nil
        polledCard = false
        guard hoverSource == .pointerPolling else { return }
        pollTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.poll() }
        }
    }

    private func poll() {
        let mouse = NSEvent.mouseLocation
        let drop = agents.first { agent in
            guard let frame = dropFrame(agent.id) else { return false }
            return hypot(mouse.x - frame.midX, mouse.y - frame.midY) <= frame.width / 2
        }?.id
        let onCard = panel.isVisible && panel.frame.contains(mouse)
        if drop != polledDrop {
            polledDrop = drop
            if let drop { onLog("hover (polling): \(name(of: drop))") }
            state.pointer(overDrop: drop, at: now)
            changed()
        }
        if onCard != polledCard {
            polledCard = onCard
            state.pointer(overCard: onCard, at: now)
            changed()
        }
    }

    // MARK: Closing on Esc and clicks elsewhere

    private func installMonitors() {
        // Clicks in other apps.
        if let global = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown],
                                                          handler: { [weak self] _ in
            MainActor.assumeIsolated { self?.clickedOutside(source: "another app") }
        }) {
            monitors.append(global)
        }
        // Esc, and clicks in Corral's own windows other than the card and the corral.
        if let local = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .keyDown],
                                                        handler: { [weak self] event in
            let isKey = event.type == .keyDown
            let isEsc = isKey && event.keyCode == 53
            let window = event.windowNumber
            let swallow = MainActor.assumeIsolated {
                self?.handleLocal(isKey: isKey, isEsc: isEsc, windowNumber: window) ?? false
            }
            return swallow ? nil : event
        }) {
            monitors.append(local)
        }
    }

    private func handleLocal(isKey: Bool, isEsc: Bool, windowNumber: Int) -> Bool {
        if isKey {
            guard isEsc, state.shown != nil else { return false }
            onLog("Esc")
            // Focus goes back to the drop first, so the corral stays up as the card closes.
            if let back = keyboardDrop { onKeyboardReturn(back) }
            dismiss()
            return true
        }
        if windowNumber != panel.windowNumber && windowNumber != corralPanel.windowNumber {
            clickedOutside(source: "another Corral window")
        }
        return false
    }

    private func clickedOutside(source: String) {
        guard state.shown != nil else { return }
        onLog("click in \(source): closing")
        dismiss()
    }
}
