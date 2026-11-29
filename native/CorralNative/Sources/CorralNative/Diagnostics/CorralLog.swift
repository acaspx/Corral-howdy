// CorralLog.swift
// The corral's own log, in the unified log (subsystem `com.studioacas.corral`, category
// `corral`): what the card controller sees, such as hovers, pins, Esc and cards opening and
// closing. The nightly reads it back with `log show` to tell a missed hover from a missing card.
// Lines name agents and actions only, never what the user typed (TP-LOG-01).

import Foundation
import os

public enum CorralLog {
    public static let subsystem = "com.studioacas.corral"
    public static let category = "corral"

    private static let logger = Logger(subsystem: subsystem, category: category)

    /// Writes `line` at the default level, which macOS keeps, so `log show` finds it later.
    public static func note(_ line: String) {
        logger.notice("\(line, privacy: .public)")
    }
}
