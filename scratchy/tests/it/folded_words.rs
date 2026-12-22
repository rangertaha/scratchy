//! Whether a text holds a word is asked of the form its consumer compares
//! it in, made by the consumer's own normaliser, through
//! `model::text::holds_word` or `model::text::holds_letter`.
//!
//! # Why this file exists
//!
//! Every consumer of a name or a string a person wrote compares it
//! folded (`model::text::fold`, `accent_fold`), and folding drops the
//! default-ignorable characters: a Hangul filler (`U+3164`) is a letter
//! raw and nothing folded. An alert rule's `strings` were checked for a
//! letter on the raw text, so `"ㅤ"` was saved and then dropped by the
//! index that folds it: a rule that could never fire, silently. The named
//! entity model's names were checked the same way, and a name naming
//! nothing took one of its type's slots. Then the strings were checked
//! folded while the index accent-folds them: a lone Devanagari vowel sign
//! (`U+093E`) is a letter folded and nothing accent-folded, another rule
//! that could never fire. The test must be on the consumer's own form.
//!
//! # The rule
//!
//! No `.any(..)` over `is_alphabetic` or `is_alphanumeric` (the test "it
//! holds a letter") in a scanned member's `src` outside
//! `model/src/text/mod.rs`, but in the files [`RAW`] lists with why. And
//! every call of `holds_word` or `holds_letter` names in its argument one
//! of the [`NORMALISERS`], the consumer's form made where it is judged.
//!
//! # What the scan cannot see
//!
//! A letter test written another way (`find`, a loop, `filter(..).count()`),
//! or one on a text already folded passed through a helper of its own; a
//! normaliser named that is not the one its consumer compares in (which
//! `model`'s tests of `is_name` and of an alert rule's strings hold, on a
//! table of strings that fold or accent-fold to nothing).

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, closing, is_at, workspace_sources};

/// The one file that tests a text for a word, on its folded form.
const TESTER: &str = "model/src/text/mod.rs";

/// The functions that make a text's form a consumer compares it in, one
/// of which the argument of a word test names (`folded` also the name a
/// caller gives the folded form it reuses).
const NORMALISERS: &[&str] = &["fold", "accent_fold", "folded", "matched_form"];

/// The word tests, which take a text's form, never a raw text.
const WORD_TESTS: &[&str] = &["holds_word", "holds_letter"];

/// The files that test a raw text for a letter on purpose, each with why.
const RAW: &[(&str, &str)] = &[];

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Each `any(..)` whose argument names `is_alphabetic` or
/// `is_alphanumeric`, in `tokens`, by line.
fn letter_tests(tokens: &[Token]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&at| {
            if !(tokens[at].is("any") && is_at(tokens, at + 1, "(")) {
                return false;
            }
            let end = closing(tokens, at + 1);
            tokens[at + 1..end]
                .iter()
                .any(|token| token.is("is_alphabetic") || token.is("is_alphanumeric"))
        })
        .map(|at| tokens[at].line)
        .collect()
}

/// Every test of whether a text holds a word is on its folded form, in
/// [`TESTER`].
#[test]
fn every_word_test_is_on_the_folded_text() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut in_tester = 0;
    for source in &sources {
        let lines = letter_tests(&source.tokens);
        if source.path == TESTER {
            in_tester += lines.len();
            continue;
        }
        if RAW.iter().any(|(path, _)| *path == source.path) {
            ensure!(
                !lines.is_empty(),
                "{}: listed in `RAW` but tests no text for a letter: remove it",
                source.path
            );
            continue;
        }
        for line in lines {
            problems.push(format!(
                "{}:{line}: tests the raw text for a letter, which folding can drop (a \
                 Hangul filler is a letter raw, nothing folded); call \
                 `model::text::holds_word` or `model::text::holds_letter` on the form \
                 its consumer compares it in, or list the file in `RAW` with why",
                source.path
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        in_tester > 0,
        "{TESTER} tests no text for a letter, so the scan is not reading it"
    );
    Ok(())
}

/// Proves the scan finds a letter test by path and by closure, and
/// nothing in a string, another predicate or test code.
#[test]
fn the_scan_finds_a_letter_test() -> anyhow::Result<()> {
    let fixture = r#"
fn a(text: &str) -> bool { text.chars().any(char::is_alphabetic) }
fn b(text: &str) -> bool { text.chars().any(|c| c.is_alphanumeric()) }
fn c(text: &str) -> bool { text.chars().any(char::is_numeric) }
fn d() { let _ = "any(char::is_alphabetic)"; }
#[cfg(test)]
mod tests { fn t(text: &str) -> bool { text.chars().any(char::is_alphabetic) } }
"#;
    assert_eq!(letter_tests(&source::tokens(fixture)?), [2, 3]);
    Ok(())
}

/// Each call of a word test in `tokens` whose argument names none of the
/// [`NORMALISERS`], by line; a function's definition is no call.
fn raw_word_tests(tokens: &[Token]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&at| {
            if !(WORD_TESTS.iter().any(|name| tokens[at].is(name)) && is_at(tokens, at + 1, "(")) {
                return false;
            }
            if at > 0 && tokens[at - 1].is("fn") {
                return false;
            }
            let end = closing(tokens, at + 1);
            !tokens[at + 1..end]
                .iter()
                .any(|token| NORMALISERS.iter().any(|name| token.is(name)))
        })
        .map(|at| tokens[at].line)
        .collect()
}

/// Every word test is asked of a text's form, its argument naming the
/// normaliser that makes it.
#[test]
fn every_word_test_names_its_form() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut calls = 0;
    for source in &sources {
        calls += source
            .tokens
            .windows(2)
            .filter(|pair| WORD_TESTS.iter().any(|name| pair[0].is(name)) && pair[1].is("("))
            .count();
        for line in raw_word_tests(&source.tokens) {
            problems.push(format!(
                "{}:{line}: a word test of a text whose form is not named: pass the form \
                 its consumer compares it in, made by its own normaliser ({})",
                source.path,
                NORMALISERS.join(", ")
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        calls > 0,
        "no word test found, so the scan is not reading them"
    );
    Ok(())
}

/// Proves the scan finds a word test of a raw text, and passes one of a
/// named form and a definition.
#[test]
fn the_scan_finds_a_raw_word_test() -> anyhow::Result<()> {
    let fixture = r"
fn a(text: &str) -> bool { holds_word(text) }
fn b(text: &str) -> bool { holds_word(&matched_form(text)) }
fn c(text: &str) -> bool { model::text::holds_letter(&fold(text)) }
pub fn holds_word(form: &str) -> bool { true }
fn d(name: &str) -> bool { holds_letter(&name) }
";
    assert_eq!(raw_word_tests(&source::tokens(fixture)?), [2, 6]);
    Ok(())
}
