//! Every file the workspace writes is written whole, through
//! `scratchy::files`.
//!
//! # Why this file exists
//!
//! Files were written several ways, each its own, and each a way to lose
//! one. In `crawl`, the HTTP cache wrote a response's body and then its
//! metadata in place, so a crash, or a second crawl reading the same
//! directory, could find a truncated body or metadata cut short, and one
//! entry's metadata beside another response's body. In the service, the
//! first start's config file was created and then written, and, cut short, was
//! never written again. `scratchy::files::AtomicFile` is the one way now: a
//! part beside the file, flushed, renamed over it, the directory flushed.
//! The service writes through it too rather than through a copy of its own.
//!
//! The scan reads every file every workspace member compiles outside
//! `cargo test` (`source::workspace_sources`), less [`NOT_SCANNED`] and
//! `scratchy::files` itself, with comments, string contents and `#[cfg(test)]`
//! items out of the way (a test writes its fixtures however it likes), and
//! fails on a call that writes a file any other way: [`WRITES`]. [`ALLOWED`]
//! names the few that are not a file written whole, each with why; an entry
//! that no longer matches fails the scan too, so a stale one cannot hide the
//! next write.

use anyhow::{Result, ensure};

use crate::source::{self, NotScanned, Token};

/// The members' directories this scan does not read, each with why.
const NOT_SCANNED: &[NotScanned] = &[
];

/// The one file allowed to write any way it likes: the writer itself.
const WRITER: &str = "scratchy/src/files.rs";

/// What writes a file other than through `scratchy::files`, as the tokens of
/// the call: `tokio::fs::write(` and `std::fs::write(` both end in
/// `fs::write(`, and `AtomicFile::create(` is not `File::create(`, `File`
/// being a word of its own.
const WRITES: &[&str] = &[
    "fs::write(",
    "File::create(",
    "File::create_new(",
    "OpenOptions::new(",
    "fs::rename(",
    "fs::copy(",
    "hard_link(",
];

/// (file, from the workspace root, the write it makes, why it is not a file
/// written whole).
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "scratchy/src/lock.rs",
        "OpenOptions::new(",
        "a database directory's lock file, the scheduler's and the service's, opened only to \
         hold an advisory lock; nothing is written to it",
    ),
    (
        "scratchy/src/export/storage.rs",
        "OpenOptions::new(",
        "a feed's output: a path the operator names, which may be a pipe or a device and may be \
         appended to, streamed an item at a time for a reader that follows it; it cannot be \
         renamed over, and is the operator's, not read back by the crawl",
    ),
];

/// The tokens of `write`: `fs::write(` is `fs`, `:`, `:`, `write`, `(`.
fn pattern(write: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut word = String::new();
    for c in write.chars() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            if !word.is_empty() {
                parts.push(std::mem::take(&mut word));
            }
            parts.push(c.to_string());
        }
    }
    if !word.is_empty() {
        parts.push(word);
    }
    parts
}

/// Every write of [`WRITES`] in `tokens`, as (line, the write).
fn raw_writes(tokens: &[Token]) -> Vec<(usize, &'static str)> {
    let patterns: Vec<(&'static str, Vec<String>)> = WRITES
        .iter()
        .map(|write| (*write, pattern(write)))
        .collect();
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        for (write, parts) in &patterns {
            let matches = parts
                .iter()
                .enumerate()
                .all(|(offset, part)| source::is_at(tokens, index + offset, part));
            if matches {
                found.push((token.line, *write));
            }
        }
    }
    found
}

/// Proves no file the workspace compiles writes a file other than whole,
/// but those [`ALLOWED`] names.
#[test]
fn every_file_is_written_whole() -> Result<()> {
    let sources = source::workspace_sources(NOT_SCANNED)?;
    ensure!(
        sources.iter().any(|file| file.path == WRITER),
        "the scan did not read {WRITER}, the writer every other file goes through; did it move?"
    );
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for file in sources.iter().filter(|file| file.path != WRITER) {
        for (line, write) in raw_writes(&file.tokens) {
            match ALLOWED
                .iter()
                .position(|(path, call, _)| *path == file.path && call == &write)
            {
                Some(at) => used[at] = true,
                None => problems.push(format!(
                    "{}:{line}: `{write}` writes a file other than through `scratchy::files` \
                     (`files::write`, or `files::AtomicFile` to stream), so a crash or a reader \
                     mid-write finds it cut short",
                    file.path
                )),
            }
        }
    }
    for ((path, call, _), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED names `{call}` in {path}, which no longer makes it: remove the entry"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds a raw write however it is spelled, and only in
/// code: not in a comment, a string, a test item or `AtomicFile`.
#[test]
fn the_scan_finds_a_raw_write_and_nothing_else() -> Result<()> {
    let fixture = r#"
        async fn store(path: &Path, body: &[u8]) -> io::Result<()> {
            tokio::fs::write(path, body).await?;
            let file = std::fs::File::create(path)?;
            let atomic = scratchy::files::AtomicFile::create(path)?;
            // std::fs::write(path, body) in a comment
            let shown = "fs::write(";
            fs::rename(path, path)
        }

        #[cfg(test)]
        mod tests {
            fn fixture(path: &Path) {
                std::fs::write(path, "x").unwrap();
            }
        }
    "#;
    let found = raw_writes(&source::tokens(fixture)?);
    ensure!(
        found == [(3, "fs::write("), (4, "File::create("), (8, "fs::rename(")],
        "found {found:?}"
    );
    Ok(())
}
