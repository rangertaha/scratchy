//! Every URL shown to people leaves out its user name and password, checked
//! by reading the code and by running a crawl.
//!
//! # Why this file exists
//!
//! A start URL such as `https://reader:password@example.com/` is how a crawl
//! signs in to a site with HTTP basic authentication, and a request used to
//! keep the credentials in its URL. A crawl now takes them out of every
//! request URL, a start URL's into the sign-in for the URL's origin, but a URL
//! can still hold them outside a crawl's requests, and the rule below is for
//! every URL. The
//! same URL was printed wherever it was formatted for people: by
//! `Debug` of a request and of a response, which hid every other credential,
//! and by every log line that named a request's URL, the engine's `download
//! failed` and the retry middleware's `retrying` among them, so a password in
//! a start URL reached the log on the first retry. Each log line had been
//! written on its own, and nothing said a URL is not safe to print.
//!
//! The one way to show a URL is `scratchy::request::RedactedUrl`, and for a URL
//! held as text, or a list of them, `scratchy::request::RedactedUrlText`, which
//! shows the URL the text holds as `RedactedUrl` does. The first test here
//! reads the `src` of every workspace member but those [`NOT_SCANNED`] names,
//! and fails on a log line, a message or a hand-written `Debug` field that
//! formats a URL without one of them. The
//! last runs a crawl whose start URLs carry a generated user name and
//! password, one of them retried and one refused, and finds neither in
//! anything the crawl logged or exported, while the site received them with
//! every request.
//!
//! # The rule
//!
//! A message is built by a `tracing` macro (`trace!` to `error!`, and
//! `event!`), by a formatting macro (`format!`, `format_args!`, `write!`,
//! `writeln!`, `print!`, `println!`, `eprint!`, `eprintln!`, `panic!`,
//! `unreachable!`, `anyhow!`, `bail!`, `ensure!`), by a `thiserror`
//! `#[error(...)]` attribute, or by a hand-written `Debug`, whose
//! `.field("name", value)` and `.field(value)` are read as a log line's
//! fields are. What it formats is each field of a log line, each argument
//! after a format string, and each `{name}` the string captures. One of those
//! is a URL when it is:
//!
//! * a place, such as `url`, `request.url` or `self.start_urls[0]`, with any
//!   `.clone()`, `.as_str()`, `.to_string()`, `.join(..)`, `.ok()`, `?` and
//!   the like after it, whose last name is named like a URL; or a call to a
//!   method named that way, such as `.url()`. A name is named like a URL when
//!   it is one of the words in [`URL_WORDS`] (`url`, `uri`, `location`,
//!   `href`, `target`, `redirect`), alone or after `_`, as in
//!   `redirect_target`, or the plural of one of the first four, as in
//!   `start_urls` (`max_redirects` is a count);
//! * a parse into a URL: `Url::parse(..)`, `Uri::from_str(..)`,
//!   `text.parse::<Url>()` or `host::join(..)`;
//! * a name the function it is in declares with a type that names `Url` or
//!   `Uri`, as the parameter `target: Url` does, or binds with `let`, `if let`,
//!   `while let` or `for` to a value that is a URL by this rule, as
//!   `let next = response.url.join(href)?` binds `next`, followed through as
//!   many bindings as it takes (`let copy = next.clone()`); or
//! * the value of a log field or a `Debug` field named like a URL, as in
//!   `location = %header` or `.field("url", &text)`.
//!
//! A URL is formatted through `RedactedUrl(..)` or `RedactedUrlText(..)`,
//! the names in [`REDACTING`], or it is listed in
//! [`ALLOWED`] with the reason. A name named like a URL that holds something
//! else in one file is listed in [`NOT_URLS`] with what it holds. A URL's
//! parts, such as `url.host_str()`, `url.path()` or `url.origin()`, are not
//! URLs by this rule: none of them holds the user name or the password.
//!
//! # What it does not see
//!
//! It reads names and a few types, not what a value holds. It does not see a
//! URL under a name not made of those words that reaches it some other way:
//! returned by a function (`let next = self.next_page()`), taken out of a
//! tuple or a `match` arm, built by `Url::options()` or any parse but the
//! four above, passed into a helper that formats its parameter under another
//! name, or put into a field of another name (`text: String`). Nor does it see
//! text written by `f.write_str(..)`, `debug_list().entries(..)` or a
//! `Display` impl that does not use a formatting macro. A binding is judged
//! for the whole function, so a name bound to a URL and later shadowed is
//! still one: that errs towards a failure, not a miss. The crawl in the last
//! test catches a value slipping through on the paths it takes, and
//! `tests/it/credentials.rs` holds `Debug` of a request and of a response to the
//! same rule. Test code, a `#[cfg(test)]` item, is not read.
//!
//! # A URL inside a value
//!
//! `Debug` of a `Signal` was derived, and printed the user name and password
//! of its URL while `Debug` of the request and the response beside it left
//! them out: an extension logging `{signal:?}` on a crawl signed in through
//! its start URL logged the password three times a page. So a second scan
//! reads every `struct` and `enum` in the same sources that derives `Debug`, and
//! fails on one with a field whose type names `Url` or `Uri`, or a field
//! named like a URL whose type names `String`, `str`, `Cow` or `OsString`, as
//! `url: String` and `start_urls: Vec<String>` do: its `Debug` is written by
//! hand, showing the URL through `RedactedUrl` or `RedactedUrlText`, or the
//! type is listed in
//! [`PRINTS_ITS_URL`] with why its URL cannot hold either. A field holding a
//! `Request` or a `Response` is not one, since their own `Debug` redacts. A
//! test then builds every signal `signals.rs` declares with a URL, a dropped
//! download and a link, each over a URL with a generated user name and
//! password, and finds neither in their `Debug`. The scan does not see a
//! `derive` behind `cfg_attr`, a URL held through a type of another crate, or
//! text holding a URL in a field of another name. Why a `PRINTS_ITS_URL` or a
//! `NOT_URLS` entry is safe is a reason a person wrote, not something checked.

use crate::logs;
use crate::source;
use scratchy::mock_site::MockSite;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::ensure;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use scratchy::linkextractor::Link;
use scratchy::middleware::downloader::{Downloaded, Side};
use scratchy::prelude::*;
use scratchy::spiders::LinkSpider;
use source::{
    Formatted, NotScanned, Source, Tok, Token, arguments, bare, closing, derives_debug, functions,
    is_at, is_literal, messages, render, tokens, workspace_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

/// A URL a message formats without `RedactedUrl`, on purpose.
#[allow(
    dead_code,
    reason = "no entry today: every URL a message formats is redacted; an exception is added to \
              ALLOWED with its reason, and the scan below reads these fields"
)]
struct Allowed {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The innermost function the message is built in.
    function: &'static str,
    /// What it formats, as `source::render` prints it.
    expression: &'static str,
    /// Why.
    why: &'static str,
}

/// Every such URL. An entry that matches nothing any more fails the test, so
/// this list cannot outlive the code it excuses.
const ALLOWED: &[Allowed] = &[];

/// A name made of a URL word that, in one file, holds something that is not a
/// URL, or not one that can carry a user name or a password.
struct NotAUrl {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The name, as a place's last name: `target` excuses `target`,
    /// `self.target` and `this.target`.
    name: &'static str,
    /// What it holds, and why that has no user name or password.
    holds: &'static str,
}

/// Every such name. An entry that excuses nothing any more fails the test, so
/// this list cannot outlive the code it excuses.
const NOT_URLS: &[NotAUrl] = &[
    NotAUrl {
        file: "scratchy/src/export/gcs.rs",
        name: "target",
        holds: "the object a feed writes to, named for messages: `gs://bucket/key`, whose \
                bucket `uri::check_bucket` refuses with a token in it and whose key is the \
                object's path, or a store supplied in code followed by the key; none of them \
                has a user name or password part",
    },
];

/// The types a URL is formatted through to leave its user name and password
/// out: `RedactedUrl` for a `Url`, and `RedactedUrlText` for a URL held as
/// text or a list of them, which shows each as `RedactedUrl` does.
const REDACTING: [&str; 2] = ["RedactedUrl", "RedactedUrlText"];

/// The words a name holding a URL is made of.
const URL_WORDS: [&str; 6] = ["url", "uri", "location", "href", "target", "redirect"];

/// The words in [`URL_WORDS`] whose plural names a list of URLs. `redirects`
/// and `targets` name counts as often as lists (`max_redirects`), so they are
/// not among them.
const PLURAL_URL_WORDS: [&str; 4] = ["url", "uri", "location", "href"];

/// The types whose values are whole URLs: the `url` crate's and the `http`
/// crate's.
const URL_TYPES: [&str; 2] = ["Url", "Uri"];

/// Methods whose result is, for this rule, the value they are called on: a
/// copy or a view of it, the same value out of an `Option` or a `Result`, or,
/// for `join`, a URL resolved against it or URLs joined into one text.
const SAME_VALUE: &[&str] = &[
    "clone",
    "as_str",
    "to_string",
    "to_owned",
    "as_ref",
    "borrow",
    "as_deref",
    "unwrap",
    "iter",
    "join",
    "ok",
    "expect",
    "map_err",
    "context",
    "with_context",
    "ok_or",
    "ok_or_else",
];

/// What a message formats, judged by the rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    /// A URL formatted through one of [`REDACTING`].
    Redacted,
    /// A URL formatted as it is.
    Url,
    /// Anything else.
    Other,
}

/// A URL a message formats as it is.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    /// The line the message starts on.
    line: usize,
    /// The innermost function it is in, or empty outside every one.
    function: String,
    /// What it formats, as `render` prints it.
    expression: String,
}

/// What the messages in one file format.
#[derive(Default)]
struct Scan {
    /// The URLs formatted as they are.
    found: Vec<Found>,
    /// How many URLs are formatted through one of [`REDACTING`].
    redacted: usize,
}

/// Where a message is built.
struct Site<'a> {
    /// The line it starts on.
    line: usize,
    /// The innermost function it is in.
    function: &'a str,
    /// The names that function declares or binds as URLs; see `typed_urls`.
    typed: BTreeSet<&'a str>,
}

/// Whether `name` names a URL, or a list of them: one of [`URL_WORDS`] alone
/// or after `_`, or the plural of one of [`PLURAL_URL_WORDS`] the same way.
fn url_named(name: &str) -> bool {
    let ends_in = |name: &str, word: &str| {
        name == word
            || name
                .strip_suffix(word)
                .is_some_and(|rest| rest.ends_with('_'))
    };
    URL_WORDS.iter().any(|word| ends_in(name, word))
        || name
            .strip_suffix('s')
            .is_some_and(|singular| PLURAL_URL_WORDS.iter().any(|word| ends_in(singular, word)))
}

/// One name of a place, as `classify` reads it.
struct Segment<'a> {
    /// The name.
    name: &'a str,
    /// Whether it is called.
    called: bool,
    /// Whether it is given type arguments naming a URL type, as
    /// `parse::<Url>` is.
    url_type: bool,
}

/// The index just past the `>` closing the `<` at `open`.
fn generics_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        if token.is("<") {
            depth += 1;
        } else if token.is(">") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return at + 1;
            }
        }
    }
    tokens.len()
}

/// What `expression` is, by the rule, where the names in `typed` are declared
/// or bound as URLs.
fn classify(expression: &[Token], typed: &BTreeSet<&str>) -> Value {
    let expression = bare(expression);
    // Read as a place: names joined by `.` or `::`, each perhaps called,
    // indexed or given type arguments, and perhaps `?` after it. Anything
    // else is not a place.
    let mut names: Vec<Segment<'_>> = Vec::new();
    let mut at = 0;
    let mut want_name = true;
    while let Some(token) = expression.get(at) {
        if want_name && token.is("<") && !names.is_empty() {
            // Type arguments after `::`, as in `parse::<Url>`.
            let end = generics_end(expression, at);
            let url_type = expression[at..end]
                .iter()
                .any(|token| URL_TYPES.iter().any(|name| token.is(name)));
            if let Some(last) = names.last_mut() {
                last.url_type |= url_type;
            }
            want_name = false;
            at = end;
        } else if want_name {
            let Some(word) = token.word() else {
                return Value::Other;
            };
            names.push(Segment {
                name: word,
                called: false,
                url_type: false,
            });
            want_name = false;
            at += 1;
        } else if token.is(".") {
            want_name = true;
            at += 1;
        } else if token.is(":") && is_at(expression, at + 1, ":") {
            want_name = true;
            at += 2;
        } else if token.is("(") {
            if let Some(last) = names.last_mut() {
                last.called = true;
            }
            at = closing(expression, at);
        } else if token.is("[") {
            at = closing(expression, at);
        } else if token.is("?") {
            at += 1;
        } else {
            return Value::Other;
        }
    }
    if want_name {
        return Value::Other;
    }
    // `scratchy::host::join`, the crate's one way to resolve a reference, builds
    // a URL as `Url::parse` does. Asked before the loop below, which reads a
    // trailing `.join(..)` as the same value as what it is called on.
    let joined = names.len() >= 2
        && names[names.len() - 1].called
        && names[names.len() - 1].name == "join"
        && names[names.len() - 2].name == "host";
    while names
        .last()
        .is_some_and(|segment| segment.called && SAME_VALUE.contains(&segment.name))
    {
        names.pop();
    }
    let Some(last) = names.last() else {
        return Value::Other;
    };
    if last.called && REDACTING.contains(&last.name) {
        return Value::Redacted;
    }
    let before = names.len().checked_sub(2).map(|index| names[index].name);
    let parsed = last.called
        && matches!(last.name, "parse" | "from_str")
        && (last.url_type || before.is_some_and(|before| URL_TYPES.contains(&before)));
    let url = parsed
        || joined
        || url_named(last.name)
        || (names.len() == 1 && !last.called && typed.contains(last.name));
    if url { Value::Url } else { Value::Other }
}

/// The name `tokens[at]` binds and the value it binds it to, when `tokens[at]`
/// begins `let name = value`, `let mut name: Type = value`, `let Some(name) =
/// value` or `let Ok(name) = value` (also after `if` or `while`), or
/// `for name in value`. The value ends at a `;`, an `else`, a `{` or a `}`
/// outside every bracket, or at `end`.
fn binding(tokens: &[Token], at: usize, end: usize) -> Option<(&str, &[Token])> {
    let is_let = tokens[at].is("let");
    if !(is_let || tokens[at].is("for")) {
        return None;
    }
    let separator = (at + 1..end)
        .take_while(|&index| !(tokens[index].is(";") || tokens[index].is("{")))
        .find(|&index| {
            if is_let {
                tokens[index].is("=")
                    && !is_at(tokens, index + 1, "=")
                    && !is_at(tokens, index + 1, ">")
                    && !["=", "!", "<", ">"]
                        .iter()
                        .any(|text| tokens[index - 1].is(text))
            } else {
                tokens[index].is("in")
            }
        })?;
    let mut pattern = &tokens[at + 1..separator];
    if let [first, rest @ ..] = pattern
        && first.is("mut")
    {
        pattern = rest;
    }
    let name = match pattern {
        [name] => name.word()?,
        [name, colon, ..] if colon.is(":") && !is_at(pattern, 2, ":") => name.word()?,
        [wrapper, open, inner @ .., close]
            if (wrapper.is("Some") || wrapper.is("Ok")) && open.is("(") && close.is(")") =>
        {
            match inner {
                [name] => name.word()?,
                [mutable, name] if mutable.is("mut") => name.word()?,
                _ => return None,
            }
        }
        _ => return None,
    };
    let mut depth = 0_usize;
    let mut stop = end;
    for (index, token) in tokens.iter().enumerate().take(end).skip(separator + 1) {
        let outside = depth == 0;
        match token.tok {
            Tok::Punct(';' | '{' | '}') if outside => {
                stop = index;
                break;
            }
            _ if outside && token.is("else") => {
                stop = index;
                break;
            }
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Some((name, &tokens[separator + 1..stop]))
}

/// The names the function spanning `start..end` declares or binds as URLs: a
/// parameter, a `let` or a closure's parameter with a type naming `Url` or
/// `Uri`, and a name bound to a value `classify` calls a URL, through as many
/// bindings as it takes.
fn typed_urls(tokens: &[Token], start: usize, end: usize) -> BTreeSet<&str> {
    let mut typed = BTreeSet::new();
    for at in start..end {
        let Some(name) = tokens[at].word() else {
            continue;
        };
        let annotated = is_at(tokens, at + 1, ":")
            && !is_at(tokens, at + 2, ":")
            && !at
                .checked_sub(1)
                .is_some_and(|before| is_at(tokens, before, ":"));
        if !annotated {
            continue;
        }
        let mut depth = 0_usize;
        for token in tokens.iter().take(end).skip(at + 2) {
            match token.tok {
                Tok::Punct('<' | '(' | '[') => depth += 1,
                // At the type's own level a closing bracket or a separator
                // ends it; inside a bracket only a closing bracket counts.
                Tok::Punct('>' | ')' | ']' | ',' | '=' | ';' | '{' | '|') if depth == 0 => break,
                Tok::Punct('>' | ')' | ']') => depth -= 1,
                _ => {}
            }
            if URL_TYPES.iter().any(|name| token.is(name)) {
                typed.insert(name);
                break;
            }
        }
    }
    // Each pass can only add names, and there are finitely many, so this
    // ends; most functions need one pass, a chain of bindings one per link.
    loop {
        let found: Vec<&str> = (start..end)
            .filter_map(|at| binding(tokens, at, end))
            .filter(|(name, value)| !typed.contains(name) && classify(value, &typed) == Value::Url)
            .map(|(name, _)| name)
            .collect();
        if found.is_empty() {
            return typed;
        }
        typed.extend(found);
    }
}

impl Scan {
    /// Judges one value a message formats, the value of the field or the
    /// argument `field` when it has a name.
    fn value(&mut self, site: &Site<'_>, field: Option<&str>, expression: &[Token]) {
        let url = match classify(expression, &site.typed) {
            Value::Redacted => {
                self.redacted += 1;
                false
            }
            Value::Url => true,
            Value::Other => field.is_some_and(url_named) && !is_literal(expression),
        };
        if url {
            self.found.push(Found {
                line: site.line,
                function: site.function.to_owned(),
                expression: render(bare(expression)),
            });
        }
    }
}

/// Where the token at `at` is: its line, the innermost function, and the
/// names that function declares or binds as URLs, worked out once per
/// function in `cache`.
fn site_of<'a>(
    tokens: &'a [Token],
    functions: &[(&'a str, usize, usize)],
    cache: &mut BTreeMap<usize, BTreeSet<&'a str>>,
    at: usize,
) -> Site<'a> {
    let line = tokens[at].line;
    let Some(&(function, start, end)) = functions
        .iter()
        .filter(|(_, start, end)| (*start..*end).contains(&at))
        .max_by_key(|(_, start, _)| *start)
    else {
        return Site {
            line,
            function: "",
            typed: BTreeSet::new(),
        };
    };
    let typed = cache
        .entry(start)
        .or_insert_with(|| typed_urls(tokens, start, end))
        .clone();
    Site {
        line,
        function,
        typed,
    }
}

/// What the messages in `tokens` format.
fn scan(tokens: &[Token]) -> Scan {
    let functions = functions(tokens);
    let mut cache = BTreeMap::new();
    let mut scan = Scan::default();
    for message in messages(tokens) {
        let site = site_of(tokens, &functions, &mut cache, message.at);
        for formatted in message.formats {
            match formatted {
                Formatted::Value { field, expression } => scan.value(&site, field, expression),
                Formatted::Capture(capture) => {
                    if url_named(&capture) || site.typed.contains(capture.as_str()) {
                        scan.found.push(Found {
                            line: site.line,
                            function: site.function.to_owned(),
                            expression: capture,
                        });
                    }
                }
            }
        }
    }
    // A hand-written `Debug`: each `.field("name", value)` of `debug_struct`,
    // and each `.field(value)` of `debug_tuple`, read as a log line's field.
    for at in 1..tokens.len() {
        if !(tokens[at].is("field") && tokens[at - 1].is(".") && is_at(tokens, at + 1, "(")) {
            continue;
        }
        let (field, expression) = match arguments(tokens, at + 1).as_slice() {
            [[name], value] => match &name.tok {
                Tok::Str(text) => (Some(text.as_str()), *value),
                _ => continue,
            },
            [value] => (None, *value),
            _ => continue,
        };
        let site = site_of(tokens, &functions, &mut cache, at);
        scan.value(&site, field, expression);
    }
    scan
}

/// Whether `expression`, as `render` prints it, is the place `name` names as
/// its last name: `name` itself, or `something.name`.
fn is_place_named(expression: &str, name: &str) -> bool {
    expression == name
        || expression
            .strip_suffix(name)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// Proves no log line, message or hand-written `Debug` in a scanned
/// member's `src` formats a URL without one of [`REDACTING`], apart from those
/// [`ALLOWED`] lists and the names [`NOT_URLS`] lists.
#[test]
fn every_url_shown_to_people_goes_through_redacted_url() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut excused = vec![false; NOT_URLS.len()];
    let mut redacted = 0;
    for source in workspace_sources(NOT_SCANNED)? {
        let scan = scan(&source.tokens);
        redacted += scan.redacted;
        for found in scan.found {
            if let Some(entry) = ALLOWED.iter().position(|entry| {
                entry.file == source.path
                    && entry.function == found.function
                    && entry.expression == found.expression
            }) {
                used[entry] = true;
                continue;
            }
            if let Some(entry) = NOT_URLS.iter().position(|entry| {
                entry.file == source.path && is_place_named(&found.expression, entry.name)
            }) {
                excused[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{} in fn {}: `{}` is a URL formatted for people as it is, user name and \
                 password included. Format it through `RedactedUrl` \
                 (scratchy::request::RedactedUrl), or `RedactedUrlText` for one held as text, \
                 whose documentation says why",
                source.path, found.line, found.function, found.expression
            ));
        }
    }
    for (entry, used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists `{}` in fn {} in {} ({}), which no message formats any more; \
                 remove the entry",
                entry.expression, entry.function, entry.file, entry.why
            ));
        }
    }
    for (entry, excused) in NOT_URLS.iter().zip(excused) {
        if !excused {
            problems.push(format!(
                "NOT_URLS lists `{}` in {} ({}), which no message there formats any more; remove \
                 the entry",
                entry.name, entry.file, entry.holds
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        redacted >= 30,
        "the scan saw only {redacted} URLs formatted through RedactedUrl, fewer than the code \
         formats, so it is not reading the messages it should"
    );
    Ok(())
}

/// Proves the scan finds a URL in every shape a message formats one, and
/// nothing formatted through `RedactedUrl`, nothing that is a URL's part, and
/// nothing in a comment, a string or test code.
///
/// Without this, a scan that found nothing would pass the test above as
/// surely as code that formats every URL through `RedactedUrl`.
#[test]
fn the_scan_finds_each_way_a_url_is_formatted() -> anyhow::Result<()> {
    let fixture = r#"
fn production(request: &Request, target: Url, host: &str) {
    warn!(url = %request.url, "a field");
    debug!(%url, "a shorthand field");
    debug!(from = %RedactedUrl(&request.url), to = %target, "a typed name");
    info!(url = %location, "a field named for a URL");
    error!("inline {url} and positional {}", done.url.as_str());
    let text = format!("{start_url:?}");
    println!("{} {}", response.status, response.url);
    anyhow::bail!("a call {}", response.url());
    tracing::trace!(url = %RedactedUrl(&request.url), host, path = request.url.path(), "none");
    let fine = format!("{}", RedactedUrl(&target).to_string());
    // warn!(url = %request.url, "in a comment");
    let quoted = "warn!(url = %request.url)";
}

fn later(response: &Response, href: &str, header_text: &str) {
    let next = response.url.join(href)?;
    warn!(%next, "a URL joined");
    let parsed = Url::parse(href).ok()?;
    let copy = parsed.clone();
    info!("{copy}");
    let generic = href.parse::<Url>()?;
    debug!(to = %generic, "type arguments");
    let resolved = scratchy::host::join(&base, href)?;
    debug!(%resolved, "the crate's bounded join");
    if let Some(found) = next.join("a").ok() {
        error!(found = ?found);
    }
    for each in start_urls.iter() {
        trace!("{each}");
    }
    let path = dir.path().join("x");
    warn!(path = %path.display(), host = next.host_str(), "a path joined, and a part");
    warn!(location = %header_text, max_redirects, "a location field, and a count");
    let text = format!("{}", redirect_target);
    let owned = next.to_string();
    info!(text = owned, "a URL turned into a string");
    f.debug_struct("Hand")
        .field("url", &self.url)
        .field("host", &self.host)
        .field("uri", &RedactedUrl(&self.url))
        .field("urls", &RedactedUrlText(&self.urls))
        .finish()
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("fetching {url} failed")]
    Fetch { url: String },
}

#[cfg(test)]
mod tests {
    fn helper() {
        warn!(url = %request.url, "in test code");
        let next = response.url.join(href)?;
        warn!(%next, "in test code");
    }
}
"#;
    let scan = scan(&tokens(fixture)?);
    let found: Vec<(&str, &str)> = scan
        .found
        .iter()
        .map(|found| (found.function.as_str(), found.expression.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("production", "request.url"),
            ("production", "url"),
            ("production", "target"),
            ("production", "location"),
            ("production", "done.url.as_str()"),
            ("production", "url"),
            ("production", "start_url"),
            ("production", "response.url"),
            ("production", "response.url()"),
            ("later", "next"),
            ("later", "copy"),
            ("later", "generic"),
            ("later", "resolved"),
            ("later", "found"),
            ("later", "each"),
            ("later", "header_text"),
            ("later", "redirect_target"),
            ("later", "owned"),
            ("", "url"),
            ("later", "self.url"),
        ],
        "the scan must find each URL formatted as it is once, in the function it is in"
    );
    assert_eq!(
        scan.redacted, 5,
        "the scan must count each URL formatted through RedactedUrl"
    );
    Ok(())
}

/// Proves the names the rule calls URLs, and the ones it does not, and what
/// a `NOT_URLS` entry's name excuses.
#[test]
fn a_name_made_of_a_url_word_names_a_url() {
    for name in [
        "url",
        "urls",
        "start_urls",
        "uri",
        "location",
        "locations",
        "href",
        "hrefs",
        "target",
        "redirect",
        "redirect_target",
    ] {
        assert!(url_named(name), "`{name}` names a URL");
    }
    for name in [
        "curl",
        "urlencoded",
        "host",
        "path",
        "locator",
        "redirects",
        "max_redirects",
        "targets",
        "status",
    ] {
        assert!(!url_named(name), "`{name}` does not name a URL");
    }
    assert!(is_place_named("target", "target"));
    assert!(is_place_named("self.target", "target"));
    assert!(!is_place_named("redirect_target", "target"));
    assert!(!is_place_named("target.url", "target"));
}

/// A type deriving `Debug` over a URL, on purpose.
struct PrintsItsUrl {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The type.
    item: &'static str,
    /// Why its URL cannot hold a user name or a password.
    why: &'static str,
}

/// Every such type. An entry that matches nothing any more fails the test,
/// so this list cannot outlive the code it excuses.
const PRINTS_ITS_URL: &[PrintsItsUrl] = &[
    PrintsItsUrl {
        file: "scratchy/src/spiders/link.rs",
        item: "PageItem",
        why: "an exported item, whose `url` `LinkSpider` fills with \
              `RedactedUrl(&response.url).to_string()`, and which a feed writes for every reader",
    },
    PrintsItsUrl {
        file: "scratchy/src/metadata/mod.rs",
        item: "Metadata",
        why: "an exported item, whose `url` the crate fills with \
              `RedactedUrl(&response.url).to_string()`, and which a feed writes for every reader",
    },
];

/// A `struct` or `enum` that derives `Debug`.
struct Derived {
    /// Its name.
    name: String,
    /// The line its `struct` or `enum` keyword is on.
    line: usize,
    /// Each place its fields name `Url` or `Uri` as a type, as `render`
    /// prints the few tokens up to it.
    urls: Vec<String>,
    /// Each field named like a URL whose type is text, as `render` prints the
    /// field.
    texts: Vec<String>,
}

/// Each place `body`, the tokens of a type's fields, names `Url` or `Uri` as
/// a type: after `:` (`url: Url`, `url::Url`), `<` (`Option<Url>`), `(` or
/// `[` (`Moved(Url)`), `&` with or without a lifetime, or a `,` inside `<>`
/// or `()` (`HashMap<String, Url>`). A variant named `Url` is not a type.
fn url_types(body: &[Token]) -> Vec<String> {
    let mut open: Vec<char> = Vec::new();
    let mut found = Vec::new();
    for (at, token) in body.iter().enumerate() {
        match &token.tok {
            Tok::Punct(bracket @ ('(' | '[' | '{' | '<')) => open.push(*bracket),
            // Closes the nearest bracket that is not a `<`: a `>` of `->`
            // leaves one open.
            Tok::Punct(')' | ']' | '}') => {
                while open.pop().is_some_and(|bracket| bracket == '<') {}
            }
            Tok::Punct('>') if at > 0 && !body[at - 1].is("-") && !body[at - 1].is("=") => {
                if open.last() == Some(&'<') {
                    open.pop();
                }
            }
            Tok::Word(word) if URL_TYPES.contains(&word.as_str()) && at > 0 => {
                let before = &body[at - 1];
                let typed = before.is(":")
                    || before.is("<")
                    || before.is("(")
                    || before.is("[")
                    || before.is("&")
                    || (before.word().is_some() && at > 1 && body[at - 2].is("&"))
                    || (before.is(",") && matches!(open.last(), Some('<' | '(')));
                if typed {
                    found.push(render(&body[at.saturating_sub(3)..=at]));
                }
            }
            _ => {}
        }
    }
    found
}

/// The types that hold text a URL can be written in.
const TEXT_TYPES: [&str; 4] = ["String", "str", "Cow", "OsString"];

/// Each named field of `body`, the tokens of a type's fields, that is named
/// like a URL and whose type names text, as `url: String`, `start_urls:
/// Vec<String>` or `location: Cow<'static, str>` do.
fn url_texts(body: &[Token]) -> Vec<String> {
    let mut open: Vec<char> = Vec::new();
    let mut found = Vec::new();
    for (at, token) in body.iter().enumerate() {
        match token.tok {
            Tok::Punct(bracket @ ('(' | '[' | '{')) => {
                open.push(bracket);
                continue;
            }
            Tok::Punct(')' | ']' | '}') => {
                open.pop();
                continue;
            }
            _ => {}
        }
        let Some(name) = token.word() else {
            continue;
        };
        // A field's name, directly inside braces, after the brace, a comma,
        // a visibility or an attribute, and before a single `:`.
        let field = open.last() == Some(&'{')
            && is_at(body, at + 1, ":")
            && !is_at(body, at + 2, ":")
            && at.checked_sub(1).is_some_and(|before| {
                ["{", ",", ")", "]", "pub"]
                    .iter()
                    .any(|text| body[before].is(text))
            });
        if !(field && url_named(name)) {
            continue;
        }
        let mut depth = 0_usize;
        let mut end = body.len();
        let mut text = false;
        for (index, token) in body.iter().enumerate().skip(at + 2) {
            match token.tok {
                Tok::Punct(',' | '}') if depth == 0 => {
                    end = index;
                    break;
                }
                Tok::Punct('<' | '(' | '[') => depth += 1,
                Tok::Punct('>' | ')' | ']') => depth = depth.saturating_sub(1),
                _ => {}
            }
            text |= TEXT_TYPES.iter().any(|name| token.is(name));
        }
        if text {
            found.push(render(&body[at..end]));
        }
    }
    found
}

/// Every `struct` and `enum` in `tokens` that derives `Debug`, in order,
/// with the URLs its fields hold.
fn debug_derived(tokens: &[Token]) -> Vec<Derived> {
    derives_debug(tokens)
        .into_iter()
        .map(|item| Derived {
            name: item.name.to_owned(),
            line: item.line,
            urls: url_types(item.body),
            texts: url_texts(item.body),
        })
        .collect()
}

/// Proves no `struct` or `enum` in a scanned member's `src` derives `Debug`
/// over a field whose type names `Url` or `Uri`, or over a field named like a
/// URL holding text, apart from those [`PRINTS_ITS_URL`] lists.
///
/// A derived `Debug` prints a URL's user name and password, and `Signal`'s
/// did, to every extension that logged `{signal:?}`. Only a `Url` field was
/// read at first, and `gns crawl start`'s and the since-removed `gns fetch`'s arguments derived
/// `Debug` over the URLs as they were typed, as `Vec<String>` and `String`.
#[test]
fn no_type_derives_debug_over_a_url() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; PRINTS_ITS_URL.len()];
    let mut derived = 0;
    for source in workspace_sources(NOT_SCANNED)? {
        for item in debug_derived(&source.tokens) {
            derived += 1;
            if item.urls.is_empty() && item.texts.is_empty() {
                continue;
            }
            if let Some(entry) = PRINTS_ITS_URL
                .iter()
                .position(|entry| entry.file == source.path && entry.item == item.name)
            {
                used[entry] = true;
                continue;
            }
            let held: Vec<&str> = item
                .urls
                .iter()
                .chain(&item.texts)
                .map(String::as_str)
                .collect();
            problems.push(format!(
                "{}:{}: `{}` derives `Debug` over a URL (`{}`), so `{{:?}}` of it prints the \
                 URL's user name and password. Write its `Debug` by hand and show the URL \
                 through `RedactedUrl`, as `Signal`, `Link` and `Request` do, or through \
                 `RedactedUrlText` for one held as text, as `service`'s `Domain` does, or list \
                 it in PRINTS_ITS_URL with why its URL cannot hold them",
                source.path,
                item.line,
                item.name,
                held.join("`, `")
            ));
        }
    }
    for (entry, used) in PRINTS_ITS_URL.iter().zip(used) {
        if !used {
            problems.push(format!(
                "PRINTS_ITS_URL lists `{}` in {} ({}), which no longer derives `Debug` over a \
                 URL; remove the entry",
                entry.item, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        derived >= 20,
        "the scan saw only {derived} types deriving `Debug`, fewer than the crates have, so it \
         is not reading them"
    );
    Ok(())
}

/// Proves the `Debug` scan finds a URL in every shape a field's type names
/// one, and a field named like a URL holding text, and nothing in a variant
/// named `Url`, a field of another name, a type that does not derive `Debug`,
/// a method, or test code.
///
/// Without this, a scan that found nothing would pass the test above as
/// surely as code whose every type holding a URL writes its own `Debug`.
#[test]
fn the_debug_scan_finds_each_way_a_type_holds_a_url() -> anyhow::Result<()> {
    let fixture = r"
#[derive(Debug, Clone)]
pub struct Named { pub url: Url, text: String }

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub(crate) enum Event {
    Moved(Url),
    Pair(String, url::Url),
    Seen { at: Option<Url>, all: Vec<Url> },
    Url(ParseError),
    Nothing,
}

#[derive(Debug)]
struct Keyed(HashMap<String, Url>, &'static Url);

#[derive(Debug, thiserror::Error)]
enum Failure {
    Url(#[from] url::ParseError),
}

#[derive(Clone)]
pub struct NotDebug { url: Url }

#[derive(Debug)]
pub struct Parts { host: String, path: String }

#[derive(Debug)]
pub struct Texts {
    #[serde(default)]
    pub(crate) location: String,
    start_urls: Vec<String>,
    name: String,
    target: Cow<'static, str>,
    uri: http::Uri,
    count: usize,
}

#[derive(Debug)]
enum Hop {
    Moved { redirect: String },
    Kept(String),
}

impl Named {
    fn url(&self) -> &Url { &self.url }
}

#[cfg(test)]
mod tests {
    #[derive(Debug)]
    struct InTests { url: Url, location: String }
}
";
    let found: Vec<(String, usize, usize)> = debug_derived(&tokens(fixture)?)
        .into_iter()
        .map(|item| (item.name, item.urls.len(), item.texts.len()))
        .collect();
    let expected: Vec<(String, usize, usize)> = [
        ("Named", 1, 0),
        ("Event", 4, 0),
        ("Keyed", 2, 0),
        ("Failure", 0, 0),
        ("Parts", 0, 0),
        ("Texts", 1, 3),
        ("Hop", 0, 1),
    ]
    .iter()
    .map(|(name, urls, texts)| ((*name).to_owned(), *urls, *texts))
    .collect();
    assert_eq!(
        found, expected,
        "the scan must find each type deriving `Debug` once, with every field type naming `Url` \
         or `Uri` and every field named like a URL holding text"
    );
    Ok(())
}

/// The variants of `Signal` whose fields name `Url`, read from its definition
/// in `sources`.
fn signal_variants_with_urls(sources: &[Source]) -> anyhow::Result<BTreeSet<String>> {
    let signals = sources
        .iter()
        .find(|source| source.path == "scratchy/src/signals.rs")
        .ok_or_else(|| anyhow::anyhow!("scratchy/src/signals.rs is not in the sources any more"))?;
    let tokens = &signals.tokens;
    let open = (0..tokens.len())
        .find(|&at| {
            tokens[at].is("enum") && is_at(tokens, at + 1, "Signal") && is_at(tokens, at + 2, "{")
        })
        .ok_or_else(|| anyhow::anyhow!("scratchy/src/signals.rs has no `enum Signal {{` any more"))?
        + 2;
    let end = closing(tokens, open).saturating_sub(1);
    let mut variants = BTreeSet::new();
    let mut at = open + 1;
    while at < end {
        while is_at(tokens, at, "#") && is_at(tokens, at + 1, "[") {
            at = closing(tokens, at + 1);
        }
        let Some(name) = tokens[at].word() else {
            anyhow::bail!(
                "scratchy/src/signals.rs:{}: expected a variant of `Signal`, so this test is not \
                 reading it right",
                tokens[at].line
            );
        };
        let mut next = at + 1;
        if is_at(tokens, next, "{") || is_at(tokens, next, "(") {
            next = closing(tokens, next);
        }
        if !url_types(&tokens[at + 1..next]).is_empty() {
            variants.insert(name.to_owned());
        }
        at = next;
        if is_at(tokens, at, ",") {
            at += 1;
        }
    }
    Ok(variants)
}

/// The name `Debug` prints first for `value`: a variant's or a struct's.
fn debug_name(value: &impl std::fmt::Debug) -> String {
    format!("{value:?}")
        .split([' ', '{', '('])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Proves `Debug` of every signal that carries a URL, of a download a
/// middleware dropped and of a link shows the URL without its user name and
/// password, for a URL that has both.
///
/// `Signal` derived its `Debug`, so an extension logging `{signal:?}` on a
/// crawl whose start URL signs in printed the password in three signals a
/// page. The signals built here are compared with every variant `signals.rs`
/// declares with a URL, so a new one fails this test until it is built here.
#[test]
fn debug_of_a_value_holding_a_url_leaves_its_credentials_out() -> anyhow::Result<()> {
    let user = generated("user");
    let password = generated("pw");
    let url = Url::parse(&format!("https://{user}:{password}@example.com/account"))?;
    let signals = [
        Signal::RequestsScheduled {
            scheduled: vec![url.clone()],
            filtered: vec![url.clone()],
        },
        Signal::RequestDropped {
            url: url.clone(),
            reason: "forbidden by robots.txt".to_owned(),
        },
        Signal::ResponseDownloaded {
            url: url.clone(),
            status: 200,
            bytes: 22,
            latency: std::time::Duration::from_millis(5),
        },
        Signal::DownloadError {
            url: url.clone(),
            error: scratchy::error::ShownText::fixed("connection refused"),
            timed_out: false,
        },
        Signal::ResponseReceived {
            url: url.clone(),
            status: 200,
        },
        Signal::ResponseIgnored {
            url: url.clone(),
            status: 404,
            reason: "404".to_owned(),
        },
        Signal::SpiderError {
            url: url.clone(),
            error: scratchy::error::ShownText::fixed("no title"),
        },
    ];
    let built: BTreeSet<String> = signals.iter().map(debug_name).collect();
    let declared = signal_variants_with_urls(&workspace_sources(NOT_SCANNED)?)?;
    ensure!(
        built == declared,
        "this test builds the signals {built:?}, and signals.rs declares {declared:?} with a URL; \
         build every one of them here"
    );
    let mut shown: Vec<(String, String)> = signals
        .iter()
        .map(|signal| (debug_name(signal), format!("{signal:?}")))
        .collect();
    let dropped = Downloaded::Dropped {
        side: Side::Request,
        url: url.clone(),
        reason: "forbidden by robots.txt".to_owned(),
    };
    shown.push(("Downloaded::Dropped".to_owned(), format!("{dropped:?}")));
    let link = Link {
        url,
        text: "Account".to_owned(),
        fragment: String::new(),
        nofollow: false,
    };
    shown.push(("Link".to_owned(), format!("{link:?}")));
    for (what, text) in &shown {
        ensure!(
            text.contains("example.com") && text.contains("/account"),
            "{what}: Debug must still show the URL, or this proves nothing"
        );
        for (secret, value) in [("password", &password), ("user name", &user)] {
            ensure!(
                !text.contains(value.as_str()),
                "{what}: Debug prints the URL's {secret}"
            );
        }
    }
    Ok(())
}

/// A value no real credential would have, different on every run: letters
/// and digits alone, so a URL holds it as written and not percent-encoded.
fn generated(label: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    format!("{label}{}x{nanos}", std::process::id())
}

/// Proves a user name and password in a start URL sign the crawl in to its
/// origin, and appear in nothing the crawl logs or exports: not when the
/// start page is retried, not when a connection is refused and the page is
/// dropped for it, and not in the items' `url`.
///
/// Every log line naming a request's URL printed it as it was, so a password
/// in a start URL reached the log on the first retry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_in_a_start_url_signs_in_and_is_never_logged_or_exported() -> Result<()> {
    // Everything logged in this test's runtime, the engine's tasks and its
    // blocking pool included.
    let capture = logs::capture();
    let user = generated("user");
    let password = generated("pw");
    let signed_in = format!("Basic {}", BASE64.encode(format!("{user}:{password}")));

    let server = MockSite::start().await;
    // Unavailable once, so the retry middleware logs the page before it is
    // fetched again.
    Mock::given(method("GET"))
        .and(path("/account"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    // Served only to a request that signs in, so an item for the page proves
    // the credentials reached the site.
    Mock::given(method("GET"))
        .and(path("/account"))
        .and(header("authorization", signed_in.as_str()))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw("<title>Account</title>", "text/html; charset=utf-8"),
        )
        .mount(&server)
        .await;
    // A port nothing listens on: the listener is dropped with the statement.
    // Its `robots.txt` cannot be fetched, which allows the origin without
    // rules, so its page is fetched, fails, and the failure logs its URL.
    let refused = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();

    // A site whose `robots.txt` answers 503, which disallows the origin, so
    // its page is dropped, and the drop logs the page's URL.
    let busy = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&busy)
        .await;

    let dir = tempfile::tempdir()?;
    let items = dir.path().join("items.jsonl");
    let site = server.address();
    let busy_site = busy.address();
    let start = [
        format!("http://{user}:{password}@{site}/account"),
        format!("http://{user}:{password}@127.0.0.1:{refused}/gone"),
        format!("http://{user}:{password}@{busy_site}/busy"),
    ];
    Crawler::builder(LinkSpider::new(&start)?)
        .settings(Settings {
            log_stats_interval_secs: 1,
            retry_times: 1,
            feeds: vec![format!("file://{}", items.display())],
            ..Settings::default()
        })
        .build()?
        .run()
        .await?;

    let exported = std::fs::read_to_string(&items)?;
    // What the assertions below stand on. Neither the log nor the items are
    // printed: they may be the leak.
    assert!(
        exported.contains("/account\""),
        "the start page must have been served, which the site does only to a request signed in \
         with the start URL's credentials"
    );
    // Each names its URL without the credentials.
    let retried = format!("http://{site}/account");
    let refused = format!("http://127.0.0.1:{refused}/gone");
    let disallowed = format!("http://{busy_site}/busy");
    let seen = capture
        .expect("the retry of the start page", |event| {
            event.message() == "retrying" && event.field("url") == Some(retried.as_str())
        })
        .expect("the refused origin's page failing", |event| {
            event.message() == "download failed" && event.field("url") == Some(refused.as_str())
        })
        .expect("the disallowed origin's page being dropped", |event| {
            event.message() == "request dropped" && event.field("url") == Some(disallowed.as_str())
        });
    for (what, secret) in [("password", &password), ("user name", &user)] {
        seen.never_contains(&format!("the start URL's {what}"), secret);
        assert!(
            !exported.contains(secret.as_str()),
            "the exported items hold the start URL's {what}"
        );
    }
    assert!(
        exported.contains(&format!("\"http://{site}/account\"")),
        "an item's url must name its page, without the credentials"
    );
    Ok(())
}
