//! Facts the documentation states about the code, checked against the code.
//!
//! # Why this file exists
//!
//! A page that lists the default middlewares, gives a setting's default or
//! says in what order the signals come was written by hand, and nothing tied
//! it to the code that decides it. One hunt found a dozen such statements
//! wrong at once: the `CrawlerBuilder` documentation leaving out two spider
//! middlewares and naming an extension that had been removed, a caption
//! calling retry the last middleware registered when it is the fifth,
//! `EngineStarted` said to come before every open hook when it comes after the
//! extensions' and `EngineStopped` after every close hook when the extensions
//! close after it, and the page on resuming a crawl saying the start URLs are
//! fetched before the queue the first run left, which is the other way round.
//!
//! # How a passage is checked
//!
//! A passage that states such a fact carries a marker naming the check that
//! reads it: `.. checked-by: <check>` in RST, `<!-- checked-by: <check> -->`
//! in Markdown, SVG and doc comments, and `# checked-by: <check>` in TOML. The marker covers the paragraph after it, the lines up to the next
//! blank line and the indented body of a directive; in an SVG, the next line;
//! in a TOML file, the rest of the file. Each check is a test in this file:
//!
//! * [`default_middleware_lists_match_the_builder`] builds a crawler and reads
//!   the `name()` of every middleware in its downloader and spider chains, once
//!   with `Settings::default()` and once with every optional default turned on.
//!   A passage must name the middlewares of a chain in the chain's order, and
//!   every one installed by default but those its marker `omits`. A marker
//!   saying `reversed` reads the passage back to front, for a response path.
//! * [`stated_setting_defaults_match_settings_default`] compares each default a
//!   passage states, in a table with a `Default` column or as a key followed by
//!   a value, and each `Type` cell, with `Settings::default()` and the struct;
//!   a table must have one row for every key. In a TOML file it reads every
//!   commented-out key.
//! * [`the_stated_signal_order_is_the_order_a_crawl_emits`] crawls one page and
//!   records, in the order they happen, every signal and the `open` and
//!   `close` hooks of an extension, the scheduler, a pipeline, an exporter and
//!   the spider (`opened`, `idle`, `closed`). The signals and hooks a passage
//!   names (`Extension::open`) must come in that order, and a passage of
//!   `docs/crawler/signals.rst` must name every one.
//! * [`the_stated_resume_order_is_the_order_the_queue_hands_out`] resumes a
//!   queue, over the database when the `sqlite` feature is on, and writes
//!   what it saw as phrases a passage must hold, and not their contraries.
//! * [`stated_bounds_match_the_code`] reads `scratchy::extract`'s
//!   node allowance and `then` depth, `service::rank`'s floor under the
//!   score's components, the sentiment's clip of an article's text
//!   (`MOST_SENTIMENT_TEXT_BYTES`), and the service's systemd stop margin
//!   and the waits it is derived from ([`stop_margin`]), each written
//!   ``` ``NAME`` (value) ``` (`` `NAME` (value) `` in Markdown), against
//!   the constants: `crawl`'s by value, `service`'s (a crate these tests do
//!   not link) as its `src` defines it.
//!
//! [`every_checked_by_marker_names_a_check_that_reads_it`] fails on a marker
//! that names no check, or a check no marker names.
//!
//! # The guard
//!
//! [`facts_of_these_shapes_are_stated_only_where_checked`] reads every `.rst`,
//! `.md` and `.svg` file, `crawl/config/settings.default.toml`, and the doc comments of
//! the `src` and `examples` of every workspace member, and fails on a statement
//! of one of these shapes outside a passage its check reads:
//!
//! * three or more middlewares of one chain named in a row, with nothing
//!   between them but commas, `and`, `then`, arrows, `·` or code marks:
//!   `robots.txt, sign-in, download timeout`;
//! * a settings key written as code and followed by a value
//!   (``` ``retry_times`` = 2 ```), a row whose first cell is a settings key
//!   in a table with a `Default` column, or a commented-out key in a TOML file;
//! * two or more signals named in a row the same way, with an arrow, `·` or
//!   `then` between them, or two of the signals that open and close a crawl
//!   (`SpiderClosed and EngineStopped`), or a table row whose first cell is a
//!   signal and which says `before`, `after`, `first`, `last` or `then`. Other
//!   signals joined by commas or `and` name which signals there are.
//!
//! # What it cannot see
//!
//! A list broken by other words ("a retry, a redirect or a meta refresh", which
//! is how it tells prose from a list), a middleware under a name that
//! `SPELLINGS` lacks ("timeout", "redirects"), boxes and arrows in a drawing,
//! numbered steps, a default written in words ("sixteen workers") or without
//! its key, a key given a value inside a code block, which may as well be an
//! example, an order said in a sentence ("comes after the extensions open"), and
//! the resume order worded any way but the phrases its check writes. It reads
//! neither `CHANGELOG.md` nor the findings register
//! (`docs/crawler/findings.rst`), which record history.

use crate::source;
use crate::wait;
use scratchy::mock_site::MockSite;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, ensure};
use scratchy::context::CrawlContext;
use scratchy::export::Durability;
use scratchy::prelude::{
    CloseReason, Crawler, ExportFlow, Exporter, Extension, Item, ItemPipeline, Output,
    PipelineFlow, Request, Response, Scheduler, Settings, Signal, Spider, async_trait,
};
use scratchy::scheduler::{AckOutcome, MemoryScheduler};
use scratchy::spiders::LinkSpider;
use source::{NotScanned, member_roots};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::TryRecvError;
use wait::within;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// The check that reads lists of default middlewares.
const MIDDLEWARES: &str = "default_middleware_lists_match_the_builder";

/// The check that reads stated setting defaults.
const DEFAULTS: &str = "stated_setting_defaults_match_settings_default";

/// The check that reads an order of signals and hooks.
const SIGNALS: &str = "the_stated_signal_order_is_the_order_a_crawl_emits";

/// The check that reads the order a resumed crawl fetches in.
const RESUME: &str = "the_stated_resume_order_is_the_order_the_queue_hands_out";

/// The check that reads the stated bounds of `scratchy::extract`.
const BOUNDS: &str = "stated_bounds_match_the_code";

/// Every check a marker may name.
const CHECKS: [&str; 5] = [MIDDLEWARES, DEFAULTS, SIGNALS, RESUME, BOUNDS];

/// This file, so the marker check can tell a check from a typo.
const THIS_FILE: &str = include_str!("documented_facts.rs");

/// The settings struct, for its fields and their declared types.
const SETTINGS_SOURCE: &str = include_str!("../../src/settings.rs");

/// The signal enum, for the names of its variants.
const SIGNALS_SOURCE: &str = include_str!("../../src/signals.rs");

/// The page that must state the whole order of a crawl.
const SIGNALS_PAGE: &str = "docs/crawler/signals.rst";

/// Files that record history, which no statement is held to.
const NOT_READ: [&str; 2] = ["CHANGELOG.md", "docs/crawler/findings.rst"];

/// The words that make a row of a signal table state an order.
const ORDER_WORDS: [&str; 5] = ["before", "after", "first", "last", "then"];

/// How the documentation spells each built-in middleware's `name()`, in lower
/// case. The middleware check fails when a name the builder installs has no
/// entry, or an entry names nothing the builder installs.
const SPELLINGS: [(&str, &[&str]); 15] = [
    ("robotstxt", &["robotstxt", "robots.txt"]),
    ("signin", &["signin", "sign-in"]),
    (
        "download_timeout",
        &["download_timeout", "download timeout", "download-timeout"],
    ),
    ("user_agent", &["user_agent", "user agent", "user-agent"]),
    (
        "random_user_agent",
        &[
            "random_user_agent",
            "random user agent",
            "random-user-agent",
        ],
    ),
    ("retry", &["retry"]),
    (
        "metarefresh",
        &["metarefresh", "meta refresh", "meta-refresh"],
    ),
    ("redirect", &["redirect"]),
    ("cookies", &["cookies"]),
    ("httpcache", &["httpcache", "http cache"]),
    ("httperror", &["httperror", "http error", "http-error"]),
    ("offsite", &["offsite"]),
    ("referer", &["referer"]),
    ("urllength", &["urllength", "url length", "url-length"]),
    ("depth", &["depth"]),
];

/// The middlewares of the spider chain; every other entry of [`SPELLINGS`] is
/// a downloader middleware. The middleware check fails when the builder puts
/// one in the other chain.
const SPIDER_SIDE: [&str; 5] = ["httperror", "offsite", "referer", "urllength", "depth"];

/// The hooks the recorded crawl notes, as the documentation names them.
const HOOKS: [&str; 11] = [
    "Extension::open",
    "Scheduler::open",
    "ItemPipeline::open",
    "Exporter::open",
    "Exporter::close",
    "ItemPipeline::close",
    "Spider::opened",
    "Spider::idle",
    "Scheduler::close",
    "Spider::closed",
    "Extension::close",
];

/// The syntax a file is written in, which decides how a marker is written and
/// how far it reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An RST page.
    Rst,
    /// Markdown.
    Markdown,
    /// An SVG drawing, one element to a line.
    Svg,
    /// Rust source, of which only the doc comments are read.
    Rust,
    /// The example settings file.
    Toml,
}

/// A file read for statements.
struct Page {
    /// The path from the workspace root, with `/` separators.
    path: String,
    /// How it is written.
    kind: Kind,
    /// Its lines. A Rust file's hold only the text of its doc comments and
    /// every other line is blank, so no paragraph runs across code.
    lines: Vec<String>,
}

impl Page {
    /// Reads the file at `path`.
    fn read(root: &Path, path: &Path, kind: Kind) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let lines = text
            .lines()
            .map(|line| match kind {
                Kind::Rust => doc_text(line).unwrap_or_default().to_owned(),
                Kind::Rst | Kind::Markdown | Kind::Svg | Kind::Toml => line.to_owned(),
            })
            .collect();
        Ok(Self {
            path: relative(root, path),
            kind,
            lines,
        })
    }

    /// Whether the line at `index` is blank.
    fn blank(&self, index: usize) -> bool {
        self.lines[index].trim().is_empty()
    }

    /// The line at `index` as `path:number`.
    fn at(&self, index: usize) -> String {
        format!("{}:{}", self.path, index + 1)
    }

    /// Every paragraph: a run of lines with no blank one, and in an SVG each
    /// line alone.
    fn paragraphs(&self) -> Vec<RangeInclusive<usize>> {
        let mut found = Vec::new();
        let mut index = 0;
        while index < self.lines.len() {
            if !self.blank(index) {
                let start = index;
                while self.kind != Kind::Svg
                    && index + 1 < self.lines.len()
                    && !self.blank(index + 1)
                {
                    index += 1;
                }
                found.push(start..=index);
            }
            index += 1;
        }
        found
    }
}

/// The text of a `///` or `//!` line after its marker, or `None` for any other
/// line, `////` included.
fn doc_text(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    ["///", "//!"]
        .into_iter()
        .find_map(|marker| trimmed.strip_prefix(marker))
        .filter(|rest| !rest.starts_with('/'))
}

/// `path` from `root`, with `/` separators.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The workspace root.
fn workspace() -> Result<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    root.canonicalize()
        .with_context(|| format!("resolving {}", root.display()))
}

/// Every `.rst`, `.md` and `.svg` file under `dir`, skipping hidden
/// directories, build output, Sphinx's underscore directories but `_static`,
/// and [`NOT_READ`].
fn documentation(root: &Path, dir: &Path, out: &mut Vec<Page>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let skipped = NOT_READ.contains(&relative(root, &path).as_str())
            || name.starts_with('.')
            || name.starts_with("target")
            || (name.starts_with('_') && name != "_static");
        if skipped {
            continue;
        }
        if path.is_dir() {
            documentation(root, &path, out)?;
        } else {
            let kind = match path.extension().and_then(|extension| extension.to_str()) {
                Some("rst") => Kind::Rst,
                Some("md") => Kind::Markdown,
                Some("svg") => Kind::Svg,
                _ => continue,
            };
            out.push(Page::read(root, &path, kind)?);
        }
    }
    Ok(())
}

/// Every `.rs` file under `dir`.
fn rust_files(root: &Path, dir: &Path, out: &mut Vec<Page>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(root, &path, out)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(Page::read(root, &path, Kind::Rust)?);
        }
    }
    Ok(())
}

/// The workspace directories whose doc comments the guard does not read,
/// each with why; every other member's are read (see
/// `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Every file the checks and the guard read.
fn pages() -> Result<Vec<Page>> {
    let root = workspace()?;
    let mut found = Vec::new();
    documentation(&root, &root, &mut found)?;
    for (dir, _) in member_roots(&["src", "examples"], NOT_SCANNED)? {
        rust_files(&root, &root.join(dir), &mut found)?;
    }
    found.push(Page::read(
        &root,
        &root.join("scratchy/config/settings.default.toml"),
        Kind::Toml,
    )?);
    // Named, so a walk that lost a directory fails here rather than passing
    // over the files it never read.
    for expected in [
        "README.rst",
        "scratchy/README.md",
        SIGNALS_PAGE,
        "docs/_static/imgs/api-1.svg",
        "scratchy/src/crawler.rs",
        "scratchy/examples/downloader_middleware.rs",
        "scratchy/config/settings.default.toml",
    ] {
        ensure!(
            found.iter().any(|page| page.path == expected),
            "the walk did not find {expected} among {} files; is it broken?",
            found.len()
        );
    }
    Ok(found)
}

/// One passage a marker hands to a check.
struct Passage {
    /// The index of its page.
    page: usize,
    /// The index of the marker's line.
    marker: usize,
    /// The check the marker names.
    check: String,
    /// Default middlewares the passage leaves out on purpose.
    omits: Vec<String>,
    /// Whether the passage lists a chain back to front.
    reversed: bool,
    /// The indexes of the lines it covers.
    lines: RangeInclusive<usize>,
}

/// How a marker for `check` is written in a file of `kind`.
fn marker_form(kind: Kind, check: &str) -> String {
    match kind {
        Kind::Rst => format!("`.. checked-by: {check}`"),
        Kind::Toml => format!("`# checked-by: {check}`"),
        Kind::Markdown | Kind::Svg | Kind::Rust => format!("`<!-- checked-by: {check} -->`"),
    }
}

/// The words after `checked-by:` on a line written as a marker, or `None` for
/// a line that starts like one and is not.
fn marker_words(kind: Kind, trimmed: &str) -> Option<Vec<&str>> {
    let html = || {
        trimmed
            .strip_prefix("<!-- checked-by:")
            .and_then(|rest| rest.strip_suffix("-->"))
    };
    let rest = match kind {
        Kind::Rst => trimmed.strip_prefix(".. checked-by:"),
        Kind::Toml => trimmed.strip_prefix("# checked-by:"),
        Kind::Markdown | Kind::Svg | Kind::Rust => html(),
    }?;
    Some(
        rest.split(|c: char| c.is_whitespace() || c == ',')
            .filter(|word| !word.is_empty())
            .collect(),
    )
}

/// The width of a line's indentation.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines the marker at `marker` covers, or `None` when it covers nothing.
fn covered(page: &Page, marker: usize) -> Option<RangeInclusive<usize>> {
    let count = page.lines.len();
    let first = (marker + 1..count).find(|&index| !page.blank(index))?;
    match page.kind {
        Kind::Toml => Some(first..=count - 1),
        Kind::Svg => Some(first..=first),
        Kind::Rst | Kind::Markdown | Kind::Rust => {
            let mut last = first;
            while last + 1 < count && !page.blank(last + 1) {
                last += 1;
            }
            let opening = page.lines[first].trim_start();
            if page.kind == Kind::Rst && opening.starts_with(".. ") && opening.contains("::") {
                let depth = indent(&page.lines[first]);
                let mut next = last + 1;
                while next < count && (page.blank(next) || indent(&page.lines[next]) > depth) {
                    if !page.blank(next) {
                        last = next;
                    }
                    next += 1;
                }
            }
            Some(first..=last)
        }
    }
}

/// Every passage on `pages`, and what is wrong with a marker.
fn passages(pages: &[Page]) -> (Vec<Passage>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for (page_index, page) in pages.iter().enumerate() {
        for (index, line) in page.lines.iter().enumerate() {
            let trimmed = line.trim();
            let starts = [".. checked-by", "<!-- checked-by", "# checked-by"]
                .iter()
                .any(|start| trimmed.starts_with(start));
            if !starts {
                continue;
            }
            let at = page.at(index);
            let Some((check, rest)) = marker_words(page.kind, trimmed)
                .as_deref()
                .and_then(<[&str]>::split_first)
                .map(|(check, rest)| ((*check).to_owned(), rest.to_vec()))
            else {
                problems.push(format!(
                    "{at}: starts like a marker and is not one; write it as {}",
                    marker_form(page.kind, "<check>")
                ));
                continue;
            };
            if !CHECKS.contains(&check.as_str()) {
                problems.push(format!(
                    "{at}: names the check `{check}`, which is not one of {CHECKS:?}"
                ));
            }
            let mut omits = Vec::new();
            let mut reversed = false;
            let mut omitting = false;
            for word in rest {
                match word {
                    "reversed" => {
                        reversed = true;
                        omitting = false;
                    }
                    "omits" => omitting = true,
                    name if omitting => omits.push(name.to_owned()),
                    other => problems.push(format!(
                        "{at}: the marker says `{other}`, which is neither `omits <names>` nor \
                         `reversed`"
                    )),
                }
            }
            let Some(lines) = covered(page, index) else {
                problems.push(format!("{at}: the marker covers no passage"));
                continue;
            };
            found.push(Passage {
                page: page_index,
                marker: index,
                check,
                omits,
                reversed,
                lines,
            });
        }
    }
    (found, problems)
}

/// Lines of a page joined into one text, remembering where each begins.
struct Joined {
    /// The lines as a reader sees them, each followed by a space.
    text: String,
    /// Where each line begins in `text`, with its index.
    starts: Vec<(usize, usize)>,
}

impl Joined {
    /// Joins the lines at `lines`, folded to lower case when `fold` is set.
    fn new(page: &Page, lines: RangeInclusive<usize>, fold: bool) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for index in lines {
            starts.push((text.len(), index));
            // One space between words, so a name broken across two lines, or
            // indented, reads as it does on the rendered page.
            let mut shown = plain(&page.lines[index])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if fold {
                shown.make_ascii_lowercase();
            }
            text.push_str(&shown);
            text.push(' ');
        }
        Self { text, starts }
    }

    /// The index of the line holding `offset`.
    fn line(&self, offset: usize) -> usize {
        self.starts
            .iter()
            .rev()
            .find(|(start, _)| *start <= offset)
            .map_or(0, |(_, index)| *index)
    }
}

/// A line as a reader sees it: inline markup tags dropped, every other tag
/// replaced by a mark no list runs across, entities decoded, and a double
/// backtick made single.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let tag = &rest[open + 1..];
        let Some(close) = tag.find('>') else {
            rest = &rest[open..];
            break;
        };
        let name = tag[..close]
            .trim_start_matches('/')
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default();
        if !matches!(name, "code" | "b" | "strong" | "em" | "i" | "tspan") {
            out.push_str(" ¦ ");
        }
        rest = &tag[close + 1..];
    }
    out.push_str(rest);
    out.replace("&rarr;", "→")
        .replace("&middot;", "·")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("``", "`")
}

/// One name found in a text.
struct Found {
    /// Where it begins.
    start: usize,
    /// Where it ends.
    end: usize,
    /// The name it spells.
    name: &'static str,
}

/// Every spelling of [`SPELLINGS`], with the name it spells.
fn middleware_spellings() -> Vec<(&'static str, &'static str)> {
    SPELLINGS
        .iter()
        .flat_map(|(name, spellings)| spellings.iter().map(move |spelling| (*name, *spelling)))
        .collect()
}

/// Whether `c` continues a middleware's name: `retry` in `retry_times` or
/// `retry/count` is not the middleware.
fn middleware_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '-')
}

/// Whether `c` continues a Rust name.
fn rust_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every spelling of `spellings` in `text` that stands as a word of its own,
/// the longest where two start at one place.
fn find(
    text: &str,
    spellings: &[(&'static str, &'static str)],
    word: fn(char) -> bool,
) -> Vec<Found> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let starts_word = !text[..at].chars().next_back().is_some_and(word);
        let longest = spellings
            .iter()
            .filter(|(_, spelling)| {
                starts_word
                    && rest.starts_with(spelling)
                    && !rest[spelling.len()..].chars().next().is_some_and(word)
            })
            .max_by_key(|(_, spelling)| spelling.len());
        if let Some((name, spelling)) = longest {
            found.push(Found {
                start: at,
                end: at + spelling.len(),
                name,
            });
            at += spelling.len();
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    found
}

/// Which chain a middleware is in: 0 downloader, 1 spider.
fn chain_of(name: &str) -> usize {
    usize::from(SPIDER_SIDE.contains(&name))
}

/// Whether what lies between two names joins them into a list.
fn joins(gap: &str) -> bool {
    gap.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '·' | '→' | '|' | '`' | '*' | '-' | '>')
    })
    .all(|word| {
        word.is_empty() || word.eq_ignore_ascii_case("and") || word.eq_ignore_ascii_case("then")
    })
}

/// Every run of at least `least` names in a row, each joined to the one before
/// as `joined` says, as the index in `found` of the name it begins with.
fn runs(
    text: &str,
    found: &[Found],
    joined: fn(&Found, &Found, &str) -> bool,
    least: usize,
) -> Vec<usize> {
    let mut runs = Vec::new();
    let mut first = 0;
    for (index, named) in found.iter().enumerate() {
        let continues = index > 0 && {
            let previous = &found[index - 1];
            joined(previous, named, &text[previous.end..named.start])
        };
        if !continues {
            if index - first >= least {
                runs.push(first);
            }
            first = index;
        }
    }
    if found.len() - first >= least {
        runs.push(first);
    }
    runs
}

/// Whether two middlewares are written as a list: of one chain, with nothing
/// but list marks between them.
fn listed(previous: &Found, next: &Found, gap: &str) -> bool {
    chain_of(previous.name) == chain_of(next.name) && joins(gap)
}

/// The signals whose place in a crawl is fixed, the two that open it and the
/// two that close it, so that naming two of them together gives an order.
const LIFECYCLE: [&str; 4] = [
    "EngineStarted",
    "SpiderOpened",
    "SpiderClosed",
    "EngineStopped",
];

/// Whether two signals are written in an order: with nothing but list marks
/// between them, and either an arrow, `·` or `then` among those, or both of
/// them among [`LIFECYCLE`]. `ResponseDownloaded, RequestDropped and
/// DownloadError` names which signals there are, not an order.
fn ordered(previous: &Found, next: &Found, gap: &str) -> bool {
    let marked = gap.contains(['→', '·', '>'])
        || gap
            .split_whitespace()
            .any(|word| word.eq_ignore_ascii_case("then"));
    joins(gap) && (marked || (LIFECYCLE.contains(&previous.name) && LIFECYCLE.contains(&next.name)))
}

/// The contents of a code span at the very start of `text`, as written in RST
/// or Markdown.
fn leading_code(text: &str) -> Option<&str> {
    [("``", "``"), ("`", "`")]
        .into_iter()
        .find_map(|(open, close)| text.strip_prefix(open)?.split_once(close))
        .map(|(inside, _)| inside)
}

/// The code in the first cell of a table row: an RST simple table row's
/// opening span.
fn first_cell_code(line: &str) -> Option<&str> {
    line.trim_start()
        .strip_prefix("``")
        .and_then(|rest| rest.split_once("``"))
        .map(|(inside, _)| inside)
}

/// The key of a commented-out `#key = value` line.
fn commented_key(line: &str) -> Option<&str> {
    let (key, _) = line.trim_start().strip_prefix('#')?.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_')).then_some(key)
}

/// Every field of `Settings` with the type it is declared with.
fn declared() -> Result<BTreeMap<&'static str, &'static str>> {
    let (_, body) = SETTINGS_SOURCE
        .split_once("pub struct Settings {")
        .context("settings.rs no longer declares `pub struct Settings {`")?;
    let (body, _) = body
        .split_once("\n}")
        .context("the Settings struct is not terminated")?;
    let fields: BTreeMap<_, _> = body
        .lines()
        .filter_map(|line| {
            line.strip_prefix("    pub ")?
                .strip_suffix(',')?
                .split_once(": ")
        })
        .collect();
    ensure!(
        fields.contains_key("concurrent_requests") && fields.len() > 20,
        "read only {} fields of Settings; did its layout change?",
        fields.len()
    );
    Ok(fields)
}

/// `Settings::default()` as TOML values, by key.
fn default_values() -> Result<toml::Table> {
    Ok(toml::to_string(&Settings::default())?.parse()?)
}

/// Whether `text` begins with something that reads as a value: a number, a
/// list, a quoted string, `true`, `false` or `empty`, bare or in a code span.
fn starts_with_value(text: &str) -> bool {
    let text = [("``"), ("`")]
        .into_iter()
        .find_map(|open| text.strip_prefix(open))
        .unwrap_or(text);
    let word = |value: &str| {
        text.strip_prefix(value)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    // A quote only opens a string that it closes, so `user_agent`". No unit."
    // is not read as a value.
    let quoted = text
        .strip_prefix('"')
        .is_some_and(|rest| rest.contains('"'));
    quoted
        || text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '[' | '−'))
        || text
            .strip_prefix('-')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        || ["true", "false", "empty"].into_iter().any(word)
}

/// Every settings key `line` writes as code followed by a value, with the text
/// from the value on.
fn keys_with_values<'a>(
    kind: Kind,
    line: &'a str,
    keys: &BTreeMap<&str, &str>,
) -> Vec<(&'a str, &'a str)> {
    let spans: &[(&str, &str)] = match kind {
        Kind::Rst => &[("``", "``")],
        Kind::Markdown | Kind::Rust => &[("`", "`")],
        Kind::Svg | Kind::Toml => &[],
    };
    let mut found = Vec::new();
    for (open, close) in spans {
        let mut rest = line;
        while let Some(start) = rest.find(open) {
            let after = &rest[start + open.len()..];
            let Some(end) = after.find(close) else {
                break;
            };
            let key = &after[..end];
            let tail = &after[end + close.len()..];
            let value =
                tail.trim_start_matches(|c: char| c.is_whitespace() || c == '=' || c == ':');
            if keys.contains_key(key) && starts_with_value(value) {
                found.push((key, value));
            }
            rest = tail;
        }
    }
    found
}

/// The value a stated default reads as, in the shape of `default`, or `None`
/// when it does not read as one. `<version>` stands for the crate's version.
fn read_value(stated: &str, default: &toml::Value) -> Option<toml::Value> {
    let decoded = stated
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace('−', "-");
    let text = decoded.trim();
    let inside = leading_code(text);
    let value = inside.unwrap_or(text).trim();
    match default {
        toml::Value::String(_) => {
            if value.starts_with("empty") {
                return Some(toml::Value::String(String::new()));
            }
            let quoted = value
                .strip_prefix('"')
                .and_then(|rest| rest.split_once('"'))
                .map(|(quoted, _)| quoted);
            quoted.or(inside).map(|written| {
                written
                    .replace("<version>", env!("CARGO_PKG_VERSION"))
                    .into()
            })
        }
        toml::Value::Integer(_) => leading_integer(value).map(toml::Value::Integer),
        toml::Value::Boolean(_) => match value.split(|c: char| !c.is_ascii_alphabetic()).next() {
            Some("true") => Some(true.into()),
            Some("false") => Some(false.into()),
            _ => None,
        },
        toml::Value::Array(_) => read_list(value),
        _ => None,
    }
}

/// The integer at the start of `text`, if one is.
fn leading_integer(text: &str) -> Option<i64> {
    let digits: String = text
        .char_indices()
        .take_while(|(index, c)| c.is_ascii_digit() || *c == '_' || (*index == 0 && *c == '-'))
        .map(|(_, c)| c)
        .filter(|c| *c != '_')
        .collect();
    digits.parse().ok()
}

/// A list of integers written `[a, b]`, `a, b` or as `empty`, `[]`.
fn read_list(text: &str) -> Option<toml::Value> {
    if text.starts_with("empty") || text.starts_with("[]") {
        return Some(toml::Value::Array(Vec::new()));
    }
    let list = text
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .map_or(text, |(inside, _)| inside);
    let mut items = Vec::new();
    for item in list.split(',').map(str::trim) {
        let Some(number) = leading_integer(item) else {
            break;
        };
        items.push(toml::Value::Integer(number));
        if !item.chars().all(|c| c.is_ascii_digit() || c == '-') {
            break;
        }
    }
    (!items.is_empty()).then_some(toml::Value::Array(items))
}

/// A table with a `Default` column: an RST simple table, its columns
/// starting where its border's runs of `=` start.
struct Table {
    /// The character each column starts at.
    starts: Vec<usize>,
    /// The `Default` column.
    default: usize,
    /// The `Type` column, if it has one.
    declared: Option<usize>,
}

impl Table {
    /// The table among `lines` that has a `Default` column, if one does.
    fn among(page: &Page, lines: &RangeInclusive<usize>) -> Option<Self> {
        for index in lines.clone() {
            let border = page.lines[index].trim_end();
            if border.starts_with('=') && border.chars().all(|c| c == '=' || c == ' ') {
                let chars: Vec<char> = border.chars().collect();
                let starts: Vec<usize> = (0..chars.len())
                    .filter(|&at| chars[at] == '=' && (at == 0 || chars[at - 1] == ' '))
                    .collect();
                let headers = page
                    .lines
                    .get(index + 1)
                    .map(|header| cells_at(header, &starts))
                    .unwrap_or_default();
                return Some(Self {
                    default: headers.iter().position(|header| header == "Default")?,
                    declared: headers.iter().position(|header| header == "Type"),
                    starts,
                });
            }
        }
        None
    }

    /// The cells of a row.
    fn cells(&self, line: &str) -> Vec<String> {
        cells_at(line, &self.starts)
    }

    /// The `Default` column and the `Type` column, if any.
    fn columns(&self) -> (usize, Option<usize>) {
        (self.default, self.declared)
    }
}

/// The cells of an RST simple table row whose columns start at `starts`.
fn cells_at(line: &str, starts: &[usize]) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    starts
        .iter()
        .enumerate()
        .map(|(column, start)| {
            let end = starts
                .get(column + 1)
                .copied()
                .unwrap_or(chars.len())
                .min(chars.len());
            chars
                .get((*start).min(end)..end)
                .map(|cell| cell.iter().collect::<String>().trim().to_owned())
                .unwrap_or_default()
        })
        .collect()
}

/// A statement of one of the guarded shapes.
struct Statement {
    /// The index of the line it is on.
    line: usize,
    /// The check that must read it.
    check: &'static str,
    /// What it states.
    what: &'static str,
}

/// Every statement of a guarded shape on `page`.
fn statements(
    page: &Page,
    keys: &BTreeMap<&str, &str>,
    variants: &[&'static str],
) -> Vec<Statement> {
    let middlewares = middleware_spellings();
    let signals: Vec<_> = variants
        .iter()
        .map(|variant| (*variant, *variant))
        .collect();
    let mut found = Vec::new();
    let mut rows = BTreeSet::new();
    for paragraph in page.paragraphs() {
        let folded = Joined::new(page, paragraph.clone(), true);
        let named = find(&folded.text, &middlewares, middleware_word);
        for first in runs(&folded.text, &named, listed, 3) {
            found.push(Statement {
                line: folded.line(named[first].start),
                check: MIDDLEWARES,
                what: "lists default middlewares",
            });
        }
        let joined = Joined::new(page, paragraph.clone(), false);
        let named = find(&joined.text, &signals, rust_word);
        for first in runs(&joined.text, &named, ordered, 2) {
            found.push(Statement {
                line: joined.line(named[first].start),
                check: SIGNALS,
                what: "names signals in an order",
            });
        }
        if page.kind != Kind::Toml && Table::among(page, &paragraph).is_some() {
            rows.extend(paragraph.filter(|&index| {
                first_cell_code(&page.lines[index]).is_some_and(|key| keys.contains_key(key))
            }));
        }
    }
    for (index, line) in page.lines.iter().enumerate() {
        let signal_row = first_cell_code(line).is_some_and(|name| variants.contains(&name))
            && line.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
                ORDER_WORDS
                    .iter()
                    .any(|order| word.eq_ignore_ascii_case(order))
            });
        if signal_row {
            found.push(Statement {
                line: index,
                check: SIGNALS,
                what: "a row of a signal table states an order",
            });
        }
        let commented = page.kind == Kind::Toml
            && commented_key(line).is_some_and(|key| keys.contains_key(key));
        if rows.contains(&index) || commented || !keys_with_values(page.kind, line, keys).is_empty()
        {
            found.push(Statement {
                line: index,
                check: DEFAULTS,
                what: "states a setting's default",
            });
        }
    }
    found
}

/// The names of the variants of `Signal`, read from its declaration.
fn signal_variants() -> Result<Vec<&'static str>> {
    let (_, body) = SIGNALS_SOURCE
        .split_once("pub enum Signal {")
        .context("signals.rs no longer declares `pub enum Signal {`")?;
    let (body, _) = body
        .split_once("\n}")
        .context("the Signal enum is not terminated")?;
    let variants: Vec<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    "))
        .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
        .filter_map(|line| line.split(|c: char| !c.is_ascii_alphanumeric()).next())
        .collect();
    ensure!(
        variants.contains(&"EngineStarted") && variants.len() > 10,
        "read only {variants:?} from the Signal enum; did its layout change?"
    );
    Ok(variants)
}

/// The names of the middlewares in the downloader and the spider chain of a
/// crawler built with `settings`.
fn chain_names(settings: Settings) -> Result<[Vec<String>; 2]> {
    let crawler = Crawler::builder(LinkSpider::new(&["https://example.com/"])?)
        .settings(settings)
        .build()?;
    let context = crawler.context();
    Ok([
        context.downloader_middlewares.names(),
        context.spider_middlewares.names(),
    ]
    .map(|names| names.into_iter().map(str::to_owned).collect()))
}

/// What is wrong with [`SPELLINGS`] and [`SPIDER_SIDE`] against the chains a
/// crawler can hold.
fn spelling_problems(possible: &[Vec<String>; 2]) -> Vec<String> {
    let mut problems = Vec::new();
    for (chain, names) in possible.iter().enumerate() {
        for name in names {
            if !SPELLINGS.iter().any(|(spelled, _)| spelled == name) {
                problems.push(format!(
                    "the builder installs `{name}`, which SPELLINGS has no entry for; add how the \
                     documentation spells it"
                ));
            } else if chain_of(name) != chain {
                problems.push(format!(
                    "the builder installs `{name}` in the other chain from the one SPIDER_SIDE \
                     says; correct SPIDER_SIDE"
                ));
            }
        }
    }
    for (name, _) in SPELLINGS {
        if !possible[chain_of(name)]
            .iter()
            .any(|installed| installed == name)
        {
            problems.push(format!(
                "SPELLINGS has `{name}`, which the builder never installs by default; remove it"
            ));
        }
    }
    problems
}

/// What is wrong with the lists of middlewares in one passage.
fn list_problems(
    page: &Page,
    passage: &Passage,
    installed: &[Vec<String>; 2],
    possible: &[Vec<String>; 2],
) -> Vec<String> {
    let joined = Joined::new(page, passage.lines.clone(), true);
    let found = find(&joined.text, &middleware_spellings(), middleware_word);
    let chains: BTreeSet<usize> = runs(&joined.text, &found, listed, 3)
        .into_iter()
        .map(|first| chain_of(found[first].name))
        .collect();
    let mut problems = Vec::new();
    if chains.is_empty() {
        problems.push(format!(
            "{}: the marker covers no list of three or more middlewares",
            page.at(passage.marker)
        ));
    }
    for chain in chains {
        let mut order: Vec<&Found> = Vec::new();
        for named in found.iter().filter(|named| chain_of(named.name) == chain) {
            if !order.iter().any(|seen| seen.name == named.name) {
                order.push(named);
            }
        }
        if passage.reversed {
            order.reverse();
        }
        let position = |name: &str| possible[chain].iter().position(|held| held == name);
        for pair in order.windows(2) {
            if position(pair[0].name) > position(pair[1].name) {
                problems.push(format!(
                    "{}: names `{}` after `{}`, but the builder installs them the other way round: \
                     {}{}",
                    page.at(joined.line(pair[1].start)),
                    pair[1].name,
                    pair[0].name,
                    possible[chain].join(", "),
                    if passage.reversed {
                        " (the marker says this passage lists them in reverse)"
                    } else {
                        ""
                    }
                ));
            }
        }
        for name in &installed[chain] {
            if !order.iter().any(|named| named.name == name) && !passage.omits.contains(name) {
                problems.push(format!(
                    "{}: leaves out `{name}`, which the builder installs by default ({}); name it, \
                     or add `omits {name}` to the marker where the page means to",
                    page.at(*passage.lines.start()),
                    installed[chain].join(", ")
                ));
            }
        }
    }
    for omitted in &passage.omits {
        if !installed.iter().flatten().any(|name| name == omitted) {
            problems.push(format!(
                "{}: the marker omits `{omitted}`, which the builder does not install by default",
                page.at(passage.marker)
            ));
        } else if found.iter().any(|named| named.name == omitted) {
            problems.push(format!(
                "{}: the marker omits `{omitted}`, and the passage names it",
                page.at(passage.marker)
            ));
        }
    }
    problems
}

/// Proves every list of default middlewares in a checked passage names them in
/// the order the builder installs them, and leaves none out.
#[test]
fn default_middleware_lists_match_the_builder() -> Result<()> {
    let cache = tempfile::tempdir()?;
    let installed = chain_names(Settings::default())?;
    let possible = chain_names(Settings {
        httpcache_enabled: true,
        httpcache_dir: cache.path().display().to_string(),
        ..Settings::default()
    })?;
    let mut problems = spelling_problems(&possible);
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let mut read = 0;
    for passage in passages
        .iter()
        .filter(|passage| passage.check == MIDDLEWARES)
    {
        read += 1;
        problems.extend(list_problems(
            &pages[passage.page],
            passage,
            &installed,
            &possible,
        ));
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        read >= 8,
        "read only {read} passages listing middlewares; did the markers go?"
    );
    Ok(())
}

/// Compares one stated default of `key` with `defaults`.
fn compare(at: &str, key: &str, stated: &str, defaults: &toml::Table, problems: &mut Vec<String>) {
    let Some(default) = defaults.get(key) else {
        return;
    };
    match read_value(stated, default) {
        Some(value) if &value == default => {}
        Some(value) => problems.push(format!(
            "{at}: states the default of `{key}` as {value}, but `Settings::default()` has \
             {default}; correct the page"
        )),
        None => problems.push(format!(
            "{at}: states a default of `{key}` this check cannot read as a value: `{}`",
            stated.chars().take(60).collect::<String>()
        )),
    }
}

/// Checks the defaults a passage of an RST, Markdown, SVG or Rust page states,
/// answering how many it read.
fn page_defaults(
    page: &Page,
    passage: &Passage,
    defaults: &toml::Table,
    declared: &BTreeMap<&str, &str>,
    problems: &mut Vec<String>,
) -> usize {
    let table = Table::among(page, &passage.lines);
    let mut rows = BTreeMap::new();
    let mut stated = 0;
    for index in passage.lines.clone() {
        let line = &page.lines[index];
        let at = page.at(index);
        let row = first_cell_code(line)
            .filter(|key| declared.contains_key(key))
            .zip(table.as_ref());
        if let Some((key, table)) = row {
            let cells = table.cells(line);
            let (default_column, type_column) = table.columns();
            let cell = cells.get(default_column).map_or("", String::as_str);
            compare(&at, key, cell, defaults, problems);
            if let Some(column) = type_column {
                let written = cells.get(column).map_or("", |cell| cell.trim_matches('`'));
                if declared.get(key) != Some(&written) {
                    problems.push(format!(
                        "{at}: gives `{key}` the type `{written}`, but `Settings` declares {:?}",
                        declared.get(key)
                    ));
                }
            }
            if rows.insert(key, index).is_some() {
                problems.push(format!("{at}: a second row for `{key}`"));
            }
            stated += 1;
        } else {
            for (key, value) in keys_with_values(page.kind, line, declared) {
                compare(&at, key, value, defaults, problems);
                stated += 1;
            }
        }
    }
    if rows.len() > 1 {
        for key in declared.keys() {
            if !rows.contains_key(key) {
                problems.push(format!(
                    "{}: the table has no row for `{key}`, which `Settings` declares; add one",
                    page.at(passage.marker)
                ));
            }
        }
    }
    stated
}

/// Checks every commented-out key of a TOML passage, answering how many it
/// read.
fn toml_defaults(
    page: &Page,
    passage: &Passage,
    defaults: &toml::Table,
    problems: &mut Vec<String>,
) -> usize {
    let mut stated = 0;
    for index in passage.lines.clone() {
        let line = &page.lines[index];
        let Some(key) = commented_key(line).filter(|key| defaults.contains_key(*key)) else {
            continue;
        };
        stated += 1;
        let body = line.trim_start().trim_start_matches('#');
        let value = body
            .parse::<toml::Table>()
            .ok()
            .and_then(|table| table.get(key).cloned());
        if value.as_ref() != defaults.get(key) {
            problems.push(format!(
                "{}: shows `{key}` commented out as `{}`, but `Settings::default()` has {}; a \
                 commented-out key shows its default",
                page.at(index),
                body.trim(),
                defaults
                    .get(key)
                    .map(ToString::to_string)
                    .unwrap_or_default()
            ));
        }
    }
    stated
}

/// Proves every setting default a checked passage states is the one
/// `Settings::default()` has, and every type the one the struct declares.
#[test]
fn stated_setting_defaults_match_settings_default() -> Result<()> {
    let defaults = default_values()?;
    let declared = declared()?;
    let serialised: BTreeSet<&str> = defaults.keys().map(String::as_str).collect();
    ensure!(
        serialised == declared.keys().copied().collect(),
        "the keys `Settings::default()` serialises to differ from the fields read from the \
         struct; is the field reader broken?"
    );
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let mut problems = Vec::new();
    let mut read = 0;
    for passage in passages.iter().filter(|passage| passage.check == DEFAULTS) {
        let page = &pages[passage.page];
        let stated = if page.kind == Kind::Toml {
            toml_defaults(page, passage, &defaults, &mut problems)
        } else {
            page_defaults(page, passage, &defaults, &declared, &mut problems)
        };
        if stated == 0 {
            problems.push(format!(
                "{}: the marker covers no stated default",
                page.at(passage.marker)
            ));
        }
        read += stated;
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        read >= 3 * declared.len(),
        "read only {read} stated defaults, fewer than the two tables and the example file hold"
    );
    Ok(())
}

/// Every step of a crawl, as the hooks see it: the signals emitted before each
/// hook, then the hook.
#[derive(Clone, Default)]
struct Recording(Arc<Mutex<Steps>>);

/// What a [`Recording`] holds.
#[derive(Default)]
struct Steps {
    /// The signals, once the extension has subscribed.
    signals: Option<Receiver<Arc<Signal>>>,
    /// The steps so far.
    taken: Vec<String>,
}

impl Steps {
    /// Moves every signal emitted so far into the steps, but `Heartbeat`,
    /// which comes on a clock and so at no fixed place.
    fn drain(&mut self) {
        let Some(signals) = self.signals.as_mut() else {
            return;
        };
        loop {
            match signals.try_recv() {
                Ok(signal) => {
                    let shown = format!("{signal:?}");
                    let name = shown
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .next()
                        .unwrap_or_default();
                    if name != "Heartbeat" {
                        self.taken.push(name.to_owned());
                    }
                }
                Err(TryRecvError::Lagged(missed)) => {
                    self.taken.push(format!("{missed} signals missed"));
                }
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
    }
}

impl Recording {
    /// Subscribes to the crawl's signals.
    fn listen(&self, context: &CrawlContext) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .signals = Some(context.signals.subscribe());
    }

    /// Notes the signals emitted so far, then `hook`.
    fn step(&self, hook: &str) {
        let mut steps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        steps.drain();
        steps.taken.push(hook.to_owned());
    }

    /// Every step, the signals after the last hook included.
    fn finish(&self) -> Vec<String> {
        let mut steps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        steps.drain();
        steps.taken.clone()
    }
}

/// An extension that notes its hooks.
struct Watching(Recording);

#[async_trait]
impl Extension for Watching {
    fn name(&self) -> &str {
        "watching"
    }

    async fn open(&self, context: &CrawlContext) -> scratchy::Result<()> {
        self.0.listen(context);
        self.0.step("Extension::open");
        Ok(())
    }

    async fn close(&self) -> scratchy::Result<()> {
        self.0.step("Extension::close");
        Ok(())
    }
}

/// An in-memory queue that notes its hooks.
struct Queue(MemoryScheduler, Recording);

#[async_trait]
impl Scheduler for Queue {
    async fn open(&self) -> scratchy::Result<()> {
        self.1.step("Scheduler::open");
        self.0.open().await
    }

    async fn close(&self) -> scratchy::Result<()> {
        self.1.step("Scheduler::close");
        self.0.close().await
    }

    async fn enqueue(&self, request: Request) -> scratchy::Result<bool> {
        self.0.enqueue(request).await
    }

    async fn next(&self) -> scratchy::Result<Option<Request>> {
        self.0.next().await
    }

    async fn ack(&self, request: &Request) -> scratchy::Result<()> {
        self.0.ack(request).await
    }

    async fn ack_outcome(&self, request: &Request) -> scratchy::Result<AckOutcome> {
        self.0.ack_outcome(request).await
    }

    async fn len(&self) -> usize {
        self.0.len().await
    }
}

/// A link spider that notes its hooks.
struct Noting(LinkSpider, Recording);

#[async_trait]
impl Spider for Noting {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn allowed_domains(&self) -> Vec<String> {
        self.0.allowed_domains()
    }

    fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
        self.0.start_requests()
    }

    async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
        self.0.parse(response).await
    }

    async fn idle(&self) -> scratchy::Result<Vec<Request>> {
        self.1.step("Spider::idle");
        self.0.idle().await
    }

    async fn opened(&self) -> scratchy::Result<()> {
        self.1.step("Spider::opened");
        self.0.opened().await
    }

    async fn closed(&self, reason: &CloseReason) -> scratchy::Result<()> {
        self.1.step("Spider::closed");
        self.0.closed(reason).await
    }
}

/// A pipeline that notes its hooks and passes every item on.
struct Keeping(Recording);

#[async_trait]
impl ItemPipeline for Keeping {
    fn name(&self) -> &str {
        "keeping"
    }

    async fn open(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        self.0.step("ItemPipeline::open");
        Ok(())
    }

    async fn close(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        self.0.step("ItemPipeline::close");
        Ok(())
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> scratchy::Result<PipelineFlow> {
        Ok(PipelineFlow::Continue(item))
    }
}

/// An exporter that notes its hooks and takes every item.
struct Writing(Recording);

#[async_trait]
impl Exporter for Writing {
    fn name(&self) -> &str {
        "writing"
    }

    async fn open(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        self.0.step("Exporter::open");
        Ok(())
    }

    async fn close(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        self.0.step("Exporter::close");
        Ok(())
    }

    async fn flush(&self, _spider: &dyn Spider) -> scratchy::Result<Durability> {
        Ok(Durability::Durable)
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> scratchy::Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }
}

/// Crawls one page that yields one item and links nowhere, with `robots.txt`
/// not obeyed so it adds no download, and answers every step in order.
async fn record_a_crawl() -> Result<Vec<String>> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw("<p>one page, no links</p>", "text/html"),
        )
        .mount(&server)
        .await;
    let recording = Recording::default();
    let crawler = Crawler::builder(Noting(LinkSpider::new(&[server.uri()])?, recording.clone()))
        .settings(Settings {
            robotstxt_obey: false,
            ..Settings::default()
        })
        .scheduler(Arc::new(Queue(MemoryScheduler::new(), recording.clone())))
        .pipeline(Keeping(recording.clone()))
        .exporter(Writing(recording.clone()))
        .extension(Watching(recording.clone()))
        .build()?;
    let report = within("a crawl of one page", crawler.run()).await??;
    ensure!(
        report.reason == CloseReason::Finished,
        "the recorded crawl must finish, and it ended {}",
        report.reason
    );
    Ok(recording.finish())
}

/// Proves every order of signals and hooks a checked passage names is the order
/// a crawl reaches them in, and that the signals page states the whole order.
#[tokio::test]
async fn the_stated_signal_order_is_the_order_a_crawl_emits() -> Result<()> {
    let recorded = record_a_crawl().await?;
    let vocabulary: Vec<_> = signal_variants()?
        .into_iter()
        .chain(HOOKS)
        .map(|name| (name, name))
        .collect();
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let mut problems = Vec::new();
    let mut whole = false;
    let mut read = 0;
    for passage in passages.iter().filter(|passage| passage.check == SIGNALS) {
        read += 1;
        let page = &pages[passage.page];
        let joined = Joined::new(page, passage.lines.clone(), false);
        let mut order: Vec<Found> = Vec::new();
        for named in find(&joined.text, &vocabulary, rust_word) {
            if !order.iter().any(|seen| seen.name == named.name) {
                order.push(named);
            }
        }
        if order.len() < 2 {
            problems.push(format!(
                "{}: the marker covers fewer than two signals or hooks",
                page.at(passage.marker)
            ));
        }
        let mut from = 0;
        for (index, named) in order.iter().enumerate() {
            let at = page.at(joined.line(named.start));
            if let Some(offset) = recorded[from..].iter().position(|step| step == named.name) {
                from += offset + 1;
            } else if recorded.iter().any(|step| step == named.name) {
                let previous = index.checked_sub(1).and_then(|before| order.get(before));
                problems.push(format!(
                    "{at}: names `{}` after `{}`, but a crawl reaches `{}` first; a crawl of one \
                     page goes: {}",
                    named.name,
                    previous.map_or("", |previous| previous.name),
                    named.name,
                    recorded.join(", ")
                ));
            } else {
                problems.push(format!(
                    "{at}: names `{}`, which the crawl this check records never reaches, so its \
                     place cannot be checked; leave it out of the order",
                    named.name
                ));
            }
        }
        whole |= page.path == SIGNALS_PAGE
            && recorded
                .iter()
                .all(|step| order.iter().any(|named| named.name == step));
    }
    if !whole {
        problems.push(format!(
            "{SIGNALS_PAGE}: no checked passage names every step of a crawl of one page, which \
             goes: {}",
            recorded.join(", ")
        ));
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(
        read >= 2,
        "read only {read} passages stating a signal order"
    );
    Ok(())
}

/// The requests the first run of the resume check leaves queued, with their
/// priorities, in the order it queues them.
const LEFT: [(&str, i32); 4] = [
    ("left-high", 1),
    ("left-first", 0),
    ("left-second", 0),
    ("left-low", -1),
];

/// The URL of a request of the resume check.
fn resume_url(name: &str) -> String {
    format!("https://resume.test/{name}")
}

/// Waits for `call`, one call of the resume check's queue, for at most
/// `wait::DEADLINE`.
///
/// Each call is bounded rather than both runs at once: over the database a
/// call is a commit or two, which a loaded disk makes take seconds, and a
/// minute for the twenty or so of both runs failed a queue that was handing
/// everything out in order. A call that never returns still ends the check.
async fn call<T, E>(what: &str, call: impl Future<Output = Result<T, E>>) -> Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
{
    Ok(within(what, call).await??)
}

/// The first run: fetches its start URL, then leaves [`LEFT`] queued.
async fn first_run(queue: &dyn Scheduler) -> Result<()> {
    call("the first run's open", queue.open()).await?;
    call(
        "the first run's start URL to be queued",
        queue.enqueue(Request::get(&resume_url("start"))?),
    )
    .await?;
    if let Some(start) = call("the first run's start URL", queue.next()).await? {
        call("the start URL's acknowledgement", queue.ack(&start)).await?;
    }
    for (name, priority) in LEFT {
        call(
            "a request the first run leaves to be queued",
            queue.enqueue(Request::get(&resume_url(name))?.with_priority(priority)),
        )
        .await?;
    }
    Ok(())
}

/// The second run: queues its start URL again, as the engine does, and answers
/// the order the queue hands everything out in.
async fn second_run(queue: &dyn Scheduler) -> Result<Vec<String>> {
    call("the second run's open", queue.open()).await?;
    ensure!(
        call(
            "the start URL to be queued again",
            queue.enqueue(Request::get(&resume_url("start"))?.without_filter()),
        )
        .await?,
        "a start URL queued again must bypass the duplicate filter"
    );
    let mut order = Vec::new();
    while let Some(request) = call("the resumed queue's next request", queue.next()).await? {
        order.push(request.url.path().trim_start_matches('/').to_owned());
        call("a resumed request's acknowledgement", queue.ack(&request)).await?;
    }
    Ok(order)
}


/// Both runs over one in-memory queue, which orders by the same rule; a build
/// without `sqlite` has no queue that outlives a process.
async fn resumed() -> Result<Vec<String>> {
    let queue = MemoryScheduler::new();
    first_run(&queue).await?;
    second_run(&queue).await
}

/// The phrase that states what `holds` says, and the one that states the
/// contrary.
fn phrase(holds: bool, says: &'static str, contrary: &'static str) -> [&'static str; 2] {
    if holds {
        [says, contrary]
    } else {
        [contrary, says]
    }
}

/// Proves the order a checked passage says a resumed crawl fetches in is the
/// order the queue hands requests out in after it is opened again.
#[tokio::test]
async fn the_stated_resume_order_is_the_order_the_queue_hands_out() -> Result<()> {
    let order = resumed().await?;
    ensure!(
        order.len() == LEFT.len() + 1,
        "the resumed queue must hand out what the first run left and the start URL: {order:?}"
    );
    let place = |name: &str| order.iter().position(|handed| handed == name);
    let phrases = [
        phrase(
            place("left-high") < place("left-first"),
            "highest first",
            "lowest first",
        ),
        phrase(
            place("left-first") < place("left-second"),
            "then oldest first",
            "then newest first",
        ),
        phrase(
            place("left-second") < place("start"),
            "fetched after the requests of its own priority",
            "fetched before the requests of its own priority",
        ),
    ];
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let mut problems = Vec::new();
    let mut read = 0;
    for passage in passages.iter().filter(|passage| passage.check == RESUME) {
        read += 1;
        let page = &pages[passage.page];
        let text = passage
            .lines
            .clone()
            .flat_map(|index| page.lines[index].split_whitespace())
            .collect::<Vec<_>>()
            .join(" ");
        for [says, contrary] in phrases {
            if !text.contains(says) || text.contains(contrary) {
                problems.push(format!(
                    "{}: must say \"{says}\" and not \"{contrary}\": the queue opened again handed \
                     out {order:?}",
                    page.at(*passage.lines.start())
                ));
            }
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    ensure!(read > 0, "no passage states the resume order");
    Ok(())
}

/// The value `name` is given where `source` defines it, as
/// `pub const NAME: f64 = 0.1;` writes it: `0.1`.
fn defined(source: &str, name: &str) -> Option<String> {
    source.lines().find_map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("pub ").unwrap_or(line);
        let rest = line.strip_prefix("const ")?.strip_prefix(name)?;
        let (_, value) = rest.strip_prefix(':')?.split_once('=')?;
        Some(value.trim().trim_end_matches(';').trim().to_owned())
    })
}

/// The stop margin of the service's systemd unit and the waits it is
/// derived from, in seconds, as `service/src/worker/parent.rs` and
/// `service/src/scheduler.rs` define them: `STOP_GRACE` three of the
/// engine's `PLUGIN_CALL_LIMIT`s, `EXIT_GRACE` and `STOP_FINISH_SECS`
/// literals, `MOST_STOP_WAIT` the stop grace, two exit graces and one call
/// limit, and `STOP_DRAIN_MARGIN_SECS` that wait and the finish.
fn stop_margin() -> Result<Vec<(&'static str, String)>> {
    let root = workspace()?;
    let parent = std::fs::read_to_string(root.join("service/src/worker/parent.rs"))?;
    let scheduler = std::fs::read_to_string(root.join("service/src/scheduler.rs"))?;
    let seconds = |text: &str| {
        text.trim_start_matches("Duration::from_secs(")
            .trim_end_matches(')')
            .parse::<u64>()
            .ok()
    };
    let call = scratchy::engine::PLUGIN_CALL_LIMIT.as_secs();
    let exit = defined(&parent, "EXIT_GRACE").as_deref().and_then(seconds);
    let finish = defined(&scheduler, "STOP_FINISH_SECS").and_then(|text| text.parse::<u64>().ok());
    let (Some(exit), Some(finish)) = (exit, finish) else {
        anyhow::bail!("no literal `EXIT_GRACE` or `STOP_FINISH_SECS`");
    };
    // Their definitions span lines: read from each `const` to its `;`.
    let body = |source: &str, name: &str| {
        let at = source.find(&format!("const {name}:"))?;
        let rest = &source[at..];
        Some(
            rest[..rest.find(';')?]
                .split_whitespace()
                .collect::<String>(),
        )
    };
    ensure!(
        body(&parent, "STOP_GRACE").is_some_and(|grace| grace
            .ends_with("=Duration::from_secs(scratchy::engine::PLUGIN_CALL_LIMIT.as_secs()*3)")),
        "`STOP_GRACE` is no longer three `PLUGIN_CALL_LIMIT`s"
    );
    ensure!(
        body(&parent, "MOST_STOP_WAIT").is_some_and(|wait| wait.ends_with(
            "STOP_GRACE.as_secs()+EXIT_GRACE.as_secs()+EXIT_GRACE.as_secs()\
             +scratchy::engine::PLUGIN_CALL_LIMIT.as_secs(),)"
        )),
        "`MOST_STOP_WAIT` is no longer the stop grace, two exit graces and a call limit"
    );
    ensure!(
        body(&scheduler, "STOP_DRAIN_MARGIN_SECS").is_some_and(|margin| margin
            .ends_with("=crate::worker::parent::MOST_STOP_WAIT.as_secs()+STOP_FINISH_SECS")),
        "`STOP_DRAIN_MARGIN_SECS` is no longer `MOST_STOP_WAIT` and the finish"
    );
    let grace = call * 3;
    Ok(vec![
        ("PLUGIN_CALL_LIMIT", call.to_string()),
        ("STOP_GRACE", grace.to_string()),
        ("EXIT_GRACE", exit.to_string()),
        ("STOP_FINISH_SECS", finish.to_string()),
        (
            "STOP_DRAIN_MARGIN_SECS",
            (grace + 2 * exit + call + finish).to_string(),
        ),
    ])
}

/// Proves a passage stating a bound gives it the value the code has,
/// written ``` ``NAME`` (value) ```, and that each is stated:
/// `scratchy::extract`'s node allowance and the depths `then` stages and
/// records nest to, which bound what a hostile page can make nested
/// stages do, and
/// `service::rank::FLOOR`, what a component of a run's score counts at
/// least; and what the sentence encoder reads of a text and answers
/// (`service::embed`'s `MOST_EMBED_TEXT_BYTES` and `DIMENSIONS`,
/// `service::models::embedder::CHUNK`).
#[test]
fn stated_bounds_match_the_code() -> Result<()> {
    let rank = std::fs::read_to_string(workspace()?.join("service/src/rank.rs"))?;
    let floor = defined(&rank, "FLOOR");
    ensure!(floor.is_some(), "no `const FLOOR` in service/src/rank.rs");
    let sentiment = std::fs::read_to_string(workspace()?.join("service/src/models/sentiment.rs"))?;
    let clip = defined(&sentiment, "MOST_SENTIMENT_TEXT_BYTES");
    ensure!(
        clip.is_some(),
        "no `const MOST_SENTIMENT_TEXT_BYTES` in service/src/models/sentiment.rs"
    );
    let embed = std::fs::read_to_string(workspace()?.join("model/src/embed.rs"))?;
    let embedder = std::fs::read_to_string(workspace()?.join("service/src/models/embedder.rs"))?;
    let mut encoder = Vec::new();
    for (source, name, file) in [
        (&embed, "MOST_EMBED_TEXT_BYTES", "embed.rs"),
        (&embed, "DIMENSIONS", "embed.rs"),
        (&embedder, "CHUNK", "models/embedder.rs"),
    ] {
        let value = defined(source, name);
        ensure!(value.is_some(), "no `const {name}` in service/src/{file}");
        encoder.push((name, value.unwrap_or_default()));
    }
    let mut bounds = vec![
        ("MAX_NODES", scratchy::extract::MAX_NODES.to_string()),
        ("MAX_THEN_DEPTH", scratchy::extract::MAX_THEN_DEPTH.to_string()),
        (
            "MAX_RECORD_DEPTH",
            scratchy::extract::MAX_RECORD_DEPTH.to_string(),
        ),
        ("FLOOR", floor.unwrap_or_default()),
        ("MOST_SENTIMENT_TEXT_BYTES", clip.unwrap_or_default()),
    ];
    bounds.extend(encoder);
    bounds.extend(stop_margin()?);
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let mut problems = Vec::new();
    let mut stated = BTreeSet::new();
    for passage in passages.iter().filter(|passage| passage.check == BOUNDS) {
        let page = &pages[passage.page];
        let text = passage
            .lines
            .clone()
            .flat_map(|index| page.lines[index].split_whitespace())
            .collect::<Vec<_>>()
            .join(" ");
        for (name, value) in &bounds {
            // Code is ``this`` in RST and `this` everywhere else.
            let named = match page.kind {
                Kind::Rst => format!("``{name}``"),
                _ => format!("`{name}`"),
            };
            if !text.contains(&named) {
                continue;
            }
            stated.insert(*name);
            if !text.contains(&format!("{named} ({value})")) {
                problems.push(format!(
                    "{}: must state {named} as `{named} ({value})`, its value in the code",
                    page.at(*passage.lines.start())
                ));
            }
        }
    }
    for (name, _) in &bounds {
        if !stated.contains(name) {
            problems.push(format!("no passage `{BOUNDS}` reads states `{name}`"));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves no page lists default middlewares, states a setting's default or
/// names signals in an order outside a passage the check for it reads.
#[test]
fn facts_of_these_shapes_are_stated_only_where_checked() -> Result<()> {
    let pages = pages()?;
    let (passages, _) = passages(&pages);
    let keys = declared()?;
    let variants = signal_variants()?;
    let mut problems = Vec::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, page) in pages.iter().enumerate() {
        for statement in statements(page, &keys, &variants) {
            *seen.entry(statement.check).or_default() += 1;
            let checked = passages.iter().any(|passage| {
                passage.page == index
                    && passage.check == statement.check
                    && passage.lines.contains(&statement.line)
            });
            if !checked {
                problems.push(format!(
                    "{}: {} outside a passage `{}` reads; put {} before its paragraph, or say it \
                     another way",
                    page.at(statement.line),
                    statement.what,
                    statement.check,
                    marker_form(page.kind, statement.check)
                ));
            }
        }
    }
    for check in [MIDDLEWARES, DEFAULTS, SIGNALS] {
        ensure!(
            seen.get(check).is_some_and(|count| *count > 0),
            "the guard found no statement for `{check}` anywhere; are its readers broken?"
        );
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves every marker names a check of this file, and every check is named
/// by a marker, so none reads nothing.
#[test]
fn every_checked_by_marker_names_a_check_that_reads_it() -> Result<()> {
    let pages = pages()?;
    let (passages, mut problems) = passages(&pages);
    for check in CHECKS {
        if !THIS_FILE.contains(&format!("fn {check}()")) {
            problems.push(format!(
                "CHECKS names `{check}`, which is not a test in this file"
            ));
        }
        if !passages.iter().any(|passage| passage.check == check) {
            problems.push(format!(
                "no passage is marked for `{check}`, so it checks nothing; mark what it reads"
            ));
        }
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the readers find the shapes they are for and pass over the prose
/// they are not.
#[test]
fn the_readers_find_the_shapes_and_pass_over_prose() -> Result<()> {
    let lists = |text: &str| {
        let folded = plain(text).to_ascii_lowercase();
        let named = find(&folded, &middleware_spellings(), middleware_word);
        runs(&folded, &named, listed, 3).len()
    };
    assert_eq!(
        lists("robots.txt, sign-in, download timeout and user agent"),
        1
    );
    assert_eq!(
        lists("``robotstxt`` → ``signin`` → ``download_timeout``"),
        1
    );
    assert_eq!(lists("``httperror``, ``offsite``, ``depth``"), 1);
    assert_eq!(lists("a retry, a redirect or a meta refresh keeps it"), 0);
    assert_eq!(
        lists("retry/count · robotstxt/error_count · redirect/count"),
        0
    );
    assert_eq!(lists("retry_times, cookies_enabled, redirect, depth"), 0);

    let variants = signal_variants()?;
    let signals: Vec<_> = variants
        .iter()
        .map(|variant| (*variant, *variant))
        .collect();
    let ordered = |text: &str| {
        let shown = plain(text);
        runs(&shown, &find(&shown, &signals, rust_word), ordered, 2).len()
    };
    assert_eq!(ordered("``SpiderClosed`` and ``EngineStopped``"), 1);
    assert_eq!(ordered("``RequestsScheduled`` or ``SpiderIdle``"), 0);
    assert_eq!(
        ordered("the ``ResponseDownloaded``, ``RequestDropped`` and ``DownloadError`` signals"),
        0
    );
    assert_eq!(ordered("scheduler, SpiderClosed, EngineStopped"), 1);
    assert_eq!(ordered("``DownloadError`` → ``ItemScraped``"), 1);

    let keys = declared()?;
    assert_eq!(
        keys_with_values(Kind::Rst, "``retry_times`` = 2 tries", &keys).len(),
        1
    );
    assert_eq!(
        keys_with_values(Kind::Rst, "``signal_buffer`` 4096 each", &keys).len(),
        1
    );
    assert_eq!(
        keys_with_values(Kind::Rst, "``robotstxt_cache_secs`` (an hour)", &keys).len(),
        0
    );

    let defaults = default_values()?;
    let value = |key: &str, stated: &str| {
        defaults
            .get(key)
            .and_then(|default| read_value(stated, default))
    };
    assert_eq!(
        value("download_max_bytes", "1073741824 (1 GiB)"),
        defaults.get("download_max_bytes").cloned()
    );
    assert_eq!(
        value("retry_priority_adjust", "−1"),
        Some(toml::Value::Integer(-1))
    );
    assert_eq!(
        value("feeds", "[] (none)"),
        Some(toml::Value::Array(Vec::new()))
    );
    assert_eq!(
        value("retry_http_codes", "500, 502. Robots cache: one entry"),
        Some(toml::Value::Array(vec![500.into(), 502.into()]))
    );
    assert_eq!(
        value("bot_name", "empty, derived"),
        Some(toml::Value::String(String::new()))
    );
    Ok(())
}
