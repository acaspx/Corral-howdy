// J0, the walking skeleton, on the bundled app (docs/04-test-plan.md §6, TP-E2E-05): add an xAI
// key → click Grok's drop → type a question → send it → the ring turns and the hover card counts
// time and spend → the card shows the answer → Send back. The app is the e2e build: Grok is a
// scripted fake that answers `answer` after a 15-second wait, so nothing here needs a key or the
// network. Each test runs the app in a fresh home folder, so it starts from a first launch
// (`Journeys.swift`).
import XCTest

final class J0Tests: XCTestCase {
    /// A made-up key: the e2e build accepts any key without asking xAI.
    static let key = "xai-e2eNightlyNotARealKey5Rk3Tz8Wq" // gitleaks:allow (made-up test key)
    static let question = "What is 2 + 2?"
    /// The start of every scripted agent's answer (`e2e::ANSWER`).
    static let answer = "Four."

    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testJ0AKeyAQuestionTheAnswerAndSendBack() throws {
        let app = try launch()

        // A first launch: no keys, and an empty corral.
        XCTAssertTrue(element(app.descendants(matching: .any), "== %@", "Corral, empty")
            .waitForExistence(timeout: 30), "the corral starts empty")

        // The welcome flow (TP-ONB-10): pick Grok, paste the key, and Connect stores it.
        let grok = agentChoice(app, "Grok")
        XCTAssertTrue(grok.waitForExistence(timeout: 30), "the welcome flow offers Grok")
        grok.click()
        let keyField = app.secureTextFields.firstMatch
        XCTAssertTrue(keyField.waitForExistence(timeout: 10), "Grok's key field shows")
        // The key's card opens below the list, past the fold on a runner's screen.
        reveal(keyField, in: app)
        keyField.click()
        keyField.typeText(Self.key)
        let connect = app.buttons["Connect"]
        XCTAssertTrue(connect.waitForExistence(timeout: 10))
        reveal(connect, in: app)
        connect.click()

        // Grok drops into the corral.
        let available = drop(app, "Grok", "available")
        XCTAssertTrue(available.waitForExistence(timeout: 20), "Grok's drop shows once the key connects")

        // Click the drop: its card is pinned, with a task field. Type the question and send it.
        available.click()
        let task = app.textFields.matching(NSPredicate(format: "placeholderValue == %@", "Give Grok a task"))
            .firstMatch
        XCTAssertTrue(task.waitForExistence(timeout: 10), "the pinned card has a task field")
        task.click()
        task.typeText(Self.question)
        // The card's Send, not the welcome flow's own first task (its Send has the same name,
        // as a web button's title rather than a label).
        app.buttons.matching(NSPredicate(format: "label == %@", "Send task")).firstMatch.click()

        // The ring turns (TP-SKEL-03).
        let working = drop(app, "Grok", "working")
        XCTAssertTrue(working.waitForExistence(timeout: 5), "the drop shows the working ring")

        // Close the pinned card, then hover the drop: the hover card counts time and spend from
        // the core (TP-SKEL-04), at least once a second.
        let status = "Working · "
        app.typeKey(.escape, modifierFlags: [])
        if try !waitForNoText(startingWith: status, in: app, timeout: 3) {
            // Esc may have gone to the task field; the card's × closes it too.
            element(app.buttons, "== %@", "Close").click()
        }
        XCTAssertTrue(try waitForNoText(startingWith: status, in: app, timeout: 5),
                      "the pinned card closes")
        // The pointer is still where it clicked the drop, so hovering there again sends no
        // hover. Move it away first (on 2026-11-29, run 46267654285, Esc closed the card and the
        // hover card never came; runs where the × was clicked had moved it already).
        // A synthesized hover is sometimes dropped on hosted runners (2026-12-12, run 48940033166;
        // 2026-12-20, run 50656931782): try the move-away-and-back up to three times. A real
        // pointer gets the card on the first try; the card's timing is TP-HOVER-01's job.
        var shown: String?
        for _ in 0..<3 where shown == nil {
            working.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                .withOffset(CGVector(dx: 0, dy: -320))
                .hover()
            working.hover()
            shown = try waitForText(startingWith: status, in: app, timeout: 5)
        }
        let first = try XCTUnwrap(shown, "the hover card shows the run")
        XCTAssertTrue(first.contains("$"), "it shows the spend: \(first)")
        Thread.sleep(forTimeInterval: 2.2)
        let later = try XCTUnwrap(try text(startingWith: status, in: app),
                                  "the hover card stays while the pointer rests on the drop")
        XCTAssertNotEqual(first, later, "the elapsed time moves on")

        // The run finishes; the card shows the answer (TP-SKEL-05).
        let done = drop(app, "Grok", "done")
        XCTAssertTrue(done.waitForExistence(timeout: 30), "the run finishes")
        done.click()
        XCTAssertNotNil(try waitForText(startingWith: Self.answer, in: app, timeout: 10),
                        "the card shows the answer")

        // Send back: the drop is idle again.
        let sendBack = app.buttons["Send back"]
        XCTAssertTrue(sendBack.waitForExistence(timeout: 5))
        sendBack.click()
        XCTAssertTrue(drop(app, "Grok", "available").waitForExistence(timeout: 10),
                      "Grok is back in the corral")
    }
}
