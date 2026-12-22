//! No prose describes a feature the code no longer has.
//!
//! # Why this file exists
//!
//! The service once ran as a cluster: several instances over one remote
//! store, a node registry, `--advertise` and `node.addr`, leases. Three
//! commits removed it (363e95ea1, 9cbf392ad, 8d5fec59d), and one
//! `gns service run` now owns its embedded store. The code went; its
//! vocabulary stayed. Six follow-up commits each found more of it
//! (93d721c10, c229db8e1, b36776db1, cd34ca452, f5651a0eb, 444d630f7),
//! and still about 120 sites said "another instance", "every instance",
//! "cluster store" or `TiKV`, one of them in a refusal a user reads. A
//! search by hand finds what its author thought to search for.
//!
//! # The rule
//!
//! Every tracked text file ([`EXTENSIONS`]) outside [`NOT_SCANNED`] is
//! read, case-insensitively, for each phrase of [`REMOVED`], and fails on
//! any it holds that [`ALLOWED`] does not name. The next removal adds its
//! rows here in the same commit (CONTRIBUTING.rst says so): its flags, its
//! config keys and the phrases that described it.
//!
//! `docs/_build` and every `target` directory are never read: git ignores
//! them, and `source::tracked_files` lists what git tracks.
//!
//! # What the scan cannot see
//!
//! A phrase not in the table, and one split across two lines.

use std::fs;

use anyhow::{Context as _, Result, ensure};

use crate::source::{NotScanned, has_extension, tracked_files, workspace_root};

/// A phrase a removal made untrue, the commit that removed what it
/// describes, and what is true instead.
type Removed = (&'static str, &'static str, &'static str);

/// The phrases refused, lower case.
const REMOVED: &[Removed] = &[
    (
        "another instance",
        "363e95ea1",
        "one service owns the store; a concurrent writer is a request, a step or a worker",
    ),
    ("other instances", "363e95ea1", "one service owns the store"),
    (
        "every instance",
        "363e95ea1",
        "one service runs every stage, step and loop",
    ),
    ("each instance", "363e95ea1", "one service runs it"),
    (
        "any instance",
        "363e95ea1",
        "one service answers every call",
    ),
    (
        "two instances",
        "363e95ea1",
        "two writers at once are two requests, steps or schedulers of the one service",
    ),
    (
        "several instances",
        "363e95ea1",
        "one service owns the store",
    ),
    (
        "whichever instance",
        "363e95ea1",
        "the service, while it crawls",
    ),
    ("instances share", "363e95ea1", "one service owns the store"),
    ("instance of a cluster", "363e95ea1", "there is no cluster"),
    (
        "instance sharing",
        "363e95ea1",
        "one service owns its store and its `[series] url`",
    ),
    (
        "cluster store",
        "363e95ea1",
        "the store is embedded, its directory locked by the one service",
    ),
    ("cluster-wide", "9cbf392ad", "leases went with the cluster"),
    ("a cluster's", "363e95ea1", "there is no cluster"),
    ("the cluster's", "363e95ea1", "there is no cluster"),
    (
        "tikv",
        "363e95ea1",
        "the store is SurrealDB embedded in the service",
    ),
    (
        "node registry",
        "363e95ea1",
        "there are no nodes to register",
    ),
    (
        "--advertise",
        "363e95ea1",
        "no instance redirects to another",
    ),
    (
        "node.addr",
        "363e95ea1",
        "there are no nodes to redirect to",
    ),
    (
        "gns/queue",
        "f7d006599",
        "every run's crawl queue is in gns/crawl",
    ),
    (
        "gns`/`queue",
        "f7d006599",
        "every run's crawl queue is in `gns`/`crawl`",
    ),
    (
        "gns``/``queue",
        "f7d006599",
        "every run's crawl queue is in ``gns``/``crawl``",
    ),
    (
        "queue_db",
        "f7d006599",
        "the queue's tables are in the crawl database, CRAWL_DB",
    ),
    (
        "three databases",
        "f7d006599",
        "the store is two databases, gns/crawl and gns/service",
    ),
];

/// The extensions of the files read: the text that says what the code does.
const EXTENSIONS: &[&str] = &[
    "rs", "rst", "md", "toml", "json", "hcl", "py", "yml", "yaml",
];

/// The tracked paths not read, a directory ending in `/`, each with why.
/// An entry naming no tracked file fails, so a stale one is removed.
const NOT_SCANNED: &[NotScanned] = &[
    (
        "crawl/",
        "the crawl library does run several crawler processes over one queue \
         (`SurrealScheduler::with_db`), so its instances are real; this scan is in it",
    ),
    (
        "docs/crawler/",
        "the crawl library's guides, which describe its several processes over one queue",
    ),
    (
        "CHANGELOG.md",
        "the history of what was removed, which names it",
    ),
    (
        "docs/spec.md",
        "the agreed plan, whose decisions record what was removed and why",
    ),
    (
        "spiders/",
        "the catalogue of sites to crawl, whose host names (tikvibes.fr) are no prose",
    ),
];

/// A file that may hold a phrase, with why: a genuine use, not a leftover.
/// An entry whose file no longer holds the phrase fails, so a stale one is
/// removed.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("Cargo.toml", "tikv", JEMALLOC),
    ("cli/Cargo.toml", "tikv", JEMALLOC),
    ("cli/src/allocator.rs", "tikv", JEMALLOC),
];

/// Why the allocator's files may say "tikv".
const JEMALLOC: &str = "the allocator's crates (`tikv-jemallocator`), named for the TiKV \
                        project that keeps them, not the removed store";

/// Whether `path` is read: one of [`EXTENSIONS`], under no entry of
/// [`NOT_SCANNED`].
fn scanned(path: &str) -> bool {
    EXTENSIONS
        .iter()
        .any(|extension| has_extension(path, extension))
        && !NOT_SCANNED
            .iter()
            .any(|(skipped, _)| excludes(skipped, path))
}

/// Whether the [`NOT_SCANNED`] entry `skipped` covers `path`.
fn excludes(skipped: &str, path: &str) -> bool {
    if skipped.ends_with('/') {
        path.starts_with(skipped)
    } else {
        path == skipped
    }
}

/// Each line of `text` holding a phrase of `removed`, in any case: its
/// number from 1 and the phrase.
fn finds<'a>(text: &str, removed: &'a [Removed]) -> Vec<(usize, &'a str)> {
    // Lower-cased whole, once: a file is searched for each phrase, and a
    // line is counted only where one is found.
    let text = text.to_lowercase();
    let mut found = Vec::new();
    for (phrase, _, _) in removed {
        for (at, _) in text.match_indices(phrase) {
            found.push((text[..at].matches('\n').count() + 1, *phrase));
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// No scanned file holds a removed feature's vocabulary.
#[test]
fn no_prose_describes_a_removed_feature() -> Result<()> {
    let root = workspace_root();
    let files = tracked_files()?;
    let mut problems = Vec::new();
    for (skipped, why) in NOT_SCANNED {
        if why.trim().is_empty() {
            problems.push(format!("the NOT_SCANNED entry {skipped} gives no reason"));
        }
        if !files.iter().any(|path| excludes(skipped, path)) {
            problems.push(format!(
                "the NOT_SCANNED entry {skipped} names no tracked file; remove it"
            ));
        }
    }
    let mut used = vec![false; ALLOWED.len()];
    let mut read = 0_usize;
    for path in files.iter().filter(|path| scanned(path)) {
        let Ok(text) = fs::read_to_string(root.join(path)) else {
            continue;
        };
        read += 1;
        for (line, phrase) in finds(&text, REMOVED) {
            if let Some(at) = ALLOWED
                .iter()
                .position(|(file, allowed, _)| file == path && *allowed == phrase)
            {
                used[at] = true;
                continue;
            }
            let (_, commit, instead) = REMOVED
                .iter()
                .find(|(removed, _, _)| *removed == phrase)
                .context("a phrase found is in the table")?;
            problems.push(format!(
                "{path}:{line}: says {phrase:?}, which {commit} removed: {instead}. \
                 Reword it to what is true now"
            ));
        }
    }
    for ((file, phrase, why), used) in ALLOWED.iter().zip(used) {
        if why.trim().is_empty() {
            problems.push(format!(
                "the ALLOWED entry {file} {phrase:?} gives no reason"
            ));
        }
        if !used {
            problems.push(format!(
                "the ALLOWED entry {file} {phrase:?} matches nothing any more; remove it"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        read > 500,
        "read only {read} files; is the list of tracked files broken?"
    );
    Ok(())
}

/// Proves the scan finds a phrase in any case, on its line, and nothing
/// in a line without one; and that the exclusions cover what they name.
#[test]
fn the_scan_finds_a_removed_phrase_in_any_case() {
    let fixture = "fn a() {}\n// Another Instance seeded it.\n// see the TiKV docs\n// a cluster of stories\n";
    assert_eq!(
        finds(fixture, REMOVED),
        [(2, "another instance"), (3, "tikv")]
    );
    assert!(scanned("service/src/lib.rs"));
    assert!(scanned("docs/index.rst"));
    assert!(!scanned("docs/crawler/scheduler.rst"));
    assert!(!scanned("scratchy/src/lib.rs"));
    assert!(!scanned("CHANGELOG.md"));
    assert!(!scanned("service/Makefile"));
}
