//! Follows `<meta http-equiv="refresh">` tags like redirects.
//!
//! Some sites redirect not with a 3xx status but with a 200 HTML page
//! carrying `<meta http-equiv="refresh" content="0; url=/new">`, which tells
//! a browser to load another URL after N seconds. This response-side
//! middleware spots such pages and treats them as redirects: it parses the
//! tag, resolves the URL, and reschedules a request for it by calling the
//! same `follow` helper the redirect middleware uses, so offsite filtering,
//! the hop limit, credential stripping and the `POST`-to-`GET` rule all
//! behave identically for both kinds of redirect.
//!
//! A relative refresh URL resolves against the document's base, which
//! `Response::base_in` reads for every link reader: the page's first
//! `<base href>` outside a `<template>`, or its URL.
//!
//! Only fast refreshes are followed. A delay above `max_delay_secs` is
//! assumed to be a "live" page that periodically reloads itself rather than
//! a redirect, and is left for the spider. A page whose refresh target is
//! its own URL is also left alone, whatever the delay.
//!
//! Most pages are not parsed here at all: a scan of the page's text
//! (`may_refresh`), decoded once for every reader of the response, finds no
//! `http-equiv` attribute that could name a refresh, and the page goes on to
//! the spider, whose parse is its one. A page the scan cannot rule out is
//! parsed, and the spider is handed that tree rather than parsing again.
//!
//! Which pages are read, and how, is not decided here. Only a 2xx response
//! is considered, and its body goes through `markup::parse`, the routine
//! every ready-made spider reads pages with: a response with no
//! `Content-Type`, or one naming HTML, XHTML or XML, is markup; a document
//! nested past the depth limit is not parsed and passes through untouched;
//! and the parse runs on tokio's blocking pool rather than on the async
//! worker. A refresh written inside `<noscript>` is not followed, as in
//! Scrapy, and where a `<noscript>` ends is read from the markup as written
//! rather than from that tree; `refreshes_as_written` says why, and how.
//! Nor is a refresh inside a `<template>`, whose contents a browser keeps out
//! of the document; both readings leave those out. It reads a page a second
//! time only when the tree holds a refresh tag, and inside
//! `untrusted::parse` too. This middleware once kept its own markup
//! test and parsed inline, and one deeply nested page then held a worker for
//! seconds; `markup.rs` has the details.
//!
//! Settings: `metarefresh_enabled` installs it, `metarefresh_maxdelay_secs`
//! is the delay limit, and `max_redirects` is shared with the redirect
//! middleware. Stats keys: `metarefresh/count`,
//! `metarefresh/reason_count/<status>` (always a 2xx code here),
//! `metarefresh/max_reached` and `offsite/filtered`.
//!
//! Installed by default in the downloader chain, between `retry` and
//! `redirect`. Because response hooks run in reverse, a response reaches
//! this middleware after `redirect` has already declined it (it was not a
//! 3xx) and before `retry` sees it.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use async_trait::async_trait;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::{LocalName, local_name};
use scraper::{ElementRef, Html};

use super::redirect::{Hop, HopPolicy, follow};
use crate::error::Result;
use crate::markup;
use crate::middleware::downloader::{DownloaderMiddleware, ResponseFlow};
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;
use crate::untrusted;

/// Follows `<meta http-equiv="refresh" content="N; url=…">` in HTML pages
/// whose delay is at most `max_delay`, as a redirect to the named URL.
pub struct MetaRefreshMiddleware {
    /// Longest refresh delay, in seconds, still treated as a redirect.
    max_delay_secs: u64,
    /// Hop limit, priority adjustment and stripped query keys, as the
    /// redirect middleware's; both count into the same per-request redirect
    /// counter.
    policy: HopPolicy,
    /// Shared crawl counters.
    stats: Arc<Stats>,
}

impl MetaRefreshMiddleware {
    /// Creates the middleware. Refreshes slower than `max_delay_secs` are
    /// left for the spider to see; hops count against `max_redirects`.
    #[must_use]
    pub fn new(max_delay_secs: u64, max_redirects: usize, stats: Arc<Stats>) -> Self {
        Self {
            max_delay_secs,
            policy: HopPolicy::new(max_redirects),
            stats,
        }
    }

    /// This middleware, queueing each refresh's target `adjust` ahead of its
    /// request.
    #[must_use]
    pub fn with_priority_adjust(mut self, adjust: i32) -> Self {
        self.policy.priority_adjust = adjust;
        self
    }

    /// This middleware, stripping the query keys `keys` (and every
    /// `utm_*` key) from each refresh's target, as the engine strips them
    /// from every request it queues (`Settings::strip_query`), so a refresh
    /// to the page itself with a stripped key added is the page.
    #[must_use]
    pub fn with_strip_query(mut self, keys: Vec<String>) -> Self {
        self.policy.strip_query = keys;
        self
    }

    /// Where a refresh tag whose `content` attribute is `content` sends a page
    /// whose base is `base`, if its delay is within the limit.
    ///
    /// `base` is `Response::base_in` over the parsed page, the base every
    /// relative link on it resolves against: a browser resolves a refresh URL
    /// against the document's base, as does Scrapy's `get_meta_refresh`, and
    /// resolving against the response URL instead sent a page declaring
    /// `<base href="/docs/">` to `refresh` in its own directory rather than to
    /// `/docs/refresh`.
    ///
    /// Returns `Option` so every "not applicable" case (no `content`,
    /// unparsable delay, too slow, bad URL) collapses to `None` through the
    /// `?` operator, and the caller only has one branch to handle.
    fn target(&self, base: &url::Url, content: Option<&str>) -> Option<url::Url> {
        let content = content?;
        // `content` looks like `5; url=/x` or, in the wild, `5,url=/x`.
        // `split_once` with an array pattern splits at the first `;` or
        // `,` and returns both halves, or `None` if neither is present.
        let (delay, url) = content.split_once([';', ','])?;
        // Browsers accept fractional delays (`0.5`), so parse as `f64`.
        // `f64::from_str` also reads `NaN`, `inf` and negatives, none of
        // them a delay: `NaN` compared false with the limit below and was
        // followed whatever the limit.
        let delay: f64 = delay
            .trim()
            .parse()
            .ok()
            .filter(|delay: &f64| delay.is_finite() && *delay >= 0.0)?;
        let url = refresh_url(url);
        // Compare the parsed delay with the limit as `f64`. Rust has no
        // lossless `u64 -> f64` conversion (an `f64` only has 53 bits of
        // mantissa), so clippy rejects `as f64`; instead the limit is
        // narrowed to `u32`, which does convert exactly via `From`. A
        // limit above `u32::MAX` seconds is clamped, which changes
        // nothing in practice.
        if delay > f64::from(u32::try_from(self.max_delay_secs).unwrap_or(u32::MAX)) {
            return None;
        }
        // Resolve relative targets against the document's base, and only
        // ever follow into `http`/`https`.
        let target = crate::host::join(base, url).ok()?;
        crate::host::is_fetchable(&target).then_some(target)
    }
}

/// The URL a refresh's `content` names after its delay and separator,
/// read as the HTML standard's declarative refresh steps read it: white
/// space skipped; then an optional `url` in any ASCII case, white space,
/// `=` and white space, all four skipped only together (`URL = /new` is
/// `/new`, a bare `url/x` is itself); then a value that opens with a quote
/// ends at that quote's next occurrence (`'/new'` is `/new`).
///
/// Only `url=` written exactly was stripped, so `0; URL = /new` was
/// followed to the relative URL `URL = /new`.
fn refresh_url(after_separator: &str) -> &str {
    let is_space = |c: char| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ');
    let rest = after_separator.trim_start_matches(is_space);
    // `get(..3)` is `None`, not a panic, on a shorter string or one whose
    // third byte is inside a character.
    let value = rest
        .get(..3)
        .filter(|name| name.eq_ignore_ascii_case("url"))
        .and_then(|_| rest[3..].trim_start_matches(is_space).strip_prefix('='))
        .map_or(rest, |value| value.trim_start_matches(is_space));
    let quoted = ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote).map(|quoted| (quote, quoted)));
    match quoted {
        Some((quote, quoted)) => &quoted[..quoted.find(quote).unwrap_or(quoted.len())],
        None => value,
    }
}

/// Whether an `http-equiv` value names a refresh.
///
/// The value is case-insensitive. `eq_ignore_ascii_case` compares without
/// allocating a lowercased copy, which `to_lowercase() == "refresh"` would.
fn is_refresh(equiv: &str) -> bool {
    equiv.trim().eq_ignore_ascii_case("refresh")
}

/// Whether `text` may hold a refresh tag: whether an `http-equiv` attribute
/// is written in it whose value could be `refresh`.
///
/// # Why a scan, and why it never misses one
///
/// Every page reached this middleware, and it parsed every one to search
/// the tree for refresh tags, which almost no page has; the spider then
/// parsed the page again. A scan of the text, a few microseconds, decides
/// which pages are worth the parse.
///
/// It errs only towards parsing. A refresh tag the tree holds is a `<meta>`
/// whose `http-equiv` attribute is `refresh`, trimmed and in any case. The
/// tokenizer lowercases only ASCII in an attribute's name, so the name is
/// written `http-equiv` in some ASCII case wherever it is. After the name
/// it reads optional spaces, `=`, optional spaces, then the value, up to its
/// closing quote, or unquoted up to a space or `>`; without the `=` the
/// value is empty. The value reaches the tree as written but for character
/// references and a NUL, which the tokenizer turns into U+FFFD, the same in
/// the raw value and the decoded one. So for every place the name is
/// written, the value is read as the tokenizer would read it there, and the
/// page may hold a refresh when one such value is `refresh` by
/// [`is_refresh`], or holds a `&` that a reference could spell it with.
/// Where the name was written in text, a comment or another attribute's
/// value, or an attribute repeated (the tokenizer keeps the first), the scan
/// says yes and the parse that follows finds nothing: a page parsed as it
/// always was.
fn may_refresh(text: &str) -> bool {
    const NAME: &str = "http-equiv";
    let bytes = text.as_bytes();
    let is_space = |byte: u8| matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ');
    // Where each value ends, and whether it holds a `&`, are read through
    // pointers that only move forward, since the places the name is
    // written are met in order: reading each value to its end afresh made
    // the scan quadratic (an unquoted value runs to the next space or `>`,
    // so `http-equiv=` repeated read the rest of the page at each place).
    let mut unquoted_end = Next::new(|byte| byte == b'>' || is_space(byte));
    let mut double_quote = Next::new(|byte| byte == b'"');
    let mut single_quote = Next::new(|byte| byte == b'\'');
    let mut ampersand = Next::new(|byte| byte == b'&');
    let skip_space = |from: usize| {
        from + bytes[from..]
            .iter()
            .take_while(|&&byte| is_space(byte))
            .count()
    };
    (0..bytes.len().saturating_sub(NAME.len() - 1))
        .filter(|&at| bytes[at..at + NAME.len()].eq_ignore_ascii_case(NAME.as_bytes()))
        .any(|at| {
            let from = skip_space(at + NAME.len());
            if bytes.get(from) != Some(&b'=') {
                return false;
            }
            let from = skip_space(from + 1);
            let (start, end) = match bytes.get(from) {
                Some(b'"') => (from + 1, double_quote.after(bytes, from + 1)),
                Some(b'\'') => (from + 1, single_quote.after(bytes, from + 1)),
                _ => (from, unquoted_end.after(bytes, from)),
            };
            // `start` and `end` are each the text's end or next to an ASCII
            // byte, so both are character boundaries.
            ampersand.after(bytes, start) < end
                || end - start > MOST_REFRESH_VALUE
                || is_refresh(&text[start..end])
        })
}

/// The longest `http-equiv` value [`may_refresh`] reads for `refresh`: a
/// longer one would be `refresh` padded with hundreds of spaces, which the
/// scan says may be one, and the parse that follows decides; reading each
/// whole had let a page of long values cost the scan their every length.
const MOST_REFRESH_VALUE: usize = 256;

/// The next byte at or after a position that `matches`, found by a pointer
/// that only moves forward: asked of positions in rising order, it reads
/// each byte of the text at most once.
struct Next<F> {
    /// What it looks for.
    matches: F,
    /// The match last found, and the position it was asked from.
    found: Option<(usize, usize)>,
}

impl<F: FnMut(u8) -> bool> Next<F> {
    /// None found yet.
    fn new(matches: F) -> Self {
        Self {
            matches,
            found: None,
        }
    }

    /// The first byte at or after `from` that matches, or the text's end.
    /// `from` never goes below the one asked before.
    fn after(&mut self, bytes: &[u8], from: usize) -> usize {
        if let Some((asked, found)) = self.found
            && asked <= from
            && found >= from
        {
            return found;
        }
        let start = self.found.map_or(from, |(_, found)| found.max(from));
        let found = bytes[start.min(bytes.len())..]
            .iter()
            .position(|&byte| (self.matches)(byte))
            .map_or(bytes.len(), |offset| start + offset);
        self.found = Some((from, found));
        found
    }
}

/// The `content` of every refresh tag in `doc`, in tree order: `None` for a
/// tag without one.
///
/// A tag inside a `<template>` is left out: a browser keeps what a template
/// holds out of the document, and never fires a refresh written there. See
/// `markup::page_nodes`.
fn refreshes_in(doc: &Html) -> Vec<Option<String>> {
    // Every `<meta>` with an `http-equiv` attribute, filtered by value in
    // Rust, since CSS attribute selectors are case-sensitive by default.
    let Ok(selector) = crate::selector::css("meta[http-equiv]") else {
        return Vec::new();
    };
    markup::page_nodes(doc)
        .filter_map(ElementRef::wrap)
        .filter(|element| selector.matches(element))
        .filter(|element| element.value().attr("http-equiv").is_some_and(is_refresh))
        .map(|element| element.value().attr("content").map(str::to_owned))
        .collect()
}

/// The `content` of every refresh tag in `text` written outside `<noscript>`
/// and outside `<template>`, in the order written: `None` for a tag without
/// one.
///
/// # Why a refresh inside `<noscript>` is left alone
///
/// Scrapy leaves it by default since 2.11.2 (`METAREFRESH_IGNORE_TAGS`). It
/// tells a browser without JavaScript to go elsewhere, usually to a page
/// saying JavaScript is required, and following it would replace this page,
/// its item and its links with that one.
///
/// # Why a refresh inside `<template>` is left alone
///
/// A browser parses what a `<template>` holds into a fragment kept out of the
/// document, where a refresh does nothing until a script copies it in, so
/// none fires. Both readers followed one: the tree holds a template's
/// contents below the element, and this pass did not know the element at all.
/// Scrapy's pattern, which reads the markup without that distinction, still
/// follows it.
///
/// # Why this is read from the markup and not from the tree
///
/// Pages are parsed with scripting off, so that a `<noscript>`'s links and
/// metadata are read, and the tree that parse builds does not keep a
/// `<noscript>` around everything written inside one. In the head the parser
/// closes it at the first thing a head may not hold, such as text, a tracking
/// pixel's `<img>` or a `<p>`, and moves the rest into `<body>`; in the body,
/// an end tag closing an element around the `<noscript>` closes it too. The
/// middleware once asked the tree whether a refresh had a `<noscript>`
/// ancestor, and followed `<noscript>Please enable JavaScript.<meta
/// http-equiv="refresh" …></noscript>`: that page and the one writing the
/// refresh after `</noscript>` build the same tree, so no question put to the
/// tree can tell them apart.
///
/// # How it is read
///
/// With html5ever's tokenizer and no tree builder. The tokenizer reports the
/// tags as written, and a sink switches it into raw text where the tree
/// builder would: after `<script>`, `<style>`, `<title>`, `<textarea>` and
/// the other raw-text elements, so a `<noscript>` inside a script's string
/// starts nothing, and after `<noscript>`, as with scripting on, so its
/// contents are text up to its `</noscript>` and no tag inside is reported.
/// That is where a browser running JavaScript, Scrapy's pattern and this
/// middleware's parse before scripting was turned off all end a `<noscript>`.
///
/// The sink also counts the `<template>` elements open, and reports no
/// refresh while one is. In HTML the tree builder honours every `<template>`
/// start tag the tokenizer reports, and a `</template>` closes the innermost
/// one open whatever was left open inside it, since nothing else may close
/// an element past a template. So a `<template>` inside another counts twice
/// and needs two end tags, a `</template>` with none open is ignored, as the
/// tree builder ignores it, and a `</template>` written inside a `<noscript>`
/// or a script is text, as it is to a browser running JavaScript.
///
/// # What is not modelled, and which way it errs
///
/// Only the switches into raw text are modelled, not the tree builder's
/// stack or its insertion modes, and that is exact only in HTML. Past the
/// point where the model can no longer tell what the tree builder reads the
/// markup as, no refresh is reported, so a refresh it cannot place is left
/// unfollowed rather than followed out of a `<noscript>`. Two things lose it:
///
/// * SVG and `MathML`. Inside one the tree builder switches into raw text for
///   none of the elements above and reads `<![CDATA[` as a section, and a tag
///   such as `<br>` or `<meta>` ends the SVG, where the tokenizer, with no tree
///   to ask, cannot see it. A `<template>` there is SVG's or `MathML`'s,
///   holding nothing apart, and a `</template>` may close one of those rather
///   than HTML's. So once an `<svg>` or `<math>` start tag has been read, the
///   first switch into raw text, the first `<!` that opens neither a comment
///   nor a doctype, the first `<template>` and the first `</template>` with
///   one open lose the model. Before that, in a page's `<head>` for one,
///   refreshes are reported as ever.
/// * A `<frameset>` start tag. Once the tree builder has taken one it ignores
///   every `<meta>`, and whether it takes one depends on what came before.
///
/// Reporting past those points was not only a refresh followed that a
/// browser would not follow. The middleware matches the tree's refreshes to
/// these by `content`, so a page with a refresh inside `<noscript>` and the
/// same refresh where no tree holds it as an element, after its `<frameset>`
/// or in an SVG comment the model read as raw text (`<svg><style><!--</style>
/// <meta …>-->`), had the one inside `<noscript>` followed.
///
/// The tree is parsed with scripting off, and the tree builder can then read
/// a `<template>` written inside a `<noscript>` as opening, where this pass
/// reads it as text: `<noscript><template></noscript>` and a refresh after
/// it. The tree then holds that refresh inside the template, so it is not
/// followed, where a browser running JavaScript would follow it. That errs
/// the same way: a refresh left alone, never one followed.
///
/// The test `refreshes_as_written_agrees_with_a_scripting_on_parse` holds the
/// model to a scripting-on parse over generated tag soup: it reports nothing
/// that parse holds as an element of the document, outside every template's
/// contents, and, in a document without `<svg>`, `<math>` or `<frameset>`,
/// everything that parse does.
///
/// One pass over the text builds no stack of open elements for a hostile
/// page to grow, and it runs only for a page whose tree holds a refresh tag.
/// The first of `refreshes` (the tree's, in its order) that `written` (those
/// written outside `<noscript>`) holds too, by `content`.
///
/// One pass over each, through a set: matched as two nested scans, a page of
/// refreshes in `<noscript>` (in the tree, never in `written`) beside as many
/// written ones cost their product in comparisons, on the runtime's worker.
fn first_written<T: Eq + std::hash::Hash>(refreshes: Vec<T>, written: Vec<T>) -> Option<T> {
    let written: std::collections::HashSet<T> = written.into_iter().collect();
    refreshes
        .into_iter()
        .find(|content| written.contains(content))
}

fn refreshes_as_written(text: &str) -> Vec<Option<String>> {
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(text));
    let tokenizer = Tokenizer::new(Refreshes::default(), TokenizerOpts::default());
    // `feed` returns before the end of the input only when the sink asks for
    // a script to be run, which this one never does.
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.found.take()
}

/// The sink `refreshes_as_written` runs html5ever's tokenizer with.
#[derive(Default)]
struct Refreshes {
    /// The `content` of each refresh tag reported so far. A `RefCell`
    /// because the tokenizer hands its sink every token by shared reference.
    found: RefCell<Vec<Option<String>>>,
    /// Whether an `<svg>` or `<math>` start tag has been read. A flag that is
    /// never cleared rather than a stack of open elements, since telling where
    /// one ends takes the tree builder.
    foreign: Cell<bool>,
    /// How many `<template>` elements are open. No refresh is reported while
    /// any is; `refreshes_as_written` says how the count follows the tree
    /// builder.
    templates: Cell<usize>,
    /// Whether the pass can no longer tell what the tree builder reads the
    /// markup as, after which no refresh is reported. `refreshes_as_written`
    /// lists what sets it.
    lost: Cell<bool>,
}

impl TokenSink for Refreshes {
    type Handle = ();

    /// Records a refresh tag, counts `<template>` start and end tags, and
    /// switches the tokenizer into raw text after the start tags that switch
    /// it when a document is parsed with scripting on; every other token is
    /// passed over but for the start tags the flags above note.
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let Token::TagToken(Tag {
            kind, name, attrs, ..
        }) = token
        else {
            return TokenSinkResult::Continue;
        };
        if name == local_name!("template") {
            self.template_tag(kind);
            return TokenSinkResult::Continue;
        }
        if kind != TagKind::StartTag {
            return TokenSinkResult::Continue;
        }
        let switch = match name {
            local_name!("meta") => {
                let value = |wanted: LocalName| {
                    attrs
                        .iter()
                        .find(|attr| attr.name.local == wanted)
                        .map(|attr| &*attr.value)
                };
                if !self.lost.get()
                    && self.templates.get() == 0
                    && value(local_name!("http-equiv")).is_some_and(is_refresh)
                {
                    self.found
                        .borrow_mut()
                        .push(value(local_name!("content")).map(str::to_owned));
                }
                TokenSinkResult::Continue
            }
            local_name!("svg") | local_name!("math") => {
                self.foreign.set(true);
                TokenSinkResult::Continue
            }
            local_name!("frameset") => {
                self.lost.set(true);
                TokenSinkResult::Continue
            }
            local_name!("title") | local_name!("textarea") => {
                TokenSinkResult::RawData(RawKind::Rcdata)
            }
            local_name!("style")
            | local_name!("xmp")
            | local_name!("iframe")
            | local_name!("noembed")
            | local_name!("noframes")
            | local_name!("noscript") => TokenSinkResult::RawData(RawKind::Rawtext),
            local_name!("script") => TokenSinkResult::RawData(RawKind::ScriptData),
            local_name!("plaintext") => TokenSinkResult::Plaintext,
            _ => TokenSinkResult::Continue,
        };
        // Inside SVG or `MathML` the tree builder would not have switched.
        if switch != TokenSinkResult::Continue && self.foreign.get() {
            self.lost.set(true);
        }
        switch
    }

    /// Whether a `<![CDATA[` opens a section, which the tokenizer asks at
    /// every `<!` that opens neither a comment nor a doctype: only inside SVG
    /// or `MathML`, which the pass cannot tell. So once an `<svg>` or `<math>`
    /// start tag has been read, asking loses the pass, and before that the
    /// answer is the one HTML gives.
    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        if self.foreign.get() {
            self.lost.set(true);
        }
        self.foreign.get()
    }
}

impl Refreshes {
    /// Counts a `<template>` start or end tag.
    ///
    /// An end tag with no template open is ignored, as the tree builder
    /// ignores it. After an `<svg>` or `<math>` start tag a template tag may
    /// be a foreign element's, so the start tag, and an end tag that would
    /// close a template, lose the pass.
    fn template_tag(&self, kind: TagKind) {
        let open = self.templates.get();
        match kind {
            TagKind::StartTag => {
                if self.foreign.get() {
                    self.lost.set(true);
                }
                self.templates.set(open.saturating_add(1));
            }
            TagKind::EndTag if open > 0 => {
                if self.foreign.get() {
                    self.lost.set(true);
                }
                self.templates.set(open - 1);
            }
            TagKind::EndTag => {}
        }
    }
}

#[async_trait]
impl DownloaderMiddleware for MetaRefreshMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "metarefresh"
    }

    /// Reschedules the refresh target of a fast-refreshing HTML page via
    /// `follow`; every other response passes through untouched.
    async fn process_response(
        &self,
        response: Response,
        spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        // An error page is not a refresh, and not worth parsing.
        if !response.is_success() {
            return Ok(ResponseFlow::Continue(response));
        }
        // `dont_redirect` covers a meta refresh as well as a 3xx, as in
        // Scrapy: a request that asked not to be redirected is not. Checked
        // before parsing, so such a request costs no parse.
        if response
            .request
            .meta_flag(crate::request::DONT_REDIRECT_KEY)
        {
            return Ok(ResponseFlow::Continue(response));
        }
        // A page with no `http-equiv` attribute that could name a refresh
        // has no refresh tag, and is not parsed here: the spider's parse is
        // then the page's one. Scanned off the worker, in the text every
        // reader shares, decoded here once for all of them; `may_refresh`
        // says why the scan never misses a refresh the tree would hold. A
        // scan that panicked found nothing, as a parse that panicked did.
        if !markup::is_markup(&response) {
            return Ok(ResponseFlow::Continue(response));
        }
        let source = response.text_source();
        let scanned = untrusted::parse(&response.body, untrusted::UNCAPPED, move |_| {
            may_refresh(&source.text())
        })
        .await;
        if scanned != Ok(true) {
            return Ok(ResponseFlow::Continue(response));
        }
        // Whether the body is safe to parse, and the parse and the search,
        // off the worker: `markup::read` decides all
        // of them, as it does for every spider. A test of its own here once drifted
        // from theirs and parsed hostile pages inline.
        //
        // Every call below only borrows the response, so it is still ours to
        // hand back in `Continue` or to pass by value into `follow`.
        //
        // The base a relative refresh resolves against is read from the same
        // tree, through `Response::base_in` as every link reader reads it, and
        // only on a page holding a refresh, in the same reading of the tree.
        let Some((refreshes, base)) = markup::read(&response, |response, doc| {
            let refreshes = refreshes_in(doc);
            let base = (!refreshes.is_empty()).then(|| response.base_in(doc));
            (refreshes, base)
        })
        .await
        .and_then(|(refreshes, base)| Some((refreshes, base?))) else {
            return Ok(ResponseFlow::Continue(response));
        };
        // Which of them were written inside `<noscript>` is read from the
        // markup, not the tree: `refreshes_as_written` says why. Uncapped, as
        // `markup::parse` is, since the tokenizer it runs has just been over
        // this whole body once.
        let source = response.text_source();
        let written = untrusted::parse(&response.body, untrusted::UNCAPPED, move |_| {
            refreshes_as_written(&source.text())
        })
        .await;
        // A scan that panicked cannot say which refreshes were written outside
        // `<noscript>`, so none is followed and the page goes on as it is.
        let written = written.ok();
        // The first refresh in the tree that was written outside `<noscript>`
        // decides. Matched by `content`, the one thing read from the tag, so
        // a match is a refresh to the same place written outside.
        let target = written
            .and_then(|written| first_written(refreshes, written))
            .and_then(|content| self.target(&base, content.as_deref()));
        let Some(target) = target else {
            return Ok(ResponseFlow::Continue(response));
        };
        Ok(follow(
            response,
            target,
            &self.policy,
            &self.stats,
            spider,
            Hop::MetaRefresh,
        ))
    }
}

// `#[cfg(test)]` compiles this module only for `cargo test`, so the tests add
// nothing to the library. `use super::*` imports every name from the enclosing
// module, private ones included, because a child module may see its parent's
// private items; that is what lets the tests reach private helpers directly.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::markup::Markup;
    use crate::middleware::builtin::testing::{html_response, spider};
    use crate::spider::Output;

    /// Proves a document built to be slow to parse is refused, not parsed on
    /// the async worker, and that its refresh is not followed.
    ///
    /// Twelve thousand nested `<div>` in front of a refresh is a 60 KB page.
    /// `LinkSpider` refused it in milliseconds, while this middleware, with
    /// a markup test and an inline parse of its own, spent seven seconds on
    /// it with the worker pinned, a 5 ms timer on the same runtime not
    /// ticking once, and then followed the refresh.
    ///
    /// The assertions are on outcomes, not on time: refused by the guard,
    /// passed through, nothing counted. Should the guard stop applying here
    /// the test still finishes, seconds later, and fails on the flow.
    #[tokio::test]
    async fn a_hostile_document_is_refused_rather_than_parsed() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(100, 10, Arc::clone(&stats));
        let refresh = r#"<meta http-equiv="refresh" content="0; url=/next">"#;
        let hostile = html_response(
            "https://example.com/page",
            &format!("{}{refresh}", "<div>".repeat(12_000)),
        )?;
        assert!(
            matches!(markup::parse(&hostile).await, Markup::TooDeep),
            "the shared guard refuses this document"
        );

        let ResponseFlow::Continue(response) =
            middleware.process_response(hostile, &spider()?).await?
        else {
            return Err(Error::other(
                "the middleware followed a refresh out of a document the guard refuses to parse",
            ));
        };
        assert_eq!(response.url.as_str(), "https://example.com/page");
        assert_eq!(stats.get_int("metarefresh/count"), 0, "no hop is counted");

        // The same refresh nested ten deep is followed, so depth was the
        // reason and not something else about the page.
        let shallow = html_response(
            "https://example.com/page",
            &format!("{}{refresh}", "<div>".repeat(10)),
        )?;
        assert!(matches!(
            middleware.process_response(shallow, &spider()?).await?,
            ResponseFlow::Reschedule(_)
        ));
        Ok(())
    }

    /// Proves a refresh is followed on exactly the pages `LinkSpider` reads
    /// links from.
    ///
    /// The two decided "is this markup" separately and disagreed: on a page
    /// with no `Content-Type`, and on `application/xhtml+xml`, the spider
    /// followed the page's links while this middleware ignored its refresh.
    #[tokio::test]
    async fn refreshes_are_followed_on_the_pages_links_are_read_from() -> Result<()> {
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::new(Stats::new()));
        let spider = spider()?;
        let body = r#"<meta http-equiv="refresh" content="0; url=/next"><a href="/a">a</a>"#;
        for (content_type, markup) in [
            (None, true),
            (Some("text/html"), true),
            (Some("Text/HTML; charset=utf-8"), true),
            (Some("application/xhtml+xml"), true),
            (Some("application/xml"), true),
            (Some("text/xml"), true),
            (Some("image/png"), false),
            (Some("text/plain"), false),
            (Some("application/json"), false),
        ] {
            let mut page = html_response("https://example.com/page", body)?;
            page.headers.remove(http::header::CONTENT_TYPE);
            if let Some(content_type) = content_type {
                page.headers
                    .insert(http::header::CONTENT_TYPE, content_type.parse()?);
            }
            let follows = matches!(
                middleware.process_response(page.clone(), &spider).await?,
                ResponseFlow::Reschedule(_)
            );
            let reads_links = spider
                .parse(page)
                .await?
                .iter()
                .any(|output| matches!(output, Output::Request(_)));
            assert_eq!(
                (follows, reads_links),
                (markup, markup),
                "{content_type:?}: (refresh followed, links read)"
            );
        }
        Ok(())
    }

    /// Proves an off-site refresh target costs the target, not the page.
    ///
    /// `follow` is shared with the redirect middleware, where a response
    /// that will not be followed is a 3xx carrying nothing worth keeping.
    /// A meta refresh arrives on an ordinary content page, so dropping it
    /// there loses the page, the item it would have produced, and every link
    /// reachable only through it. An article carrying a slow refresh to a
    /// consent or CDN host is an everyday shape, and the only trace in the
    /// report was one `offsite/filtered`, which reads as a dropped link
    /// rather than a discarded subtree.
    #[tokio::test]
    async fn an_offsite_refresh_target_does_not_discard_the_page() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(100, 5, Arc::clone(&stats));
        let spider = spider()?; // allowed_domains = ["example.com"]
        let article = html_response(
            "https://example.com/article",
            r#"<meta http-equiv="refresh" content="20; url=https://consent.partner.test/ok">
               <a href="/more">more</a>"#,
        )?;

        let flow = middleware.process_response(article, &spider).await?;
        let ResponseFlow::Continue(response) = flow else {
            return Err(Error::other(
                "the page must reach the spider even though its refresh target is off-site",
            ));
        };
        assert_eq!(
            response.url.as_str(),
            "https://example.com/article",
            "and it must be the page itself, unchanged"
        );
        assert!(
            response.body.windows(6).any(|window| window == b"/more\""),
            "the body must still be there for the spider to extract links from"
        );
        assert_eq!(
            stats.get_int(crate::host::OFFSITE_FILTERED),
            1,
            "the refusal to follow is still recorded"
        );
        Ok(())
    }

    /// Proves both halves of the delay rule with one middleware whose limit
    /// is ten seconds: a `0` second refresh is rescheduled (and its URL is
    /// resolved and de-quoted correctly, with a capitalised `Refresh` and
    /// `URL=` to prove case-insensitivity), while a `300` second refresh is
    /// passed through untouched.
    #[tokio::test]
    async fn metarefresh_follows_fast_refreshes_only() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::clone(&stats));
        let spider = spider()?;
        // `r#"..."#` is a raw string: no escaping of the inner quotes.
        let fast = html_response(
            "https://example.com/old",
            r#"<meta http-equiv="Refresh" content="0; URL='/new?x=1'">"#,
        )?;
        let ResponseFlow::Reschedule(request) = middleware.process_response(fast, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(request.url.as_str(), "https://example.com/new?x=1");
        assert_eq!(stats.get_int("metarefresh/count"), 1);
        let slow = html_response(
            "https://example.com/old",
            r#"<meta http-equiv="refresh" content="300;url=/later">"#,
        )?;
        assert!(matches!(
            middleware.process_response(slow, &spider).await?,
            ResponseFlow::Continue(_)
        ));
        // `NaN` compared false with the limit and was followed; it, an
        // infinite and a negative delay are no delay at all.
        for delay in ["NaN", "inf", "-1"] {
            let odd = html_response(
                "https://example.com/old",
                &format!(r#"<meta http-equiv="refresh" content="{delay}; url=/odd">"#),
            )?;
            assert!(
                matches!(
                    middleware.process_response(odd, &spider).await?,
                    ResponseFlow::Continue(_)
                ),
                "a delay of {delay} is not followed"
            );
        }
        Ok(())
    }

    /// Proves the URL after a refresh's delay is read as the HTML standard
    /// reads it: `url`, `=` and the white space around them skipped in any
    /// case and spacing, a quoted value ended at its closing quote, and a
    /// value without `url=` taken as it is.
    ///
    /// Only `url=` written exactly was stripped, so `0; URL = /new` was
    /// followed to `/dir/URL%20=%20/new`.
    #[test]
    fn a_refresh_url_is_read_however_its_prefix_is_spaced() -> Result<()> {
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::new(Stats::new()));
        let base = url::Url::parse("https://example.com/dir/page")?;
        for (content, expected) in [
            ("0; URL = /new", "https://example.com/new"),
            ("0; url=  '/new'", "https://example.com/new"),
            ("0;\tUrl\n=\n\"/new\" trailing", "https://example.com/new"),
            ("0, url='/new?a=1'x'", "https://example.com/new?a=1"),
            ("0; url=/new", "https://example.com/new"),
            ("0; /new", "https://example.com/new"),
            ("0; urlish", "https://example.com/dir/urlish"),
            ("0; url /new", "https://example.com/dir/url%20/new"),
        ] {
            assert_eq!(
                middleware
                    .target(&base, Some(content))
                    .as_ref()
                    .map(url::Url::as_str),
                Some(expected),
                "{content:?}"
            );
        }
        Ok(())
    }

    /// Proves a relative refresh resolves against the document's base, the one
    /// `Response::base_in` reads for every link on the page, and not against
    /// the page URL; and that a `<base>` inside a `<template>` sets nothing.
    ///
    /// A browser, and Scrapy's `get_meta_refresh`, resolve a refresh URL
    /// against the document's base. The middleware resolved it against the
    /// page URL, so a page at `/dir/page` declaring `<base href="/docs/">`
    /// refreshed to `/dir/next` while each of its links went to `/docs/`.
    #[tokio::test]
    async fn a_relative_refresh_resolves_against_the_documents_base() -> Result<()> {
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::new(Stats::new()));
        let spider = spider()?;
        let refresh = r#"<meta http-equiv="refresh" content="0; url=next">"#;
        for (shape, body, expected) in [
            (
                "a base before the refresh",
                format!(r#"<head><base href="/docs/">{refresh}</head>"#),
                "https://example.com/docs/next",
            ),
            (
                "a base after the refresh",
                format!(r#"<head>{refresh}<base href="https://other.example.com/docs/"></head>"#),
                "https://other.example.com/docs/next",
            ),
            (
                "a base inside a template",
                format!(r#"<template><base href="/hidden/"></template>{refresh}"#),
                "https://example.com/dir/next",
            ),
            (
                "no base",
                refresh.to_owned(),
                "https://example.com/dir/next",
            ),
        ] {
            let page = html_response("https://example.com/dir/page", &body)?;
            let base = page.base_in(&page.html());
            let ResponseFlow::Reschedule(request) =
                middleware.process_response(page, &spider).await?
            else {
                return Err(Error::other(format!("expected a reschedule: {shape}")));
            };
            assert_eq!(request.url.as_str(), expected, "{shape}");
            assert_eq!(
                crate::host::join(&base, "next")?.as_str(),
                expected,
                "{shape}: a link to the same place goes there too"
            );
        }
        Ok(())
    }

    /// Proves that `follow` applies its 2xx rule here: a meta refresh on
    /// the result page of a `POST` replays as a body-less `GET`, the way a
    /// browser would. The helper builds a `GET` response, so the test swaps
    /// in a `POST` request to set up the scenario.
    #[tokio::test]
    async fn refresh_after_a_post_replays_as_get() -> Result<()> {
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut page = html_response(
            "https://example.com/search",
            r#"<meta http-equiv="refresh" content="0; url=/results">"#,
        )?;
        page.request = crate::request::Request::post("https://example.com/search", "q=x")?;
        let ResponseFlow::Reschedule(next) = middleware.process_response(page, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(next.method, http::Method::GET);
        assert!(next.body.is_none());
        Ok(())
    }

    /// Proves the self-refresh exception. The delay limit is set to `100`
    /// so the `30` second refresh would otherwise be followed; the page is
    /// left to the spider purely because its target is its own URL.
    /// Following it would loop until `max_redirects` and lose the page.
    #[tokio::test]
    async fn a_page_refreshing_itself_is_left_to_the_spider() -> Result<()> {
        let middleware = MetaRefreshMiddleware::new(100, 5, Arc::new(Stats::new()));
        let spider = spider()?;
        let live = html_response(
            "https://example.com/live",
            r#"<meta http-equiv="refresh" content="30; url=/live">"#,
        )?;
        assert!(matches!(
            middleware.process_response(live, &spider).await?,
            ResponseFlow::Continue(_)
        ));
        Ok(())
    }

    /// The refresh these tests write inside and outside `<noscript>`.
    const REFRESH: &str = r#"<meta http-equiv="refresh" content="0; url=/enable-javascript">"#;

    /// A page whose head holds a `<noscript>` holding `noscript`, then a
    /// title, and whose body links to `/next`.
    fn in_head(noscript: &str) -> String {
        format!(
            r#"<html><head><noscript>{noscript}</noscript><title>App</title></head><body><a href="/next">next</a></body></html>"#
        )
    }

    /// Proves a refresh written inside `<noscript>` is not followed wherever
    /// the parser puts it, in the head or in the body.
    ///
    /// Scrapy ignores these by default since 2.11.2: they send a client
    /// without JavaScript to a page saying JavaScript is required, and
    /// following one loses the page, its item and its links. Pages are parsed
    /// with scripting off, and the parser closes a `<noscript>` in the head at
    /// the first thing a head may not hold, such as text, a tracking `<img>`
    /// or a `<p>`, and puts the rest, the refresh included, into `<body>`. In
    /// the body an end tag or a `<p>` closing an element around the
    /// `<noscript>` closes it too. Asking the tree whether the refresh had a
    /// `<noscript>` around it followed every one of those.
    #[tokio::test]
    async fn a_refresh_written_inside_noscript_is_not_followed() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::clone(&stats));
        let spider = spider()?;
        let refresh = REFRESH;
        let inside = [
            ("alone, in the head", in_head(refresh)),
            (
                "after text, in the head",
                in_head(&format!("Please enable JavaScript.{refresh}")),
            ),
            (
                "after a tracking pixel, in the head",
                in_head(&format!(
                    r#"<img height="1" width="1" src="/tr?id=1"> {refresh}"#
                )),
            ),
            (
                "after a paragraph, in the head",
                in_head(&format!("<p>This app needs JavaScript.</p>{refresh}")),
            ),
            (
                "after a stylesheet, in the head",
                in_head(&format!(
                    r#"<link rel="stylesheet" href="/nojs.css">{refresh}"#
                )),
            ),
            (
                "inside nested elements, in the head",
                in_head(&format!("<div><span>{refresh}</span></div>")),
            ),
            (
                "inside a paragraph, in the body",
                format!(
                    r#"<body><div id="app"></div><noscript><p>{refresh}</p></noscript></body>"#
                ),
            ),
            (
                "after an end tag that closes it in the tree, in the body",
                format!("<body><div><noscript>JavaScript is off.</div>{refresh}</noscript></body>"),
            ),
            (
                "after a paragraph that closes it in the tree, in the body",
                format!("<body><p>Loading<noscript><p>{refresh}</noscript></p></body>"),
            ),
            // The two below hold the same refresh a second time where no tree
            // holds it as an element, and the middleware matches the tree's
            // refreshes to the ones written outside by `content`.
            (
                "and again after a <frameset>, which ignores it",
                format!(
                    r#"<html><head><noscript>{refresh}</noscript></head><frameset><frame src="/f">{refresh}</frameset></html>"#
                ),
            ),
            (
                "and again inside an SVG CDATA section, after a `>`",
                format!(
                    "<html><head><noscript>{refresh}</noscript></head><body><svg><![CDATA[ a > b {refresh} ]]></svg></body></html>"
                ),
            ),
            (
                "and again inside a comment in an SVG <style>",
                format!(
                    "<html><head><noscript>{refresh}</noscript></head><body><svg><style><!--</style>{refresh}--></style></svg></body></html>"
                ),
            ),
        ];
        let mut followed = Vec::new();
        for (shape, page) in &inside {
            match middleware
                .process_response(html_response("https://example.com/app", page)?, &spider)
                .await?
            {
                ResponseFlow::Continue(response) => {
                    assert_eq!(response.url.as_str(), "https://example.com/app");
                }
                _ => followed.push(*shape),
            }
        }
        assert!(
            followed.is_empty(),
            "followed a refresh written inside <noscript>: {followed:?}"
        );
        assert_eq!(stats.get_int("metarefresh/count"), 0, "no hop is counted");
        Ok(())
    }

    /// Proves a refresh written outside `<noscript>` is followed, even on a
    /// page that builds the same tree as one writing it inside.
    ///
    /// Where a `<noscript>` ends is read from the markup, at its
    /// `</noscript>`, so a refresh after that is not held back by it, and a
    /// `<noscript>` in a script's string starts nothing.
    #[tokio::test]
    async fn a_refresh_written_outside_noscript_is_followed() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::clone(&stats));
        let spider = spider()?;
        let refresh = REFRESH;
        let outside = [
            (
                "after a <noscript> of text, in the head",
                format!(
                    "<html><head><noscript>Please enable JavaScript.</noscript>{refresh}<title>App</title></head></html>"
                ),
            ),
            (
                "after a <noscript> of markup, in the body",
                format!(
                    "<body><noscript><p>This app needs JavaScript.</p></noscript><div>{refresh}</div></body>"
                ),
            ),
            (
                "after a script writing a <noscript>",
                format!(
                    r#"<html><head><script>document.write("<noscript>");</script>{refresh}</head></html>"#
                ),
            ),
            (
                "with no <noscript>",
                format!("<html><head>{refresh}</head></html>"),
            ),
        ];
        for (shape, page) in &outside {
            let flow = middleware
                .process_response(html_response("https://example.com/app", page)?, &spider)
                .await?;
            let ResponseFlow::Reschedule(request) = flow else {
                return Err(Error::other(format!(
                    "a refresh written outside <noscript> must be followed: {shape}"
                )));
            };
            assert_eq!(
                request.url.as_str(),
                "https://example.com/enable-javascript"
            );
        }
        assert_eq!(stats.get_int("metarefresh/count"), 4);

        // Written inside and written outside, with the same text before it:
        // the parser builds one tree for both, so the tree cannot tell them
        // apart and the markup as written has to.
        assert_eq!(
            markup::parse_html(&in_head(&format!("Please enable JavaScript.{refresh}"))).html(),
            markup::parse_html(&format!(
                r#"<html><head><noscript>Please enable JavaScript.</noscript>{refresh}<title>App</title></head><body><a href="/next">next</a></body></html>"#
            ))
            .html(),
        );
        Ok(())
    }

    /// Proves a refresh written inside a `<template>` is not followed, however
    /// the template is written, and a refresh after the template closes is.
    ///
    /// A browser keeps a template's contents out of the document, so a
    /// refresh in one never fires. The middleware followed it: the tree holds
    /// the contents below the template element, and the pass over the markup
    /// did not know the element. Each reader is checked on its own as well as
    /// through the middleware, since either alone keeps the refresh from
    /// being followed; the one exception is marked, where the scripting-off
    /// tree ends the template early and only the pass knows better.
    #[tokio::test]
    async fn a_refresh_inside_a_template_is_not_followed() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = MetaRefreshMiddleware::new(10, 5, Arc::clone(&stats));
        let spider = spider()?;
        let refresh = REFRESH;
        // The shape, the page, and whether the scripting-off tree also holds
        // the refresh inside the template.
        let inside = [
            (
                "alone",
                format!(r#"<template>{refresh}</template><a href="/next">next</a>"#),
                true,
            ),
            (
                "in the head",
                format!("<html><head><template>{refresh}</template></head><body></body></html>"),
                true,
            ),
            (
                "in an outer template, after an inner one closes",
                format!("<template><template></template>{refresh}</template>"),
                true,
            ),
            (
                "after a </template> with none open, which closes nothing",
                format!("</template><template>{refresh}</template>"),
                true,
            ),
            (
                "in a table",
                format!("<table><template>{refresh}</template></table>"),
                true,
            ),
            (
                "past a </template> written inside a <noscript> in the template",
                format!(
                    "<body><template><noscript></template></noscript>{refresh}</template></body>"
                ),
                false,
            ),
        ];
        let mut wrong = Vec::new();
        for (shape, page, tree_agrees) in &inside {
            if !refreshes_as_written(page).is_empty() {
                wrong.push(format!("{shape}: the pass over the markup reports it"));
            }
            if *tree_agrees && !refreshes_in(&markup::parse_html(page)).is_empty() {
                wrong.push(format!("{shape}: the tree reports it"));
            }
            match middleware
                .process_response(html_response("https://example.com/app", page)?, &spider)
                .await?
            {
                ResponseFlow::Continue(response) => {
                    assert_eq!(response.url.as_str(), "https://example.com/app");
                }
                other => wrong.push(format!("{shape}: followed, {other:?}")),
            }
        }
        assert!(
            wrong.is_empty(),
            "a refresh inside <template> is inert to a browser:\n{}",
            wrong.join("\n")
        );
        assert_eq!(stats.get_int("metarefresh/count"), 0, "no hop is counted");

        let outside = [
            (
                "after a template",
                format!("<template><p>row</p></template>{refresh}"),
            ),
            (
                "after a template inside a template",
                format!("<template><template></template></template>{refresh}"),
            ),
            (
                "after a </template> with none open",
                format!("<template></template></template>{refresh}"),
            ),
        ];
        for (shape, page) in &outside {
            let flow = middleware
                .process_response(html_response("https://example.com/app", page)?, &spider)
                .await?;
            let ResponseFlow::Reschedule(request) = flow else {
                return Err(Error::other(format!(
                    "a refresh after its templates close must be followed: {shape}"
                )));
            };
            assert_eq!(
                request.url.as_str(),
                "https://example.com/enable-javascript"
            );
        }
        Ok(())
    }

    /// `text` parsed as a browser running JavaScript parses it: with
    /// scripting on, so a `<noscript>`'s contents are text.
    fn parsed_with_scripting_on(text: &str) -> Html {
        use html5ever::tendril::TendrilSink as _;
        use html5ever::tree_builder::TreeBuilderOpts;

        let options = html5ever::ParseOpts {
            tree_builder: TreeBuilderOpts {
                scripting_enabled: true,
                ..TreeBuilderOpts::default()
            },
            ..html5ever::ParseOpts::default()
        };
        html5ever::parse_document(scraper::HtmlTreeSink::new(Html::new_document()), options)
            .one(text)
    }

    /// The refreshes a browser running JavaScript fires from `doc`, a tree
    /// parsed with scripting on: every refresh tag the parser inserted into
    /// the document as an element, including into a `<body>` a `<frameset>`
    /// then replaced, since a refresh fires when its tag is inserted. That
    /// leaves out the ones written inside `<noscript>`, by the meaning the
    /// policy gives "written inside", since such a parse keeps a
    /// `<noscript>`'s contents as text, and the ones in a template's contents.
    ///
    /// Template contents are found by how `scraper` stores them, below a
    /// fragment node, and not through `markup::page_nodes`, so that the
    /// walk the middleware uses is checked against this rather than with it.
    fn refreshes_a_browser_fires(doc: &Html) -> Vec<Option<String>> {
        doc.tree
            .nodes()
            .filter(|node| {
                !node
                    .ancestors()
                    .any(|ancestor| matches!(ancestor.value(), scraper::Node::Fragment))
            })
            .filter_map(ElementRef::wrap)
            .filter(|element| {
                element.value().name() == "meta"
                    && element.value().attr("http-equiv").is_some_and(is_refresh)
            })
            .map(|element| element.value().attr("content").map(str::to_owned))
            .collect()
    }

    /// What tag soup for [`refreshes_as_written_agrees_with_a_scripting_on_parse`]
    /// is made of, besides refresh tags: what opens and closes a `<noscript>`,
    /// raw text, RCDATA, a comment or a CDATA section, what moves the tree
    /// builder between insertion modes, and SVG and `MathML` with their HTML
    /// integration points.
    const SOUP: &[&str] = &[
        "<noscript>",
        "</noscript>",
        "<noscript>",
        "</noscript>",
        "<NoScript>",
        "<noscript/>",
        "<svg>",
        "</svg>",
        "<svg/>",
        "<math>",
        "</math>",
        "<title>",
        "</title>",
        "<desc>",
        "<foreignObject>",
        "</foreignObject>",
        "<mi>",
        "<annotation-xml encoding=\"text/html\">",
        "<script>",
        "</script>",
        "<style>",
        "</style>",
        "<textarea>",
        "</textarea>",
        "<xmp>",
        "</xmp>",
        "<iframe>",
        "</iframe>",
        "<noembed>",
        "</noembed>",
        "<noframes>",
        "</noframes>",
        "<plaintext>",
        "<template>",
        "</template>",
        "<template>",
        "</template>",
        "<TEMPLATE>",
        "<template/>",
        "<table>",
        "</table>",
        "<tr>",
        "<td>",
        "<select>",
        "</select>",
        "<option>",
        "<frameset>",
        "<head>",
        "</head>",
        "<body>",
        "</body>",
        "<html>",
        "<p>",
        "</p>",
        "<div>",
        "</div>",
        "<b>",
        "<img>",
        "<br/>",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE html>",
        "<",
        ">",
        "</",
        "\"",
        "'",
        "x",
        " ",
    ];

    /// A refresh tag whose `content` is `0; url=/r{id}`, spelled one of three
    /// ways, so each tag in a document is told apart by what both readers
    /// report of it.
    fn refresh_tag(id: usize, spelling: usize) -> String {
        match spelling % 3 {
            0 => format!(r#"<meta http-equiv="refresh" content="0; url=/r{id}">"#),
            1 => format!("<META HTTP-EQUIV=Refresh CONTENT='0; url=/r{id}'>"),
            _ => format!(r#"<meta content="0; url=/r{id}" http-equiv="refresh"/>"#),
        }
    }

    /// Whether `text` holds a start tag of something `refreshes_as_written`
    /// does not model, where it may leave out a refresh the tree holds: its
    /// documentation lists them. Read loosely, as text, so a `<svg` in a
    /// comment counts too; that only lets more documents leave one out.
    fn unmodelled(text: &str) -> bool {
        let text = text.to_ascii_lowercase();
        ["<svg", "<math", "<frameset"]
            .iter()
            .any(|tag| text.contains(tag))
    }

    /// How the middleware's two readers disagree with a browser running
    /// JavaScript about a document.
    #[derive(Debug, Default)]
    struct Disagreement {
        /// The contents only `refreshes_as_written` reports.
        over: Vec<String>,
        /// The contents only the browser fires, counted only in a document
        /// that is not [`unmodelled`].
        under: Vec<String>,
        /// What `refreshes_in` selects from the browser's tree, when that is
        /// not what the browser fires: the tree walk reading a template's
        /// contents, or leaving out what is not in one.
        selected: Option<Vec<Option<String>>>,
    }

    /// How `refreshes_as_written`, and `refreshes_in` over the same tree,
    /// disagree about `text` with a browser running JavaScript, if they do in
    /// a way the middleware does not accept.
    fn disagreement(text: &str) -> Option<Disagreement> {
        let written = refreshes_as_written(text);
        let doc = parsed_with_scripting_on(text);
        let browser = refreshes_a_browser_fires(&doc);
        let only_in = |these: &[Option<String>], those: &[Option<String>]| -> Vec<String> {
            these
                .iter()
                .filter(|content| !those.contains(content))
                .map(|content| content.clone().unwrap_or_default())
                .collect()
        };
        let selected = refreshes_in(&doc);
        // Compared as sets of contents with their repeats: the browser's list
        // is in the order the parser created the tags, and a tag the parser
        // moved is elsewhere in tree order.
        let sorted = |contents: &[Option<String>]| {
            let mut contents = contents.to_vec();
            contents.sort();
            contents
        };
        let differs = sorted(&selected) != sorted(&browser);
        let found = Disagreement {
            over: only_in(&written, &browser),
            under: if unmodelled(text) {
                Vec::new()
            } else {
                only_in(&browser, &written)
            },
            selected: differs.then_some(selected),
        };
        (!found.over.is_empty() || !found.under.is_empty() || found.selected.is_some())
            .then_some(found)
    }

    /// `pieces` with every piece removed that the disagreement does not need,
    /// one at a time and from the end, until none can be.
    fn shrunk(mut pieces: Vec<String>) -> Vec<String> {
        loop {
            let before = pieces.len();
            for at in (0..pieces.len()).rev() {
                let mut fewer = pieces.clone();
                fewer.remove(at);
                if disagreement(&fewer.concat()).is_some() {
                    pieces = fewer;
                }
            }
            if pieces.len() == before {
                return pieces;
            }
        }
    }

    /// Proves `refreshes_as_written` reports no refresh a browser running
    /// JavaScript does not fire, and, in a document without `<svg>`, `<math>`
    /// or `<frameset>`, every refresh it does, and that `refreshes_in` selects
    /// from that browser's tree exactly what it fires, over generated tag
    /// soup.
    ///
    /// The pass models where the tree builder switches the tokenizer into raw
    /// text and which `<template>` elements are open, and a model drifts in
    /// the modes nobody wrote a case for. So the documents here mix refresh
    /// tags, inside and outside `<noscript>` and `<template>`, with the pieces
    /// in [`SOUP`] at random, from a fixed seed, and each is read by the pass
    /// and, parsed with scripting on, by the browser's rule, which leaves out
    /// what a template holds. A refresh the pass reports and the browser does
    /// not fire can be followed out of a `<noscript>` or a `<template>`, since
    /// the middleware matches by `content`; one the browser fires and the pass
    /// does not is left unfollowed, which the pass accepts only where its
    /// documentation says it does not model the tree. The two passes once
    /// agreed with each other and both followed a refresh inside a template,
    /// which is why the answer is the browser's and not either pass's. A
    /// failure prints how many documents disagree and the shortest, cut down
    /// to the pieces the disagreement needs.
    ///
    /// Its first runs found three refreshes the pass reported and the tree did
    /// not hold as elements: one after `<frameset>`, which the tree builder
    /// ignores; one after the first `>` of a CDATA section in `MathML`, which
    /// it holds as text; and one after `<math><noembed><br/><iframe></noembed>`,
    /// where the `<br/>` ends the `MathML` and the `<iframe>` holds the rest as
    /// text while the pass was still in the `<noembed>`.
    #[test]
    fn refreshes_as_written_agrees_with_a_scripting_on_parse() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut below = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % u64::try_from(bound).unwrap_or(u64::MAX)).unwrap_or(0)
        };
        let mut failures = Vec::new();
        for _ in 0..12_000 {
            let mut pieces = Vec::new();
            let mut id = 0;
            for _ in 0..=below(24) {
                if below(4) == 0 {
                    id += 1;
                    pieces.push(refresh_tag(id, below(3)));
                } else {
                    pieces.push(SOUP[below(SOUP.len())].to_owned());
                }
            }
            if disagreement(&pieces.concat()).is_some() {
                failures.push(pieces);
            }
        }
        let count = failures.len();
        if let Some(shortest) = failures
            .into_iter()
            .min_by_key(|pieces| pieces.concat().len())
        {
            let document = shrunk(shortest).concat();
            let Disagreement {
                over,
                under,
                selected,
            } = disagreement(&document).unwrap_or_default();
            panic!(
                "{count} generated documents are read differently by the middleware and a \
                 browser running JavaScript; the shortest, cut down: {document:?}. Only \
                 refreshes_as_written reports {over:?}; only the browser fires {under:?}; \
                 refreshes_in selects {selected:?} from the browser's tree where that differs \
                 from what it fires"
            );
        }
    }

    /// Spellings of a refresh tag the scan must not miss, and of tags it may
    /// pass over: the value quoted either way or not at all, in any case,
    /// with spaces around the `=` and inside the quotes, spelt with a
    /// character reference, and a NUL in the value, which the tokenizer makes
    /// U+FFFD and no refresh.
    const SPELLINGS: &[&str] = &[
        r#"<meta http-equiv="refresh" content="0; url=/r">"#,
        "<META HTTP-EQUIV=REFRESH CONTENT='0; url=/r'>",
        "<meta\thttp-equiv \n=\x0c ' Refresh\u{a0}' content=0;url=/r>",
        "<meta http-equiv=&#114;efresh content=0;url=/r>",
        "<meta http-equiv='re&#x66;resh' content='0;url=/r'>",
        "<meta http-equiv=refresh/ content=0;url=/r>",
        "<meta http-equiv=refresh>",
        "<meta http-equiv=\"refresh\0\" content=0;url=/r>",
        "<meta http-equiv content=refresh>",
        "<meta http-equiv=\"content-type\" content=\"text/html\">",
        "<meta http-equivx=refresh content=0;url=/r>",
        "<meta http-equiv='x' http-equiv=refresh content=0;url=/r>",
        "<meta http-equiv=\"refresh",
    ];

    /// Proves the scan reads a page of hostile `http-equiv`s in time linear
    /// in its length: each unquoted value had been read to its end from
    /// every place the name was written, so a few megabytes of
    /// `http-equiv=` held a thread for tens of minutes. A count of the
    /// bytes the pointers read stands in for the clock.
    /// Proves the tree's refreshes are matched to those written outside
    /// `<noscript>` in a number of comparisons linear in the two: a page of
    /// refreshes in `<noscript>` beside as many written ones had cost their
    /// product, tens of seconds on the runtime's worker for a few megabytes.
    #[test]
    fn refreshes_are_matched_in_linear_comparisons() {
        #[derive(Debug)]
        struct Counted<'a>(u32, &'a Cell<usize>);
        impl PartialEq for Counted<'_> {
            fn eq(&self, other: &Self) -> bool {
                self.1.set(self.1.get() + 1);
                self.0 == other.0
            }
        }
        impl Eq for Counted<'_> {}
        impl std::hash::Hash for Counted<'_> {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.0.hash(state);
            }
        }
        const N: u32 = 2_000;
        let compared = Cell::new(0);
        // The tree's: N in `<noscript>` (never written) and then the written
        // ones; written: those alone.
        let tree = (0..N)
            .chain(N..2 * N)
            .map(|n| Counted(n, &compared))
            .collect();
        let written = (N..2 * N).map(|n| Counted(n, &compared)).collect();
        let found = first_written(tree, written);
        assert_eq!(found.map(|found| found.0), Some(N));
        let most = 4 * 2 * usize::try_from(N).unwrap_or(usize::MAX);
        assert!(
            compared.get() <= most,
            "{} comparisons for {N} refreshes",
            compared.get()
        );
    }

    #[test]
    fn a_page_of_names_is_scanned_once() {
        // Small enough that a scan reading the rest of the page from each
        // place fails the count, not the clock.
        let page = "http-equiv=".repeat(2_000);
        let mut reads = 0_usize;
        {
            let mut next = Next::new(|byte| {
                reads += 1;
                byte == b'>'
            });
            let mut at = 0;
            while at < page.len() {
                let _ = next.after(page.as_bytes(), at);
                at += "http-equiv=".len();
            }
        }
        assert!(reads <= page.len(), "{reads} reads of {} bytes", page.len());
        // Its values run past the longest a refresh is read for, so the
        // scan says it may hold one and the parse decides.
        assert!(may_refresh(&page));
        let short = "http-equiv=x ".repeat(200_000);
        assert!(!may_refresh(&short));
        assert!(may_refresh(&format!("{short}<meta http-equiv=refresh>")));
    }

    /// Proves the scan never rules out a page whose tree holds a refresh tag,
    /// on the spellings above, alone and inside generated tag soup, and does
    /// rule out a page with no `http-equiv` that could name one, so such a
    /// page is not parsed.
    #[test]
    fn the_scan_never_rules_out_a_refresh_the_tree_holds() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut below = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % u64::try_from(bound).unwrap_or(u64::MAX)).unwrap_or(0)
        };
        let mut documents: Vec<String> = SPELLINGS.iter().map(|&tag| tag.to_owned()).collect();
        for _ in 0..4_000 {
            let mut document = String::new();
            for _ in 0..=below(16) {
                if below(4) == 0 {
                    document.push_str(SPELLINGS[below(SPELLINGS.len())]);
                } else {
                    document.push_str(SOUP[below(SOUP.len())]);
                }
            }
            documents.push(document);
        }
        let missed: Vec<&String> = documents
            .iter()
            .filter(|document| !refreshes_in(&markup::parse_html(document)).is_empty())
            .filter(|document| !may_refresh(document))
            .collect();
        assert!(
            missed.is_empty(),
            "the scan rules out {} documents whose tree holds a refresh; the shortest: {:?}",
            missed.len(),
            missed.iter().min_by_key(|document| document.len())
        );
        for ruled_out in [
            "<html><head><title>No refresh</title></head><body><p>x</p></body></html>",
            r#"<meta http-equiv="content-type" content="text/html; charset=utf-8">"#,
            "<meta http-equiv=refresh\0 content=0;url=/r>",
            "<p>http-equiv</p>",
        ] {
            assert!(!may_refresh(ruled_out), "{ruled_out}");
        }
    }
}
