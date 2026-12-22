//! A secret's value is never in a log line, an error or a panic.
//!
//! # Why this file exists
//!
//! The service holds its webhooks' signing secrets, sealed at rest
//! (`service::secret`). In the clear one is a
//! `SecretValue` (or a token a `service::auth::Secret`), whose `Debug`
//! prints a placeholder and which has no `Display`, so `{:?}` of anything
//! holding one shows nothing; `.expose()` is the one way to its text, each
//! caller listed in `shown_secrets.rs`'s `EXPOSED`. What that list cannot
//! see is where the text goes inside a function allowed it: one
//! `warn!("... {}", key.expose())`, one `Error::Io(format!(.., key.expose()))`
//! would put a signing secret in the journal or in an answer.
//!
//! # The rule
//!
//! In every scanned member's `src`, no `.expose()` call is inside the
//! arguments of a macro that writes a log line, prints, panics or makes an
//! error ([`MACROS`]), nor inside the arguments of an error variant
//! ([`ERRORS`]: `Error::Io(..)` and the rest, `anyhow!`). Test code is not read.
//!
//! # What it cannot see
//!
//! A value taken out first and logged through a variable (`let key =
//! value.expose(); warn!("{key}")`): `shown_secrets.rs` holds `.expose()` to
//! the functions that need it, each saying where its text goes.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, closing, is_at, workspace_sources};

/// The directories this scan does not read, each with why; every other
/// member's is read.
const NOT_SCANNED: &[NotScanned] = &[];

/// The macros whose arguments reach a log line, standard output or error,
/// a panic or an error's text.
const MACROS: &[&str] = &[
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "event",
    "println",
    "eprintln",
    "print",
    "eprint",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "assert",
    "assert_eq",
    "assert_ne",
    "anyhow",
    "bail",
    "ensure",
    "failure",
    "fail",
];

/// The error types whose variants carry text to a caller.
const ERRORS: &[&str] = &["Error", "ApiError", "CliFailure"];

/// The spans (token ranges) of `tokens` whose text reaches a log line or
/// an error: each forbidden macro's arguments, and each error variant's.
fn spans(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for at in 0..tokens.len() {
        let macro_call = tokens[at].word().is_some_and(|word| MACROS.contains(&word))
            && is_at(tokens, at + 1, "!")
            && (is_at(tokens, at + 2, "(")
                || is_at(tokens, at + 2, "[")
                || is_at(tokens, at + 2, "{"));
        if macro_call {
            found.push((at + 2, closing(tokens, at + 2)));
            continue;
        }
        let variant = tokens[at].word().is_some_and(|word| ERRORS.contains(&word))
            && is_at(tokens, at + 1, ":")
            && is_at(tokens, at + 2, ":")
            && tokens.get(at + 3).and_then(Token::word).is_some()
            && is_at(tokens, at + 4, "(");
        if variant {
            found.push((at + 4, closing(tokens, at + 4)));
        } else if tokens[at].is("ApiError") && is_at(tokens, at + 1, "(") {
            found.push((at + 1, closing(tokens, at + 1)));
        }
    }
    found
}

/// The lines of each `.expose()` call in `tokens` inside a span of
/// [`spans`].
fn exposed_in_spans(tokens: &[Token]) -> Vec<usize> {
    let spans = spans(tokens);
    (1..tokens.len())
        .filter(|&at| {
            tokens[at].is("expose") && tokens[at - 1].is(".") && is_at(tokens, at + 1, "(")
        })
        .filter(|at| spans.iter().any(|(open, close)| open < at && at < close))
        .map(|at| tokens[at].line)
        .collect()
}

/// Proves no `.expose()` in a scanned member's `src` is an argument of a
/// log, print, panic or error macro, or of an error variant.
#[test]
fn no_secret_value_reaches_a_log_or_an_error() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut scanned = 0;
    for source in workspace_sources(NOT_SCANNED)? {
        scanned += 1;
        for line in exposed_in_spans(&source.tokens) {
            problems.push(format!(
                "{}:{line}: a secret's text (`.expose()`) is an argument of a log line, a panic \
                 or an error: its value would reach the journal or a caller. Say what failed \
                 in fixed words, never the value",
                source.path
            ));
        }
    }
    ensure!(
        scanned > 0,
        "no source was read; is the scan reading the workspace?"
    );
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds an `.expose()` in a log macro, a panic, an error
/// variant and an `ApiError`, and none in a request's header or a string.
#[test]
fn the_scan_finds_a_value_in_a_log_or_an_error() -> anyhow::Result<()> {
    let fixture = r#"
fn a() { warn!("key {}", key.expose()); }
fn b() { let header = format!("Bearer {}", key.expose()); }
fn c() { Err(Error::Io(format!("{}", key.expose()))) }
fn d() { panic!("{}", key.expose()) }
fn e() { let _ = "warn!(x.expose())"; }
fn f() { ApiError(StatusCode::CONFLICT, key.expose().to_owned()) }
"#;
    assert_eq!(exposed_in_spans(&source::tokens(fixture)?), [2, 4, 5, 7]);
    Ok(())
}
