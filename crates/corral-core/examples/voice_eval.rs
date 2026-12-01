//! The voice eval's verdict (M6's exit: word error rate ≤ 5% on the command phrase set; ADR-018,
//! TP-VOICE-06). `native/CorralNative/Support/voice-eval.sh` runs it after `CorralVoiceEval`,
//! which writes what Apple's engine heard for each phrase, one `phrase<TAB>heard` line each.
//!
//! Each heard phrase is scored as the core took it ([`understood`]: a sound-alike of one agent's
//! name is that name, TP-VOICE-08), against the phrase, in words without case or punctuation,
//! pooled over the set. The rate as heard is shown too. Exits non-zero over 5%, or when the heard
//! file doesn't match the phrase set: a check that can't score fails.
//!
//!     cargo run -p corral-core --example voice_eval -- <phrase file> <heard file>

use corral_core::ids::AgentId;
use corral_core::mention::Addressee;
use corral_core::voice::{Spoken, hear, understood};
use std::process::ExitCode;

/// M6's exit.
const LIMIT: f64 = 0.05;

/// The agents the phrases name, as the core's phrase test has them
/// (`crates/corral-core/tests/voice_phrases.rs`).
const AGENTS: [(&str, &str); 4] = [
    ("grok", "Grok"),
    ("claude", "Claude"),
    ("gpt", "GPT"),
    ("claude-code", "Claude Code"),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, phrases, heard] = args.as_slice() else {
        println!("usage: voice_eval <phrase file> <heard file>");
        return ExitCode::from(2);
    };
    match run(phrases, heard) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            println!("The voice eval couldn't score: {why}");
            ExitCode::FAILURE
        }
    }
}

/// One phrase's words wrong, out of its words.
#[derive(Clone, Copy, Default)]
struct Score {
    errors: usize,
    words: usize,
}

impl Score {
    fn add(self, other: Score) -> Score {
        Score {
            errors: self.errors + other.errors,
            words: self.words + other.words,
        }
    }

    fn rate(self) -> f64 {
        if self.words == 0 {
            0.0
        } else {
            self.errors as f64 / self.words as f64
        }
    }
}

fn run(phrase_file: &str, heard_file: &str) -> Result<bool, String> {
    let phrases = read(phrase_file)?;
    let phrases: Vec<&str> = phrases
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let heard = read(heard_file)?;
    let heard: Vec<(&str, &str)> = heard
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.split_once('\t')
                .ok_or_else(|| format!("a line of {heard_file} has no tab: {line:?}"))
        })
        .collect::<Result<_, _>>()?;
    if phrases.is_empty() {
        return Err(format!("no phrases in {phrase_file}"));
    }
    if heard.len() != phrases.len() {
        return Err(format!(
            "{heard_file} has {} phrases; {phrase_file} has {}",
            heard.len(),
            phrases.len()
        ));
    }
    let agents: Vec<Addressee> = AGENTS
        .into_iter()
        .map(|(id, name)| Addressee {
            id: AgentId::from(id),
            name: name.to_owned(),
            shown: true,
        })
        .collect();

    let mut as_heard = Score::default();
    let mut as_taken = Score::default();
    let mut misses = Vec::new();
    let mut not_commands = Vec::new();
    for (phrase, (said, words)) in phrases.iter().zip(&heard) {
        if phrase != said {
            return Err(format!(
                "{heard_file} has {said:?} where the phrase is {phrase:?}"
            ));
        }
        let taken = understood(words, &agents);
        if let Spoken::Dictation(_) = hear(words, &agents) {
            not_commands.push(flat(words));
        }
        let raw = score(phrase, words);
        let took = score(phrase, &taken);
        as_heard = as_heard.add(raw);
        as_taken = as_taken.add(took);
        if took.errors > 0 {
            misses.push((phrase, flat(words), flat(&taken), took.errors));
        }
    }

    let passed = as_taken.rate() <= LIMIT;
    println!(
        "## Voice eval: {}",
        if passed { "passed" } else { "failed" }
    );
    println!();
    println!(
        "Word error rate {:.1}% on {} command phrases as Corral took them ({} errors in {} words; the limit is 5%).",
        as_taken.rate() * 100.0,
        phrases.len(),
        as_taken.errors,
        as_taken.words
    );
    println!();
    println!(
        "As Apple's engine heard them, before sound-alike names were placed: {:.1}% ({} errors).",
        as_heard.rate() * 100.0,
        as_heard.errors
    );
    println!();
    match not_commands.as_slice() {
        [] => println!("Every phrase was taken as a command."),
        some => println!(
            "{} of {} phrases weren't taken as a command, so would land in the prompt bar unsent: {}.",
            some.len(),
            phrases.len(),
            some.join("; ")
        ),
    }
    if !misses.is_empty() {
        println!();
        println!("| Said | Heard | Taken as | Errors |");
        println!("| --- | --- | --- | --- |");
        for (said, heard, taken, errors) in misses {
            println!("| {said} | {heard} | {taken} | {errors} |");
        }
    }
    Ok(passed)
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("couldn't read {path}: {e}"))
}

/// `text` as lowercase words, without the punctuation around them.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// `text`'s words, safe in a Markdown table cell.
fn flat(text: &str) -> String {
    let words = words(text).join(" ").replace('|', "/");
    if words.is_empty() {
        "(nothing)".to_owned()
    } else {
        words
    }
}

/// How far `heard` is from `said`, in words.
fn score(said: &str, heard: &str) -> Score {
    let said = words(said);
    let heard = words(heard);
    let mut previous: Vec<usize> = (0..=heard.len()).collect();
    let mut current = vec![0; heard.len() + 1];
    for (i, a) in said.iter().enumerate() {
        current[0] = i + 1;
        for (j, b) in heard.iter().enumerate() {
            let swap = previous[j] + usize::from(a != b);
            current[j + 1] = swap.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    Score {
        errors: previous[heard.len()],
        words: said.len(),
    }
}
