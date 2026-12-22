//! Every loop keeps time through `scratchy::interval`, whose missed ticks are
//! delayed, never burst.
//!
//! # Why this file exists
//!
//! `tokio::time::interval` defaults to `MissedTickBehavior::Burst`: after a
//! body slower than its period it fires every tick it missed back to back.
//! The scheduler's tick, the series loop, the track loop and the task
//! watch were built that way, so one slow tick (a model call, a long
//! scan) was followed by a run of ticks with no rest between, each
//! loading the store again. `scratchy::interval::every` and `every_from`
//! build the interval with `MissedTickBehavior::Delay`.
//!
//! # The rule
//!
//! Outside [`HELPER`], in every scanned member's `src` and `tests`, no
//! path to tokio's `interval` or `interval_at` (`time::interval(…)`, or
//! either named in a `use` of `time`): an interval is made through the
//! helper. A method of the same name (`level.interval()`) is another
//! thing and is left alone.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, test_sources, workspace_sources};

/// The one file that builds tokio's interval.
const HELPER: &str = "scratchy/src/interval.rs";

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether the word at `at` is tokio's `interval` or `interval_at` named
/// through `time`: right after `time::`, or in a `use` whose path holds
/// `time`.
fn names_tokio_interval(tokens: &[Token], at: usize) -> bool {
    let Some(word) = tokens[at].word() else {
        return false;
    };
    if word != "interval" && word != "interval_at" {
        return false;
    }
    let before = |back: usize| at.checked_sub(back).map(|index| &tokens[index]);
    if before(1).is_some_and(|token| token.is(":"))
        && before(2).is_some_and(|token| token.is(":"))
        && before(3).is_some_and(|token| token.is("time"))
    {
        return true;
    }
    if !before(1).is_some_and(|token| token.is("{") || token.is(",")) {
        return false;
    }
    // In a `use` list: the path it lists from holds `time`.
    for index in (0..at).rev() {
        let token = &tokens[index];
        if token.is(";") || token.is("}") {
            return false;
        }
        if token.is("use") {
            return tokens[index..at].iter().any(|token| token.is("time"));
        }
    }
    false
}

/// Each line of `tokens` naming tokio's interval.
fn interval_uses(tokens: &[Token]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|at| names_tokio_interval(tokens, *at))
        .map(|at| tokens[at].line)
        .collect()
}

/// No file but [`HELPER`] builds tokio's interval.
#[test]
fn every_interval_is_the_helpers() -> anyhow::Result<()> {
    let mut sources = workspace_sources(NOT_SCANNED)?;
    sources.extend(test_sources(NOT_SCANNED)?);
    let mut problems = Vec::new();
    let mut in_helper = 0;
    for source in &sources {
        let found = interval_uses(&source.tokens);
        if source.path == HELPER {
            in_helper += found.len();
            continue;
        }
        for line in found {
            problems.push(format!(
                "{}:{line}: tokio's interval, which bursts its missed ticks; build it with \
                 `scratchy::interval::every` (or `every_from`), which delays them",
                source.path
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        in_helper > 0,
        "{HELPER} builds no interval, so the scan is not reading it"
    );
    Ok(())
}

/// Proves the scan finds a path to tokio's interval and one named in a
/// `use`, and nothing in a method of the same name, a string or a comment.
#[test]
fn the_scan_finds_tokios_interval() -> anyhow::Result<()> {
    let fixture = r#"
fn a() { let _ = tokio::time::interval(PERIOD); }
use tokio::time::{Instant, interval_at};
fn b() { let _ = time::interval_at(start, PERIOD); }
fn c(level: Level) { let _ = level.interval(); let _ = "time::interval(x)"; }
// tokio::time::interval in a comment
fn d() { let _ = scratchy::interval::every(PERIOD); }
"#;
    let lines = interval_uses(&source::all_tokens(fixture)?);
    assert_eq!(lines, [2, 3, 4]);
    Ok(())
}
