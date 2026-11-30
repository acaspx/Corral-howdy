// CorralWordErrors.swift
// Word error rate for the voice eval (M6's exit: ≤ 5% on the command phrase set; ADR-018): what
// Apple's engine heard against the phrase it was given. Words are compared without case or
// punctuation; each swapped, missing or extra word is one error; the rate pools every phrase.
// Test tooling: nothing in the app decides on it.

import Foundation

public enum CorralWordErrors {
    /// Errors against the words said, for one phrase or many.
    public struct Score: Equatable, Sendable {
        public var errors: Int
        public var words: Int

        /// Errors per word said; 0 with nothing said.
        public var rate: Double { words == 0 ? 0 : Double(errors) / Double(words) }

        /// Every phrase's errors over every phrase's words.
        public static func total(_ scores: [Score]) -> Score {
            Score(errors: scores.reduce(0) { $0 + $1.errors }, words: scores.reduce(0) { $0 + $1.words })
        }
    }

    /// `text` as lowercase words, without the punctuation around them.
    public static func words(_ text: String) -> [String] {
        let edges = CharacterSet.punctuationCharacters.union(.symbols)
        return text.lowercased()
            .split(whereSeparator: \.isWhitespace)
            .map { $0.trimmingCharacters(in: edges) }
            .filter { !$0.isEmpty }
    }

    /// How far what was `heard` is from what was `said`, in words.
    public static func score(said: String, heard: String) -> Score {
        let reference = words(said)
        return Score(errors: distance(reference, words(heard)), words: reference.count)
    }

    /// The phrases in a phrase file: one per line, blank lines skipped.
    public static func phrases(_ text: String) -> [String] {
        text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
    }

    /// The fewest swaps, deletions and insertions turning `a` into `b`.
    static func distance(_ a: [String], _ b: [String]) -> Int {
        guard !a.isEmpty else { return b.count }
        guard !b.isEmpty else { return a.count }
        var previous = Array(0...b.count)
        var current = [Int](repeating: 0, count: b.count + 1)
        for i in 1...a.count {
            current[0] = i
            for j in 1...b.count {
                let substitute = previous[j - 1] + (a[i - 1] == b[j - 1] ? 0 : 1)
                current[j] = min(substitute, previous[j] + 1, current[j - 1] + 1)
            }
            swap(&previous, &current)
        }
        return previous[b.count]
    }
}
