//! Every place the code parses a response body, checked against the one
//! routine that is allowed to run a parse.
//!
//! # Why this file exists
//!
//! "Is this body markup, and is it safe to parse here" was answered twice:
//! once for the ready-made spiders and once, differently, inside the default
//! meta-refresh middleware, which parsed every page inline with no depth
//! guard. A 60 KB page of nested `<div>` then held an async worker for seven
//! seconds, while the spider refused the same page in milliseconds. The
//! answer for HTML lives in `crawl/src/markup.rs`.
//!
//! The same mistake was then made for a body that is not HTML, where this
//! test did not look: the `robots.txt` middleware parsed each file inline,
//! and a 20 MB file of wildcard rules held a worker for 14.6 seconds. And the
//! HTML guard's own scan ran on the worker before the move to the blocking
//! pool. So the test now checks where every parse runs, not only where HTML
//! is parsed: it reads the `src` of every workspace member but those
//! [`NOT_SCANNED`] names, and fails on any call to a
//! known parser that is not inside a call to `untrusted::parse`, the routine
//! that runs work on a body off the async worker within a byte cap, apart
//! from the parsing primitives a spider author calls by hand.
//!
//! # What counts as parsing
//!
//! A call to `parse_document`, `parse_fragment`, libxml2's `default_html`,
//! `markup::parse_html` or `markup_depth`, whatever the path in front of it;
//! `refreshes_as_written`, the meta-refresh middleware's pass over a page's
//! tags; `Robot::new`, the `robots.txt` parser; `nesting::parse`,
//! `nesting::guarded` and `nesting::depth`, the parses behind the HTML guard;
//! and html5ever's `TreeBuilder::new` and `Tokenizer::new`, which only
//! `nesting.rs` may call, as only it may call `parse_document`, except that
//! the meta-refresh pass may create a tokenizer and nothing more;
//! `Readability::new`, `Readability::from` and `dom_query`'s
//! `Document::from`, which parse a page again in Readability's own DOM,
//! where `extract/readable.rs` copies the page's tree into it instead;
//! `.html()` and `.links()`, which parse the response
//! they are called on; and `.extract(..)` or `Metadata::extract(..)`, which do
//! the same on the response they are given. The `_in` variants take a
//! document that was already parsed and are not counted. **A new parser is
//! added here.** The source is read as tokens by `source/mod.rs`, so
//! doc-comment examples, strings and `#[cfg(test)]` code are not counted
//! either.

use crate::source;

use anyhow::ensure;

use source::{NotScanned, Tok, Token, enclosing_function, render, workspace_sources};

/// The file holding the routine every parse runs inside.
const ROUTINE_FILE: &str = "scratchy/src/untrusted.rs";

/// A function allowed to parse a response body outside the routine.
struct Parser {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function the call is in.
    function: &'static str,
    /// Why it may.
    why: &'static str,
}

/// Every such function. An entry that no longer parses anything fails the
/// test, so this list cannot quietly outlive the code it excuses.
const PARSERS: &[Parser] = &[
    Parser {
        file: "scratchy/src/response.rs",
        function: "html",
        why: "the public parsing primitive; documented as unguarded",
    },
    Parser {
        file: "scratchy/src/response.rs",
        function: "markup_depth",
        why: "the public nesting primitive, for a caller facing arbitrary pages to run where it chooses",
    },
    Parser {
        file: "scratchy/src/response.rs",
        function: "links",
        why: "`html` plus `links_in`, for a spider author",
    },
    Parser {
        file: "scratchy/src/response.rs",
        function: "xpath_nodes",
        why: "the public XPath primitive, behind the `xpath` feature",
    },
    Parser {
        file: "scratchy/src/linkextractor.rs",
        function: "extract",
        why: "`html` plus `extract_in`, for a spider author",
    },
    Parser {
        file: "scratchy/src/metadata/mod.rs",
        function: "extract",
        why: "`html` plus `extract_in`, for a spider author",
    },
    Parser {
        file: "scratchy/src/discover.rs",
        function: "feeds",
        why: "the public feed-autodiscovery primitive: the guarded parse of at most `MAX_BYTES` of \
              a page's text, for a caller to run where it chooses",
    },
    Parser {
        file: "scratchy/src/markup.rs",
        function: "parse_html",
        why: "the unguarded parse behind `Response::html`, for a page a spider author chose; \
              every call to it is checked here like any other parse",
    },
    Parser {
        file: "scratchy/src/nesting.rs",
        function: "build",
        why: "the one place html5ever's tree builder runs, holding the options every HTML parse \
              in the crate shares; reached only through `nesting::parse`, `nesting::guarded` \
              and `nesting::depth`, each checked here like any other parse",
    },
    Parser {
        file: "scratchy/src/middleware/builtin/metarefresh.rs",
        function: "refreshes_as_written",
        why: "the meta-refresh middleware's pass of html5ever's tokenizer over a page, reading \
              which refresh tags were written inside <noscript>; every call to it is checked \
              here like any other parse",
    },
];

/// Functions that parse whatever path they are reached through.
const PARSE_FUNCTIONS: &[&str] = &[
    "parse_document",
    "parse_fragment",
    "default_html",
    "markup_depth",
    "parse_html",
    "refreshes_as_written",
];

/// The HTML parser's own entry points, `scraper`'s and html5ever's alike.
/// Each builds a tree with options of its own choosing, so they are called
/// in [`ONE_PARSE`] only, even inside `untrusted::parse`.
const ENTRY_POINTS: &[&str] = &["parse_document", "parse_fragment"];

/// The parser's entry points named by a path: its tree builder and its
/// tokenizer, which [`ONE_PARSE`] drives by hand. Held to the same rule as
/// [`ENTRY_POINTS`].
const ENTRY_PATHS: &[(&str, &str)] = &[("TreeBuilder", "new"), ("Tokenizer", "new")];

/// The file and function that call [`ENTRY_POINTS`] and [`ENTRY_PATHS`]:
/// the guarded parse in `nesting.rs`.
const ONE_PARSE: (&str, &str) = ("scratchy/src/nesting.rs", "build");

/// The one function besides [`ONE_PARSE`] that may create html5ever's
/// tokenizer, and nothing else the parser offers: the meta-refresh
/// middleware's pass over a page's tags as written. It builds no tree, so it
/// cannot build one with options of its own; it reads where a `<noscript>`
/// ends the way a reader running scripts does, which is what it is for.
const TOKENS_ONLY: (&str, &str) = (
    "scratchy/src/middleware/builtin/metarefresh.rs",
    "refreshes_as_written",
);

/// Functions whose name alone says too little, so they count only behind
/// the path segment given: `Robot::new`, not every `new`.
const PARSE_PATHS: &[(&str, &str)] = &[
    ("Robot", "new"),
    ("nesting", "parse"),
    ("nesting", "guarded"),
    ("nesting", "depth"),
    ("TreeBuilder", "new"),
    ("Tokenizer", "new"),
    ("Readability", "new"),
    ("Readability", "from"),
    ("Document", "from"),
];

/// Types whose `html`, `links` or `extract` parses when named as a path, as
/// in `Response::html(&page)`.
const PARSING_TYPES: &[&str] = &["Response", "LinkExtractor", "Metadata"];

/// Whether the call whose name is the token at `index` parses a body.
fn parses(tokens: &[Token], index: usize) -> bool {
    let Tok::Word(name) = &tokens[index].tok else {
        return false;
    };
    let next_is = |offset: usize, text: &str| {
        tokens
            .get(index + offset)
            .is_some_and(|token| token.is(text))
    };
    // `index.checked_sub` rather than `index - 1`: a call at the very start
    // of a file has nothing before it.
    let before = |back: usize| index.checked_sub(back).and_then(|at| tokens.get(at));
    // `fn markup_depth(` defines the function; it does not call it.
    if !next_is(1, "(") || before(1).is_some_and(|token| token.is("fn")) {
        return false;
    }
    if PARSE_FUNCTIONS.contains(&name.as_str()) {
        return true;
    }
    let behind_a_path = |segment: &str| {
        before(1).is_some_and(|token| token.is(":"))
            && before(2).is_some_and(|token| token.is(":"))
            && before(3).is_some_and(|token| token.is(segment))
    };
    if PARSE_PATHS
        .iter()
        .any(|&(segment, function)| name == function && behind_a_path(segment))
    {
        return true;
    }
    let method = match name.as_str() {
        // No arguments: `.html()` and `.links()` parse their receiver. With
        // arguments they are some other method of the same name.
        "html" | "links" => next_is(2, ")"),
        "extract" => true,
        _ => return false,
    };
    let on_a_value = before(1).is_some_and(|token| token.is("."));
    let on_a_type = before(1).is_some_and(|token| token.is(":"))
        && before(2).is_some_and(|token| token.is(":"))
        && before(3)
            .and_then(Token::word)
            .is_some_and(|word| PARSING_TYPES.contains(&word));
    method && (on_a_value || on_a_type)
}

/// Whether the token at `index` is inside the arguments of a call to
/// `untrusted::parse`, such as the closure it is given.
///
/// Walks back from the token, matching parentheses: an opening one with no
/// closing partner before `index` is one the token is inside. A parse
/// written in a closure defined elsewhere and passed in by name is not found
/// this way, and fails the test; write it inside the call.
fn inside_the_routine(tokens: &[Token], index: usize) -> bool {
    let mut depth = 0_usize;
    for at in (0..index).rev() {
        match tokens[at].tok {
            Tok::Punct(')') => depth += 1,
            Tok::Punct('(') if depth > 0 => depth -= 1,
            Tok::Punct('(') => {
                let named = |back: usize, text: &str| {
                    at.checked_sub(back)
                        .and_then(|before| tokens.get(before))
                        .is_some_and(|token| token.is(text))
                };
                if named(1, "parse") && named(2, ":") && named(3, ":") && named(4, "untrusted") {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[
];

/// Proves no code parses a response body except inside `untrusted::parse`,
/// or in one of the primitives listed in [`PARSERS`].
#[test]
fn every_body_parse_runs_inside_the_shared_routine() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    ensure!(
        sources.iter().any(|source| source.path == ROUTINE_FILE),
        "the shared routine is not where this test looks for it"
    );
    let mut problems = Vec::new();
    let mut used = vec![false; PARSERS.len()];
    for source in &sources {
        let tokens = &source.tokens;
        for index in 0..tokens.len() {
            if !parses(tokens, index) {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            // The entry point called, by its function name or, for a path,
            // its type: `parse_document`, `TreeBuilder`, `Tokenizer`.
            let entry_point = tokens[index].word().and_then(|name| {
                if ENTRY_POINTS.contains(&name) {
                    return Some(name);
                }
                ENTRY_PATHS
                    .iter()
                    .find(|&&(segment, function)| {
                        name == function
                            && index
                                .checked_sub(3)
                                .and_then(|at| tokens.get(at))
                                .is_some_and(|token| token.is(segment))
                    })
                    .map(|&(segment, _)| segment)
            });
            let site = (source.path.as_str(), function);
            let allowed =
                site == ONE_PARSE || (entry_point == Some("Tokenizer") && site == TOKENS_ONLY);
            if entry_point.is_some() && !allowed {
                let end = (index + 6).min(tokens.len());
                let start = index.saturating_sub(4);
                problems.push(format!(
                    "{}:{} in fn {function}: `{}` builds an HTML tree with options of its \
                     own. Call markup::parse_html, which parses with scripting off: a tree \
                     built any other way holds a <noscript> body as text, where the nesting \
                     guard measured elements and Response::html gives a spider author elements",
                    source.path,
                    tokens[index].line,
                    render(&tokens[start..end])
                ));
                continue;
            }
            if inside_the_routine(tokens, index) {
                continue;
            }
            if let Some(entry) = PARSERS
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
                "{}:{} in fn {function}: `{}` parses a response body outside \
                 `untrusted::parse`, on the async worker and with no byte cap. Parse \
                 inside that call (see crawl/src/untrusted.rs for what went wrong \
                 each time a parser did not; HTML goes through markup::parse), or, for \
                 a new public primitive a spider author calls by hand, add it to \
                 PARSERS with the reason",
                source.path,
                tokens[index].line,
                render(&tokens[start..end])
            ));
        }
    }
    for (entry, used) in PARSERS.iter().zip(used) {
        if !used {
            problems.push(format!(
                "PARSERS lists fn {} in {} ({}), which no longer parses anything; \
                 remove the entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
