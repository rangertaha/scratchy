//! Work stopped by its caller's stop is `Error::Stopped`, never a busy
//! store's `Error::Conflict`.
//!
//! # Why this file exists
//!
//! A request to the model worker whose caller's stop fired, a pipeline
//! batch and the stories step stopped part way all answered
//! `Error::Conflict`, the error of a store that lost a transaction
//! conflict. A conflict says "busy, try again": the store's writes retry
//! it, an API caller is told the store is busy, and a step's outcome is a
//! failure unless its own stop happened to fire. `Error::Stopped` says
//! what happened, and every reader of an error treats it as the stop's.
//!
//! # The rule
//!
//! In every scanned member's `src` and tests, no `Conflict(` is followed,
//! within its parentheses, by a string literal naming a stop (`stop`,
//! `stopped`, `stopping`): that is `Error::Stopped`.
//!
//! # What the scan cannot see
//!
//! A message built elsewhere and passed to `Conflict` by name.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Tok, closing, workspace_sources};

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Proves no `Conflict(...)` carries words of a stop.
#[test]
fn stopped_work_is_never_a_conflict() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut read = 0usize;
    for source in &sources {
        read += 1;
        let tokens = &source.tokens;
        for (at, token) in tokens.iter().enumerate() {
            if !token.is("Conflict") || !tokens.get(at + 1).is_some_and(|next| next.is("(")) {
                continue;
            }
            let end = closing(tokens, at + 1);
            let stop = tokens[at + 1..end.min(tokens.len())]
                .iter()
                .any(|inner| matches!(&inner.tok, Tok::Str(text) if text.contains("stop")));
            if stop {
                problems.push(format!(
                    "{}:{}: a stop answered as a busy store's conflict; answer \
                     `Error::Stopped`",
                    source.path, token.line
                ));
            }
        }
    }
    ensure!(read > 0, "the scan read no source");
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
