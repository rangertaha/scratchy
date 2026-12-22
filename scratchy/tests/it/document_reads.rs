//! Every reading of a parsed page, checked against the one routine that
//! reads it off the async worker.
//!
//! # Why this file exists
//!
//! `markup::parse` moved the parse of a page to the blocking pool, and every
//! reader then walked the tree it handed back on the async worker:
//! `LinkSpider`'s links and title, `MetaSpider`'s metadata, one walk per rule
//! in `RuleSpider`, the meta-refresh middleware's search. Each walk is
//! computation with no `await` in it, and each amplification a page could make
//! a reader do landed on the worker because of it: a URL built per link from a
//! 1 MB `<base href>` (20 GB for a 1.3 MB page), a link's text copied once per
//! nested anchor (500 MB for 1 MB), an `RDFa` IRI copied per term (160 GB for
//! 1.4 MB). `markup::read` parses and reads in one trip to the blocking pool
//! and hands back only what was read.
//!
//! This test keeps it the one way: it reads the `src` of every workspace
//! member but those [`NOT_SCANNED`] names, and fails on a call to
//! `markup::parse`, or a use of `Markup::Document(` (the parsed tree, out
//! of `Response::document`'s answer), outside `crawl/src/markup.rs`,
//! apart from the public primitives [`PRIMITIVES`] lists. The source is read
//! as tokens by `source/mod.rs`, so comments, strings and `#[cfg(test)]` code
//! are not counted.

use crate::source;

use anyhow::ensure;

use source::{NotScanned, Token, enclosing_function, render, workspace_sources};

/// The file the routine lives in.
const ROUTINE_FILE: &str = "scratchy/src/markup.rs";

/// A function allowed to take the parsed tree itself.
struct Primitive {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function the call is in.
    function: &'static str,
    /// Why it may.
    why: &'static str,
}

/// Every such function. An entry that no longer takes the tree fails the
/// test, so this list cannot quietly outlive the code it excuses.
const PRIMITIVES: &[Primitive] = &[Primitive {
    file: "scratchy/src/response.rs",
    function: "document",
    why: "the public guarded parse, `Response::document`, for a spider author who reads the tree himself",
}];

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether the token at `index` is a call to `markup::parse(` or a use
/// of `Markup::Document(`.
fn takes_the_tree(tokens: &[Token], index: usize) -> bool {
    let Some(name) = tokens[index].word() else {
        return false;
    };
    if !tokens.get(index + 1).is_some_and(|token| token.is("(")) {
        return false;
    }
    let before = |back: usize| index.checked_sub(back).and_then(|at| tokens.get(at));
    match name {
        "Document" => {
            before(1).is_some_and(|token| token.is(":"))
                && before(2).is_some_and(|token| token.is(":"))
                && before(3).is_some_and(|token| token.is("Markup"))
        }
        "parse" => {
            before(1).is_some_and(|token| token.is(":"))
                && before(2).is_some_and(|token| token.is(":"))
                && before(3).is_some_and(|token| token.is("markup"))
        }
        _ => false,
    }
}

/// Proves no code takes a parsed page's tree onto the async worker except
/// through `markup::read`, or in one of the primitives listed in
/// [`PRIMITIVES`].
#[test]
fn every_page_is_read_off_the_async_worker() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    ensure!(
        sources.iter().any(|source| source.path == ROUTINE_FILE),
        "{ROUTINE_FILE} is not among the sources, so this test is not looking where the routine is"
    );
    let mut problems = Vec::new();
    let mut used = vec![false; PRIMITIVES.len()];
    for source in sources.iter().filter(|source| source.path != ROUTINE_FILE) {
        let tokens = &source.tokens;
        for index in 0..tokens.len() {
            if !takes_the_tree(tokens, index) {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            if let Some(entry) = PRIMITIVES
                .iter()
                .position(|entry| entry.file == source.path && entry.function == function)
            {
                used[entry] = true;
                continue;
            }
            let end = (index + 6).min(tokens.len());
            let start = index.saturating_sub(4);
            problems.push(format!(
                "{}:{} in fn {function}: `{}` takes a parsed page onto the async worker. \
                 Read it through `markup::read`, which parses and reads on the blocking pool \
                 (see its documentation for the pages that made it so)",
                source.path,
                tokens[index].line,
                render(&tokens[start..end])
            ));
        }
    }
    for (entry, used) in PRIMITIVES.iter().zip(used) {
        if !used {
            problems.push(format!(
                "PRIMITIVES lists fn {} in {} ({}), which no longer takes the tree; \
                 remove the entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan recognises each shape it looks for and nothing else.
#[test]
fn the_scan_sees_each_way_to_take_the_tree() -> anyhow::Result<()> {
    let found = |text: &str| -> anyhow::Result<bool> {
        let tokens = source::tokens(text)?;
        Ok((0..tokens.len()).any(|index| takes_the_tree(&tokens, index)))
    };
    ensure!(found("fn f() { markup::parse(&response); }")?);
    ensure!(found("fn f() { crate::markup::parse(self); }")?);
    ensure!(found(
        "fn f() { if let Markup::Document(doc) = response.document().await {} }"
    )?);
    ensure!(!found("fn f() { markup::read(&response, |r, d| ()); }")?);
    ensure!(!found("fn f() { url::Url::parse(text); }")?);
    ensure!(!found("fn f() { Parsed::Document(doc); }")?);
    Ok(())
}
