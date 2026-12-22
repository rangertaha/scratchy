//! A command follows a server-sent stream in one place:
//! `cli/src/commands/follow.rs` ([`HOME`]), where each command says how
//! its stream ends (`Ends::Done`, `Ends::Never`) and the one loop reads
//! it, opening a dropped stream again.
//!
//! # Why this file exists
//!
//! Seven commands each read their stream in a loop of their own, and they
//! disagreed about what a clean close means. The service closes a stream
//! with no end event when its lease ends (a token revoked, the service
//! stopping), and a run's stream has no end of its own but the run's
//! `done`: `gns crawl run get --follow` exited 0 with no `done` when the
//! service stopped mid-run, `gns crawl item tail`, `gns track live` and
//! `gns series streams --follow` exited 0 when the service went away, and
//! `gns ticker --follow`, `gns alert watch` and `gns entity mix --follow`
//! each carried a copy of one reconnect loop.
//!
//! # The rule
//!
//! In every scanned member's `src` (test code aside), outside [`HOME`] and
//! the files [`ALLOWED`] names with why: no `.next_event(` call and no
//! `Update::` (a followed stream's `recv` matched by hand).
//!
//! # What the scan cannot see
//!
//! A stream read with `.recv()` whose answer is never matched by the name
//! `Update` (passed on whole, or matched through an alias).

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, is_at, workspace_sources};

/// The one place a command reads a followed stream.
const HOME: &str = "cli/src/commands/follow.rs";

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// (file, why) for each file allowed a stream read of its own.
const ALLOWED: &[(&str, &str)] = &[
];

/// Each place in `tokens` a followed stream is read by hand, by line.
fn stream_reads(tokens: &[Token]) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if token.is(".") && is_at(tokens, at + 1, "next_event") && is_at(tokens, at + 2, "(") {
            found.push((token.line, "`.next_event(`"));
        }
        if token.is("Update") && is_at(tokens, at + 1, ":") && is_at(tokens, at + 2, ":") {
            found.push((token.line, "`Update::`"));
        }
    }
    found
}

/// No command reads a followed stream outside [`HOME`].
#[test]
fn every_follow_goes_through_the_follow_module() -> anyhow::Result<()> {
    for (file, why) in ALLOWED {
        ensure!(!why.trim().is_empty(), "{file} is allowed with no reason");
    }
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut at_home = 0;
    for source in &sources {
        let reads = stream_reads(&source.tokens);
        if source.path == HOME {
            at_home += reads.len();
            continue;
        }
        if ALLOWED.iter().any(|(file, _)| *file == source.path) {
            continue;
        }
        for (line, what) in reads {
            problems.push(format!(
                "{}:{line}: {what}: a followed stream is read in `{HOME}` alone; implement \
                 its `Source`, saying how the stream ends, and call `follow`",
                source.path
            ));
        }
    }
    for (file, _) in ALLOWED {
        ensure!(
            sources.iter().any(|source| source.path == *file),
            "{file} is allowed but not read: remove the entry"
        );
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        at_home > 0,
        "{HOME} reads no stream; is the scan reading it?"
    );
    Ok(())
}

/// Proves the scan finds a stream read by hand, and nothing else.
#[test]
fn the_scan_finds_a_follow_loop_written_again() -> anyhow::Result<()> {
    let fixture = r"
fn a() { while let Some(e) = stream.next_event().await? {} }
fn b() { match stream.recv().await { Ok(Some(Update::Event(e))) => {} _ => {} } }
fn c() { match x { client::Update::Gone { oldest } => {} } }
fn d() { let _ = StoryUpdate::ALL; fn next_event() {} let u: Update = x; }
";
    let lines: Vec<usize> = stream_reads(&source::tokens(fixture)?)
        .into_iter()
        .map(|(line, _)| line)
        .collect();
    assert_eq!(lines, [2, 3, 4]);
    Ok(())
}
