//! Every "is this the same page" question, checked against the one routine
//! that is allowed to answer it.
//!
//! # Why this file exists
//!
//! The duplicate filter decides by `Request::fingerprint`, which reads a URL
//! with its query sorted, its percent-escapes upper-cased and its fragment
//! dropped. Two other places asked the same question their own way: the
//! engine compared fingerprints and redirect counts before exempting a
//! request going back on the queue, and the meta refresh middleware compared
//! raw URLs, fragment included. A hop to the page itself spelled differently
//! (a `302 Location: /a` on `/a`, a reordered query, a meta refresh to
//! `#main`) was then judged a new page by one check and a duplicate by the
//! filter, and the page was lost. Both now ask `Request::is_same_resource`.
//!
//! This test keeps it one: it reads the `src` of every workspace member and
//! fails on an `==` or `!=` whose operand is a `fingerprint()` call or a
//! `.url` field, outside `Request::is_same_resource`. The source is read as
//! tokens by `source/mod.rs`, so comments, strings and `#[cfg(test)]` code
//! are not counted.

use crate::source;

use anyhow::ensure;

use source::{NotScanned, Token, enclosing_function, render, workspace_sources};

/// The file and function that answer the question.
const ANSWER: (&str, &str) = ("scratchy/src/request.rs", "is_same_resource");

/// A comparison allowed outside [`ANSWER`].
struct Allowed {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function the comparison is in.
    function: &'static str,
    /// Why it may.
    why: &'static str,
}

/// Every such comparison. An entry that no longer compares fails the test,
/// so this list cannot quietly outlive the code it excuses.
///
/// Empty, and meant to stay so: code that asks whether two requests are the
/// same page calls `Request::is_same_resource`.
const ALLOWED: &[Allowed] = &[];

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether the tokens at `index` and after are `==` or `!=`: the lexer gives
/// each character of an operator a token of its own, so `==` is two, and one
/// preceded by `=`, `<`, `>` or `!` is part of another operator.
fn is_equality(tokens: &[Token], index: usize) -> bool {
    let first = &tokens[index];
    let starts = first.is("=") || first.is("!");
    let then_equals = tokens.get(index + 1).is_some_and(|token| token.is("="));
    let part_of_another = index
        .checked_sub(1)
        .and_then(|at| tokens.get(at))
        .is_some_and(|token| ["=", "<", ">", "!"].iter().any(|op| token.is(op)));
    starts && then_equals && !part_of_another
}

/// Whether `operand`, the tokens of one side of a comparison nearest the
/// operator first, ends in a `fingerprint()` call or a `.url` field.
fn names_a_page(operand: &[&Token]) -> bool {
    match operand {
        [close, open, name, ..] if close.is(")") && open.is("(") => name.is("fingerprint"),
        [name, dot, ..] => name.is("url") && dot.is("."),
        _ => false,
    }
}

/// The left operand of the comparison at `index`, nearest the operator
/// first: words, `.`, `&`, `*` and empty calls `()`.
fn left(tokens: &[Token], index: usize) -> Vec<&Token> {
    tokens[..index]
        .iter()
        .rev()
        .take_while(|token| {
            token.word().is_some() || [".", "&", "*", "(", ")"].iter().any(|op| token.is(op))
        })
        .collect()
}

/// The right operand of the comparison at `index`, nearest the operator
/// first, in reverse so [`names_a_page`] reads its end: words, `.`, `&`,
/// `*` and empty calls `()`.
fn right(tokens: &[Token], index: usize) -> Vec<&Token> {
    let mut operand: Vec<&Token> = Vec::new();
    for (at, token) in tokens.iter().enumerate().skip(index + 2) {
        let call = token.is("(") && tokens.get(at + 1).is_some_and(|next| next.is(")"));
        let closes_call = token.is(")") && tokens[at - 1].is("(");
        if token.word().is_some()
            || token.is(".")
            || token.is("&")
            || token.is("*")
            || call
            || closes_call
        {
            operand.push(token);
        } else {
            break;
        }
    }
    operand.reverse();
    operand
}

/// Proves no code compares fingerprints or request URLs to ask whether two
/// requests are the same page, except `Request::is_same_resource` or a
/// function listed in [`ALLOWED`].
#[test]
fn every_same_page_question_goes_through_is_same_resource() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let answer = sources
        .iter()
        .find(|source| source.path == ANSWER.0)
        .ok_or_else(|| anyhow::anyhow!("{} is not there any more", ANSWER.0))?;
    ensure!(
        (0..answer.tokens.len()).any(|index| {
            is_equality(&answer.tokens, index)
                && enclosing_function(&answer.tokens, index) == Some(ANSWER.1)
                && names_a_page(&left(&answer.tokens, index))
        }),
        "fn {} in {} compares no fingerprints, so this test is not looking where the answer is",
        ANSWER.1,
        ANSWER.0
    );
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for source in &sources {
        let tokens = &source.tokens;
        for index in 0..tokens.len() {
            if !is_equality(tokens, index)
                || !(names_a_page(&left(tokens, index)) || names_a_page(&right(tokens, index)))
            {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            if (source.path.as_str(), function) == ANSWER {
                continue;
            }
            if let Some(entry) = ALLOWED
                .iter()
                .position(|entry| entry.file == source.path && entry.function == function)
            {
                used[entry] = true;
                continue;
            }
            let end = (index + 8).min(tokens.len());
            let start = index.saturating_sub(6);
            problems.push(format!(
                "{}:{} in fn {function}: `{}` asks whether two requests are the same page by \
                 comparing their fingerprints or URLs; call `Request::is_same_resource`, the \
                 duplicate filter's own comparison (see its documentation for the pages lost \
                 when three places asked three ways)",
                source.path,
                tokens[index].line,
                render(&tokens[start..end])
            ));
        }
    }
    for (entry, used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists fn {} in {} ({}), which no longer compares; remove the entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
