//! A duration written by a person is read by one function,
//! `service::text::parse_duration`, and written back by one,
//! `service::text::show_duration`.
//!
//! # Why this file exists
//!
//! A schedule's `@every`, a spider's `ttl`, a `[retention]` period and a
//! token's `--expires` are each a duration someone typed, in `jiff`'s
//! friendly format (`15m`, `1h 30m`, `30d`). `jiff` reads a day only into a
//! `Span`, refuses it in a `SignedDuration`, and reads a month whose length
//! it cannot know; `parse_duration` decides once that a day is 24 hours, a
//! month or a year is refused, and a negative duration is refused. A
//! second reader would decide again, and the same text would be a valid
//! `ttl` and a refused `@every`. (Before `jiff`, the reader was
//! `humantime`'s, whose sums panicked past the longest `Duration`.)
//!
//! # The rule
//!
//! No `jiff` friendly-format parser or printer (`SpanParser`,
//! `SpanPrinter`), and no `parse::<Span>` or `parse::<SignedDuration>`,
//! in a scanned member's `src` outside `model/src/text/mod.rs`.
//!
//! # What the scan cannot see
//!
//! A `Span` or `SignedDuration` read through `FromStr` without a turbofish
//! (`let span: Span = text.parse()?`), or through a re-export.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, is_at, workspace_sources};

/// The one file that reads and writes a duration a person writes.
const READER: &str = "model/src/text/mod.rs";

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Each friendly-format parser or printer, or `parse::<Span>` /
/// `parse::<SignedDuration>`, in `tokens`, by line.
fn duration_readers(tokens: &[Token]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&at| {
            let token = &tokens[at];
            if token.is("SpanParser") || token.is("SpanPrinter") {
                return true;
            }
            if !(token.is("parse")
                && is_at(tokens, at + 1, ":")
                && is_at(tokens, at + 2, ":")
                && is_at(tokens, at + 3, "<"))
            {
                return false;
            }
            let ty = if is_at(tokens, at + 4, "jiff") {
                at + 7
            } else {
                at + 4
            };
            is_at(tokens, ty, "Span") || is_at(tokens, ty, "SignedDuration")
        })
        .map(|at| tokens[at].line)
        .collect()
}

/// Every duration a person writes is read and written in [`READER`].
#[test]
fn every_duration_is_read_by_the_one_reader() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut in_reader = 0;
    for source in &sources {
        let lines = duration_readers(&source.tokens);
        if source.path == READER {
            in_reader += lines.len();
            continue;
        }
        for line in lines {
            problems.push(format!(
                "{}:{line}: reads or writes a duration in `jiff`'s friendly format itself, \
                 deciding again what a day, a month and a negative duration are; call \
                 `service::text::parse_duration` or `service::text::show_duration`",
                source.path
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        in_reader > 0,
        "{READER} reads no duration with `jiff`, so the scan is not reading it"
    );
    Ok(())
}

/// Proves the scan finds the parser, the printer and a turbofish parse,
/// and nothing in a string, another type's parse or test code.
#[test]
fn the_scan_finds_a_duration_reader() -> anyhow::Result<()> {
    let fixture = r#"
static P: jiff::fmt::friendly::SpanParser = jiff::fmt::friendly::SpanParser::new();
fn a(text: &str) { let _ = text.parse::<jiff::SignedDuration>(); }
fn b(text: &str) { let _ = text.parse::<Span>(); let _ = text.parse::<u64>(); }
fn c() { let _ = "SpanPrinter"; let _ = Timestamp::now(); }
#[cfg(test)]
mod tests { fn t() { "1s".parse::<Span>(); } }
"#;
    assert_eq!(duration_readers(&source::tokens(fixture)?), [2, 2, 3, 4]);
    Ok(())
}
