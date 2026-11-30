// CorralTalkKey.swift
// The hold-to-talk shortcut (M6 item 4, ADR-018): hold it to talk, from any app, with the bar
// open or closed; let go to hand the words to Rust. ⌃⌥V by default, changeable from the corral's
// right-click menu and remembered. Registered with Carbon's RegisterEventHotKey, like the summon
// shortcut: it works while another app is in front and needs no Accessibility permission.

import Carbon.HIToolbox
import Foundation

/// The shortcut held to talk. A preference, like `CorralSummonKey`; never one of its keys.
public enum CorralTalkKey: String, CaseIterable, Sendable {
    case controlOptionV
    case controlOptionM
    case controlShiftV
    case off

    public static let defaultsKey = "corral.talkKey"

    /// The menu wording.
    public var title: String {
        switch self {
        case .controlOptionV: "⌃⌥V"
        case .controlOptionM: "⌃⌥M"
        case .controlShiftV: "⌃⇧V"
        case .off: "Off"
        }
    }

    /// The key and modifiers Carbon registers; nil for Off.
    public var carbon: (keyCode: UInt32, modifiers: UInt32)? {
        switch self {
        case .controlOptionV: (keyCode: UInt32(kVK_ANSI_V), modifiers: UInt32(controlKey | optionKey))
        case .controlOptionM: (keyCode: UInt32(kVK_ANSI_M), modifiers: UInt32(controlKey | optionKey))
        case .controlShiftV: (keyCode: UInt32(kVK_ANSI_V), modifiers: UInt32(controlKey | shiftKey))
        case .off: nil
        }
    }

    /// The saved choice, or ⌃⌥V.
    public static func load(from defaults: UserDefaults = .standard) -> CorralTalkKey {
        defaults.string(forKey: defaultsKey).flatMap(CorralTalkKey.init(rawValue:)) ?? .controlOptionV
    }

    public func save(to defaults: UserDefaults = .standard) {
        defaults.set(rawValue, forKey: Self.defaultsKey)
    }
}
