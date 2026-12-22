//! Autodiscovery: the syndication feeds a page advertises about itself,
//! and which of its links lead to its articles.
//!
//! # Feeds
//!
//! A site that publishes a feed says so in its `<head>`, in the convention
//! every feed reader relies on:
//!
//! ```html
//! <link rel="alternate" type="application/rss+xml" href="/feed.xml">
//! ```
//!
//! [`feeds`] reads those tags and returns where they point, resolved
//! against the page's base: its URL, or its `<base href>` when it declares
//! one, as a browser resolves them. It is the first step of learning what a
//! domain publishes: a feed is a cleaner source of its articles than any
//! guess at its layout.
//!
//! # Bounds
//!
//! The page is untrusted. Only the first [`MAX_BYTES`] of the text are
//! read (feed links live in the `<head>`), the parse is the crate's guarded
//! one, which refuses a document that nests or costs too much, and at most
//! [`MAX_FEEDS`] URLs are returned. A page that is not HTML, is cut off, or
//! is a flood of `<link>` tags yields what it yields, never a panic.
//!
//! # Article links
//!
//! A site's articles are told from its navigation by two signs a crawl
//! that wants articles first can read before fetching: the link's address
//! ([`article_like`]: a date, an `/articles/<id>`, a numeric or opaque id,
//! a long slug) and where on the page it sits ([`in_navigation`]: the
//! header, the nav, the footer). The address also says which section an
//! article is filed under ([`section_of`]), so a sample can take a few of
//! each, and whether it is a live blog's ([`live_segment`]: one address
//! streaming many posts, not one story). None of them fetches anything.

use ::url::Url;

use crate::markup::{self, MAX_NESTING};
use crate::nesting;

/// The most feed URLs [`feeds`] returns: far more than a site advertises,
/// few enough that a `<link>` flood costs nothing.
pub const MAX_FEEDS: usize = 50;

/// The most bytes of a page [`feeds`] reads; the rest is ignored.
pub const MAX_BYTES: usize = 1 << 20;

/// The media types that name a feed outright.
const FEED_TYPES: &[&str] = &[
    "application/rss+xml",
    "application/atom+xml",
    "application/feed+json",
];

/// The feeds `html`, the page fetched from `page`, advertises with
/// `<link rel="alternate">`, as absolute URLs resolved against the page's
/// base (`page`, or the page's own `<base href>`), in page order, each once, at most
/// [`MAX_FEEDS`].
///
/// A link counts when its `rel` includes `alternate` and its `type` is RSS,
/// Atom or JSON Feed (`application/feed+json`); `application/json`, which
/// early JSON Feed publishers used, counts only when the `href` names a
/// feed. A link whose `href` does not resolve to an `http` or `https` URL
/// is skipped.
///
/// This parses `html` itself, so a caller on an async worker runs it off the
/// worker, as it would [`Response::links`](crate::response::Response::links).
#[must_use]
pub fn feeds(html: &str, page: &Url) -> Vec<Url> {
    let Ok(doc) = nesting::guarded(prefix(html, MAX_BYTES), MAX_NESTING) else {
        return Vec::new();
    };
    feeds_in(&doc, page)
}

/// The feeds `doc`, the page fetched from `page`, advertises, as [`feeds`]
/// returns them — for a caller that has already parsed the page once,
/// through the crawl's guarded reader ([`Response::read_document`]), so a
/// page is not parsed twice.
///
/// [`Response::read_document`]: crate::response::Response::read_document
#[must_use]
pub fn feeds_in(doc: &scraper::Html, page: &Url) -> Vec<Url> {
    let base = markup::base(doc, page);
    let mut found: Vec<Url> = Vec::new();
    for element in markup::page_nodes(doc).filter_map(scraper::ElementRef::wrap) {
        if found.len() >= MAX_FEEDS {
            break;
        }
        let tag = element.value();
        if tag.name() != "link" || !is_feed(tag) {
            continue;
        }
        let Some(url) = tag
            .attr("href")
            .and_then(|href| crate::host::join(&base, href.trim()).ok())
        else {
            continue;
        };
        if matches!(url.scheme(), "http" | "https") && !found.contains(&url) {
            found.push(url);
        }
    }
    found
}

/// Whether the `<link>` is an alternate of the page that is a feed.
fn is_feed(tag: &scraper::node::Element) -> bool {
    let alternate = tag.attr("rel").is_some_and(|rel| {
        rel.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("alternate"))
    });
    if !alternate {
        return false;
    }
    let media = tag
        .attr("type")
        .and_then(|kind| kind.split(';').next())
        .map_or_else(String::new, |kind| kind.trim().to_ascii_lowercase());
    FEED_TYPES.contains(&media.as_str())
        || (media == "application/json"
            && tag
                .attr("href")
                .is_some_and(|href| href.to_ascii_lowercase().contains("feed")))
}

/// The first `max` bytes of `text`, cut at a character boundary.
fn prefix(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The fewest digits a numeric id in an article's address has: a year
/// (`/election/2026`) is no id.
pub const MIN_ID_DIGITS: usize = 5;

/// The fewest characters an opaque id (`c0jq1x2y3zzo`) has.
pub const MIN_OPAQUE_ID: usize = 8;

/// The fewest hyphenated words a slug has to read as a story's headline
/// (`quake-hits-the-coast-overnight`) rather than a section's name
/// (`crime-and-justice`, `president-donald-trump-47`).
pub const MIN_SLUG_WORDS: usize = 5;

/// The path segments that name an article and are followed by its id
/// (`/news/articles/c0jq1x2y3zzo`, `/travel/article/20261104-…`).
pub const ARTICLE_WORDS: &[&str] = &["article", "articles", "story", "stories"];

/// Whether `url`'s address reads like an article's rather than a section,
/// a listing or an account page: its path holds a date (`/2026/11/04/`,
/// `/2026/11/`, `20261104-…`, `2026-11-04`), an article word followed by
/// an id (`/articles/<id>`), a numeric id of at least [`MIN_ID_DIGITS`]
/// digits, an opaque id of letters and digits at least [`MIN_OPAQUE_ID`]
/// long, or a slug of at least [`MIN_SLUG_WORDS`] words. A trailing
/// `index.html` reads as the directory it is in. The home page is none.
///
/// A guess from the address alone, for ordering what to fetch: a page is
/// an article by what it holds, not by this.
#[must_use]
pub fn article_like(url: &Url) -> bool {
    let mut segments: Vec<&str> = url
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments
        .last()
        .is_some_and(|last| last.eq_ignore_ascii_case("index.html"))
    {
        segments.pop();
    }
    if segments.is_empty() {
        return false;
    }
    let dated_path = segments.windows(2).any(|pair| {
        is_year(pair[0])
            && pair[1].len() <= 2
            && pair[1].parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))
    });
    let after_word = segments
        .windows(2)
        .any(|pair| ARTICLE_WORDS.contains(&pair[0].to_ascii_lowercase().as_str()));
    dated_path
        || after_word
        || segments.iter().any(|segment| {
            let stem = segment.trim_end_matches(".html").trim_end_matches(".htm");
            dated_segment(stem) || has_id(stem) || is_opaque_id(stem) || is_long_slug(stem)
        })
}

/// The section an article's address files it under: the first segment of
/// its path, its last aside, that names something (a letter in it) and is
/// no date and no article word (`articles`), as written
/// (`/2026/11/05/politics/<slug>` is `politics`'s, `/sport/football/articles/<id>`
/// `sport`'s); `None` when none does (`/2026/11/05/<slug>`, `/story-12345`).
///
/// What a crawl spreading its article sample across a site's sections
/// files each article-like address under.
#[must_use]
pub fn section_of(url: &Url) -> Option<&str> {
    let segments: Vec<&str> = url
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let (_, before) = segments.split_last()?;
    before.iter().copied().find(|segment| {
        segment.bytes().any(|byte| byte.is_ascii_alphabetic())
            && !ARTICLE_WORDS.contains(&segment.to_ascii_lowercase().as_str())
            && !dated_segment(segment)
    })
}

/// The path segments a live blog is filed under: one address streaming
/// many posts (`/sport/football/live/<id>`, `/politics/live-news/<slug>`).
pub const LIVE_WORDS: &[&str] = &[
    "live",
    "live-news",
    "live-updates",
    "live-blog",
    "liveblog",
    "live-coverage",
];

/// The segment of `url`'s path, its last aside, that files it as a live
/// blog ([`LIVE_WORDS`], any case); `None` for any other address, a
/// section of live pages (`/live`) among them.
#[must_use]
pub fn live_segment(url: &Url) -> Option<&str> {
    let segments: Vec<&str> = url
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let (_, before) = segments.split_last()?;
    before
        .iter()
        .copied()
        .find(|segment| LIVE_WORDS.contains(&segment.to_ascii_lowercase().as_str()))
}

/// Whether `segment`, a path segment, names live coverage: one of
/// [`LIVE_WORDS`], or a name with `live` among its hyphenated words
/// (`/watch-live-news`), any case. A live page streams posts; it is no
/// section to follow and no article.
#[must_use]
pub fn is_live_name(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    LIVE_WORDS.contains(&lower.as_str()) || lower.split('-').any(|word| word == "live")
}

/// Whether `segment` is a year of this era (`1990`..`2099`).
fn is_year(segment: &str) -> bool {
    segment.len() == 4
        && segment
            .parse::<u16>()
            .is_ok_and(|year| (1990..=2099).contains(&year))
}

/// Whether `segment` starts with or holds a date: `20261104-…` or
/// `2026-11-04`.
fn dated_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let compact = bytes.len() >= 8
        && bytes[..8].iter().all(u8::is_ascii_digit)
        && is_year(&segment[..4])
        && bytes.get(8).is_none_or(|next| !next.is_ascii_digit());
    let dashed = segment.char_indices().any(|(at, _)| {
        segment.get(at..at + 10).is_some_and(|part| {
            let b = part.as_bytes();
            is_year(&part[..4])
                && b[4] == b'-'
                && b[7] == b'-'
                && b[5..7].iter().chain(&b[8..10]).all(u8::is_ascii_digit)
        })
    });
    compact || dashed
}

/// Whether `segment` is, or ends in, a numeric id of at least
/// [`MIN_ID_DIGITS`] digits (`12345678`, `story-12345678`).
fn has_id(segment: &str) -> bool {
    let tail = segment.rsplit(['-', '_']).next().unwrap_or(segment);
    tail.len() >= MIN_ID_DIGITS && tail.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether `segment` is an opaque id: letters and digits, no separator, at
/// least [`MIN_OPAQUE_ID`] long, with two digits or more and a letter.
fn is_opaque_id(segment: &str) -> bool {
    let digits = segment.bytes().filter(u8::is_ascii_digit).count();
    segment.len() >= MIN_OPAQUE_ID
        && segment.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && digits >= 2
        && digits < segment.len()
}

/// Whether `segment` is a slug of at least [`MIN_SLUG_WORDS`] words.
fn is_long_slug(segment: &str) -> bool {
    segment
        .split(['-', '_'])
        .filter(|word| !word.is_empty())
        .count()
        >= MIN_SLUG_WORDS
}

/// The ARIA landmark roles of a page's chrome, with the tag each stands
/// for.
const NAVIGATION_ROLES: &[(&str, &str)] = &[
    ("banner", "header"),
    ("navigation", "nav"),
    ("contentinfo", "footer"),
];

/// The elements a story is written in: a `<header>` or `<footer>` inside
/// one is the story's own, not the page's chrome.
const CONTENT_TAGS: &[&str] = &["article", "main"];

/// Whether `element` sits in the page's chrome: inside a `<nav>`, or a
/// `<header>` or `<footer>` that is the page's own (not one inside an
/// `<article>` or `<main>`), each by tag or by ARIA landmark role
/// (`navigation`, `banner`, `contentinfo`). A link there leads to the
/// site's sections and pages, not to the stories the page lists; one in
/// the page's content may.
#[must_use]
pub fn in_navigation(element: scraper::ElementRef<'_>) -> bool {
    let mut chrome = false;
    for ancestor in element.ancestors().filter_map(scraper::ElementRef::wrap) {
        let tag = ancestor.value();
        let role = tag.attr("role").and_then(|role| {
            NAVIGATION_ROLES
                .iter()
                .find(|(landmark, _)| role.eq_ignore_ascii_case(landmark))
                .map(|(_, as_tag)| *as_tag)
        });
        match role.unwrap_or(tag.name()) {
            "nav" => return true,
            "header" | "footer" => chrome = true,
            name if CONTENT_TAGS.contains(&name) => return false,
            _ => {}
        }
    }
    chrome
}
