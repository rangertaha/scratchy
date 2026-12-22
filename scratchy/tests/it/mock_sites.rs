//! Every test starts its wiremock servers as `scratchy::mock_site::MockSite`.
//!
//! # Why this file exists
//!
//! Dropping a `wiremock::MockServer` blocks the dropping thread on a tokio
//! lock through `futures::executor::block_on`. Dropped at the end of a
//! test's async body, inside a tokio poll whose cooperative budget that body
//! had spent, the lock answers `Pending` forever and the thread spins in the
//! drop. `learn::a_learn_not_replacing_composes_the_better_stored_rule` hung
//! so for hours, after its last assertion, inside `make test CI=1`, and
//! `event_files::a_reader_after_a_restart_gets_the_whole_run`, which drops a
//! server as it ends too, hung there for a day. A
//! `MockSite` drops its server on a thread outside every runtime
//! (`crawl/src/mock_site.rs` says how).
//!
//! # What the scan reads
//!
//! Every workspace member's tests and the `#[cfg(test)]` items of its `src`,
//! and every member's `src` besides, but the directories [`NOT_SCANNED`]
//! names. It fails on the word `MockServer` anywhere but in
//! `crawl/src/mock_site.rs`: a test that names the type can start one, own
//! one or drop one, and a `MockSite` reaches the server through `Deref`
//! wherever a `&MockServer` is asked for.
//!
//! # What it cannot see
//!
//! A server reached through a re-export under another name, or one built by
//! a macro.

use crate::source;

use anyhow::{Result, ensure};
use source::{NotScanned, Source, all_tokens, test_sources, workspace_sources};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// The one file that may name `MockServer`: the wrapper's.
const WRAPPER: &str = "scratchy/src/mock_site.rs";

/// The lines of `source` that name `MockServer`.
fn named(source: &Source) -> Vec<usize> {
    source
        .tokens
        .iter()
        .filter(|token| token.is("MockServer"))
        .map(|token| token.line)
        .collect()
}

/// Proves no test starts, owns or drops a `wiremock::MockServer` but
/// through `MockSite`.
#[test]
fn every_mock_server_is_a_mock_site() -> Result<()> {
    let mut sources = test_sources(NOT_SCANNED)?;
    sources.extend(workspace_sources(NOT_SCANNED)?);
    ensure!(
        sources.iter().any(|source| source.path == WRAPPER),
        "{WRAPPER} is not among the sources read; did the wrapper move?"
    );
    let mut problems = Vec::new();
    for source in sources.iter().filter(|source| source.path != WRAPPER) {
        for line in named(source) {
            problems.push(format!(
                "{}:{line}: names `MockServer`, whose drop can hang the test that drops it; start \
                 the server with `scratchy::mock_site::MockSite::start()` and pass `&MockSite` \
                 where a `&MockServer` is asked for",
                source.path
            ));
        }
    }
    problems.sort();
    problems.dedup();
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Spends what is left of the running task's cooperative budget without
/// yielding: each uncontended lock is ready at once and costs one unit.
async fn spend_the_budget() {
    let lock = tokio::sync::Mutex::new(());
    while tokio::task::coop::has_budget_remaining() {
        drop(lock.lock().await);
    }
}

/// Proves a `MockSite` dropped in a poll that spent its budget is dropped,
/// where a bare `MockServer` spins in its drop forever: with this body and
/// the server a `MockServer`, the test never ends.
#[tokio::test]
async fn a_mock_site_is_dropped_after_the_budget_is_spent() {
    let site = scratchy::mock_site::MockSite::start().await;
    spend_the_budget().await;
    assert!(
        !tokio::task::coop::has_budget_remaining(),
        "the budget is spent"
    );
    drop(site);
}

/// Proves the scan finds the type named in each place a test could name it,
/// and passes a `MockSite`.
#[test]
fn the_scan_finds_every_mock_server() -> Result<()> {
    let fixture = r"
        use wiremock::{Mock, MockServer};
        async fn site() -> wiremock::MockServer { MockServer::start().await }
        async fn fine() -> MockSite { MockSite::start().await }
    ";
    let source = Source {
        path: "fixture.rs".to_owned(),
        tokens: all_tokens(fixture)?,
    };
    ensure!(named(&source) == [2, 3, 3], "{:?}", named(&source));
    Ok(())
}
