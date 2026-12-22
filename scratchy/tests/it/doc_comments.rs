//! No doc comment is cut in two.
//!
//! # Why this file exists
//!
//! Three times an edit split a doc comment and left the halves apart: the
//! opening line stayed on top of an unrelated comment further up the file,
//! and the rest began mid-sentence above its own function. It happened in
//! `tests/it/crawl.rs`, then in `response.rs` and `middleware/builtin/redirect.rs`.
//! Nothing failed, because a test's doc comment is never rendered, and each
//! was found only by someone reading past it.
//!
//! So this test reads every Rust file in the workspace, the `src`, `tests`
//! and `examples` of every member the root `Cargo.toml` lists, for the two
//! marks such a cut leaves:
//!
//! * a doc comment whose first line starts with a lower-case letter, the tail
//!   of a sentence that began somewhere else;
//! * a doc line that does not end a sentence, directly followed by a line
//!   that opens a new "Proves ..." comment, a head left on top of another
//!   comment.

use crate::source;

use std::fs;
use std::path::{Path, PathBuf};

use source::{NotScanned, member_roots, workspace_root};

/// The directories of each workspace member this scan reads.
const DIRS: &[&str] = &["src", "tests", "examples"];

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Collects every `.rs` file under `dir`.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// The marker and text of a `///` or `//!` line, without the marker and one
/// space after it; `None` for any other line, `////` included.
fn doc_text(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    for marker in ["///", "//!"] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            if rest.starts_with('/') {
                return None;
            }
            return Some((marker, rest.strip_prefix(' ').unwrap_or(rest)));
        }
    }
    None
}

/// Proves no doc comment in the workspace starts mid-sentence or runs into
/// the next one.
#[test]
fn no_doc_comment_is_cut_in_two() -> anyhow::Result<()> {
    let root = workspace_root();
    let root = root.as_path();
    let mut files = Vec::new();
    for (_, dir) in member_roots(DIRS, NOT_SCANNED)? {
        rust_files(&dir, &mut files)?;
    }
    assert!(
        files.len() > 50,
        "found only {} Rust files; the scan no longer finds the sources",
        files.len()
    );

    let mut problems = Vec::new();
    for path in &files {
        let source = fs::read_to_string(path)?;
        let shown = path.strip_prefix(root).unwrap_or(path).display();
        let mut previous: Option<(&str, &str)> = None;
        for (index, line) in source.lines().enumerate() {
            let current = doc_text(line);
            if let Some((marker, text)) = current {
                let opens_a_comment = previous.is_none_or(|(before, _)| before != marker);
                if opens_a_comment && text.chars().next().is_some_and(char::is_lowercase) {
                    problems.push(format!(
                        "{shown}:{}: a doc comment starts mid-sentence: {text:?}",
                        index + 1
                    ));
                }
                if let Some((before_marker, before)) = previous
                    && before_marker == marker
                    && text.starts_with("Proves ")
                    && !before.is_empty()
                    && !before.starts_with("Proves ")
                    && !before.ends_with(['.', ':', '!', '?', '`', ')'])
                {
                    problems.push(format!(
                        "{shown}:{}: a doc comment runs into the next one: {before:?} is \
                         followed by {text:?}",
                        index + 1
                    ));
                }
            }
            previous = current;
        }
    }
    assert!(
        problems.is_empty(),
        "doc comments cut in two; rejoin each with its other half:\n{}",
        problems.join("\n")
    );
    Ok(())
}
