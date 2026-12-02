// CorralLinkedMenu.swift
// The corral's right-click menu, second part: linked apps (ADR-005, docs/07 §8.3). Consumer Muse
// and your dot can't take tasks from Corral, so they show as drops that open the app. Rust
// decides what's shown and checks every choice; this only lists them and reports the click.

import SwiftUI

/// What the linked-apps part of the menu shows. Pure, so it's testable without a menu.
public struct CorralLinkedMenuModel: Equatable, Sendable {
    public struct Item: Equatable, Sendable {
        public let title: String
        public let checked: Bool
        public let intent: CorralIntent

        public init(title: String, checked: Bool, intent: CorralIntent) {
            self.title = title
            self.checked = checked
            self.intent = intent
        }
    }

    /// The dot looks OpenAI publishes, as Rust names them (`corral_adapters::linked::DotLook`).
    public static let looks: [(id: String, title: String)] = [
        ("ring", "Ring"), ("felipe", "Felipe"), ("alfred", "Alfred"), ("iggy", "Iggy"), ("todd", "Todd"),
    ]

    /// "Muse", checked when its drop shows; choosing it toggles.
    public let muse: Item
    /// One per look, checked on yours; choosing one shows your dot in it.
    public let dotLooks: [Item]
    /// "Hide your dot", when it shows.
    public let hideDot: Item?
    /// Muse's status, when its drop shows: each status (checked on the one set), then "Clear
    /// status" when one is set (TP-LINK-08).
    public let museStatus: [Item]?
    /// Your dot's, the same way.
    public let dotStatus: [Item]?

    public init(links: CorralLinks) {
        muse = Item(title: "Muse", checked: links.muse,
                    intent: links.muse ? .hideLinked(id: "muse") : .showLinked(id: "muse", look: nil))
        dotLooks = Self.looks.map { look in
            Item(title: look.title, checked: links.dot == look.id,
                 intent: .showLinked(id: "dot", look: look.id))
        }
        hideDot = links.dot == nil ? nil
            : Item(title: "Hide your dot", checked: false, intent: .hideLinked(id: "dot"))
        museStatus = links.muse ? Self.statusItems(id: "muse", current: links.museStatus) : nil
        dotStatus = links.dot != nil ? Self.statusItems(id: "dot", current: links.dotStatus) : nil
    }

    private static func statusItems(id: String, current: CorralLinkedStatus?) -> [Item] {
        var items = CorralLinkedStatus.allCases.map { status in
            Item(title: status.title, checked: status == current,
                 intent: .setLinkedStatus(id: id, status: status.rawValue))
        }
        if current != nil {
            items.append(Item(title: "Clear status", checked: false, intent: .setLinkedStatus(id: id, status: nil)))
        }
        return items
    }
}

/// The menu items.
public struct CorralLinkedMenu: View {
    let model: CorralLinkedMenuModel
    let onIntent: (CorralIntent) -> Void

    public init(model: CorralLinkedMenuModel, onIntent: @escaping (CorralIntent) -> Void) {
        self.model = model
        self.onIntent = onIntent
    }

    public var body: some View {
        Section("Linked apps") {
            item(model.muse)
            if let statuses = model.museStatus {
                statusMenu("Muse's status", statuses)
            }
            Menu("Your dot") {
                ForEach(model.dotLooks, id: \.title) { item($0) }
                if let hide = model.hideDot {
                    Divider()
                    item(hide)
                }
            }
            if let statuses = model.dotStatus {
                statusMenu("Your dot's status", statuses)
            }
        }
    }

    /// The statuses, then "Clear status" after a divider when one is set.
    private func statusMenu(_ title: String, _ items: [CorralLinkedMenuModel.Item]) -> some View {
        Menu(title) {
            ForEach(Array(items.prefix(CorralLinkedStatus.allCases.count)), id: \.title) { item($0) }
            if items.count > CorralLinkedStatus.allCases.count, let clear = items.last {
                Divider()
                item(clear)
            }
        }
    }

    private func item(_ item: CorralLinkedMenuModel.Item) -> some View {
        Button {
            onIntent(item.intent)
        } label: {
            if item.checked {
                Label(item.title, systemImage: "checkmark")
            } else {
                Text(item.title)
            }
        }
    }
}
