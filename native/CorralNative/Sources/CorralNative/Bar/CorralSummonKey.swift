// CorralSummonKey.swift
// The prompt bar's summon shortcut (docs/07 §6.1, TP-BAR-09): ⌃⌥Space by default, changeable from
// the corral's right-click menu and remembered. Registered with Carbon's RegisterEventHotKey,
// which works while another app is in front and needs no Accessibility permission.

import Carbon.HIToolbox
import Foundation

/// The shortcut that opens and closes the prompt bar. A display preference, like `CorralLevel`.
public enum CorralSummonKey: String, CaseIterable, Sendable {
    case controlOptionSpace
    case controlOptionP
    case controlShiftSpace
    case off

    public static let defaultsKey = "corral.summonKey"

    /// The menu wording.
    public var title: String {
        switch self {
        case .controlOptionSpace: "⌃⌥Space"
        case .controlOptionP: "⌃⌥P"
        case .controlShiftSpace: "⌃⇧Space"
        case .off: "Off"
        }
    }

    /// The key and modifiers Carbon registers; nil for Off.
    public var carbon: (keyCode: UInt32, modifiers: UInt32)? {
        switch self {
        case .controlOptionSpace: (keyCode: UInt32(kVK_Space), modifiers: UInt32(controlKey | optionKey))
        case .controlOptionP: (keyCode: UInt32(kVK_ANSI_P), modifiers: UInt32(controlKey | optionKey))
        case .controlShiftSpace: (keyCode: UInt32(kVK_Space), modifiers: UInt32(controlKey | shiftKey))
        case .off: nil
        }
    }

    /// The saved choice, or ⌃⌥Space.
    public static func load(from defaults: UserDefaults = .standard) -> CorralSummonKey {
        defaults.string(forKey: defaultsKey).flatMap(CorralSummonKey.init(rawValue:)) ?? .controlOptionSpace
    }

    public func save(to defaults: UserDefaults = .standard) {
        defaults.set(rawValue, forKey: Self.defaultsKey)
    }
}

/// A registered shortcut: the summon key, or the talk key. Each registering replaces its own
/// shortcut; several can be live at once.
@MainActor
public final class CorralHotkey {
    /// Called on the main thread when the shortcut goes down.
    public var onFire: () -> Void
    /// Called on the main thread when it comes up (the talk key).
    public var onRelease: () -> Void = {}
    private var ref: EventHotKeyRef?
    private let id: UInt32

    /// Carbon's callback is a C function and can't capture, so it finds the shortcut by its ID.
    private static var live: [UInt32: Weak] = [:]
    private static var nextID: UInt32 = 1
    private static var handler: EventHandlerRef?
    private nonisolated static let signature: OSType = 0x434F_524C // "CORL"

    private final class Weak {
        weak var hotkey: CorralHotkey?
        init(_ hotkey: CorralHotkey) { self.hotkey = hotkey }
    }

    public init(onFire: @escaping () -> Void) {
        self.onFire = onFire
        id = Self.nextID
        Self.nextID += 1
    }

    /// Registers `key` in place of this one's current shortcut. False if another app holds it.
    @discardableResult
    public func register(_ key: CorralSummonKey) -> Bool {
        register(key.carbon, title: key.title)
    }

    /// Registers `key` in place of this one's current shortcut. False if another app holds it.
    @discardableResult
    public func register(_ key: CorralTalkKey) -> Bool {
        register(key.carbon, title: key.title)
    }

    private func register(_ keys: (keyCode: UInt32, modifiers: UInt32)?, title: String) -> Bool {
        unregister()
        guard let keys else { return true }
        Self.installHandler()
        var newRef: EventHotKeyRef?
        let hotKeyID = EventHotKeyID(signature: Self.signature, id: id)
        let status = RegisterEventHotKey(keys.keyCode, keys.modifiers, hotKeyID, GetApplicationEventTarget(), 0, &newRef)
        guard status == noErr, let newRef else {
            NSLog("CorralNative: couldn't register the shortcut %@ (%d)", title, status)
            return false
        }
        ref = newRef
        Self.live[id] = Weak(self)
        return true
    }

    public func unregister() {
        if let ref {
            // Nothing to do if it fails: the shortcut is going either way.
            _ = UnregisterEventHotKey(ref)
        }
        ref = nil
        Self.live[id] = nil
    }

    /// Stops listening (the app is quitting). The handler goes with the last shortcut.
    public func stop() {
        unregister()
        guard Self.live.isEmpty, let handler = Self.handler else { return }
        // Nothing to do if it fails: the app is quitting.
        _ = RemoveEventHandler(handler)
        Self.handler = nil
    }

    private static func installHandler() {
        guard handler == nil else { return }
        let specs = [
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed)),
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyReleased)),
        ]
        var installed: EventHandlerRef?
        let status = InstallEventHandler(GetApplicationEventTarget(), { _, event, _ in
            guard let event else { return OSStatus(eventNotHandledErr) }
            var hotKeyID = EventHotKeyID()
            let read = GetEventParameter(
                event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                nil, MemoryLayout<EventHotKeyID>.size, nil, &hotKeyID)
            guard read == noErr, hotKeyID.signature == CorralHotkey.signature else {
                return OSStatus(eventNotHandledErr)
            }
            let down = GetEventKind(event) == UInt32(kEventHotKeyPressed)
            let id = hotKeyID.id
            // Carbon delivers hot keys on the main run loop; hop explicitly all the same. The
            // main queue keeps a press before its release.
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let hotkey = CorralHotkey.live[id]?.hotkey else { return }
                    if down { hotkey.onFire() } else { hotkey.onRelease() }
                }
            }
            return noErr
        }, specs.count, specs, nil, &installed)
        if status == noErr {
            handler = installed
        } else {
            NSLog("CorralNative: couldn't listen for shortcuts (%d)", status)
        }
    }
}
