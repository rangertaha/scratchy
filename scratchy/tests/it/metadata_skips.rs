//! Every refusal of the metadata extractors' budget is recorded in
//! `skipped`.
//!
//! # Why this file exists
//!
//! `skipped` is how a consumer of `scratchy::metadata::Metadata` tells "the
//! page has none" from "the page had some and it was not kept". The budget's
//! charges once answered `bool`, and recording a refusal was a second call
//! beside each one, which six of them left out: a microdata item came out
//! typed `[]` or without its `itemid`, a property whose value had been paid
//! for lost it to its name, an `RDFa` resource lost its id, a `prefix`
//! declaration vanished and left later terms unexpanded, and a refused
//! `vocab` switched off the one around it, so a cheap `typeof="Person"` came
//! out as the bare word. `skipped` said nothing.
//!
//! Now every charge on `Budget` (in `crawl/src/metadata/mod.rs`) answers
//! `Result<(), Refused>`, and a `Refused` is spent only by recording it. The
//! compiler holds a charge nobody looks at (`must_use`), and the crate's own
//! tests panic on a refusal dropped unrecorded. What neither sees is a
//! refusal thrown away on a path no test reaches, through `.is_err()`,
//! `.ok()`, `let _ =` or `Err(_)`. So this test reads the `src` of every
//! workspace member and fails on a charge consumed any way but the three
//! that record it:
//!
//! * `budget.take_entry().or_record(skipped, || …)`, which records and says
//!   whether it was taken;
//! * `if let Err(refused) = budget.take_work(1) { … }`, which binds the
//!   refusal by name, for a caller that records it with `refused.record`
//!   after doing something else first (the compiler holds the name to being
//!   used);
//! * `budget.take_entry()?`, passing it on to a caller that does one of
//!   these.
//!
//! It also fails on code reading or writing the budget's allowances directly
//! outside `Budget`'s own methods, which is how a check could skip the
//! charges altogether.
//!
//! The source is read as tokens by `source/mod.rs`, so comments, strings and
//! `#[cfg(test)]` code are not counted.

use crate::source;

use anyhow::ensure;

use source::{
    NotScanned, Token, closing, enclosing_function, is_at, receiver_start, render, tokens,
    workspace_sources,
};

/// The files holding the budget and the extractors that spend it.
const METADATA: &str = "scratchy/src/metadata/";

/// The budget's charges, each answering `Result<(), Refused>`.
const CHARGES: &[&str] = &[
    "take_entry",
    "take_bytes",
    "check_bytes",
    "take_work",
    "take_copy",
    "take_work_and_bytes",
];

/// The budget's allowances.
const ALLOWANCES: &[&str] = &["entries", "bytes", "work"];

/// `Budget`'s own methods, the only code that touches [`ALLOWANCES`].
const BUDGET_METHODS: &[&str] = &[
    "new",
    "take_entry",
    "take_bytes",
    "check_bytes",
    "take_work",
    "take_copy",
    "take_work_and_bytes",
];

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether the method call named at `index` (after its `.`) is bound as
/// `let Err(name) = <receiver>.charge(…)`, with a name and not `_`.
fn bound_by_name(tokens: &[Token], index: usize) -> bool {
    let start = receiver_start(tokens, index - 1);
    let before = |back: usize| start.checked_sub(back).and_then(|at| tokens.get(at));
    before(1).is_some_and(|token| token.is("="))
        && before(2).is_some_and(|token| token.is(")"))
        && before(3)
            .and_then(Token::word)
            .is_some_and(|name| name != "_")
        && before(4).is_some_and(|token| token.is("("))
        && before(5).is_some_and(|token| token.is("Err"))
        && before(6).is_some_and(|token| token.is("let"))
}

/// The places in `tokens` where a charge is consumed without recording what
/// it refused, or an allowance is touched outside `Budget`, as
/// `(line, excerpt, what)`.
fn unrecorded(tokens: &[Token]) -> Vec<(usize, String, &'static str)> {
    let mut found = Vec::new();
    let excerpt = |index: usize| {
        let start = index.saturating_sub(4);
        let end = (index + 8).min(tokens.len());
        render(&tokens[start..end])
    };
    for index in 1..tokens.len() {
        let Some(name) = tokens[index].word() else {
            continue;
        };
        if !tokens[index - 1].is(".") {
            continue;
        }
        let calls = is_at(tokens, index + 1, "(");
        if CHARGES.contains(&name) && calls {
            let after = closing(tokens, index + 1);
            let recorded = (is_at(tokens, after, ".") && is_at(tokens, after + 1, "or_record"))
                || is_at(tokens, after, "?")
                || bound_by_name(tokens, index);
            if !recorded {
                found.push((
                    tokens[index].line,
                    excerpt(index),
                    "consumes a budget charge without recording its refusal",
                ));
            }
        } else if ALLOWANCES.contains(&name)
            && !calls
            && !enclosing_function(tokens, index).is_some_and(|f| BUDGET_METHODS.contains(&f))
        {
            found.push((
                tokens[index].line,
                excerpt(index),
                "touches a budget allowance outside `Budget`'s methods",
            ));
        }
    }
    found
}

/// Proves the scan passes the three recording shapes and finds each way of
/// throwing a refusal away.
#[test]
fn the_scan_knows_a_recorded_charge_from_a_dropped_one() -> anyhow::Result<()> {
    let fixture = tokens(
        r"
        fn fine(budget: &mut Budget, skipped: &mut Vec<Skipped>) -> Charge {
            if !budget.take_entry().or_record(skipped, || String::new()) { return Ok(()); }
            if let Err(refused) = self.budget.take_work(1) { refused.record(skipped, String::new); }
            budget.take_copy(value.weight())?;
            Ok(())
        }
        fn dropped(budget: &mut Budget) {
            if budget.take_entry().is_err() { return; }
            let _ = budget.take_bytes(3);
            if let Err(_) = budget.take_work(1) { return; }
            if budget.bytes < 3 { return; }
        }
        ",
    )?;
    let lines: Vec<usize> = unrecorded(&fixture)
        .into_iter()
        .map(|(line, _, _)| line)
        .collect();
    ensure!(
        lines == [9, 10, 11, 12],
        "exactly the four lines of fn dropped are found: {lines:?}"
    );
    Ok(())
}

/// Proves every refusal of the metadata budget is recorded: no charge is
/// consumed but through `or_record`, a named `Err` binding or `?`, and no
/// code reads the allowances past the charges.
#[test]
fn every_budget_refusal_is_recorded() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let metadata: Vec<_> = sources
        .iter()
        .filter(|source| source.path.starts_with(METADATA))
        .collect();
    let charges = metadata
        .iter()
        .flat_map(|source| source.tokens.iter())
        .filter(|token| CHARGES.iter().any(|charge| token.is(charge)))
        .count();
    ensure!(
        charges > 20,
        "found {charges} budget charges under {METADATA}; is the scan looking where the \
         extractors are?"
    );
    let mut problems = Vec::new();
    for source in metadata {
        for (line, excerpt, what) in unrecorded(&source.tokens) {
            problems.push(format!(
                "{}:{line}: `{excerpt}` {what}. Charge through `Budget` and spend the \
                 refusal with `.or_record(skipped, || …)`, `let Err(refused) = …` followed by \
                 `refused.record`, or `?`",
                source.path
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
