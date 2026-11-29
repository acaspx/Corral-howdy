// The performance budgets on the bundled app (docs/04-test-plan.md §7, Spike S2), measured nightly
// and reported, not yet enforced. Hosted runners are slower and noisier than an M1, so a budget
// fails the nightly only once it has a calibration run on the same runner and has been missed
// three nights running; until then these record the numbers (TP-PERF-01..03).
//
// - Cold start (budget < 1.5 s): launch to the corral on screen, by the clock.
// - Summon (budget p95 < 150 ms): the hotkey opening the prompt bar to its field taking the
//   keyboard, timed by the app's own "Summon" signpost (`CorralSignposts`).
// - Memory (budget < 300 MB with 8 active runs): the app's memory over a run. The e2e build has
//   four agents, so for now this is one run at a time, and it counts the app's own process, not
//   the main window's WebKit processes.
import XCTest

final class PerformanceTests: XCTestCase {
    /// A made-up key: the e2e build accepts any key without asking xAI.
    static let key = "xai-e2ePerformanceNotARealKey3Wd6Lp1" // gitleaks:allow (made-up test key)

    override func setUp() {
        continueAfterFailure = false
    }

    /// Launch to the corral on screen, by the clock. `XCTApplicationLaunchMetric` records only a
    /// test's own target app, and this one launches the e2e app by bundle ID: on the first night
    /// (run 46266038381) it passed without measuring anything.
    @MainActor
    func testPerf01ColdStart() throws {
        let app = try launch()
        let corral = element(app.descendants(matching: .any), "== %@", "Corral, empty")
        XCTAssertTrue(corral.waitForExistence(timeout: 30), "the corral is up")
        app.terminate()
        let options = XCTMeasureOptions()
        options.iterationCount = 5
        options.invocationOptions = [.manuallyStop]
        measure(metrics: [XCTClockMetric()], options: options) {
            app.launch()
            XCTAssertTrue(corral.waitForExistence(timeout: 30), "the corral is up")
            stopMeasuring()
            app.terminate()
        }
    }

    @MainActor
    func testPerf02Summon() throws {
        let app = try launch()
        XCTAssertTrue(element(app.descendants(matching: .any), "== %@", "Corral, empty")
            .waitForExistence(timeout: 30), "the corral is up")
        let field = app.textFields["corral.prompt-bar.field"]
        let options = XCTMeasureOptions()
        options.iterationCount = 10
        let summon = XCTOSSignpostMetric(subsystem: "com.studioacas.corral", category: "performance",
                                         name: "Summon")
        measure(metrics: [summon], options: options) {
            // The default summon shortcut, ⌃⌥Space (CorralSummonKey).
            app.typeKey(" ", modifierFlags: [.control, .option])
            XCTAssertTrue(field.waitForExistence(timeout: 5), "the hotkey opens the prompt bar")
            app.typeKey(.escape, modifierFlags: [])
            XCTAssertTrue(field.waitForNonExistence(timeout: 5), "Esc closes it")
        }
    }

    @MainActor
    func testPerf03MemoryOverARun() throws {
        let app = try launch()
        connect(key: Self.key, looksLike: "an xAI", in: app)
        XCTAssertTrue(drop(app, "Grok", "available").waitForExistence(timeout: 20), "Grok drops in")
        let options = XCTMeasureOptions()
        options.iterationCount = 3
        measure(metrics: [XCTMemoryMetric(application: app)], options: options) {
            let available = drop(app, "Grok", "available")
            XCTAssertTrue(available.waitForExistence(timeout: 10))
            available.click()
            let task = app.textFields.matching(NSPredicate(format: "placeholderValue == %@", "Give Grok a task"))
                .firstMatch
            XCTAssertTrue(task.waitForExistence(timeout: 10))
            task.click()
            task.typeText("What is 2 + 2?")
            app.buttons["Send task"].click()
            let done = drop(app, "Grok", "done")
            XCTAssertTrue(done.waitForExistence(timeout: 40), "the run finishes")
            done.click()
            let sendBack = app.buttons["Send back"]
            XCTAssertTrue(sendBack.waitForExistence(timeout: 5))
            sendBack.click()
        }
    }
}
