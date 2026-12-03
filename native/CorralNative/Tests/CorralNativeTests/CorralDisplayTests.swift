// CorralDisplayTests.swift: which display the corral lives on (M7 item 1; docs/07 §4, decided
// 2026-12-02). By default it follows the display with the menu bar; from its right-click menu the
// user can pin it to a display. A pinned display that's unplugged sends it to the menu bar's
// display until it's back. A display preference only, saved like the level.
import AppKit
import Foundation
import Testing
@testable import CorralNative

private let laptop = CorralDisplay(id: "37D8832A-2D66-02CA-B9F7-8F30A301B230", name: "Built-in Retina Display")
private let studio = CorralDisplay(id: "9C5E1A44-0B1F-4C1B-8D6E-2A7F3C9B5E10", name: "Studio Display")

private func defaults() -> UserDefaults {
    let name = "corral.tests.display.\(UUID().uuidString)"
    let d = UserDefaults(suiteName: name)!
    d.removePersistentDomain(forName: name)
    return d
}

@Test("TP-PLACE-02 by default the corral follows the display with the menu bar")
func followsTheMenuBar() {
    #expect(CorralDisplayChoice.followMenuBar.resolve(among: [laptop, studio]) == laptop)
    #expect(CorralDisplayChoice.followMenuBar.resolve(among: [studio, laptop]) == studio,
            "the menu bar moved to the Studio Display")
    #expect(CorralDisplayChoice.followMenuBar.resolve(among: []) == nil)
}

@Test("TP-PLACE-02 pinned to a display, the corral stays there")
func honorsThePin() {
    #expect(CorralDisplayChoice.pinned(studio).resolve(among: [laptop, studio]) == studio)
    #expect(CorralDisplayChoice.pinned(studio).resolve(among: [studio, laptop]) == studio)
}

@Test("TP-PLACE-07 a pinned display unplugged sends the corral to the menu bar's, and back when it returns")
func unpluggedFallsBack() {
    let pin = CorralDisplayChoice.pinned(studio)
    #expect(pin.resolve(among: [laptop]) == laptop)
    #expect(pin.resolve(among: [laptop, studio]) == studio, "the pin is kept")
}

@Test("TP-PLACE-07 a display renamed keeps the pin: it's matched by its ID")
func matchedByID() {
    let renamed = CorralDisplay(id: studio.id, name: "Studio Display (2)")
    #expect(CorralDisplayChoice.pinned(studio).resolve(among: [laptop, renamed]) == renamed)
}

@Test("TP-PLACE-08 the choice is remembered, and anything damaged means follow the menu bar")
func remembered() {
    let d = defaults()
    #expect(CorralDisplayChoice.load(from: d) == .followMenuBar, "nothing saved yet")
    CorralDisplayChoice.pinned(studio).save(to: d)
    #expect(CorralDisplayChoice.load(from: d) == .pinned(studio))
    CorralDisplayChoice.followMenuBar.save(to: d)
    #expect(CorralDisplayChoice.load(from: d) == .followMenuBar)
    #expect(d.object(forKey: CorralDisplayChoice.defaultsKey) == nil, "following is the absence of a pin")

    for bad in ["not json", #"{"id":""}"#, #"{"id":"x","name":"y","extra":1}"#,
                #"{"id":"\#(String(repeating: "a", count: 200))","name":"y"}"#] {
        d.set(bad, forKey: CorralDisplayChoice.defaultsKey)
        #expect(CorralDisplayChoice.load(from: d) == .followMenuBar, "\(bad.prefix(30))")
    }
    d.set(42, forKey: CorralDisplayChoice.defaultsKey)
    #expect(CorralDisplayChoice.load(from: d) == .followMenuBar)
}

@Test("TP-PLACE-09 the menu: follow the menu bar, then each display, checked on the choice")
func menuListsDisplays() {
    let m = CorralDisplayMenuModel(choice: .followMenuBar, displays: [laptop, studio])
    #expect(m.shows)
    #expect(m.items.map(\.title) == ["Follow the menu bar", "Built-in Retina Display", "Studio Display"])
    #expect(m.items.map(\.checked) == [true, false, false])
    #expect(m.items.map(\.choice) == [.followMenuBar, .pinned(laptop), .pinned(studio)])

    let pinned = CorralDisplayMenuModel(choice: .pinned(studio), displays: [laptop, studio])
    #expect(pinned.items.map(\.checked) == [false, false, true])
}

@Test("TP-PLACE-09 a pinned display that's unplugged stays in the menu, checked, marked not connected")
func menuKeepsAnUnpluggedPin() {
    let m = CorralDisplayMenuModel(choice: .pinned(studio), displays: [laptop])
    #expect(m.shows, "even with one display left, so the pin can be undone")
    #expect(m.items.map(\.title) == ["Follow the menu bar", "Built-in Retina Display", "Studio Display (not connected)"])
    #expect(m.items.map(\.checked) == [false, false, true])
}

@Test("TP-PLACE-09 with one display and no pin there's nothing to choose, so no menu")
func noMenuForOneDisplay() {
    #expect(!CorralDisplayMenuModel(choice: .followMenuBar, displays: [laptop]).shows)
}

@Test("TP-PLACE-09 two displays with the same name are told apart")
func sameNames() {
    let a = CorralDisplay(id: "A", name: "LG HDR 4K")
    let b = CorralDisplay(id: "B", name: "LG HDR 4K")
    let m = CorralDisplayMenuModel(choice: .followMenuBar, displays: [laptop, a, b])
    #expect(m.items.map(\.title) == ["Follow the menu bar", "Built-in Retina Display", "LG HDR 4K", "LG HDR 4K (2)"])
}

@MainActor
@Test("TP-PLACE-02 the Mac's displays, menu bar first, each with its own ID; a pin finds its screen")
func realDisplays() {
    let displays = CorralDisplay.connected()
    #expect(displays.count == NSScreen.screens.count)
    #expect(Set(displays.map(\.id)).count == displays.count)
    #expect(displays.allSatisfy { !$0.id.isEmpty && !$0.name.isEmpty })
    #expect(CorralDisplay.screen(for: .followMenuBar) === NSScreen.screens.first)
    if let first = displays.first {
        #expect(CorralDisplay.screen(for: .pinned(first)) === NSScreen.screens.first)
    }
    #expect(CorralDisplay.screen(for: .pinned(studio)) === NSScreen.screens.first,
            "a display that isn't connected falls back to the menu bar's")
}
