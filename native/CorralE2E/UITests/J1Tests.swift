// J1, first launch, on the bundled app (docs/04-test-plan.md §6, TP-E2E-06): add an xAI key →
// Grok drops in → rename it Ada in the agent editor → give Ada a task from its card → its trace
// column shows above the corral while it works → the card shows the answer → Send back. The app is
// the e2e build (`Journeys.swift`): Ada is a scripted fake, so nothing here needs a key or the
// network.
import XCTest

final class J1Tests: XCTestCase {
    /// A made-up key: the e2e build accepts any key without asking xAI.
    static let key = "xai-e2eFirstLaunchNotARealKey7Hm2Qc9" // gitleaks:allow (made-up test key)
    static let task = "Draft my week's plan"
    /// The start of every scripted agent's answer (`e2e::ANSWER`).
    static let answer = "Four."

    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testJ1AKeyANameATaskItsTraceColumnAndSendBack() throws {
        let app = try launch()

        // A first launch: an empty corral. The key connects, and Grok drops in.
        XCTAssertTrue(element(app.descendants(matching: .any), "== %@", "Corral, empty")
            .waitForExistence(timeout: 30), "the corral starts empty")
        connect(key: Self.key, looksLike: "an xAI", in: app)
        XCTAssertTrue(drop(app, "Grok", "available").waitForExistence(timeout: 20),
                      "Grok's drop shows once the key connects")

        // Agents: Grok is the first agent in the editor. Rename it Ada and save.
        let name = app.textFields.matching(NSPredicate(format: "value == %@", "Grok")).firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 10), "the agent editor shows Grok's name")
        reveal(name, in: app)
        name.click()
        name.typeKey("a", modifierFlags: .command)
        name.typeText("Ada")
        let save = app.buttons["Save Grok"]
        XCTAssertTrue(save.waitForExistence(timeout: 5))
        reveal(save, in: app)
        save.click()

        // The drop takes the new name.
        let available = drop(app, "Ada", "available")
        XCTAssertTrue(available.waitForExistence(timeout: 10), "the drop is Ada's now")
        XCTAssertFalse(drop(app, "Grok", "available").exists, "and no longer Grok's")

        // Click Ada's drop and give it the task from its card.
        available.click()
        let field = app.textFields.matching(NSPredicate(format: "placeholderValue == %@", "Give Ada a task"))
            .firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "the pinned card has a task field")
        field.click()
        field.typeText(Self.task)
        app.buttons["Send task"].click()

        // While Ada works, its trace column stands above the corral, with the task on it. The
        // column says "Ada, Working: …" (the drop says "working"), so the match ignores case, and
        // it stops before the apostrophe, which the card's field may have curled.
        XCTAssertTrue(drop(app, "Ada", "working").waitForExistence(timeout: 5),
                      "the drop shows the working ring")
        let column = app.buttons.matching(
            NSPredicate(format: "label BEGINSWITH[c] %@", "Ada, working: Draft my week")
        ).firstMatch
        XCTAssertTrue(column.waitForExistence(timeout: 5), "Ada's trace column shows the task")

        // The run finishes: the column folds, and the card shows the answer.
        let done = drop(app, "Ada", "done")
        XCTAssertTrue(done.waitForExistence(timeout: 30), "the run finishes")
        XCTAssertTrue(column.waitForNonExistence(timeout: 5), "the column folds when the run ends")
        done.click()
        XCTAssertNotNil(try waitForText(startingWith: Self.answer, in: app, timeout: 10),
                        "the card shows the answer")

        // Send back: Ada is available again, still named Ada.
        let sendBack = app.buttons["Send back"]
        XCTAssertTrue(sendBack.waitForExistence(timeout: 5))
        sendBack.click()
        XCTAssertTrue(drop(app, "Ada", "available").waitForExistence(timeout: 10),
                      "Ada is back in the corral")
    }
}
