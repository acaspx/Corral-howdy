// CorralBridge.swift
// The narrow C ABI between the Rust core and CorralNative (ADR-001, docs/01 §2).
//
//   Rust → Swift   corral_native_abi_version, corral_native_start, corral_native_set_roster,
//                  corral_native_notify, corral_native_authenticate, corral_native_prompt_bar,
//                  corral_native_stop
//   Swift → Rust   one callback: (pointer, length) of a JSON intent (Fixtures/bridge/intent-*-v1.json)
//
// Notifications and Touch ID need a real app bundle: UNUserNotificationCenter refuses to work
// for a bare executable, so they only work from the packaged Corral.app.
//
// Rules for every entry point:
//   - Main thread only. Called from any other thread it returns `notMainThread` and does nothing;
//     it never hops threads on Rust's behalf, so ordering stays Rust's job.
//   - Returns a status code; never traps on bad input (TP-BRIDGE-03). Payloads are JSON bytes,
//     so the ABI carries no Swift or Rust types and needs no shared headers.
//   - The intent callback's bytes are only valid during the call; Rust copies them.
//   - Swift reports what the user did. It never decides anything (AGENTS.md rule 3).

import AppKit
import LocalAuthentication
import SwiftUI
import UserNotifications

/// `void (*)(const uint8_t *bytes, intptr_t len)`
public typealias CorralIntentCallback = @convention(c) (UnsafePointer<UInt8>?, Int) -> Void

/// Status codes returned across the ABI. Rust mirrors these in `bridge::Status`.
/// `Error` so a refusal can travel in a `Result` inside Swift.
public enum CorralBridgeStatus: Int32, Error, Sendable {
    case ok = 0
    case notMainThread = 1
    case alreadyStarted = 2
    case notStarted = 3
    case rejected = 4
    case nullArgument = 5
}

/// Bump when any signature or payload above changes. Rust refuses to start on a mismatch.
public let corralNativeABIVersion: UInt32 = 4

@MainActor
final class CorralBridgeModel: ObservableObject {
    @Published var agents: [CorralAgentToken] = []
    @Published var hiddenCount = 0
    /// Which linked apps show, from Rust, for the right-click menu.
    @Published var links = CorralLinks(muse: false, dot: nil)
    /// Where the corral sits; the user's choice, remembered across launches.
    @Published var level = CorralLevel.load()
    /// Which display it's on; the user's choice, remembered across launches (TP-PLACE-02).
    @Published var display = CorralDisplayChoice.load()
    /// The Mac's displays, menu bar first, for the right-click menu; read again when they change.
    @Published var displays: [CorralDisplay] = []
    /// The prompt bar's shortcut; the user's choice, remembered across launches.
    @Published var summonKey = CorralSummonKey.load()
    /// Bumped to put keyboard focus on a drop (TP-A11Y-01).
    @Published var focus = CorralFocusRequest()
    /// Another app holds it, so it does nothing: the menu says so.
    @Published var summonKeyTaken = false
    /// The shortcut held to talk; the user's choice, remembered across launches.
    @Published var talkKey = CorralTalkKey.load()
    /// Another app holds it.
    @Published var talkKeyTaken = false
    /// When each drop's trace column last began to fold, so the drop settles as it lands.
    @Published var folds: [String: TimeInterval] = [:]
}

struct CorralBridgeRoot: View {
    @ObservedObject var model: CorralBridgeModel
    var body: some View {
        CorralGlassView(agents: model.agents, hiddenCount: model.hiddenCount, onIntent: { intent in
            MainActor.assumeIsolated {
                // A click on a drop opens its card here; the card's buttons and field talk to Rust.
                // A double-click on the background opens the prompt bar, which talks to Rust.
                switch intent {
                case .openAgent(let id): CorralBridge.cards?.dropClicked(id)
                case .summonPromptBar: CorralBridge.bar?.open()
                default: CorralBridge.emit(intent)
                }
            }
        }, onHoverDrop: { id, inside in
            MainActor.assumeIsolated { CorralBridge.cards?.swiftUIHover(drop: id, inside: inside) }
        }, onSelectionChange: { ids in
            MainActor.assumeIsolated { CorralBridge.bar?.setSelection(ids) }
        }, onDragUp: { id in
            MainActor.assumeIsolated {
                CorralBridge.bar?.open(naming: CorralBridge.model.agents.first(where: { $0.id == id })?.name)
            }
        }, focusRequest: model.focus, folds: model.folds, onKeyboard: { move in
            MainActor.assumeIsolated { CorralBridge.keyboard(move) }
        })
        .contextMenu {
            CorralLevelMenu(current: model.level) { level in
                MainActor.assumeIsolated { CorralBridge.setLevel(level) }
            }
            CorralDisplayMenu(model: CorralDisplayMenuModel(choice: model.display, displays: model.displays)) { choice in
                MainActor.assumeIsolated { CorralBridge.setDisplay(choice) }
            }
            CorralSummonMenu(current: model.summonKey, taken: model.summonKeyTaken) { key in
                MainActor.assumeIsolated { CorralBridge.setSummonKey(key) }
            }
            CorralTalkMenu(current: model.talkKey, taken: model.talkKeyTaken) { key in
                MainActor.assumeIsolated { CorralBridge.setTalkKey(key) }
            }
            CorralLinkedMenu(model: CorralLinkedMenuModel(links: model.links)) { intent in
                MainActor.assumeIsolated { CorralBridge.emit(intent) }
            }
            CorralStopAllMenu(agents: model.agents) { intent in
                MainActor.assumeIsolated { CorralBridge.emit(intent) }
            }
        }
    }
}

@MainActor
enum CorralBridge {
    static var panel: CorralPanel?
    /// Each drop's card (SK-6): hover, pin, the task field and the buttons.
    static var cards: CorralCardController?
    /// The prompt bar's window (docs/07 §6.1).
    static var bar: CorralPromptBarController?
    /// The shortcut that opens it.
    static var hotkey: CorralHotkey?
    /// The shortcut held to talk (ADR-018).
    static var talkHotkey: CorralHotkey?
    /// The trace tree above the corral (docs/07 §8.3).
    static var trace: CorralTraceController?
    /// The latest trace tree from Rust.
    static var latestTrace = CorralTrace.empty

    /// Redraws the trace tree over the corral as it is now.
    static func showTrace() {
        trace?.update(trace: latestTrace, rankedIDs: model.agents.map(\.id), barFrame: bar?.shownFrame)
    }
    static var callback: CorralIntentCallback?
    /// Rust has sent a roster since the corral started: Shortcuts' actions wait for it.
    static var hasRoster = false
    static let model = CorralBridgeModel()
    /// The prompt bar's state: Rust's latest answer (docs/07 §6.1).
    static let promptBar = CorralPromptBar()
    private static var screenObserver: NSObjectProtocol?
    private static var keyObserver: NSObjectProtocol?
    private static let notificationDelegate = CorralNotificationDelegate()
    /// The Touch ID prompt that's up, if any. A second request is refused rather than queued.
    private static var authContext: LAContext?

    static func start(_ callback: CorralIntentCallback) -> CorralBridgeStatus {
        guard panel == nil else { return .alreadyStarted }
        self.callback = callback
        // Shortcuts' phrases name the corral's agents; this also keeps the actions linked in.
        CorralShortcuts.updateAppShortcutParameters()
        let panel = CorralPanel(rootView: CorralBridgeRoot(model: model), level: model.level)
        self.panel = panel
        cards = CorralCardController(corralPanel: panel) { intent in
            MainActor.assumeIsolated { CorralBridge.emit(intent) }
        }
        cards?.onLog = { CorralLog.note($0) }
        bar = CorralPromptBarController(corralPanel: panel, answer: promptBar, onIntent: { intent in
            MainActor.assumeIsolated { CorralBridge.emit(intent) }
        }, onOpen: {
            MainActor.assumeIsolated { CorralBridge.cards?.dismiss() }
        })
        bar?.onToCorral = {
            MainActor.assumeIsolated { CorralBridge.focusCorral() }
        }
        cards?.onKeyboardReturn = { id in
            MainActor.assumeIsolated { CorralBridge.focusCorral(on: id) }
        }
        cards?.onDismiss = {
            MainActor.assumeIsolated { CorralBridge.applyLevel() }
        }
        cards?.onShown = { id in
            // The other trace columns fade to 28% while a card is open (docs/07 §7.2).
            MainActor.assumeIsolated { CorralBridge.trace?.focus(id) }
        }
        bar?.onShown = { _ in
            MainActor.assumeIsolated {
                CorralBridge.applyLevel()
                CorralBridge.showTrace()
            }
        }
        trace = CorralTraceController(corralPanel: panel) { intent in
            MainActor.assumeIsolated { CorralBridge.emit(intent) }
        }
        trace?.onFold = { id, at in
            MainActor.assumeIsolated {
                // Only drops in the corral: the map never outgrows the roster.
                let shown = Set(CorralBridge.model.agents.map(\.id))
                var folds = CorralBridge.model.folds.filter { shown.contains($0.key) }
                if shown.contains(id) { folds[id] = at }
                CorralBridge.model.folds = folds
            }
        }
        hotkey = CorralHotkey {
            MainActor.assumeIsolated { CorralBridge.bar?.summon() }
        }
        model.summonKeyTaken = !(hotkey?.register(model.summonKey) ?? true)
        let talk = CorralHotkey {
            MainActor.assumeIsolated { CorralBridge.bar?.talkKeyDown() }
        }
        talk.onRelease = {
            MainActor.assumeIsolated { CorralBridge.bar?.talkKeyUp() }
        }
        talkHotkey = talk
        model.talkKeyTaken = !talk.register(model.talkKey)
        place()
        panel.orderFrontRegardless()
        // Displays plugged in, unplugged or rearranged: put the corral back at the bottom centre of
        // its display, which may now be another one (TP-PLACE-07).
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { CorralBridge.place() }
        }
        // The corral stays up while the keyboard is in it, then goes back (TP-A11Y-02).
        keyObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: panel, queue: .main) { _ in
            MainActor.assumeIsolated { CorralBridge.applyLevel() }
        }
        // The delegate is set at launch so a click on a notification that launched the app is seen.
        // UNUserNotificationCenter traps in a bare executable, so it's only touched inside a .app.
        if inAppBundle {
            let center = UNUserNotificationCenter.current()
            center.delegate = notificationDelegate
            center.setNotificationCategories(Set(CorralNotificationRequest.allCategoryActionSets.map(category)))
        }
        return .ok
    }

    /// UNUserNotificationCenter traps outside a real .app on disk. An Info.plist embedded in a
    /// bare binary (Tauri does that in dev) gives a bundle identifier but isn't enough.
    static var inAppBundle: Bool {
        Bundle.main.bundleURL.pathExtension == "app" && Bundle.main.bundleIdentifier != nil
    }

    private static func category(_ actions: [CorralNotificationRequest.Action]) -> UNNotificationCategory {
        let buttons = actions.map { action -> UNNotificationAction in
            switch action {
            // Approve from a notification still needs the Mac unlocked; Rust adds Touch ID on top
            // for critical risks, and never offers inline Approve for high or critical.
            case .approve: UNNotificationAction(identifier: "corral.approve", title: "Approve", options: [.authenticationRequired])
            case .deny: UNNotificationAction(identifier: "corral.deny", title: "Deny", options: [.destructive])
            case .open: UNNotificationAction(identifier: "corral.open", title: "Open", options: [.foreground])
            }
        }
        return UNNotificationCategory(identifier: CorralNotificationRequest.categoryID(for: actions),
                                      actions: buttons, intentIdentifiers: [], options: [.customDismissAction])
    }

    static func notify(_ data: Data) -> CorralBridgeStatus {
        guard panel != nil else { return .notStarted }
        guard inAppBundle else { return .rejected }
        let request: CorralNotificationRequest
        switch CorralNotificationRequest.decode(data) {
        case .failure(let error):
            NSLog("CorralNative: notification rejected (%@)", String(describing: error))
            return .rejected
        case .success(let r): request = r
        }
        // Completion-handler APIs. The closures are explicitly @Sendable: without that, Swift 6
        // infers them main-actor isolated and traps when the system calls them on its own queue.
        // They carry only Sendable values and hop to the main thread before emitting.
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert, .sound]) { @Sendable granted, error in
            guard granted, error == nil else {
                CorralBridge.onMain { CorralBridge.emitNotificationFailed(request.checkpoint, .notAuthorized) }
                return
            }
            let content = UNMutableNotificationContent()
            content.title = request.title
            content.body = request.body
            content.sound = .default
            content.categoryIdentifier = CorralNotificationRequest.categoryID(for: request.actions)
            content.userInfo = ["checkpoint": request.checkpoint, "nonce": request.nonce]
            let note = UNNotificationRequest(identifier: "corral.checkpoint.\(request.checkpoint)", content: content, trigger: nil)
            UNUserNotificationCenter.current().add(note) { @Sendable error in
                guard let error else { return }
                NSLog("CorralNative: notification failed (%@)", String(describing: error))
                CorralBridge.onMain { CorralBridge.emitNotificationFailed(request.checkpoint, .failed) }
            }
        }
        return .ok
    }

    static func authenticate(_ data: Data) -> CorralBridgeStatus {
        guard panel != nil else { return .notStarted }
        guard authContext == nil else { return .rejected }
        let request: CorralAuthRequest
        switch CorralAuthRequest.decode(data) {
        case .failure(let error):
            NSLog("CorralNative: Touch ID request rejected (%@)", String(describing: error))
            return .rejected
        case .success(let r): request = r
        }
        let context = LAContext()
        context.localizedFallbackTitle = ""          // with Touch ID: no "Enter Password" button
        var error: NSError?
        // Touch ID when it can be used. When it can't (no sensor, a closed laptop, none enrolled,
        // locked out), macOS asks for the login password in its own prompt instead (decided
        // 2026-11-18). With neither, Rust is told `unavailable` and the checkpoint waits.
        let policy: LAPolicy
        if context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) {
            policy = .deviceOwnerAuthenticationWithBiometrics
        } else if context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) {
            policy = .deviceOwnerAuthentication
        } else {
            emit(data: CorralIntentWire.encodeAuthResult(request: request.request, outcome: .unavailable))
            return .ok
        }
        authContext = context                        // kept alive until the reply
        context.evaluatePolicy(policy, localizedReason: request.reason) { @Sendable success, error in
            let outcome = success ? CorralAuthOutcome.ok : CorralBridge.outcome(for: error)
            CorralBridge.onMain {
                CorralBridge.authContext = nil
                CorralBridge.emit(data: CorralIntentWire.encodeAuthResult(request: request.request, outcome: outcome))
            }
        }
        return .ok
    }

    nonisolated static func outcome(for error: (any Error)?) -> CorralAuthOutcome {
        guard let error = error as? LAError else { return .failed }
        switch error.code {
        case .userCancel, .systemCancel, .appCancel, .userFallback: return .cancelled
        case .biometryNotAvailable, .biometryNotEnrolled, .passcodeNotSet: return .unavailable
        default: return .failed
        }
    }

    /// Runs `work` on the main thread from a system callback on any queue.
    nonisolated static func onMain(_ work: @escaping @MainActor @Sendable () -> Void) {
        DispatchQueue.main.async { MainActor.assumeIsolated { work() } }
    }

    static func emitNotificationAction(checkpoint: String, nonce: String, action: CorralNotificationResponse) {
        emit(data: CorralIntentWire.encodeNotificationAction(checkpoint: checkpoint, nonce: nonce, action: action))
    }

    static func emitNotificationFailed(_ checkpoint: String, _ reason: CorralNotificationFailure) {
        emit(data: CorralIntentWire.encodeNotificationFailed(checkpoint: checkpoint, reason: reason))
    }

    static func setRoster(_ data: Data) -> CorralBridgeStatus {
        guard panel != nil else { return .notStarted }
        switch CorralRoster.decode(data) {
        case .failure(let error):
            NSLog("CorralNative: roster rejected (%@); keeping the previous one", String(describing: error))
            return .rejected
        case .success(let roster):
            hasRoster = true
            model.agents = roster.agents
            bar?.voice.use(names: roster.agents.map(\.name))
            model.hiddenCount = roster.hiddenCount
            model.links = roster.links
            place()
            cards?.update(agents: roster.agents, cards: roster.cards)
            latestTrace = roster.trace
            showTrace()
            return .ok
        }
    }

    /// Rust's answer for the prompt bar. An answer for an older edit is dropped, not an error.
    static func setPromptBar(_ data: Data) -> CorralBridgeStatus {
        guard panel != nil else { return .notStarted }
        switch CorralPromptBarSnapshot.decode(data) {
        case .failure(let error):
            NSLog("CorralNative: prompt bar answer rejected (%@)", String(describing: error))
            return .rejected
        case .success(let answer):
            if promptBar.receive(answer) { bar?.received(answer.outcome) }
            return .ok
        }
    }

    /// Rust's answer to what push-to-talk heard: words for the bar, or what a command did.
    static func voiceAnswer(_ data: Data) -> CorralBridgeStatus {
        guard panel != nil else { return .notStarted }
        guard let answer = CorralVoiceAnswer.decode(data) else {
            NSLog("CorralNative: voice answer rejected")
            return .rejected
        }
        bar?.voiceAnswered(answer)
        return .ok
    }

    /// The user picked where the corral sits.
    static func setLevel(_ level: CorralLevel) {
        model.level = level
        level.save()
        applyLevel()
        showTrace()
    }

    /// The user's level, or above app windows while the prompt bar is open or the keyboard is in
    /// the corral or a card it opened (docs/07 §5, §10).
    static func applyLevel() {
        let raised = (bar?.isOpen ?? false) || (panel?.isKeyWindow ?? false)
            || (cards?.openedFromKeyboard ?? false)
        panel?.apply(level: raised ? model.level.whileBarOpen : model.level)
    }

    /// The user picked which display the corral is on (TP-PLACE-02).
    static func setDisplay(_ choice: CorralDisplayChoice) {
        model.display = choice
        choice.save()
        place()
    }

    /// The user picked the prompt bar's shortcut.
    static func setSummonKey(_ key: CorralSummonKey) {
        model.summonKey = key
        key.save()
        model.summonKeyTaken = !(hotkey?.register(key) ?? true)
    }

    /// The user picked the shortcut held to talk.
    static func setTalkKey(_ key: CorralTalkKey) {
        model.talkKey = key
        key.save()
        model.talkKeyTaken = !(talkHotkey?.register(key) ?? true)
    }

    static func stop() -> CorralBridgeStatus {
        guard let panel else { return .notStarted }
        cards?.stop()
        cards = nil
        bar?.stop()
        bar = nil
        hotkey?.stop()
        hotkey = nil
        talkHotkey?.stop()
        talkHotkey = nil
        trace?.stop()
        trace = nil
        panel.orderOut(nil)
        self.panel = nil
        hasRoster = false
        callback = nil
        if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) }
        screenObserver = nil
        if let keyObserver { NotificationCenter.default.removeObserver(keyObserver) }
        keyObserver = nil
        return .ok
    }

    /// The corral takes keyboard focus, on drop `id` or the most used (docs/07 §10, TP-A11Y-02).
    static func focusCorral(on id: String? = nil) {
        guard let panel else { return }
        panel.apply(level: model.level.whileBarOpen)
        panel.makeKey()
        model.focus = CorralFocusRequest(id: id, count: model.focus.count &+ 1)
    }

    /// Space or Return on a focused drop pins its card; ↑ or Esc goes back to the prompt bar.
    static func keyboard(_ move: CorralKeyboard.Move) {
        switch move {
        case .open(let id):
            // The card opens where the bar is, so the bar closes, keeping its text.
            bar?.close()
            cards?.dropClicked(id, fromKeyboard: true)
        case .toBar: bar?.open()
        case .focus, .none: break
        }
    }

    static func emit(_ intent: CorralIntent) {
        emit(data: CorralIntentWire.encode(intent))
    }

    static func emit(data: Data?) {
        guard let callback, let data else { return }
        data.withUnsafeBytes { raw in
            callback(raw.bindMemory(to: UInt8.self).baseAddress, raw.count)
        }
    }

    /// Puts the corral at the bottom centre of its display: the pinned one while it's connected,
    /// otherwise the one with the menu bar (TP-PLACE-02, 07). Its card, trace tree and prompt bar
    /// follow the panel's screen: when the corral moves to another display, an open card and the
    /// prompt bar close (a waiting checkpoint stays on its drop), and the trace tree moves with it.
    static func place() {
        model.displays = CorralDisplay.connected()
        let screen = CorralDisplay.screen(for: model.display)
        let moved = panel?.screen != nil && panel?.screen != screen
        panel?.place(canvas: CorralLayout.layout(rankedIDs: model.agents.map(\.id)).canvas, on: screen)
        if moved {
            cards?.dismiss()
            bar?.close()
            showTrace()
        }
    }
}

// MARK: C entry points

/// Copies `count` bytes from Rust, refusing null pointers and anything over `limit` before copying.
private func borrowed(_ bytes: UnsafePointer<UInt8>?, _ count: Int, limit: Int) -> Result<Data, CorralBridgeStatus> {
    guard let bytes, count >= 0 else { return .failure(.nullArgument) }
    guard count <= limit else { return .failure(.rejected) }
    return .success(Data(bytes: bytes, count: count))
}

@_cdecl("corral_native_abi_version")
public func corral_native_abi_version() -> UInt32 { corralNativeABIVersion }

@_cdecl("corral_native_start")
public func corral_native_start(_ callback: CorralIntentCallback?) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    guard let callback else { return CorralBridgeStatus.nullArgument.rawValue }
    return MainActor.assumeIsolated { CorralBridge.start(callback).rawValue }
}

@_cdecl("corral_native_set_roster")
public func corral_native_set_roster(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    switch borrowed(bytes, count, limit: CorralRoster.maxBytes) {
    case .failure(let status): return status.rawValue
    case .success(let data): return MainActor.assumeIsolated { CorralBridge.setRoster(data).rawValue }
    }
}

@_cdecl("corral_native_notify")
public func corral_native_notify(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    switch borrowed(bytes, count, limit: CorralNotificationRequest.maxBytes) {
    case .failure(let status): return status.rawValue
    case .success(let data): return MainActor.assumeIsolated { CorralBridge.notify(data).rawValue }
    }
}

@_cdecl("corral_native_authenticate")
public func corral_native_authenticate(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    switch borrowed(bytes, count, limit: CorralAuthRequest.maxBytes) {
    case .failure(let status): return status.rawValue
    case .success(let data): return MainActor.assumeIsolated { CorralBridge.authenticate(data).rawValue }
    }
}

@_cdecl("corral_native_prompt_bar")
public func corral_native_prompt_bar(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    switch borrowed(bytes, count, limit: CorralPromptBarSnapshot.maxBytes) {
    case .failure(let status): return status.rawValue
    case .success(let data): return MainActor.assumeIsolated { CorralBridge.setPromptBar(data).rawValue }
    }
}

@_cdecl("corral_native_voice_answer")
public func corral_native_voice_answer(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    switch borrowed(bytes, count, limit: CorralVoiceAnswer.maxBytes) {
    case .failure(let status): return status.rawValue
    case .success(let data): return MainActor.assumeIsolated { CorralBridge.voiceAnswer(data).rawValue }
    }
}

@_cdecl("corral_native_stop")
public func corral_native_stop() -> Int32 {
    guard Thread.isMainThread else { return CorralBridgeStatus.notMainThread.rawValue }
    return MainActor.assumeIsolated { CorralBridge.stop().rawValue }
}

// MARK: Notification responses

/// Receives the user's click on a Corral notification and reports it to Rust. Holds no state.
final class CorralNotificationDelegate: NSObject, UNUserNotificationCenterDelegate {
    /// Show checkpoint notifications even while Corral is the active app.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            didReceive response: UNNotificationResponse) async {
        let info = response.notification.request.content.userInfo
        // Only Corral's own notifications carry these; anything else is ignored.
        guard let checkpoint = info["checkpoint"] as? String, CorralRoster.isValidID(checkpoint),
              let nonce = info["nonce"] as? String, CorralRoster.isValidID(nonce),
              let action = CorralNotificationResponse.action(for: response.actionIdentifier) else { return }
        await MainActor.run {
            // Open shows the card the core already sent for that checkpoint; Rust decides the rest.
            if action == .open { CorralBridge.cards?.openCard(forCheckpoint: checkpoint) }
            CorralBridge.emitNotificationAction(checkpoint: checkpoint, nonce: nonce, action: action)
        }
    }
}
