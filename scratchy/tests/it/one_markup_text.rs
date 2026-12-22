//! Markup is read as text by one function, `scratchy::text::markup_to_text`.
//!
//! # Why this file exists
//!
//! A fragment of HTML in text was turned into its words by hand twice, and
//! the two drifted: a feed entry's title took every `<` for a tag, so
//! `S&P 500 < 4,000 for the first time <b>today</b>` became `S&P 500
//! today`, while an extractor's `strip_html` read a bare `<` as text but
//! decoded seven entities by a chain of `replace`, leaving `&rsquo;` and
//! `&#8217;` raw. One function now strips the tags, decodes every entity
//! through `html_escape` and collapses the whitespace, and both call it.
//!
//! # The rule
//!
//! Outside `crawl/src/text.rs`, no scanned member's `src` names an `in_tag`
//! (a tag state kept by hand) or calls `replace` with an entity literal
//! (`.replace("&amp;", "&")`, a decoding by hand).
//!
//! # What the scan cannot see
//!
//! A tag state under another name, or entities decoded another way (a
//! `match` over the entity's name).

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Tok, Token, is_at, tokens, workspace_sources};

/// The one file that reads markup as text.
const HOME: &str = "scratchy/src/text.rs";

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether `token` is a string literal naming one entity, as `&amp;`.
fn is_entity(token: &Token) -> bool {
    matches!(&token.tok, Tok::Str(text)
        if text.len() > 2 && text.starts_with('&') && text.ends_with(';'))
}

/// The lines of `tokens` reading markup as text by hand.
fn by_hand(tokens: &[Token]) -> Vec<usize> {
    let mut lines: Vec<usize> = (0..tokens.len())
        .filter(|&at| {
            tokens[at].is("in_tag")
                || (tokens[at].is("replace")
                    && is_at(tokens, at + 1, "(")
                    && tokens.get(at + 2).is_some_and(is_entity))
        })
        .map(|at| tokens[at].line)
        .collect();
    lines.dedup();
    lines
}

/// Every fragment of markup is read as text through `markup_to_text`.
#[test]
fn markup_is_read_as_text_through_markup_to_text() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut home = 0;
    for source in &sources {
        let lines = by_hand(&source.tokens);
        if source.path == HOME {
            home += usize::from(source.tokens.iter().any(|token| token.is("markup_to_text")));
            continue;
        }
        for line in lines {
            problems.push(format!("{}:{line}", source.path));
        }
    }
    ensure!(
        home > 0,
        "{HOME} defines no markup_to_text; the scan is out of date"
    );
    ensure!(
        problems.is_empty(),
        "markup read as text by hand: call scratchy::text::markup_to_text, the one \
         reading of tags, a bare `<` and entities:\n{}",
        problems.join("\n")
    );
    Ok(())
}

/// The scan finds a tag state and an entity chain, and leaves an escape
/// (the other way round) and a plain `replace` alone.
#[test]
fn the_scan_finds_markup_read_by_hand() -> anyhow::Result<()> {
    let fixture = "fn f(t: &str) -> String {\n\
                   let mut in_tag = false;\n\
                   let a = t.replace(\"&amp;\", \"&\");\n\
                   let b = t.replace(\"&\", \"&amp;\");\n\
                   t.replace(\"a\", \"b\")\n\
                   }";
    ensure!(
        by_hand(&tokens(fixture)?) == [2, 3],
        "{:?}",
        by_hand(&tokens(fixture)?)
    );
    Ok(())
}
