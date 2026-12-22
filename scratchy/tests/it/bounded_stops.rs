//! No server's stop waits for its open calls without a bound.
//!
//! # Why this file exists
//!
//! `gns service run` stops its servers (the REST API, the gRPC API, the
//! Flight SQL endpoint) and only then writes what the service holds
//! (`service::boot::Booted::stopped`: the detached writes, the tokens'
//! last use, the tracks' held rows, the runs' events). The REST API's stop
//! was bounded, but the gRPC API and the Flight SQL endpoint stopped
//! through tonic's `serve_with_incoming_shutdown`, which waits for every
//! open connection for ever: a Flight `DoGet` whose client stopped reading
//! kept the stop from ever writing, and the kill that followed lost it.
//!
//! Every server now stops through `service::boot::within_grace`, which
//! gives the open calls `STOP_GRACE` past the stop and then drops the
//! server.
//!
//! # The rule
//!
//! In every scanned member's `src` (test code aside), each call of a
//! draining stop ([`DRAINS`]) sits in a function that also calls
//! `within_grace`, but those [`ALLOWED`] lists with why nothing waits on
//! them; and [`HOME`] defines `within_grace`.
//!
//! # What the scan cannot see
//!
//! A server stopped by a name it does not know, or a drain handed to
//! another function that awaits it without the bound.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, functions, workspace_sources};

/// Where the one bound is defined.
const HOME: &str = "service/src/boot/grace.rs";

/// The calls that stop a server by waiting for its open connections.
const DRAINS: &[&str] = &[
    "serve_with_shutdown",
    "serve_with_incoming_shutdown",
    "graceful_shutdown",
    "with_graceful_shutdown",
];

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// (file, function, why) for each drain nothing waits on.
const ALLOWED: &[(&str, &str, &str)] = &[(
    "scratchy/src/metrics.rs",
    "serve",
    "each metrics connection drains in a task of its own, which nothing \
     awaits: the endpoint's stop ends with its accept loop",
)];

/// Each drain in `tokens` whose innermost function never calls
/// `within_grace`: (line, the function's name, the drain).
fn unbounded(tokens: &[Token]) -> Vec<(usize, String, String)> {
    let functions = functions(tokens);
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let Some(drain) = token.word().filter(|word| DRAINS.contains(word)) else {
            continue;
        };
        let innermost = functions
            .iter()
            .filter(|(_, start, end)| *start <= at && at < *end)
            .max_by_key(|(_, start, _)| *start);
        let Some((name, start, end)) = innermost else {
            found.push((token.line, String::new(), drain.to_owned()));
            continue;
        };
        if !tokens[*start..*end]
            .iter()
            .any(|token| token.is("within_grace"))
        {
            found.push((token.line, (*name).to_owned(), drain.to_owned()));
        }
    }
    found
}

/// Every draining stop is bounded by `within_grace`, and the bound exists.
#[test]
fn every_server_stop_is_bounded() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut drains = 0;
    let mut home = false;
    for source in &sources {
        if source.path == HOME {
            home = source
                .tokens
                .windows(2)
                .any(|pair| pair[0].is("fn") && pair[1].is("within_grace"));
            continue;
        }
        drains += source
            .tokens
            .iter()
            .filter(|token| token.word().is_some_and(|word| DRAINS.contains(&word)))
            .count();
        for (line, function, drain) in unbounded(&source.tokens) {
            if let Some(index) = ALLOWED
                .iter()
                .position(|(file, name, _)| source.path == *file && function == *name)
            {
                used[index] = true;
                continue;
            }
            problems.push(format!(
                "{}:{line}: `{drain}` in `{function}` waits for the open calls without \
                 a bound; stop the server through `service::boot::within_grace`",
                source.path
            ));
        }
    }
    for ((file, function, _), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "{file}'s `{function}` is in ALLOWED but drains nothing unbounded"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(home, "{HOME} defines no `fn within_grace`");
    ensure!(
        drains >= 3,
        "the scan found {drains} drains: is it reading?"
    );
    Ok(())
}

/// Proves the scan finds a drain in a function that never bounds it, and
/// passes one whose function does, a drain in a closure of it included.
#[test]
fn the_scan_finds_an_unbounded_stop() -> anyhow::Result<()> {
    let fixture = r#"
async fn a(l: L) { Server::builder().serve_with_incoming_shutdown(l, s).await; }
async fn b(l: L) { let f = Server::builder().serve_with_incoming_shutdown(l, s); within_grace(&c, g, f).await; }
async fn c(h: H) { tokio::spawn(async move { h.graceful_shutdown(None) }); within_grace(&c, g, x).await; }
fn d() { let _ = "serve_with_shutdown"; }
// with_graceful_shutdown
async fn e(r: R) { axum::serve(l, r).with_graceful_shutdown(s).await; }
"#;
    let tokens = source::tokens(fixture)?;
    let found: Vec<(usize, String)> = unbounded(&tokens)
        .into_iter()
        .map(|(line, function, _)| (line, function))
        .collect();
    assert_eq!(found, [(2, "a".to_owned()), (7, "e".to_owned())]);
    Ok(())
}
