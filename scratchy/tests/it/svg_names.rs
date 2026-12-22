//! Every code name a diagram writes is a name the source tree has.
//!
//! # Why this file exists
//!
//! `docs_references.rs` holds the names a diagram marks with the class `id`
//! to the code, and nothing else a diagram says. The rest of its text drifted
//! as the code moved: `stories-stage.svg` kept `mark_clustered` after the
//! function was gone, `item-pipeline.svg` a `JsonLinesExporter` long split
//! into a feed and its formats, and `data-model.svg` a `request_pending`
//! index the queue no longer defines. Each read as a fact, and none failed.
//!
//! The test here reads the text of every `<text>` and `<tspan>`, and every
//! `aria-label`, of each diagram under `docs/_static/imgs/`, picks out what
//! reads as code ([`code_names`]): a `Type::path`, a `name()` call, a
//! `snake_case` name with an underscore, a `CamelCase` name of two words or
//! more. It fails on any whose words appear nowhere in the source tree: the
//! files git tracks, less the documentation (`docs/`, every `.rst`, `.md`
//! and `.svg`), this file, and Rust comment lines, so a diagram cannot be
//! held up by prose that repeats it. A file's path counts as source too, so a diagram
//! may name an example by its file (`link_rules`). A name a diagram writes on
//! purpose that the tree has no reason to hold, such as Scrapy's, is listed
//! in [`ALLOWED`] with why; an entry no diagram writes any more fails too.

use std::collections::BTreeSet;
use std::fs;

use anyhow::{Context as _, Result, ensure};

use crate::source::{has_extension, tracked_files, workspace_root};

/// Where the diagrams are.
const DIAGRAM_DIR: &str = "docs/_static/imgs/";

/// This file, whose list and fixtures name what a diagram must not hold up.
const THIS: &str = "scratchy/tests/it/svg_names.rs";

/// Names a diagram writes that the source tree has no reason to hold, each
/// with why.
const ALLOWED: &[(&str, &str)] = &[
    (
        "CloseSpider",
        "Scrapy's exception, which scrapy-differences-page-limit.svg compares with",
    ),
    (
        "DontCloseSpider",
        "Scrapy's exception, which scrapy-differences-engine-loop.svg compares with",
    ),
    (
        "SitemapSpider",
        "Scrapy's spider class, which scrapy-differences-spiders.svg compares with",
    ),
    (
        "close_spider_async",
        "Scrapy's engine method, which scrapy-differences-shutdown.svg compares with",
    ),
    (
        "enqueue_request",
        "Scrapy's scheduler method, which scrapy-differences-dupefilter.svg compares with",
    ),
    (
        "needs_backout",
        "Scrapy's engine method, which scrapy-differences-engine-loop.svg compares with",
    ),
    (
        "process_exception",
        "Scrapy's middleware hook, which scrapy-differences-middleware-order.svg compares \
         with",
    ),
    (
        "request_seen",
        "Scrapy's dupe filter method, which scrapy-differences-dupefilter.svg compares with",
    ),
    (
        "response_received",
        "Scrapy's signal, which scrapy-differences-page-limit.svg compares with",
    ),
    (
        "send_catch_log",
        "Scrapy's signal dispatch, which the scrapy-differences diagrams compare with",
    ),
    (
        "spider_idle",
        "Scrapy's signal, which scrapy-differences-engine-loop.svg compares with",
    ),
    (
        "spider_is_idle",
        "Scrapy's engine method, which scrapy-differences-engine-loop.svg compares with",
    ),
];

/// `text` with the XML entities a diagram writes decoded.
fn decoded(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The text a diagram shows or says: the text after each `<text>`,
/// `<tspan>` and `</tspan>` up to the next tag, and each `aria-label`,
/// entities decoded.
pub(crate) fn diagram_texts(svg: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let Some((tag, body)) = after.split_once('>') else {
            break;
        };
        if let Some((_, label)) = tag.split_once("aria-label=\"")
            && let Some((label, _)) = label.split_once('"')
        {
            texts.push(decoded(label));
        }
        let element = tag.split_whitespace().next().unwrap_or("");
        if matches!(element, "text" | "tspan" | "/tspan") {
            let text = body.split('<').next().unwrap_or("");
            if !text.trim().is_empty() {
                texts.push(decoded(text));
            }
        }
        rest = body;
    }
    texts
}

/// Whether `word` is `snake_case` with an underscore: lower-case letters and
/// digits in two parts or more, starting with a letter.
fn is_snake(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word.contains('_')
        && !word.ends_with('_')
        && !word.contains("__")
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `word` is `CamelCase` of two words or more, each a capital and
/// then lower-case letters or digits (`FeedExporter`, not `SurrealDB`).
fn is_camel(word: &str) -> bool {
    let mut humps = 0;
    let mut chars = word.chars().peekable();
    while let Some(first) = chars.next() {
        if !first.is_ascii_uppercase() {
            return false;
        }
        let mut tail = 0;
        while chars
            .peek()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        {
            chars.next();
            tail += 1;
        }
        if tail == 0 {
            return false;
        }
        humps += 1;
    }
    humps >= 2
}

/// The code names `text` writes: each run of letters, digits, `_` and `::`
/// that is a `Type::path`, a call (`name()`), a `snake_case` name or a
/// `CamelCase` one. A run inside a file name or a dotted path (`feed.rs`,
/// `a.b`) is part of that, and not a name.
fn code_names(text: &str) -> Vec<String> {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':';
    let mut names = Vec::new();
    let mut index = 0;
    let bytes = text.as_bytes();
    while index < bytes.len() {
        if !is_part(char::from(bytes[index])) {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && is_part(char::from(bytes[index])) {
            index += 1;
        }
        let run = text[start..index].trim_matches(':');
        let before = text[..start].chars().next_back();
        let after = &text[index..];
        if run.is_empty()
            || matches!(before, Some('.' | '/' | '-'))
            || after.starts_with(['.', '/', '-'])
                && after[1..].starts_with(|c: char| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let call = after.starts_with("()");
        let path = run.contains("::")
            && run
                .split("::")
                .all(|part| part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'));
        if path || (call && !run.contains(':')) || is_snake(run) || is_camel(run) {
            names.push(if call {
                format!("{run}()")
            } else {
                run.to_owned()
            });
        }
    }
    names
}

#[test]
fn the_reader_finds_what_reads_as_code() {
    let svg = r#"<svg role="img" aria-label="read_batch, then Store::put">
        <text x="1" class="t">FeedExporter</text>
        <text class="e">via <tspan class="m">close_stories()</tspan> &amp; more</text>
        <text>SurrealDB, a Plain word, export/feed.rs, spec.rules and v1.2</text>
        <text>new() and Item::new(url), sort_key: ok</text></svg>"#;
    let texts = diagram_texts(svg);
    assert_eq!(
        texts,
        [
            "read_batch, then Store::put",
            "FeedExporter",
            "via ",
            "close_stories()",
            " & more",
            "SurrealDB, a Plain word, export/feed.rs, spec.rules and v1.2",
            "new() and Item::new(url), sort_key: ok",
        ]
    );
    let names: Vec<String> = texts.iter().flat_map(|text| code_names(text)).collect();
    assert_eq!(
        names,
        [
            "read_batch",
            "Store::put",
            "FeedExporter",
            "close_stories()",
            "new()",
            "Item::new",
            "sort_key",
        ]
    );
}

/// Every word of `text`: the runs of letters, digits and `_`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// Whether `path` is documentation, whose words do not make a name real.
fn is_documentation(path: &str) -> bool {
    path.starts_with("docs/")
        || ["rst", "md", "svg"]
            .iter()
            .any(|extension| has_extension(path, extension))
}

/// Every word of the source tree: of each tracked file that is not
/// documentation or this file, less Rust comment lines, and of each
/// tracked path.
fn source_words(files: &[String]) -> BTreeSet<String> {
    let root = workspace_root();
    let mut found = BTreeSet::new();
    for file in files {
        found.extend(words(file).map(str::to_owned));
        if is_documentation(file) || file == THIS {
            continue;
        }
        let Ok(text) = fs::read_to_string(root.join(file)) else {
            // Not text: an image, an archive, a model's fixture.
            continue;
        };
        let rust = has_extension(file, "rs");
        for line in text
            .lines()
            .filter(|line| !(rust && line.trim_start().starts_with("//")))
        {
            found.extend(words(line).map(str::to_owned));
        }
    }
    found
}

#[test]
fn every_code_name_a_diagram_writes_exists() -> Result<()> {
    let root = workspace_root();
    let files = tracked_files()?;
    let source = source_words(&files);
    ensure!(
        source.contains("tracked_files"),
        "the source walk did not find crawl's tests; is it broken?"
    );
    let mut problems = Vec::new();
    let mut allowed_seen = BTreeSet::new();
    let mut read = 0;
    for file in files
        .iter()
        .filter(|file| file.starts_with(DIAGRAM_DIR) && has_extension(file, "svg"))
    {
        read += 1;
        let svg = fs::read_to_string(root.join(file)).with_context(|| format!("reading {file}"))?;
        let mut reported = BTreeSet::new();
        for text in diagram_texts(&svg) {
            for name in code_names(&text) {
                let bare = name.trim_end_matches("()");
                if words(bare).all(|word| source.contains(word)) {
                    continue;
                }
                if let Some((allowed, _)) = ALLOWED.iter().find(|(allowed, _)| *allowed == bare) {
                    allowed_seen.insert(*allowed);
                    continue;
                }
                if reported.insert(name.clone()) {
                    problems.push(format!(
                        "{file}: writes `{name}`, which no source file has outside comments; \
                         draw what the code has, or list it in ALLOWED with why"
                    ));
                }
            }
        }
    }
    ensure!(
        read > 10,
        "read only {read} diagrams under {DIAGRAM_DIR}; is the walk broken?"
    );
    for (name, _) in ALLOWED {
        if !allowed_seen.contains(name) {
            problems.push(format!(
                "ALLOWED lists `{name}`, which no diagram writes, or the source now has; remove \
                 it"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// The diagrams that draw the pipeline's stages, each of which names
/// every stage `WorkStage::name` spells.
const STAGE_DIAGRAMS: &[&str] = &["pipeline-flow.svg", "stage-contract.svg"];

/// The stages' names, as `model/src/work.rs`'s `WorkStage::name` spells
/// them (`crawl` cannot depend on `model`, which depends on it).
fn stage_names(work: &str) -> Vec<String> {
    let body = work
        .split_once("pub const fn name(self) -> &'static str {")
        .map_or("", |(_, body)| body);
    let body = body.split_once("\n    }\n").map_or(body, |(body, _)| body);
    body.lines()
        .filter_map(|line| line.split_once("=> \""))
        .filter_map(|(_, rest)| rest.split_once('"'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// Every pipeline diagram shows every declared stage by name: the flow
/// once drew no translate and no publish stage, and the ticker after the
/// stories, years of stages behind the code.
#[test]
fn the_pipeline_diagrams_draw_every_stage() -> Result<()> {
    let root = workspace_root();
    let work =
        fs::read_to_string(root.join("model/src/work.rs")).context("reading model/src/work.rs")?;
    let stages = stage_names(&work);
    ensure!(
        stages.len() >= 10 && stages.iter().any(|stage| stage == "publish"),
        "the stages were not read from WorkStage::name: {stages:?}"
    );
    let mut problems = Vec::new();
    for diagram in STAGE_DIAGRAMS {
        let path = root.join(DIAGRAM_DIR).join(diagram);
        let svg = fs::read_to_string(&path).with_context(|| format!("reading {diagram}"))?;
        let texts: BTreeSet<String> = diagram_texts(&svg)
            .into_iter()
            .map(|text| text.trim().to_owned())
            .collect();
        for stage in &stages {
            if !texts.contains(stage) {
                problems.push(format!("{diagram} draws no `{stage}` stage"));
            }
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
