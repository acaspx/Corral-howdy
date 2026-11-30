// CorralTalkMenu.swift
// The corral's right-click menu: which shortcut is held to talk (M6 item 4, ADR-018).

import SwiftUI

public struct CorralTalkMenu: View {
    let current: CorralTalkKey
    /// The shortcut is held by another app.
    let taken: Bool
    let onPick: (CorralTalkKey) -> Void

    public init(current: CorralTalkKey, taken: Bool, onPick: @escaping (CorralTalkKey) -> Void) {
        self.current = current
        self.taken = taken
        self.onPick = onPick
    }

    public var body: some View {
        Section("Hold to talk") {
            ForEach(CorralTalkKey.allCases, id: \.self) { key in
                Button {
                    onPick(key)
                } label: {
                    if key == current {
                        Label(key.title, systemImage: "checkmark")
                    } else {
                        Text(key.title)
                    }
                }
            }
            if taken {
                Text("\(current.title) is taken by another app. Pick another.")
            }
        }
    }
}
