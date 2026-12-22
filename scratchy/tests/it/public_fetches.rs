//! A request sent outside a crawl run is sent through one of the two
//! downloader constructors of `service/src/outbound.rs`, each of which
//! keeps off private addresses unless a person asked for them:
//! `downloader` for `gns crawl spider health`'s and `gns mcp`'s pages;
//! `poster` for a webhook's deliveries, sent to
//! a private address only inside a range `[webhooks] allow` names.
//!
//! # Why this file exists
//!
//! `gns mcp`'s `spider_health_get` built its downloader from the library's
//! `Settings::default()`, whose `allow_private` is on (a crawl run on
//! one's own machine may read it). An agent, steered by a page it read,
//! could name a spider whose start URL is a loopback or link-local address
//! and have the MCP host fetch it: a request forgery from the person's own
//! machine, on the person's network. The service turns `allow_private`
//! off for everything it fetches; the command line's fetches outside a
//! run did not.
//!
//! # The rule
//!
//! No member but `crawl` (whose engine builds a crawl run's downloader from
//! the run's own settings) calls an `HttpDownloader` constructor outside
//! [`CONSTRUCTORS`] in [`FILE`]; and no such call there or anywhere is
//! handed `Settings::default()` as it is.
//!
//! # What the scan cannot see
//!
//! A downloader built under another name (a re-export, a type alias), or
//! a crawl engine started for a one-off fetch.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, closing, enclosing_function, is_at, workspace_sources};

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// The file holding the constructors.
const FILE: &str = "service/src/outbound.rs";

/// The constructors: of a page's fetch, and of a webhook's delivery.
const CONSTRUCTORS: [&str; 2] = ["downloader", "poster"];

/// Each `HttpDownloader::<constructor>(` call in `tokens`: its line, the
/// function it is in, and whether its argument is `Settings::default()`.
fn constructions(tokens: &[Token]) -> Vec<(usize, Option<&str>, bool)> {
    (0..tokens.len())
        .filter(|&at| {
            tokens[at].is("HttpDownloader")
                && is_at(tokens, at + 1, ":")
                && is_at(tokens, at + 2, ":")
                && tokens.get(at + 3).and_then(Token::word).is_some()
                && is_at(tokens, at + 4, "(")
        })
        .map(|at| {
            let close = closing(tokens, at + 4);
            // `Settings::default()` itself, not a struct a field of which
            // is set and the rest taken from it (`..Settings::default()`).
            let argument = &tokens[at + 5..close];
            let defaulted = !argument.iter().any(|token| token.is("{"))
                && (0..argument.len()).any(|inner| {
                    argument[inner].is("Settings")
                        && is_at(argument, inner + 1, ":")
                        && is_at(argument, inner + 3, "default")
                });
            (tokens[at].line, enclosing_function(tokens, at), defaulted)
        })
        .collect()
}

/// Every downloader outside a crawl run is built by one of the
/// constructors.
#[test]
fn every_fetch_outside_a_run_is_built_by_the_one_constructor() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut in_constructor = 0;
    for source in sources
        .iter()
        .filter(|source| !source.path.starts_with("crawl/"))
    {
        for (line, function, defaulted) in constructions(&source.tokens) {
            if defaulted {
                problems.push(format!(
                    "{}:{line}: builds a downloader from `Settings::default()`, whose \
                     `allow_private` is on: it fetches loopback and private addresses",
                    source.path
                ));
            } else if source.path == FILE
                && function.is_some_and(|function| CONSTRUCTORS.contains(&function))
            {
                in_constructor += 1;
            } else {
                problems.push(format!(
                    "{}:{line}: builds a downloader of its own; fetch through `{FILE}`'s \
                     `{}`, which keep off private addresses",
                    source.path,
                    CONSTRUCTORS.join("` or `")
                ));
            }
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        in_constructor >= CONSTRUCTORS.len(),
        "{FILE}'s `{}` do not each build a downloader; is the scan reading it?",
        CONSTRUCTORS.join("` and `")
    );
    Ok(())
}

/// Proves the scan finds each constructor call, where it is, and an
/// argument of `Settings::default()` as it is (not a struct setting a
/// field over it), and nothing in a string.
#[test]
fn the_scan_finds_a_downloader_built() -> anyhow::Result<()> {
    let fixture = r#"
fn downloader() { HttpDownloader::with_redirects(&settings) }
fn other() { HttpDownloader::new(&scratchy::prelude::Settings::default()) }
fn named() { let _ = "HttpDownloader::new(x)"; HttpDownloader::new(&Settings::default()) }
fn spread() { HttpDownloader::new(&Settings { allow_private: false, ..Settings::default() }) }
"#;
    assert_eq!(
        constructions(&source::tokens(fixture)?),
        [
            (2, Some("downloader"), false),
            (3, Some("other"), true),
            (4, Some("named"), true),
            (5, Some("spread"), false),
        ]
    );
    Ok(())
}
