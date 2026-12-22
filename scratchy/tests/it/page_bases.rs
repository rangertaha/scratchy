//! A relative URL on a page is resolved against the page's base, its
//! `<base href>` honoured, as a browser resolves it: through
//! `Response::base_in` or `extract::Page::base`, both of which call
//! `markup::base` ([`HELPER`]).
//!
//! # Why this file exists
//!
//! The link readers honoured `<base href>`, and two readers beside them did
//! not: `discover::feeds_in` resolved a feed against the URL its caller
//! passed, which the scout passed as the response's own URL, and the
//! `absolute_url` transform resolved against `page.url()`. On `/dir/page`
//! declaring `<base href="/kept/">`, its feed `kept.xml` was read as
//! `/dir/kept.xml`, where a browser reads `/kept/kept.xml`; the scout's
//! `og:image` and a byline's author links were resolved the same wrong way.
//!
//! # The rule
//!
//! In every scanned member's `src` (test code aside), outside the functions
//! [`ALLOWED`] names with why, no URL is resolved against a page's own URL:
//!
//! - no join (`host::join(base, …)`, `base.join(…)`,
//!   `Response::follow_from(base, …)`) whose base is a `.url` field or a
//!   `.url()` call;
//! - no `.url` field or `.url()` call handed to a parameter named `base` of
//!   any function the scan reads that joins or follows, so a resolver taking its base from its
//!   caller cannot be handed the page's URL in its place.
//!
//! # What the scan cannot see
//!
//! A page's URL first bound to a name of its own (`let base =
//! response.url.clone()`), or handed to a parameter named otherwise.

use crate::source;

use anyhow::ensure;
use source::{
    NotScanned, Source, Token, arguments, bare, is_at, receiver_start, workspace_sources,
};

/// The one function deciding a page's base.
const HELPER: (&str, &str) = ("scratchy/src/markup.rs", "base");

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// (file, function, why) for each function allowed to resolve against a
/// URL that is not a page's base.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "scratchy/src/response.rs",
        "follow",
        "`Response::follow`, offered to a spider with no parsed document: it cannot see a \
         `<base href>` without parsing the body, and its documentation sends a page's links \
         to `follow_in` and `follow_from`",
    ),
    (
        "scratchy/src/middleware/builtin/redirect.rs",
        "target",
        "a `Location` header resolves against the URL the response came from (RFC 9110), \
         not against a base the body declares",
    ),
];

/// Whether `expression` ends in a `.url` field or a `.url()` call.
fn is_own_url(expression: &[Token]) -> bool {
    let expression = bare(expression);
    let n = expression.len();
    let field = n >= 2 && expression[n - 1].is("url") && expression[n - 2].is(".");
    let call = n >= 4
        && expression[n - 3].is("url")
        && expression[n - 4].is(".")
        && expression[n - 2].is("(")
        && expression[n - 1].is(")");
    field || call
}

/// The parameter names of every resolver `sources` define (a function
/// whose body joins or follows), `self` left out, by function name.
fn parameters(sources: &[Source]) -> Vec<(String, Vec<Option<String>>)> {
    let mut found = Vec::new();
    for source in sources {
        let tokens = &source.tokens;
        for (at, token) in tokens.iter().enumerate() {
            if !token.is("fn") {
                continue;
            }
            let Some(name) = tokens.get(at + 1).and_then(Token::word) else {
                continue;
            };
            // The parameter list opens at the first `(` after the name and
            // its generics.
            let Some(open) = (at + 2..tokens.len().min(at + 64)).find(|&i| tokens[i].is("("))
            else {
                continue;
            };
            let names = arguments(tokens, open)
                .into_iter()
                .filter(|parameter| !parameter.iter().any(|token| token.is("self")))
                .map(|parameter| {
                    let colon = parameter.iter().position(|token| token.is(":"))?;
                    bare(&parameter[..colon])
                        .last()
                        .and_then(Token::word)
                        .map(ToOwned::to_owned)
                })
                .collect();
            // Only a resolver: a function whose body joins or follows.
            let body = &tokens[open..source::end_of_item(tokens, at).min(tokens.len())];
            if body
                .iter()
                .any(|token| token.is("join") || token.is("follow_from"))
            {
                found.push((name.to_owned(), names));
            }
        }
    }
    found
}

/// Every place in `tokens` a URL is resolved against a page's own URL: the
/// index of the call's name and what it is.
fn own_url_joins(
    tokens: &[Token],
    parameters: &[(String, Vec<Option<String>>)],
) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let Some(name) = token.word() else {
            continue;
        };
        if !is_at(tokens, at + 1, "(") {
            continue;
        }
        let method = at > 0 && tokens[at - 1].is(".");
        let arguments = arguments(tokens, at + 1);
        // `base.join(reference)`: the base is the receiver.
        if method && name == "join" && arguments.len() == 1 {
            let start = receiver_start(tokens, at - 1);
            if is_own_url(&tokens[start..at - 1]) {
                found.push((at, "joins onto a page's own URL".to_owned()));
            }
            continue;
        }
        // `host::join(base, reference)` and `follow_from(base, reference)`.
        let path_join =
            name == "join" && at >= 3 && tokens[at - 1].is(":") && tokens[at - 3].is("host");
        if (path_join || name == "follow_from")
            && arguments.first().is_some_and(|base| is_own_url(base))
        {
            found.push((at, format!("`{name}` against a page's own URL")));
            continue;
        }
        // A page's own URL handed to a parameter named `base`.
        for (index, argument) in arguments.iter().enumerate() {
            if !is_own_url(argument) {
                continue;
            }
            let takes_base = parameters.iter().any(|(function, names)| {
                function == name
                    && names
                        .get(index)
                        .is_some_and(|parameter| parameter.as_deref() == Some("base"))
            });
            if takes_base {
                found.push((at, format!("hands a page's own URL to `{name}`'s `base`")));
            }
        }
    }
    found
}

/// No URL on a page is resolved against the page's own URL outside
/// [`ALLOWED`].
#[test]
fn every_relative_url_resolves_against_the_page_base() -> anyhow::Result<()> {
    for (file, function, why) in ALLOWED {
        ensure!(
            !why.trim().is_empty(),
            "{file} {function} is allowed with no reason"
        );
    }
    let sources = workspace_sources(NOT_SCANNED)?;
    let helper = sources
        .iter()
        .find(|source| source.path == HELPER.0)
        .ok_or_else(|| anyhow::anyhow!("{} is not where this scan looks for it", HELPER.0))?;
    ensure!(
        helper
            .tokens
            .windows(2)
            .any(|pair| pair[0].is("fn") && pair[1].is(HELPER.1)),
        "fn {} is not in {}",
        HELPER.1,
        HELPER.0
    );
    let parameters = parameters(&sources);
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for source in &sources {
        for (at, what) in own_url_joins(&source.tokens, &parameters) {
            let line = source.tokens[at].line;
            let function = source::enclosing_function(&source.tokens, at).unwrap_or("<none>");
            if let Some(entry) = ALLOWED
                .iter()
                .position(|(file, allowed, _)| *file == source.path && *allowed == function)
            {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{line} in fn {function}: {what}. A relative URL on a page resolves against \
                 the page's base, its `<base href>` honoured: take it from \
                 `Response::base_in` or `extract::Page::base`, or add the function to ALLOWED \
                 with why",
                source.path
            ));
        }
    }
    for ((file, function, _), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists fn {function} in {file}, which no longer resolves against a \
                 page's own URL: remove the entry"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each shape the readers bypassed the base by, and
/// passes over a join onto a base.
#[test]
fn the_scan_finds_a_join_onto_a_page_url() -> anyhow::Result<()> {
    let fixture = source::tokens(
        r#"
fn feeds_in(doc: &Html, base: &Url) -> Vec<Url> { host::join(base, href) }
fn push_link(links: &mut Vec<Url>, base: &Url, href: Option<&str>) { host::join(base, href) }
fn a(response: &Response) { response.url.join(href); }
fn b(context: &Context) { crate::host::join(context.url, text); }
fn c(page: &Page) { scratchy::host::join(page.url(), text); }
fn d(response: &Response, doc: &Html) { scratchy::discover::feeds_in(doc, &response.url); }
fn e(response: &Response) { push_link(&mut links, &response.url, href); }
fn f(response: &Response) { Response::follow_from(&response.url, href); }
fn g(response: &Response, doc: &Html) {
    let base = response.base_in(doc);
    crate::host::join(&base, href);
    push_link(&mut links, &base, href);
    parts.join(", ");
    logged(&response.url);
    Client::new(&response.url);
}
fn new(base: &Url) -> Client { Client { base } }
"#,
    )?;
    let sources = [Source {
        path: "scratchy/src/fixture.rs".to_owned(),
        tokens: fixture.clone(),
    }];
    let lines: Vec<usize> = own_url_joins(&fixture, &parameters(&sources))
        .into_iter()
        .map(|(at, _)| fixture[at].line)
        .collect();
    assert_eq!(lines, [4, 5, 6, 7, 8, 9]);
    Ok(())
}
