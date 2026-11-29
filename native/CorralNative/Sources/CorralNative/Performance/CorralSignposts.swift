// CorralSignposts.swift
// The app's own timings for the performance budgets (docs/04 §7, TP-PERF-04), as `os_signpost`
// intervals the nightly reads with `XCTOSSignpostMetric` (native/CorralE2E). Signposts cost
// almost nothing when nothing is recording, so they're in every build.
//
// - "Summon": the summon shortcut opening the prompt bar, to the bar's field taking the keyboard
//   (budget p95 < 150 ms). It starts in Carbon's hotkey callback, so the time the system takes to
//   deliver the key isn't in it.

import os

@MainActor
public enum CorralSignposts {
    public nonisolated static let subsystem = "com.studioacas.corral"
    public nonisolated static let category = "performance"

    private static let signposter = OSSignposter(subsystem: subsystem, category: category)
    private static var summon: OSSignpostIntervalState?

    /// The summon shortcut is opening the bar. A press before the field took the keyboard ends
    /// the open interval and starts another, so there's never more than one open.
    public static func summonStarted() {
        if let open = summon {
            signposter.endInterval("Summon", open)
        }
        summon = signposter.beginInterval("Summon")
    }

    /// The bar's field took the keyboard. Ends the summon interval, if one is open; true when it
    /// did.
    @discardableResult
    public static func summonEnded() -> Bool {
        guard let open = summon else { return false }
        signposter.endInterval("Summon", open)
        summon = nil
        return true
    }

    /// Forgets an open interval (for tests).
    static func reset() {
        summon = nil
    }
}
