// What every journey on the bundled e2e app shares: launching it from a first launch, finding
// drops and texts, connecting a key, and bringing a part of the main window into view.
import XCTest

/// The e2e build's bundle ID (`apps/desktop/src-tauri/tauri.e2e.conf.json`).
let corralE2EBundleID = "com.studioacas.corral.e2e"

extension XCTestCase {
    /// The app, launched from a first launch: its own empty home folder, so no keys, settings or
    /// event store from an earlier run (or from the real Corral on a developer's Mac).
    @MainActor
    func launch() throws -> XCUIApplication {
        let home = FileManager.default.temporaryDirectory
            .appendingPathComponent("corral-e2e-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        addTeardownBlock {
            // Cleanup only: a leftover folder in the temporary folder harms nothing.
            try? FileManager.default.removeItem(at: home)
        }
        let app = XCUIApplication(bundleIdentifier: corralE2EBundleID)
        app.launchEnvironment["HOME"] = home.path
        // The corral sits on the desktop by default, behind the main window; on a small runner
        // screen the window can cover it. Its "Always on top" level (saved as `corral.level`)
        // keeps every drop clickable, and changes nothing else.
        app.launchArguments += ["-corral.level", "floating"]
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        return app
    }

    /// The first element of `query` whose label or value equals `text`. Equality only: a string
    /// operation on `value` throws when an element's value isn't a string.
    @MainActor
    func element(_ query: XCUIElementQuery, _ format: String, _ text: String) -> XCUIElement {
        let either = "(label \(format)) OR (value \(format))"
        return query.matching(NSPredicate(format: either, text, text)).firstMatch
    }

    /// One of the welcome flow's agents, by name. Each is a toggle button (`aria-pressed`), which
    /// WebKit shows to accessibility as a checkbox (`CheckBox, title: 'Grok', value: 0` in the
    /// nightly's snapshot), its name in its title rather than its label, so this matches either,
    /// on a button, toggle, checkbox or radio button.
    @MainActor
    func agentChoice(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        let kinds: [XCUIElement.ElementType] = [.button, .toggle, .checkBox, .radioButton]
        let predicate = NSPredicate(format: "(label == %@ OR title == %@) AND elementType IN %@",
                                    name, name, kinds.map { NSNumber(value: $0.rawValue) })
        return app.descendants(matching: .any).matching(predicate).firstMatch
    }

    /// A drop, by its agent's name and status ("Grok, working, number 1 by use").
    @MainActor
    func drop(_ app: XCUIApplication, _ name: String, _ status: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "\(name), \(status),"))
            .firstMatch
    }

    /// The first text in the app that starts with `prefix`, read from one snapshot of its
    /// accessibility tree. A query can't ask this: `value BEGINSWITH` throws on the first text
    /// whose value isn't a string, as the nightly found on 2026-11-28 (a `1` in the main window).
    @MainActor
    func text(startingWith prefix: String, in app: XCUIApplication) throws -> String? {
        var stack = [try app.snapshot()]
        while let node = stack.popLast() {
            if node.elementType == .staticText {
                for said in [node.value as? String, node.label] {
                    if let said, said.hasPrefix(prefix) { return said }
                }
            }
            stack.append(contentsOf: node.children)
        }
        return nil
    }

    /// Waits up to `timeout` for a text starting with `prefix`, and returns it.
    @MainActor
    func waitForText(
        startingWith prefix: String, in app: XCUIApplication, timeout: TimeInterval
    ) throws -> String? {
        let deadline = Date().addingTimeInterval(timeout)
        while true {
            if let said = try text(startingWith: prefix, in: app) { return said }
            if Date() >= deadline { return nil }
            Thread.sleep(forTimeInterval: 0.25)
        }
    }

    /// Waits up to `timeout` until no text starts with `prefix`.
    @MainActor
    func waitForNoText(
        startingWith prefix: String, in app: XCUIApplication, timeout: TimeInterval
    ) throws -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while true {
            if try text(startingWith: prefix, in: app) == nil { return true }
            if Date() >= deadline { return false }
            Thread.sleep(forTimeInterval: 0.25)
        }
    }

    /// Pastes `key` into the main window's key field, waits for the field to name its provider
    /// (`looksLike`, as in "Looks like an xAI key."), and connects it. On a first launch the window
    /// shows the welcome flow (TP-ONB-10); this skips it for the settings page first. J0 goes
    /// through the welcome flow itself.
    @MainActor
    func connect(key: String, looksLike: String, in app: XCUIApplication) {
        let skip = app.buttons["Skip setup"]
        if skip.waitForExistence(timeout: 10) {
            skip.click()
        }
        let keyField = app.secureTextFields.firstMatch
        XCTAssertTrue(keyField.waitForExistence(timeout: 30), "the key field shows")
        reveal(keyField, in: app)
        keyField.click()
        keyField.typeText(key)
        XCTAssertTrue(element(app.staticTexts, "== %@", "Looks like \(looksLike) key.")
            .waitForExistence(timeout: 10), "the field suggests the provider")
        let connect = app.buttons["Connect"]
        XCTAssertTrue(connect.waitForExistence(timeout: 10))
        reveal(connect, in: app)
        connect.click()
    }

    /// Scrolls the main window until `element` can be clicked. The window is one long page; on a
    /// runner's screen its lower sections start below the fold. Scrolls whichever way brings the
    /// element closer, at most 20 times.
    @MainActor
    func reveal(_ element: XCUIElement, in app: XCUIApplication) {
        let page = app.webViews.firstMatch
        var delta: CGFloat = -120
        for _ in 0..<20 where !element.isHittable {
            let before = element.frame.midY - page.frame.midY
            page.scroll(byDeltaX: 0, deltaY: delta)
            let after = element.frame.midY - page.frame.midY
            if abs(after) > abs(before) { delta = -delta }
        }
        XCTAssertTrue(element.isHittable, "\(element.debugDescription) comes into view")
    }
}
