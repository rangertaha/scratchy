//! Every scan of the workspace reads every member, or says why not.
//!
//! # Why this file exists
//!
//! The scans that read the code (`shown_errors.rs`, `wall_clock.rs`,
//! `doc_comments.rs` and a dozen more) each named the directories they read
//! by hand: `crawl/src` and `cli/src`, sometimes `crawl/tests` and
//! `cli/tests`. `service` and `client` joined the workspace later, and fell
//! outside most of them, so a sleep in a `service` test, a derived `Debug`
//! over a URL in `client`, and a doc comment cut in two in either were never
//! looked at, and nothing said so.
//!
//! Now `source::member_roots` reads the members from the root `Cargo.toml`
//! and every scan iterates them, less a `NOT_SCANNED` list of its own in
//! which each directory left out carries its reason; it fails on an entry
//! naming no member's directory, and on a member of which a scan reads
//! nothing without saying why. The tests here hold the rest:
//!
//! * every member is a directory with a manifest, and every directory at the
//!   top of the workspace with a manifest is a member, so the list read is the
//!   list that builds;
//! * no file under `crawl/tests` names a member's directory as a string
//!   (`"cli/src"`, `"../service"`) except as an entry of a `NOT_SCANNED`
//!   list, or defines its own `workspace_sources` or `test_sources`, so the
//!   next scan cannot go back to a list of its own.

use crate::source;

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use source::{Tok, all_tokens, end_of_item, is_at, members, workspace_root};

/// The directories of a member a scan may read.
const MEMBER_DIRS: [&str; 3] = ["src", "tests", "examples"];

/// The one file allowed to turn members into directories.
const HELPER: &str = "it/source/mod.rs";

/// This file, whose fixtures name roots to prove the reader finds them.
const THIS: &str = "it/scan_roots.rs";

/// Proves the members the scans read are the crates the workspace builds.
#[test]
fn the_members_read_are_the_crates_built() -> Result<()> {
    let root = workspace_root();
    let members = members()?;
    let mut problems = Vec::new();
    for member in &members {
        if !root.join(member).join("Cargo.toml").is_file() {
            problems.push(format!(
                "the root Cargo.toml lists member {member}, which has no {member}/Cargo.toml"
            ));
        }
    }
    for entry in fs::read_dir(&root).with_context(|| format!("reading {}", root.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if path.join("Cargo.toml").is_file() && !members.contains(&name) {
            problems.push(format!(
                "{name}/Cargo.toml is a crate the root Cargo.toml's [workspace] members does not \
                 list, so no scan reads it; add it to members"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        members.iter().any(|member| member == "scratchy"),
        "the members read from the root Cargo.toml, {members:?}, do not include this crate"
    );
    Ok(())
}

/// Every `.rs` file under `dir`, as its path from `crawl/tests`.
fn guard_files(tests: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            guard_files(tests, &path, out)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let relative = path
                .strip_prefix(tests)?
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            out.push(relative);
        }
    }
    Ok(())
}

/// Whether `text` names a member's directory the way a hand-written list of
/// roots does: `<member>/<dir>`, or a path from this crate to a sibling
/// (`../cli`, `../service/src`).
fn names_a_root(text: &str, members: &[String]) -> bool {
    let text = text.trim_end_matches('/');
    members.iter().any(|member| {
        let sibling = text
            .strip_prefix("../")
            .and_then(|rest| rest.strip_prefix(member.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let dir = text
            .strip_prefix(member.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| MEMBER_DIRS.contains(&rest));
        sibling || dir
    })
}

#[test]
fn the_root_reader_knows_a_root_from_a_file() {
    let members = ["crawl".to_owned(), "cli".to_owned()];
    for root in ["cli/src", "scratchy/tests/", "../cli", "../cli/src"] {
        assert!(names_a_root(root, &members), "{root} is a root");
    }
    for other in [
        "cli/src/commands.rs",
        "scratchy/README.md",
        "../../docs/index.rst",
        "../clients",
        "docs/src",
    ] {
        assert!(!names_a_root(other, &members), "{other} is not a root");
    }
}

/// Proves no scan lists the directories it reads by hand.
#[test]
fn no_scan_lists_its_roots_by_hand() -> Result<()> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let members = members()?;
    let mut files = Vec::new();
    guard_files(&tests, &tests, &mut files)?;
    files.sort();
    ensure!(
        files.len() > 20 && files.iter().any(|file| file == HELPER),
        "found only {} files under crawl/tests; is the walk broken?",
        files.len()
    );
    let mut problems = Vec::new();
    let mut exclusions = 0_usize;
    for file in files.iter().filter(|file| *file != HELPER && *file != THIS) {
        let text = fs::read_to_string(tests.join(file))?;
        let tokens = all_tokens(&text).with_context(|| format!("tokenizing {file}"))?;
        let mut index = 0;
        while index < tokens.len() {
            if is_at(&tokens, index, "const") && is_at(&tokens, index + 1, "NOT_SCANNED") {
                let end = end_of_item(&tokens, index);
                exclusions += tokens[index..end]
                    .iter()
                    .filter(|token| matches!(&token.tok, Tok::Str(text) if names_a_root(text, &members)))
                    .count();
                index = end;
                continue;
            }
            let token = &tokens[index];
            if let Tok::Str(literal) = &token.tok
                && names_a_root(literal, &members)
            {
                problems.push(format!(
                    "scratchy/tests/{file}:{}: names {literal:?}, a workspace member's directory, by \
                     hand; read the roots with `source::member_roots` (or `workspace_sources`, \
                     `test_sources`), and leave a directory out by listing it in NOT_SCANNED \
                     with why",
                    token.line
                ));
            }
            if is_at(&tokens, index, "fn")
                && ["workspace_sources", "test_sources", "member_roots"]
                    .iter()
                    .any(|name| is_at(&tokens, index + 1, name))
            {
                problems.push(format!(
                    "scratchy/tests/{file}:{}: defines its own `{}`; use the one in \
                     crawl/tests/{HELPER}, which reads every workspace member",
                    token.line,
                    tokens[index + 1].word().unwrap_or_default()
                ));
            }
            index += 1;
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        exclusions > 0,
        "read no NOT_SCANNED entry under crawl/tests; did the lists' shape change?"
    );
    Ok(())
}
