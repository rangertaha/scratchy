//! Every walk of a request through downloader middlewares, checked against
//! the one routine that is allowed to make it.
//!
//! # Why this file exists
//!
//! The engine walked each page through the downloader middlewares itself,
//! and emitted the signals the `downloader/*` statistics count. The
//! `robots.txt` fetch was then given a second walk,
//! `DownloaderMiddlewareChain::download`, which emitted none. The middlewares
//! count whatever passes them, so a failing `robots.txt` showed up as page
//! retries in `retry/*` while `downloader/*` left it out; and the second walk
//! could not say which half of the chain had dropped a request, which the
//! engine reports as two different signals. Every rule about the walk had to
//! be written twice and kept the same by hand.
//!
//! There is one walk now, and this test keeps it one: it reads the `src` of
//! every workspace member and fails on any call to `process_request`,
//! `process_response` or `process_error` outside
//! `crawl/src/middleware/downloader.rs`. Calling one of them on a single
//! middleware, outside a test, is a walk too, only a shorter one.
//!
//! The source is read as tokens by `source/mod.rs`, so comments, strings and
//! `#[cfg(test)]` code are not counted.

use crate::source;

use anyhow::ensure;

use source::{NotScanned, Token, enclosing_function, render, workspace_sources};

/// The file the walk lives in.
const WALK: &str = "scratchy/src/middleware/downloader.rs";

/// The hooks a walk calls.
const HOOKS: &[&str] = &["process_request", "process_response", "process_error"];

/// A function allowed to call a hook outside the walk.
struct Walker {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function the call is in.
    function: &'static str,
    /// Why it may.
    why: &'static str,
}

/// Every such function. An entry that no longer calls a hook fails the test,
/// so this list cannot quietly outlive the code it excuses.
///
/// Empty, and meant to stay so: a function that needs a request sent through
/// downloader middlewares calls `DownloaderMiddlewareChain::download`.
const WALKERS: &[Walker] = &[];

/// Whether the token at `index` is a call to one of the [`HOOKS`]: the name,
/// after a `.` or a `::`, before a `(`. A definition (`fn process_request(`)
/// is not a call.
fn calls_a_hook(tokens: &[Token], index: usize) -> bool {
    let Some(name) = tokens[index].word() else {
        return false;
    };
    if !HOOKS.contains(&name) || !tokens.get(index + 1).is_some_and(|token| token.is("(")) {
        return false;
    }
    let before = |back: usize| index.checked_sub(back).and_then(|at| tokens.get(at));
    let on_a_value = before(1).is_some_and(|token| token.is("."));
    let on_a_path = before(1).is_some_and(|token| token.is(":"))
        && before(2).is_some_and(|token| token.is(":"));
    on_a_value || on_a_path
}

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Proves no code walks a request through downloader middlewares except
/// `DownloaderMiddlewareChain::download`, or a function listed in
/// [`WALKERS`].
#[test]
fn every_downloader_middleware_walk_goes_through_the_chain() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let walk = sources
        .iter()
        .find(|source| source.path == WALK)
        .ok_or_else(|| anyhow::anyhow!("the walk is not in {WALK} any more"))?;
    ensure!(
        (0..walk.tokens.len()).any(|index| calls_a_hook(&walk.tokens, index)),
        "{WALK} calls no hook, so this test is not looking where the walk is"
    );
    let mut problems = Vec::new();
    let mut used = vec![false; WALKERS.len()];
    for source in sources.iter().filter(|source| source.path != WALK) {
        let tokens = &source.tokens;
        for index in 0..tokens.len() {
            if !calls_a_hook(tokens, index) {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            if let Some(entry) = WALKERS
                .iter()
                .position(|entry| entry.file == source.path && entry.function == function)
            {
                used[entry] = true;
                continue;
            }
            // Enough of the line to recognise the call by.
            let end = (index + 6).min(tokens.len());
            let start = index.saturating_sub(4);
            problems.push(format!(
                "{}:{} in fn {function}: `{}` walks a request through downloader \
                 middlewares outside `DownloaderMiddlewareChain::download`. Send it \
                 through that method with a `DownloadObserver` (see its documentation \
                 for what went wrong when there were two walks)",
                source.path,
                tokens[index].line,
                render(&tokens[start..end])
            ));
        }
    }
    for (entry, used) in WALKERS.iter().zip(used) {
        if !used {
            problems.push(format!(
                "WALKERS lists fn {} in {} ({}), which no longer calls a hook; \
                 remove the entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
