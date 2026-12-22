//! Statistic keys checked against the code that writes them, and the
//! Prometheus endpoint checked across a crawl's shutdown.
//!
//! # Why this file exists
//!
//! The list of statistic keys lives in three places: the calls that write
//! them, the reference table in `docs/crawler/stats.rst`, and `MAPPING` in
//! `crawl/src/metrics.rs`. `crawl.rs` reconciles the table with `MAPPING`,
//! and a healthy crawl's output with both. None of those checks starts from
//! the code. A key that only a *failing* crawl writes, and that nobody added
//! to the table, passes all of them: `extension/panics` did, and a panicking
//! extension showed up in a scrape only as
//! `gns_stats_unexported_key_info{key="extension/panics"}`.
//!
//! The first two tests here start from the source. The last two are about how
//! long the endpoint answers, which a monitoring system depends on just as
//! much and which no unit test can see, because the order in which the engine
//! shuts a crawl down decides it.
//!
//! # How the source is read, and why not with a regular expression
//!
//! A write can span lines (`context`, `.stats`, `.set(` on three), appear in a
//! doc-comment example the crate never runs, or sit in a `#[cfg(test)]`
//! module writing made-up keys such as `"a"`. A pattern over lines gets each
//! of those wrong, and gets them wrong silently. So each file is first cut
//! into tokens (words, string literals and single punctuation characters,
//! with comments thrown away) and calls are recognised on tokens. The lexer
//! is small because it only has to know where strings and comments begin and
//! end. It lives in `source/mod.rs`, shared with `markup_sites.rs`.
//!
//! Every write it recognises must then be *classified*: a literal key, a
//! `format!` whose run-time part it can account for, a constant, or a
//! parameter whose callers pass literals. Anything else fails the test with
//! the call quoted rather than being skipped, because a skipped call is
//! exactly the hole this file exists to close.

use crate::source;
#[cfg(feature = "prometheus")]
use crate::wait;

use std::collections::BTreeSet;

use anyhow::ensure;

use source::{
    Source, Tok, Token, enclosing_function, end_of_item, find_source, is_at, render, sources,
};

/// The reference table, read at compile time so the test cannot pass by
/// failing to find the file.
const REFERENCE: &str = include_str!("../../../docs/crawler/stats.rst");

/// The `Stats` methods that write a key.
///
/// Not trusted: `check_key_methods` compares this and [`READERS`] with the
/// methods `stats.rs` actually has. A writer missing from this list would make
/// every call to it invisible, which is the failure the whole file guards.
const WRITERS: &[&str] = &["inc", "add", "set", "max"];

/// The `Stats` methods that take a key and only read it.
const READERS: &[&str] = &["get", "get_int"];

/// A call on something named `stats` that is not a write to the collector.
struct NotAStatistic {
    /// The file, relative to `crawl/src`, with `/` separators.
    file: &'static str,
    /// The call exactly as `render` prints it.
    call: &'static str,
}

/// Every such call. An entry that no longer matches anything fails the test,
/// so this list cannot quietly outlive the code it excuses.
const NOT_STATISTICS: &[NotAStatistic] = &[
    // `LogStats` keeps its handle to the collector in a `OnceLock` field that
    // is also called `stats`, and `OnceLock::set` stores that handle once.
    NotAStatistic {
        file: "extension.rs",
        call: "stats.set(Arc::clone(&context.stats))",
    },
];

/// A placeholder in a key's *front* (before its final `/`), where it changes
/// which metric the key belongs to, and where its values come from.
///
/// A placeholder in the last segment needs no entry: that is a status code or
/// a depth, which `Shape::Suffix` turns into a label.
struct Placeholder {
    /// The file the `format!` is in.
    file: &'static str,
    /// The name between the braces.
    name: &'static str,
    /// The `let` that gives it its value, as `render` prints it. Required to
    /// exist, so the entry cannot describe code that has changed.
    binding: &'static str,
    /// The function in the same file whose string literals are every value
    /// the binding can take.
    values_from: &'static str,
}

/// Every placeholder in the front of a key.
const PLACEHOLDERS: &[Placeholder] = &[Placeholder {
    file: "middleware/builtin/redirect.rs",
    name: "kind",
    binding: "let kind=hop.label();",
    values_from: "label",
}];

/// A key that arrives as a function parameter, and the function whose callers
/// supply it as a literal.
struct Forwarded {
    /// The file the function is defined in.
    file: &'static str,
    /// The function that writes the parameter.
    function: &'static str,
    /// The parameter holding the key.
    parameter: &'static str,
}

/// Every key passed in from somewhere else.
const FORWARDED: &[Forwarded] = &[Forwarded {
    file: "engine.rs",
    function: "stop_for_a_dead_destination",
    parameter: "counter",
}];

/// The arguments of the call whose `(` is at `open`, and the index just past
/// its `)`.
fn arguments(tokens: &[Token], open: usize) -> (Vec<&[Token]>, usize) {
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut start = open + 1;
    for (index, token) in tokens.iter().enumerate().skip(open + 1) {
        match token.tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')') if depth == 0 => {
                if start < index {
                    found.push(&tokens[start..index]);
                }
                return (found, index + 1);
            }
            Tok::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Tok::Punct(',') if depth == 0 => {
                found.push(&tokens[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    (found, tokens.len())
}

/// The tokens between the braces of `fn name`'s body.
fn function_body<'a>(tokens: &'a [Token], name: &str) -> Option<&'a [Token]> {
    let start = (0..tokens.len()).find(|&at| tokens[at].is("fn") && is_at(tokens, at + 1, name))?;
    let open = (start..tokens.len()).find(|&at| tokens[at].is("{"))?;
    let end = end_of_item(tokens, open);
    tokens.get(open + 1..end.saturating_sub(1))
}

/// Which argument of `fn function` is called `parameter`.
fn parameter_position(tokens: &[Token], function: &str, parameter: &str) -> Option<usize> {
    let at =
        (0..tokens.len()).find(|&at| tokens[at].is("fn") && is_at(tokens, at + 1, function))?;
    let open = (at..tokens.len()).find(|&at| tokens[at].is("("))?;
    arguments(tokens, open)
        .0
        .iter()
        .position(|parameter_tokens| {
            parameter_tokens
                .iter()
                .find(|token| !token.is("mut"))
                .is_some_and(|token| token.is(parameter))
        })
}

/// A statistic key, or the fixed front of a family of them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// A whole key, such as `retry/count`.
    Exact(String),
    /// Everything before a key's final `/`, the rest being chosen at run
    /// time: `downloader/response_status_count` for `.../200`, `.../404`.
    /// This is the shape `Shape::Suffix` maps.
    Stem(String),
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exact(key) => f.write_str(key),
            Self::Stem(stem) => write!(f, "{stem}/<run-time value>"),
        }
    }
}

/// One key, and the call that writes it.
struct Written {
    /// The key.
    key: Key,
    /// `file:line` of the call.
    at: String,
}

/// Whether `name` is spelled like a constant.
fn is_constant_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The value of `const NAME: &str = "...";`, wherever in the crate it is.
fn string_constant(sources: &[Source], name: &str) -> Result<String, String> {
    let mut values = BTreeSet::new();
    for source in sources {
        let tokens = &source.tokens;
        for at in 0..tokens.len() {
            if !(tokens[at].is("const")
                && is_at(tokens, at + 1, name)
                && is_at(tokens, at + 2, ":"))
            {
                continue;
            }
            let equals = (at..tokens.len()).find(|&k| tokens[k].is("="));
            match equals
                .and_then(|k| tokens.get(k + 1))
                .map(|token| &token.tok)
            {
                Some(Tok::Str(value)) => {
                    values.insert(value.clone());
                }
                _ => return Err(format!("the constant `{name}` is not a string literal")),
            }
        }
    }
    let mut values = values.into_iter();
    match (values.next(), values.next()) {
        (Some(value), None) => Ok(value),
        (None, _) => Err(format!("no `const {name}: &str` found in crawl/src")),
        (Some(_), Some(_)) => Err(format!("two constants called `{name}` disagree")),
    }
}

/// The values a placeholder in the front of a key can take, per
/// [`PLACEHOLDERS`].
fn placeholder_values(file: &str, name: &str, sources: &[Source]) -> Result<Vec<String>, String> {
    let entry = PLACEHOLDERS
        .iter()
        .find(|entry| entry.file == file && entry.name == name)
        .ok_or_else(|| {
            format!(
                "`{{{name}}}` decides which metric the key belongs to; add a PLACEHOLDERS entry \
                 saying where its values come from"
            )
        })?;
    let source = find_source(sources, file)?;
    if !render(&source.tokens).contains(entry.binding) {
        return Err(format!(
            "PLACEHOLDERS says `{name}` is bound by `{}`, which is no longer in {file}",
            entry.binding
        ));
    }
    let values: Vec<String> = function_body(&source.tokens, entry.values_from)
        .unwrap_or_default()
        .iter()
        .filter_map(|token| match &token.tok {
            Tok::Str(value) => Some(value.clone()),
            _ => None,
        })
        .collect();
    if values.is_empty() {
        return Err(format!(
            "`fn {}` in {file} has no string literals to give `{name}` its values",
            entry.values_from
        ));
    }
    Ok(values)
}

/// Replaces each `{name}` in `text` with every value it can take.
fn expand(text: &str, file: &str, sources: &[Source]) -> Result<Vec<String>, String> {
    let Some(open) = text.find('{') else {
        return Ok(vec![text.to_owned()]);
    };
    let close = text[open..]
        .find('}')
        .map(|offset| open + offset)
        .ok_or_else(|| format!("`{text}` has an unclosed placeholder"))?;
    let values = placeholder_values(file, &text[open + 1..close], sources)?;
    let mut expanded = Vec::new();
    for rest in expand(&text[close + 1..], file, sources)? {
        for value in &values {
            expanded.push(format!("{}{value}{rest}", &text[..open]));
        }
    }
    Ok(expanded)
}

/// The keys a `format!` template can produce.
///
/// A placeholder in the last segment makes the result a [`Key::Stem`],
/// matched against a `Shape::Suffix` row; that covers both
/// `.../{status}` and `.../over_{DEEPEST_COUNTED}`. A placeholder before the
/// last `/` changes the metric itself and has to be expanded.
fn keys_from_template(template: &str, file: &str, sources: &[Source]) -> Result<Vec<Key>, String> {
    let Some((front, last)) = template.rsplit_once('/') else {
        return if template.contains('{') {
            Err(format!("`{template}` has no fixed part to match a row by"))
        } else {
            Ok(vec![Key::Exact(template.to_owned())])
        };
    };
    Ok(expand(front, file, sources)?
        .into_iter()
        .map(|front| {
            if last.contains('{') {
                Key::Stem(front)
            } else {
                Key::Exact(format!("{front}/{last}"))
            }
        })
        .collect())
}

/// The keys a parameter can hold, per [`FORWARDED`]: every literal its
/// function's callers pass in that position.
fn forwarded_keys(
    source: &Source,
    call: usize,
    parameter: &str,
    sources: &[Source],
) -> Result<Vec<Key>, String> {
    let function = enclosing_function(&source.tokens, call);
    let entry = FORWARDED
        .iter()
        .find(|entry| {
            entry.file == source.path
                && entry.parameter == parameter
                && Some(entry.function) == function
        })
        .ok_or_else(|| {
            format!(
                "the key is `{parameter}`, a variable; add a FORWARDED entry saying where it \
                 comes from"
            )
        })?;
    let position = parameter_position(&source.tokens, entry.function, parameter)
        .ok_or_else(|| format!("`fn {}` has no parameter `{parameter}`", entry.function))?;
    let mut keys = Vec::new();
    for caller in sources {
        let tokens = &caller.tokens;
        for (at, token) in tokens.iter().enumerate() {
            let is_definition = at
                .checked_sub(1)
                .and_then(|before| tokens.get(before))
                .is_some_and(|before| before.is("fn"));
            if !token.is(entry.function) || !is_at(tokens, at + 1, "(") || is_definition {
                continue;
            }
            match arguments(tokens, at + 1).0.get(position) {
                Some(
                    [
                        Token {
                            tok: Tok::Str(template),
                            ..
                        },
                    ],
                ) => keys.extend(keys_from_template(template, &caller.path, sources)?),
                other => {
                    return Err(format!(
                        "{}:{} passes `{}` to `{}`, which is not a literal key",
                        caller.path,
                        token.line,
                        other.map_or_else(String::new, |tokens| render(tokens)),
                        entry.function
                    ));
                }
            }
        }
    }
    if keys.is_empty() {
        return Err(format!("nothing calls `{}`", entry.function));
    }
    Ok(keys)
}

/// The keys one writer call can produce, from its first argument.
fn classify(
    source: &Source,
    call: usize,
    argument: &[Token],
    sources: &[Source],
) -> Result<Vec<Key>, String> {
    // `stats.inc("retry/count")`.
    if let [
        Token {
            tok: Tok::Str(key), ..
        },
    ] = argument
    {
        return Ok(vec![Key::Exact(key.clone())]);
    }
    // `stats.inc(&format!("downloader/response_status_count/{status}"))`.
    if let [
        ampersand,
        format,
        bang,
        open,
        Token {
            tok: Tok::Str(template),
            ..
        },
        ..,
    ] = argument
        && ampersand.is("&")
        && format.is("format")
        && bang.is("!")
        && open.is("(")
    {
        return keys_from_template(template, &source.path, sources);
    }
    // `stats.inc(crate::host::OFFSITE_FILTERED)` or `stats.inc(counter)`.
    let is_path = argument
        .iter()
        .all(|token| token.word().is_some() || token.is(":"));
    if is_path && let Some(name) = argument.last().and_then(Token::word) {
        if is_constant_name(name) {
            return string_constant(sources, name).map(|value| vec![Key::Exact(value)]);
        }
        if argument.len() == 1 {
            return forwarded_keys(source, call, name, sources);
        }
    }
    Err("cannot tell which key this writes".to_owned())
}

/// Every place a `Stats` handle is given a name other than `stats`.
///
/// Writes are found by their receiver being called `stats`, so a handle
/// held under another name would write keys this file never saw. Naming the
/// handle `stats` everywhere is already the crate's habit; this makes it a
/// rule for the places a name is written down (fields, parameters,
/// annotated `let`s, and accessor functions).
fn stats_under_other_names(source: &Source) -> Vec<String> {
    let tokens = &source.tokens;
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !token.is("Stats") {
            continue;
        }
        // Back over the wrappers a handle is held in: `&`, `Arc<`, `OnceLock<`.
        let mut back = index;
        while back > 0
            && ["&", "<", "Arc", "OnceLock", "mut"]
                .iter()
                .any(|wrapper| tokens[back - 1].is(wrapper))
        {
            back -= 1;
        }
        let before = |distance: usize| back.checked_sub(distance).and_then(|at| tokens.get(at));
        let name = if before(1).is_some_and(|t| t.is(":")) && !before(2).is_some_and(|t| t.is(":"))
        {
            // `stats: Arc<Stats>`. Two colons would be a path, `stats::Stats`.
            before(2).and_then(Token::word)
        } else if before(1).is_some_and(|t| t.is(">")) && before(2).is_some_and(|t| t.is("-")) {
            // `fn stats(&self) -> Arc<Stats>`.
            enclosing_function(tokens, index)
        } else {
            None
        };
        if let Some(name) = name
            && name != "stats"
        {
            found.push(format!(
                "{}:{}: a Stats handle is called `{name}`, so writes through it would go unseen",
                source.path, token.line
            ));
        }
    }
    found
}

/// Fails unless the `Stats` methods taking a key are exactly [`WRITERS`] and
/// [`READERS`].
fn check_key_methods(sources: &[Source]) -> anyhow::Result<()> {
    let stats = find_source(sources, "stats.rs").map_err(anyhow::Error::msg)?;
    let found: BTreeSet<&str> = stats
        .tokens
        .windows(10)
        .filter_map(|window| {
            let name = window.get(1).and_then(Token::word)?;
            (render(window) == format!("fn {name}(&self,key:&str")).then_some(name)
        })
        .collect();
    let known: BTreeSet<&str> = WRITERS.iter().chain(READERS).copied().collect();
    ensure!(
        found == known,
        "the Stats methods taking a key are {found:?}, but this test knows only {known:?}; \
         put each new one in WRITERS or READERS, or every call to it goes unchecked"
    );
    Ok(())
}

/// Checks that each table entry still describes code that exists, so a
/// stale entry fails instead of lingering.
fn check_tables(sources: &[Source], problems: &mut Vec<String>) {
    for entry in FORWARDED {
        let known = find_source(sources, entry.file).is_ok_and(|source| {
            parameter_position(&source.tokens, entry.function, entry.parameter).is_some()
        });
        if !known {
            problems.push(format!(
                "FORWARDED names `{}` of `fn {}` in {}, which no longer exists",
                entry.parameter, entry.function, entry.file
            ));
        }
    }
    for entry in PLACEHOLDERS {
        if !find_source(sources, entry.file)
            .is_ok_and(|source| render(&source.tokens).contains(entry.binding))
        {
            problems.push(format!(
                "PLACEHOLDERS names `{}` in {}, which is no longer there",
                entry.binding, entry.file
            ));
        }
    }
}

/// Every statistic key the crate's own code writes, with where.
fn written_keys() -> anyhow::Result<Vec<Written>> {
    let sources = sources()?;
    check_key_methods(&sources)?;
    let mut written = Vec::new();
    let mut problems = Vec::new();
    let mut excused = BTreeSet::new();
    check_tables(&sources, &mut problems);
    for source in &sources {
        problems.extend(stats_under_other_names(source));
        let tokens = &source.tokens;
        for (index, token) in tokens.iter().enumerate() {
            // `stats.inc(`, or through an accessor, `stats().inc(`.
            let dot = if is_at(tokens, index + 1, "(") && is_at(tokens, index + 2, ")") {
                index + 3
            } else {
                index + 1
            };
            let Some(method) = tokens.get(dot + 1).and_then(Token::word) else {
                continue;
            };
            if !token.is("stats")
                || !is_at(tokens, dot, ".")
                || !WRITERS.contains(&method)
                || !is_at(tokens, dot + 2, "(")
            {
                continue;
            }
            let (arguments, end) = arguments(tokens, dot + 2);
            let call = render(&tokens[index..end]);
            let at = format!("{}:{}", source.path, token.line);
            if let Some(entry) = NOT_STATISTICS
                .iter()
                .position(|entry| entry.file == source.path && entry.call == call)
            {
                excused.insert(entry);
                continue;
            }
            let outcome = match arguments.first() {
                Some(first) => classify(source, index, first, &sources),
                None => Err("it has no arguments".to_owned()),
            };
            match outcome {
                Ok(keys) => written.extend(keys.into_iter().map(|key| Written {
                    key,
                    at: at.clone(),
                })),
                Err(why) => problems.push(format!("{at}: `{call}`: {why}")),
            }
        }
    }
    for (index, entry) in NOT_STATISTICS.iter().enumerate() {
        if !excused.contains(&index) {
            problems.push(format!(
                "NOT_STATISTICS excuses `{}` in {}, which is no longer there",
                entry.call, entry.file
            ));
        }
    }
    ensure!(
        problems.is_empty(),
        "this test could not account for every statistics write under crawl/src, so it \
         cannot vouch for the keys it did find. Teach it about each of these instead of \
         skipping them:\n{}",
        problems.join("\n")
    );
    // A guard on the guard: a lexer that lost its way would find nothing,
    // and nothing is always documented.
    let keys: BTreeSet<&Key> = written.iter().map(|written| &written.key).collect();
    ensure!(
        keys.len() >= 40
            && keys.contains(&Key::Exact("item_scraped_count".to_owned()))
            && keys.contains(&Key::Stem("downloader/response_status_count".to_owned())),
        "the scan found too little to be trusted: {keys:?}"
    );
    Ok(written)
}

/// Whether the reference table lists `key`.
fn documented(key: &Key) -> bool {
    match key {
        Key::Exact(key) => REFERENCE.contains(&format!("``{key}``")),
        // The table writes a run-time tail as `<n>`.
        Key::Stem(stem) => REFERENCE.contains(&format!("``{stem}/<")),
    }
}

/// Proves every statistic key the crate writes is in the reference table,
/// reading the keys out of the calls that write them.
///
/// The live-crawl check in `crawl.rs` sees only what a healthy crawl writes,
/// and the documentation-driven one only what is already documented. A key
/// written on a failure path and never documented escaped both.
#[test]
fn every_statistic_key_the_source_writes_is_documented() -> anyhow::Result<()> {
    let written = written_keys()?;
    let missing: BTreeSet<String> = written
        .iter()
        .filter(|written| !documented(&written.key))
        .map(|written| format!("{} (written at {})", written.key, written.at))
        .collect();
    assert!(
        missing.is_empty(),
        "these statistics are written under crawl/src but are missing from the key table in \
         docs/crawler/stats.rst, so nobody reading the reference can know they exist: {missing:#?}"
    );
    Ok(())
}

/// Whether `MAPPING` has the row `key` needs: an exact row for a whole key,
/// a `Suffix` row for a stem, the same split `metrics::rule_for` makes.
#[cfg(feature = "prometheus")]
fn mapped(key: &Key) -> bool {
    use scratchy::metrics::{MAPPING, Shape};
    match key {
        Key::Exact(key) => MAPPING
            .iter()
            .any(|rule| rule.key == key.as_str() && !matches!(rule.shape, Shape::Suffix(..))),
        Key::Stem(stem) => MAPPING
            .iter()
            .any(|rule| rule.key == stem.as_str() && matches!(rule.shape, Shape::Suffix(..))),
    }
}

/// Proves every statistic key the crate writes has a Prometheus mapping,
/// reading the keys out of the calls that write them.
///
/// Without a row a key reaches a scrape only as a name in
/// `gns_stats_unexported_key_info`, which no dashboard graphs. The keys most
/// likely to lack one are those only a failure writes, and those are the
/// ones an operator is looking for when they look at all.
#[cfg(feature = "prometheus")]
#[test]
fn every_statistic_key_the_source_writes_has_a_prometheus_mapping() -> anyhow::Result<()> {
    let written = written_keys()?;
    let missing: BTreeSet<String> = written
        .iter()
        .filter(|written| !mapped(&written.key))
        .map(|written| format!("{} (written at {})", written.key, written.at))
        .collect();
    assert!(
        missing.is_empty(),
        "these statistics are written under crawl/src but have no row in metrics::MAPPING, \
         so a Prometheus scrape shows them only as gns_stats_unexported_key_info: {missing:#?}"
    );
    Ok(())
}

/// Proves every counter broken down by status or reason adds up to the
/// counter of its whole, on a crawl that reaches every such family.
///
/// A family's help says it counts something "by HTTP status code", and
/// nothing tied the increments to that: `robotstxt/response_status_count`
/// left out every 200 for as long as it existed. Each `Shape::Suffix` row now
/// declares the total its members add up to, and this crawl is built to write
/// every family that has one, so a new family fails here until the crawl
/// reaches it too, and a writer that counts some of its events and not
/// others fails `breakdown_mismatches`.
#[cfg(feature = "prometheus")]
#[tokio::test(flavor = "multi_thread")]
async fn every_breakdown_adds_up_to_its_total() -> anyhow::Result<()> {
    use anyhow::anyhow;
    use scratchy::metrics::{MAPPING, Shape, Sum, breakdown_mismatches};
    use scratchy::mock_site::MockSite;
    use scratchy::prelude::*;
    use scratchy::spiders::LinkSpider;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    let html = |body: &str| {
        ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
    };
    let server = MockSite::start().await;
    let routes = [
        (
            "/robots.txt",
            ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /private\n"),
        ),
        (
            "/",
            html(
                r#"<a href="/moved">m</a><a href="/refresh">r</a><a href="/missing">x</a>
                   <a href="/failing">f</a>"#,
            ),
        ),
        (
            "/moved",
            ResponseTemplate::new(302).insert_header("location", "/a"),
        ),
        (
            "/refresh",
            html(r#"<meta http-equiv="refresh" content="0; url=/b">"#),
        ),
        ("/a", html("<title>a</title>")),
        ("/b", html("<title>b</title>")),
        ("/missing", ResponseTemplate::new(404)),
        ("/failing", ResponseTemplate::new(503)),
    ];
    for (route, answer) in routes {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(answer)
            .mount(&server)
            .await;
    }

    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            log_stats_interval_secs: 1,
            download_timeout_secs: 5,
            ..Settings::default()
        })
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(wait::DEADLINE, crawler.run())
        .await
        .map_err(|_| anyhow!("the crawl hung"))??;
    let snapshot = stats.snapshot();

    let mismatches = breakdown_mismatches(&snapshot);
    assert!(
        mismatches.is_empty(),
        "a family's members must add up to its total: {mismatches:#?}"
    );
    // Reached means the total counted something, so the check above compared
    // a family with events in it rather than two zeros.
    let unreached: Vec<&str> = MAPPING
        .iter()
        .filter_map(|rule| match rule.shape {
            Shape::Suffix(_, Sum::Total(total)) => Some(total),
            _ => None,
        })
        .filter(|total| stats.get_int(total) == 0)
        .collect();
    assert!(
        unreached.is_empty(),
        "this crawl must reach every family that declares a total, and counted nothing in \
         {unreached:?}; serve what reaches it"
    );
    Ok(())
}

/// How long the Prometheus endpoint answers, checked against a real crawl.
#[cfg(feature = "prometheus")]
mod endpoint {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex, PoisonError};

    use anyhow::anyhow;
    use async_trait::async_trait;
    use scratchy::export::{ExportFlow, Exporter};
    use scratchy::extension::Extension;
    use scratchy::metrics::PrometheusMetrics;
    use scratchy::mock_site::MockSite;
    use scratchy::prelude::*;
    use scratchy::spiders::LinkSpider;
    use tokio::sync::{Notify, oneshot};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    // Every wait below ends on a signal, not on a timer; the deadline only
    // turns a hang into a failure.
    use super::wait::DEADLINE;

    /// A point a test double stops at until the test lets it through.
    ///
    /// Arrival is a `oneshot` because it happens once and the test must be
    /// able to await it. Release is a `Notify` because `notify_one` leaves a
    /// permit behind when nobody is waiting yet, so a release sent early is
    /// kept rather than lost.
    struct Gate {
        /// Fired on arrival. Behind a mutex because `pass` takes `&self`, and
        /// in an `Option` so it can be taken out and fired exactly once.
        arrived: Mutex<Option<oneshot::Sender<()>>>,
        /// Awaited after arrival.
        release: Arc<Notify>,
    }

    impl Gate {
        /// A gate, the receiver that says something has reached it, and the
        /// handle that lets it through.
        fn new() -> (Self, oneshot::Receiver<()>, Arc<Notify>) {
            let (arrived, arrival) = oneshot::channel();
            let release = Arc::new(Notify::new());
            let gate = Self {
                arrived: Mutex::new(Some(arrived)),
                release: Arc::clone(&release),
            };
            (gate, arrival, release)
        }

        /// Announces arrival, then waits to be released.
        async fn pass(&self) {
            // Taken in its own statement, so the `std` mutex guard is dropped
            // before the `.await` below; holding one across an await point
            // could block a runtime thread.
            let arrived = self
                .arrived
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(arrived) = arrived {
                // The test may have given up and dropped the receiver, in
                // which case there is nobody to tell.
                let _ = arrived.send(());
            }
            self.release.notified().await;
        }
    }

    /// An exporter whose destination gives up on the first item, and which
    /// then takes as long to close as the test lets it.
    struct GivesUpThenClosesSlowly {
        /// Where `close` waits.
        closing: Gate,
    }

    #[async_trait]
    impl Exporter for GivesUpThenClosesSlowly {
        fn name(&self) -> &str {
            "gives-up-then-closes-slowly"
        }

        async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
            Ok(ExportFlow::Stop {
                reason: "the destination is gone".to_owned(),
            })
        }

        /// It accepts nothing, so nothing waits.
        async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
            Ok(scratchy::export::Durability::Durable)
        }

        async fn close(&self, _spider: &dyn Spider) -> Result<()> {
            self.closing.pass().await;
            Ok(())
        }
    }

    /// An extension that holds the engine in its `close`.
    struct ClosesSlowly {
        /// Where `close` waits.
        closing: Gate,
    }

    #[async_trait]
    impl Extension for ClosesSlowly {
        fn name(&self) -> &str {
            "closes-slowly"
        }

        async fn close(&self) -> Result<()> {
            self.closing.pass().await;
            Ok(())
        }
    }

    /// An exporter whose destination cannot be opened.
    struct CannotOpen;

    #[async_trait]
    impl Exporter for CannotOpen {
        fn name(&self) -> &str {
            "cannot-open"
        }

        async fn open(&self, _spider: &dyn Spider) -> Result<()> {
            Err(Error::other("the destination is unreachable"))
        }

        async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
            Ok(ExportFlow::Written)
        }

        /// It never opens, so it holds nothing.
        async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
            Ok(scratchy::export::Durability::Durable)
        }
    }

    /// A site of one page with no links, so the crawl produces exactly one
    /// item and the exporter's stop counter can only ever reach one.
    async fn one_page_site() -> MockSite {
        let server = MockSite::start().await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw("<title>Only</title>", "text/html; charset=utf-8"),
            )
            .mount(&server)
            .await;
        server
    }

    /// Settings that keep the crawl to the one page, one request at a time.
    fn one_at_a_time() -> Settings {
        Settings {
            robotstxt_obey: false,
            concurrent_requests: 1,
            ..Settings::default()
        }
    }

    /// An endpoint on a port the operating system picks, so two copies of
    /// the suite running at once cannot collide.
    fn any_port() -> PrometheusMetrics {
        PrometheusMetrics::new(SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    /// One HTTP/1.1 GET of `/metrics`, returning the whole response.
    ///
    /// Written out by hand so the test depends on nothing but a socket.
    /// `Connection: close` makes the server hang up after answering, so
    /// reading to the end returns the whole response and cannot block.
    async fn scrape(address: SocketAddr) -> std::io::Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = tokio::net::TcpStream::connect(address).await?;
        stream
            .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        Ok(String::from_utf8_lossy(&response).into_owned())
    }

    /// Proves the endpoint answers for the whole of a crawl's shutdown, and
    /// stops only when the extension is closed.
    ///
    /// It used to stop the moment shutdown began, because its token was a
    /// child of the crawl's. That hid everything written from then on: a
    /// destination that stopped the crawl and then took two seconds to close
    /// answered not one of 178 scrapes in that time, so
    /// `gns_exporter_stopped_total` was never seen, and `finish_reason`, which
    /// is written later still, could not be scraped at all.
    ///
    /// The crawl is held at two points with gates rather than sleeps. First
    /// in the exporter's `close`, after the stop counter is written and before
    /// the finish reason is. Then in an extension registered ahead of the
    /// metrics one: extensions close in registration order, so that holds
    /// the engine after the finish reason is written and before the endpoint
    /// is stopped.
    #[tokio::test]
    async fn the_endpoint_answers_until_the_extension_closes_not_when_shutdown_starts()
    -> anyhow::Result<()> {
        let server = one_page_site().await;
        let (exporter_gate, exporter_closing, exporter_release) = Gate::new();
        let (extension_gate, extension_closing, extension_release) = Gate::new();
        let metrics = any_port();
        let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
            .settings(one_at_a_time())
            .exporter(GivesUpThenClosesSlowly {
                closing: exporter_gate,
            })
            .extension(ClosesSlowly {
                closing: extension_gate,
            })
            // `PrometheusMetrics` is a handle around shared state, so the
            // clone kept here can read back the port the registered one bound.
            .extension(metrics.clone())
            .build()?;
        let run = tokio::spawn(crawler.run());

        tokio::time::timeout(DEADLINE, exporter_closing)
            .await
            .map_err(|_| anyhow!("the exporter never reached `close`"))??;
        let bound = metrics
            .bound_address()
            .ok_or_else(|| anyhow!("the metrics endpoint never bound a port"))?;
        let during_close = scrape(bound).await.map_err(|err| {
            anyhow!(
                "the metrics endpoint stopped answering while an exporter was still closing, so \
                 the counter saying a destination stopped the crawl could not be scraped: {err}"
            )
        })?;
        assert!(
            !run.is_finished(),
            "the scrape must have happened while the crawl was still shutting down"
        );
        assert!(
            during_close.contains("gns_exporter_stopped_total 1"),
            "a scrape while the exporter closes must show that it stopped the crawl:\n{during_close}"
        );

        exporter_release.notify_one();
        tokio::time::timeout(DEADLINE, extension_closing)
            .await
            .map_err(|_| anyhow!("the engine never reached the extensions' `close`"))??;
        let after_finish = scrape(bound).await.map_err(|err| {
            anyhow!(
                "the metrics endpoint stopped answering before its own extension was closed, so \
                 the finish reason could not be scraped: {err}"
            )
        })?;
        assert!(
            after_finish.contains("gns_crawl_finish_reason_info{reason=\"cancelled\"} 1"),
            "once the finish reason is written it must be scrapeable until the endpoint's own \
             extension closes:\n{after_finish}"
        );

        extension_release.notify_one();
        let report = tokio::time::timeout(DEADLINE, run)
            .await
            .map_err(|_| anyhow!("the crawl did not return once released"))???;
        assert_eq!(report.reason, CloseReason::Cancelled);
        assert!(
            tokio::net::TcpStream::connect(bound).await.is_err(),
            "the endpoint must be stopped by the time the crawl returns, or a second crawl in \
             the same process races the first for the port"
        );
        Ok(())
    }

    /// Proves the endpoint is still stopped when a component opened after it
    /// fails to open.
    ///
    /// The server's token used to be a child of the crawl's, and the engine
    /// cancels that token on this path too, so it may have been what stopped
    /// the server here. Now only `close` stops it, so this checks the engine
    /// still closes extensions when `open` fails part-way. Were it not to,
    /// the listener would outlive the crawl for the life of the process.
    #[tokio::test]
    async fn the_endpoint_still_stops_when_a_later_component_fails_to_open() -> anyhow::Result<()> {
        let metrics = any_port();
        // Nothing is fetched: the exporter fails before the first request.
        let crawler = Crawler::builder(LinkSpider::new(&["http://127.0.0.1/"])?)
            .settings(one_at_a_time())
            .extension(metrics.clone())
            .exporter(CannotOpen)
            .build()?;
        let report = tokio::time::timeout(DEADLINE, crawler.run())
            .await
            .map_err(|_| anyhow!("the crawl did not return after its exporter failed to open"))??;
        assert!(
            matches!(report.reason, CloseReason::Error(_)),
            "the crawl must report that it failed to open: {}",
            report.reason
        );
        let bound = metrics.bound_address().ok_or_else(|| {
            anyhow!("the metrics extension opens before the exporter, so it must have bound")
        })?;
        assert!(
            tokio::net::TcpStream::connect(bound).await.is_err(),
            "the metrics endpoint outlived a crawl whose exporter failed to open; only \
             `close` stops it, so the engine must close extensions on this path"
        );
        Ok(())
    }
}
