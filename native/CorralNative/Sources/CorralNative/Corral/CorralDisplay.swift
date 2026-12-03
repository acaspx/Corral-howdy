// CorralDisplay.swift
// Which display the corral lives on (M7 item 1; docs/07 §4, decided 2026-12-02). By default it
// follows the display with the menu bar; from its right-click menu the user can pin it to a
// display. A pinned display that's unplugged sends it to the menu bar's display until it's back.
// Like the level, a display preference only: it lives here, not in the core.

import AppKit
import CoreGraphics
import SwiftUI

/// A display, by the ID macOS keeps for it across launches (its UUID) and the name it shows.
public struct CorralDisplay: Equatable, Hashable, Sendable, Codable {
    /// The display's UUID; the longest kept.
    static let maxIDLength = 64
    /// The longest name kept; a longer one is cut.
    static let maxNameLength = 80

    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }

    /// The Mac's displays, the one with the menu bar first (`NSScreen.screens` order).
    @MainActor
    public static func connected() -> [CorralDisplay] {
        NSScreen.screens.compactMap(display(of:))
    }

    /// The screen the corral goes on for `choice`: the pinned display while it's connected,
    /// otherwise the one with the menu bar.
    @MainActor
    public static func screen(for choice: CorralDisplayChoice) -> NSScreen? {
        let screens = NSScreen.screens
        if case .pinned(let pinned) = choice,
           let screen = screens.first(where: { display(of: $0)?.id == pinned.id }) {
            return screen
        }
        return CorralPanel.defaultScreen()
    }

    @MainActor
    static func display(of screen: NSScreen) -> CorralDisplay? {
        let key = NSDeviceDescriptionKey("NSScreenNumber")
        guard let number = screen.deviceDescription[key] as? NSNumber,
              let uuid = CGDisplayCreateUUIDFromDisplayID(number.uint32Value)?.takeRetainedValue()
        else { return nil }
        let id = (CFUUIDCreateString(nil, uuid) as String?) ?? ""
        guard !id.isEmpty, id.count <= maxIDLength else { return nil }
        let name = String(screen.localizedName.prefix(maxNameLength))
        return CorralDisplay(id: id, name: name.isEmpty ? "Display" : name)
    }
}

/// Where the user wants the corral: following the menu bar, or pinned to a display.
public enum CorralDisplayChoice: Equatable, Hashable, Sendable {
    case followMenuBar
    case pinned(CorralDisplay)

    public static let defaultsKey = "corral.display"

    /// The display to use among `displays` (menu bar first): the pinned one while it's there,
    /// otherwise the first.
    public func resolve(among displays: [CorralDisplay]) -> CorralDisplay? {
        if case .pinned(let pinned) = self, let found = displays.first(where: { $0.id == pinned.id }) {
            return found
        }
        return displays.first
    }

    private struct Saved: Decodable {
        let id: String
        let name: String
        init(from decoder: Decoder) throws {
            try rejectUnknownKeys(decoder, allowed: ["id", "name"])
            let c = try decoder.container(keyedBy: AnyKey.self)
            id = try c.decode(String.self, forKey: AnyKey("id"))
            name = try c.decode(String.self, forKey: AnyKey("name"))
        }
    }

    /// The saved choice. Nothing saved, or anything damaged, is following the menu bar.
    public static func load(from defaults: UserDefaults = .standard) -> CorralDisplayChoice {
        guard let text = defaults.string(forKey: defaultsKey),
              let saved = try? JSONDecoder().decode(Saved.self, from: Data(text.utf8)),
              !saved.id.isEmpty, saved.id.count <= CorralDisplay.maxIDLength,
              saved.name.count <= CorralDisplay.maxNameLength else { return .followMenuBar }
        return .pinned(CorralDisplay(id: saved.id, name: saved.name))
    }

    public func save(to defaults: UserDefaults = .standard) {
        switch self {
        case .followMenuBar:
            defaults.removeObject(forKey: Self.defaultsKey)
        case .pinned(let display):
            guard let data = try? JSONEncoder().encode(display),
                  let text = String(data: data, encoding: .utf8) else { return }
            defaults.set(text, forKey: Self.defaultsKey)
        }
    }
}

/// The right-click menu's display section: follow the menu bar, then each display, checked on the
/// choice. A pinned display that's unplugged stays listed, checked, so the pin can be undone.
public struct CorralDisplayMenuModel: Equatable, Sendable {
    public struct Item: Equatable, Sendable {
        public let title: String
        public let checked: Bool
        public let choice: CorralDisplayChoice
    }

    public let items: [Item]
    /// Whether there's anything to choose: more than one display, or a pin to undo.
    public let shows: Bool

    public init(choice: CorralDisplayChoice, displays: [CorralDisplay]) {
        var items = [Item(title: "Follow the menu bar", checked: choice == .followMenuBar, choice: .followMenuBar)]
        var seen: [String: Int] = [:]
        for display in displays {
            let n = (seen[display.name] ?? 0) + 1
            seen[display.name] = n
            let title = n == 1 ? display.name : "\(display.name) (\(n))"
            let checked: Bool
            if case .pinned(let pinned) = choice { checked = pinned.id == display.id } else { checked = false }
            items.append(Item(title: title, checked: checked, choice: .pinned(display)))
        }
        var unplugged = false
        if case .pinned(let pinned) = choice, !displays.contains(where: { $0.id == pinned.id }) {
            items.append(Item(title: "\(pinned.name) (not connected)", checked: true, choice: choice))
            unplugged = true
        }
        self.items = items
        self.shows = displays.count > 1 || unplugged
    }
}

/// The display section of the corral's right-click menu.
public struct CorralDisplayMenu: View {
    let model: CorralDisplayMenuModel
    let onPick: (CorralDisplayChoice) -> Void

    public init(model: CorralDisplayMenuModel, onPick: @escaping (CorralDisplayChoice) -> Void) {
        self.model = model
        self.onPick = onPick
    }

    public var body: some View {
        if model.shows {
            Section("Show the corral on") {
                ForEach(Array(model.items.enumerated()), id: \.offset) { _, item in
                    Button {
                        onPick(item.choice)
                    } label: {
                        if item.checked {
                            Label(item.title, systemImage: "checkmark")
                        } else {
                            Text(item.title)
                        }
                    }
                }
            }
        }
    }
}
