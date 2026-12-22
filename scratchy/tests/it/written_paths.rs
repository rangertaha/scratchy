//! Every file path the documentation, a Rust comment or a diagram writes
//! names a file the tree has.
//!
//! # Why this file exists
//!
//! A path written in prose is a pointer a reader follows, and nothing held
//! it to the tree. `spider-files.rst` sent readers to
//! `cli/src/spec_file/hcl_map.rs` after the file moved to `service`, three
//! diagrams and a module doc named `pipeline/export.rs` long after the
//! exporter left it, and the test site's plan a `reviews/kind.json` its
//! bundle had renamed. Each read as a fact, and none failed.
//!
//! The test here reads every `.rst` and `.md` file git tracks whole, the
//! comment lines (`//`) of every `.rs` file, and the text and `aria-label`s
//! of every `.svg` (`svg_names::diagram_texts`), and picks out each
//! relative path that ends in a file name with a known extension
//! ([`written_paths`]). A path is found when a tracked file or directory is
//! at it, read from the workspace root, from the file's own directory when
//! it starts `./` or `../`, or as the tail of a longer path at a `/`
//! (`pipeline/mod.rs` for `service/src/scheduler/pipeline/mod.rs`), since prose names a
//! file from the crate or module it is about. It fails on any path not
//! found.
//!
//! What is not a path in the tree is never picked: a URL, an absolute path
//! (`/etc/gns/config.toml`), one under a placeholder or a home or an
//! environment variable (`<data>/runs/<run>.ndjson`, `~/.config/gns/…`,
//! `$TMPDIR/…`), one with a glob. A path written on purpose that the tree
//! does not hold (an example, another project's file, a file a build or a
//! test writes) is listed in [`ALLOWED`] with the file writing it and why;
//! an entry no file writes any more fails too. `CHANGELOG.md` and
//! `docs/spec.md` record history, and are not read, nor is this file
//! ([`NOT_READ`]).

use std::collections::BTreeSet;
use std::fs;

use anyhow::{Context as _, Result, ensure};

use crate::source::{has_extension, tracked_files, workspace_root};
use crate::svg_names::diagram_texts;

/// The extensions a written path's file name ends in for it to be read as a
/// path to a file.
const EXTENSIONS: [&str; 26] = [
    "conf", "crt", "css", "csv", "gguf", "gz", "hcl", "html", "js", "json", "jsonl", "lock", "md",
    "ndjson", "onnx", "parquet", "pem", "py", "rs", "rst", "sh", "sql", "svg", "toml", "txt",
    "xml",
];

/// Files that record history, whose paths were true when written, each with
/// why.
const NOT_READ: [(&str, &str); 3] = [
    (
        "CHANGELOG.md",
        "each entry names the files of its change as they were",
    ),
    (
        "docs/spec.md",
        "the agreed plan, each section naming the files of its decision as they were",
    ),
    (
        "scratchy/tests/it/written_paths.rs",
        "this guard, whose doc recounts paths that went stale",
    ),
];

/// Paths written on purpose that the tree does not hold: the file writing
/// it, the path, and why.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "docs/service/series.rst",
        "catalogue/stream.parquet",
        "the streams' catalogue, a file in the series' store, not the tree",
    ),
    (
        "series/src/stream/merge.rs",
        "catalogue/merge.parquet",
        "the same-as folds the streams follow, a file in the series' store, not the tree",
    ),
    (
        "docs/service/series.rst",
        "catalogue/merge.parquet",
        "the same-as folds the streams follow, a file in the series' store, not the tree",
    ),
    (
        "series/src/stream/mod.rs",
        "catalogue/stream.parquet",
        "the streams' catalogue, a file in the series' store, not the tree",
    ),
    (
        "scratchy/src/export/uri.rs",
        "out/../items.jsonl",
        "an example of one place written two ways",
    ),
    (
        "scratchy/tests/it/docs_references.rs",
        "topics/commands.html",
        "the published page a README link once named, which that guard's doc recounts",
    ),
    (
        "docs/_static/imgs/scrapy-differences-engine-loop.svg",
        "core/engine.py",
        "Scrapy's engine, which the diagram compares with",
    ),
    (
        "docs/_static/imgs/scrapy-differences-scheduler.svg",
        "scrapy/core/scheduler.py",
        "Scrapy's scheduler, which the diagram compares with",
    ),
    (
        "docs/crawler/scrapy-differences.rst",
        "scrapy/downloadermiddlewares/redirect.py",
        "Scrapy's redirect middleware, which the page compares with",
    ),
    (
        "docs/crawler/scrapy-differences.rst",
        "scrapy/downloadermiddlewares/retry.py",
        "Scrapy's retry middleware, which the page compares with",
    ),
    (
        "docs/service/deploy-vm.rst",
        "caddy/state.tar.gz",
        "an object in the deployment's backup bucket",
    ),
    (
        "docs/service/quality.rst",
        "target/tmp/roles-answers.rs",
        "what `make quality` writes, under the build output",
    ),
    (
        "e2e/site/PLAN.rst",
        "docs/crawler/testing.rst",
        "a page the site's plan proposes",
    ),
    (
        "scripts/README.md",
        "build/news-spiders.json",
        "what the script writes",
    ),
    (
        "service/src/models/embedder.rs",
        "1_Pooling/config.json",
        "a file of the embedding model's download",
    ),
    (
        "service/src/seed/catalogue.rs",
        "us/cnn.hcl",
        "an example of a catalogue file's path under spiders/",
    ),
    (
        "service/src/seed/catalogue.rs",
        "us/extractors/cnn.hcl",
        "an example of a catalogue file's path under spiders/",
    ),
    (
        "rest/tests/it/quality.rs",
        "target/tmp/roles-answers.rs",
        "what the test writes, under the build output",
    ),
];

/// Whether `c` can be part of a written path.
fn is_path_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/')
}

/// The relative file paths `text` writes: each run of path characters with
/// a `/` in it past its leading `./` and `../`, whose last part is a file
/// name with one of [`EXTENSIONS`]. A run that starts `/` (an absolute path,
/// or a path under a URL's host, a placeholder or `~`), or that follows a
/// `:`, `<`, `>`, `{`, `}`, `$`, `~`, `*`, `@`, `%` or `=`, names no file of
/// the tree, and is not picked.
fn written_paths(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        let Some(first) = rest.chars().next() else {
            break;
        };
        if !is_path_char(first) {
            index += first.len_utf8();
            continue;
        }
        let length = rest.find(|c: char| !is_path_char(c)).unwrap_or(rest.len());
        let run = &rest[..length];
        let before = text[..index].chars().next_back();
        index += length;
        let run = run.trim_end_matches(['.', '-']);
        if run.starts_with('/')
            || matches!(
                before,
                Some(':' | '<' | '>' | '{' | '}' | '$' | '~' | '*' | '@' | '%' | '=')
            )
        {
            continue;
        }
        let mut inner = run;
        while let Some(rest) = inner
            .strip_prefix("./")
            .or_else(|| inner.strip_prefix("../"))
        {
            inner = rest;
        }
        let Some((_, name)) = inner.rsplit_once('/') else {
            continue;
        };
        let parts_named = inner.split('/').all(|part| !part.is_empty());
        let file = name
            .rsplit_once('.')
            .is_some_and(|(stem, extension)| !stem.is_empty() && EXTENSIONS.contains(&extension));
        if parts_named && file {
            found.push(run);
        }
    }
    found
}

#[test]
fn the_reader_picks_relative_file_paths_alone() {
    let text = "See `service/src/store/story.rs`, ``../_static/imgs/a.svg`` and \
        store/story.rs. Not https://example.com/a/b.json, /etc/gns/config.toml, \
        <data>/runs/<run>.ndjson, ~/.config/gns/config.toml, $TMPDIR/x/y.rs, \
        ./items.jsonl, and/or, a/b, v1.2/x, crawl/src/ or --file=a/b.json.";
    assert_eq!(
        written_paths(text),
        [
            "service/src/store/story.rs",
            "../_static/imgs/a.svg",
            "store/story.rs",
        ]
    );
}

/// The tracked files and their directories, as paths from the root, and
/// every tail of one at a `/` (`store/story.rs` of
/// `service/src/store/story.rs`).
#[derive(Default)]
struct Tree {
    /// Every tracked file and directory.
    paths: BTreeSet<String>,
    /// Every tail of one of `paths` after a `/`.
    tails: BTreeSet<String>,
}

impl Tree {
    /// The tree of `files`, each a tracked file's path from the root.
    fn of<'a>(files: impl IntoIterator<Item = &'a str>) -> Self {
        let mut tree = Self::default();
        for file in files {
            let mut at = file;
            loop {
                tree.paths.insert(at.to_owned());
                let mut tail = at;
                while let Some((_, rest)) = tail.split_once('/') {
                    tree.tails.insert(rest.to_owned());
                    tail = rest;
                }
                match at.rsplit_once('/') {
                    Some((parent, _)) => at = parent,
                    None => break,
                }
            }
        }
        tree
    }
}

/// Whether `path`, written in `file`, names a tracked file or directory:
/// from the root, from `file`'s directory when it starts `./` or `../`, or
/// as the tail of one at a `/`.
fn found(path: &str, file: &str, tree: &Tree) -> bool {
    if path.starts_with("./") || path.starts_with("../") {
        let mut at: Vec<&str> = file.split('/').collect();
        at.pop();
        for part in path.split('/') {
            match part {
                "." => {}
                ".." => {
                    if at.pop().is_none() {
                        return false;
                    }
                }
                part => at.push(part),
            }
        }
        return tree.paths.contains(&at.join("/"));
    }
    tree.paths.contains(path) || tree.tails.contains(path)
}

#[test]
fn a_path_is_found_from_the_root_its_file_or_as_a_tail() {
    let tree = Tree::of(["docs/guide/a.rst", "service/src/store/story.rs"]);
    let file = "docs/guide/b.rst";
    assert!(found("docs/guide/a.rst", file, &tree));
    assert!(found("docs/guide", file, &tree));
    assert!(found("store/story.rs", file, &tree));
    assert!(found("./a.rst", file, &tree));
    assert!(found("../guide/a.rst", file, &tree));
    assert!(!found("tory/story.rs", file, &tree));
    assert!(!found("../a.rst", file, &tree));
    assert!(!found("../../../a.rst", file, &tree));
    assert!(!found("pipeline/export.rs", file, &tree));
}

/// The text of `file` that may write a path: a page whole, a Rust file's
/// comment lines, a diagram's text and labels; each with its line number.
fn readable(file: &str, text: &str) -> Vec<(usize, String)> {
    if has_extension(file, "svg") {
        // A diagram writes one element a line, so a line at a time keeps
        // each text's line number.
        return text
            .lines()
            .enumerate()
            .flat_map(|(index, line)| {
                diagram_texts(line)
                    .into_iter()
                    .map(move |shown| (index + 1, shown))
            })
            .collect();
    }
    let rust = has_extension(file, "rs");
    text.lines()
        .enumerate()
        .filter(|(_, line)| !rust || line.trim_start().starts_with("//"))
        .map(|(index, line)| (index + 1, line.to_owned()))
        .collect()
}

#[test]
fn every_written_path_exists() -> Result<()> {
    let root = workspace_root();
    let files = tracked_files()?;
    let tree = Tree::of(files.iter().map(String::as_str));
    let mut problems = Vec::new();
    let mut allowed_seen = BTreeSet::new();
    let mut read = 0;
    for (file, _) in NOT_READ {
        ensure!(
            files.iter().any(|tracked| tracked == file),
            "NOT_READ lists {file}, which git does not track; remove it"
        );
    }
    for file in &files {
        let readable_kind = ["rst", "md", "rs", "svg"]
            .iter()
            .any(|extension| has_extension(file, extension));
        if !readable_kind || NOT_READ.iter().any(|(skipped, _)| skipped == file) {
            continue;
        }
        read += 1;
        let text =
            fs::read_to_string(root.join(file)).with_context(|| format!("reading {file}"))?;
        for (line, written) in readable(file, &text) {
            for path in written_paths(&written) {
                if found(path, file, &tree) {
                    continue;
                }
                if let Some(entry) = ALLOWED
                    .iter()
                    .find(|(by, allowed, _)| by == file && *allowed == path)
                {
                    allowed_seen.insert((entry.0, entry.1));
                    continue;
                }
                problems.push(format!(
                    "{file}:{line}: writes `{path}`, which names no file the tree has; write \
                     where it is now, or list it in ALLOWED with why"
                ));
            }
        }
    }
    ensure!(
        read > 100,
        "read only {read} files that may write a path; is the walk broken?"
    );
    for (by, path, _) in ALLOWED {
        if !allowed_seen.contains(&(*by, *path)) {
            problems.push(format!(
                "ALLOWED lists `{path}` in {by}, which that file no longer writes, or the tree \
                 now has; remove it"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}
