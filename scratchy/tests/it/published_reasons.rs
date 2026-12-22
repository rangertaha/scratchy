//! A test that publishes everything over a running service says why it
//! does not run the pipeline's real order.
//!
//! # Why this file exists
//!
//! The crawl writes the pipeline's item; the stages work it in the
//! pipeline's database; Publish copies what they let through to the
//! product. The tests' `published` helper skips that order: it copies
//! every pipeline item to the product at once, whatever its stages did.
//! Run before a stage, it leaves a product copy the service would not have
//! yet. The topics stage read its batch from the product, and found
//! nothing for any item not published: every test published first, so
//! none failed, and a test passed only because of it.
//!
//! `App::settle` runs the real order: the pipeline stepped until no row
//! moves, Publish's copy among it. `run_once` and `run_each` settle; a
//! test that publishes everything instead does so for a reason (the
//! product's read is its subject, or this instance lacks a model a stage
//! waits for), and says it.
//!
//! # The rule
//!
//! In every member's tests, a call of `published` over a running service,
//! `.published().await` (`App::published`) or `support::published(&app`,
//! has a `//` comment on the line above it: the reason it does not
//! settle.
//!
//! # What the scan cannot see
//!
//! A call split over lines, and `support::published` of a store not named
//! `app`: a store-level test, which runs no scheduler to settle.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use regex::Regex;

use crate::source;
use source::{NotScanned, member_roots, workspace_root};

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Proves every call publishing everything over a running service says
/// why it does not settle.
#[test]
fn a_publish_of_everything_says_why_it_does_not_settle() -> Result<()> {
    let call = Regex::new(r"\.published\(\)\.await|support::published\(\s*&?app\b")?;
    let root = workspace_root();
    let mut files = Vec::new();
    for (prefix, dir) in member_roots(&["src", "tests"], NOT_SCANNED)? {
        if prefix.ends_with("/tests") {
            rust_files(&dir, &mut files)?;
        }
    }
    ensure!(!files.is_empty(), "the scan read no test file");
    let mut problems = Vec::new();
    for file in &files {
        let text =
            fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
        let mut above = "";
        for (at, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if call.is_match(line) && !code.starts_with("//") && !code.contains("fn published") {
                let reason = above.trim_start();
                if !reason.starts_with("//") || reason.starts_with("///") {
                    let path = file.strip_prefix(&root).unwrap_or(file);
                    problems.push(format!(
                        "{}:{}: publishes everything with no reason above it; run the \
                         real order (`App::settle`), or say in a `//` comment why not",
                        path.display(),
                        at + 1
                    ));
                }
            }
            if !code.is_empty() {
                above = line;
            }
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}
