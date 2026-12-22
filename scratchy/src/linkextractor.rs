//! Link extraction: which links on a page a crawl should care about.
//!
//! # Why this module exists
//!
//! [`Response::links`](crate::response::Response::links) answers one
//! question only, "every `<a href>` on this page", and a real crawl almost
//! never wants that. A crawl of a shop wants `/product/1234` but not
//! `/product/1234?sort=price`, which is the same page again; a crawl of one
//! section wants the links inside `<div id="content">` but not the hundred
//! in the site navigation that appear on every page; a crawl of one site
//! wants to skip the outbound links to social networks.
//!
//! Without somewhere to put those rules, every spider writes them into its
//! own `parse`, and each copy gets a different subset right. The rules that
//! were already central — resolving against `<base href>`, refusing schemes
//! the downloader cannot fetch, dropping fragments — are the ones the copies
//! forget first, because they are invisible until a crawl misbehaves.
//!
//! So the rules live here, in one configurable value a spider builds once
//! and applies to every page. It is modelled on [Scrapy's link
//! extractor](https://docs.scrapy.org/en/latest/topics/link-extractors.html)
//! and uses the same vocabulary, so a reader who knows Scrapy can predict
//! what each knob does.
//!
//! # What it does not do
//!
//! It extracts and filters; it does not schedule. Turning a [`Link`] into a
//! request is the caller's job, and the offsite and depth middlewares still
//! apply their own policy afterwards. That separation is deliberate: an
//! extractor with no crawl attached is testable on a string of HTML, which
//! is what the tests at the bottom of this file do.
//!
//! # The order the rules apply in
//!
//! Order matters, because a filter that runs too early sees a different URL
//! from the one the crawl will fetch:
//!
//! 1. The candidate elements are found (`tags` × `attrs`), in document
//!    order, optionally narrowed to the regions matching `restrict_css`.
//! 2. Each attribute value is resolved against the document's base, and its
//!    fragment is removed: `page#a` and `page#b` are one download.
//! 3. Schemes the downloader cannot speak are dropped.
//! 4. The URL is canonicalised, if `canonicalize` is on.
//! 5. `allow` and `deny` are applied to the result. They see the final URL,
//!    the one a request would be made for, so a pattern written against
//!    what the crawl logs actually matches. Which hosts a crawl goes to is
//!    not the extractor's to say: the spider's allowed domains decide that
//!    for every link alike (the offsite middleware, `crate::host`).
//! 6. Duplicates are dropped, if `unique` is on, keeping the first, but a
//!    copy outside every `<template>` wins over one a template holds: a link
//!    a template holds is still extracted, as Scrapy's extractor extracts
//!    it, yet a page linking a URL in its own markup links it with that
//!    anchor's text and `rel`, not with its script's copy.
//!
//! # Read next
//!
//! `response.rs` for `base_in` and `links_in`, `host.rs` for the domain and
//! scheme rules this module reuses rather than restates, `canonical.rs` for
//! the canonical form it shares with the request fingerprint, and
//! `selector.rs` for the CSS helpers.

use std::collections::HashSet;

use regex::Regex;
use scraper::Html;
use url::Url;

use crate::canonical;
use crate::error::{Error, Result};
use crate::extract::is_template_content;
use crate::host;
use crate::response::Response;
use crate::selector::{ElementRef, Selector, css};

/// One link found on a page.
///
/// # Why this is not just a `Url`
///
/// A rule-based crawl decides what to do with a link from more than its
/// address. The anchor text is how a spider tells "Next page" from "Terms of
/// service" when both are `/page/2`-shaped, and it is usually the only label
/// the item being scraped will ever have. `rel="nofollow"` is the site
/// asking not to be crawled through that link. The fragment is the part that
/// had to be removed to make the URL a unique download, but it is also how a
/// single-page document names its sections, so it is kept rather than thrown
/// away.
///
/// Returning only the URL means every caller that needs one of those has to
/// parse the page a second time to find the element it came from.
///
/// `Debug` is written by hand below, so the URL is shown without a user name
/// and password, which a link written on a page, or resolved against a page
/// that was fetched signed in, can carry.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    /// The absolute URL, with the fragment removed, ready to request.
    pub url: Url,
    /// The element's text, with surrounding whitespace trimmed, and without
    /// what a `<template>` inside it holds, which a browser does not show.
    /// At most [`MAX_LINK_TEXT_BYTES`] long.
    ///
    /// Empty for an element that has no text, such as `<area>` or an anchor
    /// wrapping only an image.
    pub text: String,
    /// The fragment that was stripped from `url`, without its `#`.
    ///
    /// Empty when the reference had none.
    pub fragment: String,
    /// Whether the element carried `rel="nofollow"`.
    ///
    /// Recorded rather than acted on: whether to honour it is a crawl
    /// policy, and this type is not the place that decides policy.
    pub nofollow: bool,
}

/// The most of an element's text a [`Link`] keeps, in bytes.
///
/// An element's text is its whole subtree's, and links nest: `<a>` is not a
/// breakout tag inside `<svg>`, so 500 nested anchors around 1 MB of text,
/// one 1 MB page, gave 500 links of 1 MB text each, 500 MB, and `RuleSpider`
/// wrote each into its request's meta, and so into the queue. No link text a
/// person reads is this long; what is past it is cut, at a character
/// boundary.
pub const MAX_LINK_TEXT_BYTES: usize = 1024;

/// An element's text as a [`Link`] holds it: its text nodes, outside any
/// `<template>`, trimmed, and at most [`MAX_LINK_TEXT_BYTES`] of it. The walk
/// stops once that much is read, so the cost of a long text is paid once and
/// not once per anchor around it.
#[must_use]
pub fn link_text(element: scraper::ElementRef<'_>) -> String {
    let mut text = String::new();
    for node in crate::markup::subtree_nodes(element) {
        let Some(fragment) = node.value().as_text() else {
            continue;
        };
        let fragment: &str = if text.is_empty() {
            fragment.trim_start()
        } else {
            fragment
        };
        let room = MAX_LINK_TEXT_BYTES - text.len();
        if fragment.len() >= room {
            let mut end = room;
            while !fragment.is_char_boundary(end) {
                end -= 1;
            }
            text.push_str(&fragment[..end]);
            break;
        }
        text.push_str(fragment);
    }
    let end = text.trim_end().len();
    text.truncate(end);
    text
}

/// Prints every field as a derived `Debug` would, with the URL shown through
/// `RedactedUrl`, without its user name and password. It used to be derived.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("url", &crate::request::RedactedUrl(&self.url))
            .field("text", &self.text)
            .field("fragment", &self.fragment)
            .field("nofollow", &self.nofollow)
            .finish()
    }
}

/// Extracts the links a crawl cares about from a page.
///
/// # Why a builder
///
/// Every field has a sensible default, and a typical use sets one or two of
/// them. A constructor taking nine arguments would make each call site an
/// unreadable row of empty vectors and bare `true`/`false`, so each setting
/// is its own named method. The methods take `self` by value and return it,
/// which is what lets them be chained.
///
/// The ones that compile something — a regular expression, a CSS selector, a
/// tag name — return [`Result`], so a typo is reported once, where the
/// extractor is built, rather than silently matching nothing on every page
/// of a crawl. `?` chains them exactly as it would any other fallible call.
///
/// ```
/// use scratchy::prelude::*;
///
/// # fn demo(response: &scratchy::response::Response) -> scratchy::Result<()> {
/// let extractor = LinkExtractor::new()
///     .allow([r"/product/\d+"])?
///     .deny([r"/product/\d+/reviews"])?
///     .restrict_css(["div#catalogue"])?
///     .canonicalize(true);
///
/// for link in extractor.extract(response) {
///     println!("{} -> {}", link.text, link.url);
/// }
/// # Ok(())
/// # }
/// ```
///
/// # Defaults
///
/// An extractor straight from [`LinkExtractor::new`] reads `href` from `<a>`
/// and `<area>`, filters nothing, and de-duplicates. Those are Scrapy's
/// defaults, and they are what makes the no-argument form useful on its own.
#[derive(Debug, Clone)]
pub struct LinkExtractor {
    /// Patterns a URL must match one of. Empty means "no restriction", which
    /// is not the same as "match nothing"; see [`LinkExtractor::allow`].
    allow: Vec<Regex>,
    /// Patterns a URL must match none of.
    deny: Vec<Regex>,
    /// Regions of the page to look in. Empty means the whole document.
    ///
    /// Compiled once here rather than per page: a selector parse per page of
    /// a broad crawl is work repeated for an answer that cannot change.
    restrict_css: Vec<Selector>,
    /// Element names that may carry a link.
    tags: Vec<String>,
    /// Attribute names read from those elements.
    attrs: Vec<String>,
    /// Whether to normalise the URL before filtering and de-duplicating.
    canonicalize: bool,
    /// Whether to drop repeats, keeping the first occurrence.
    unique: bool,
}

impl Default for LinkExtractor {
    /// Scrapy's defaults: `href` on `<a>` and `<area>`, nothing filtered,
    /// duplicates dropped, URLs left as the page wrote them.
    ///
    /// `unique` defaults to `true` because a page that links the same target
    /// from a heading and a "read more" button below it is the normal case,
    /// not the exception, and a caller who forgot to ask for de-duplication
    /// would schedule both.
    ///
    /// `canonicalize` defaults to `false` because rewriting a URL can change
    /// what it means: a server is free to treat `?b=2&a=1` as a different
    /// resource from `?a=1&b=2`, and a crawl should not assume otherwise
    /// unless it was asked to.
    fn default() -> Self {
        Self {
            allow: Vec::new(),
            deny: Vec::new(),
            restrict_css: Vec::new(),
            tags: vec!["a".to_owned(), "area".to_owned()],
            attrs: vec!["href".to_owned()],
            canonicalize: false,
            unique: true,
        }
    }
}

impl LinkExtractor {
    /// An extractor with the defaults described on [`LinkExtractor`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps only URLs matching at least one of these regular expressions.
    ///
    /// # Why an empty list is "everything", not "nothing"
    ///
    /// An extractor that was never given a pattern must not drop every link,
    /// because the no-argument extractor is the useful default. So an empty
    /// `allow` imposes no restriction, and clearing it with `allow([])`
    /// restores that. `deny` is the way to exclude.
    ///
    /// The patterns are matched anywhere in the absolute URL, not anchored
    /// to it: `r"/product/\d+"` matches `https://example.com/shop/product/12`.
    /// Anchor with `^` and `$` when that matters.
    ///
    /// # Errors
    ///
    /// Fails on a pattern the `regex` crate cannot compile, reported as
    /// [`Error::Regex`].
    pub fn allow<I, S>(mut self, patterns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.allow = compile(patterns)?;
        Ok(self)
    }

    /// Drops URLs matching any of these regular expressions.
    ///
    /// `deny` beats [`LinkExtractor::allow`]: a URL matching both is
    /// dropped. That is the order that makes "everything under `/docs/`
    /// except the printable copies" expressible, which is the common shape.
    ///
    /// # Errors
    ///
    /// Fails on a pattern that does not compile, as [`Error::Regex`].
    pub fn deny<I, S>(mut self, patterns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.deny = compile(patterns)?;
        Ok(self)
    }

    /// Looks for links only inside the regions matching these CSS selectors.
    ///
    /// # Why this is worth having
    ///
    /// Site navigation, breadcrumbs and footers repeat the same links on
    /// every page. They are not wrong, they are just noise: the scheduler
    /// de-duplicates them eventually, but only after each one has been
    /// resolved, filtered and fingerprinted, on every page of the crawl.
    /// Restricting to the region that holds the real content is the cheapest
    /// way to not generate them in the first place.
    ///
    /// A region's own element counts as inside it, so
    /// `restrict_css(["a.next"])` selects that anchor rather than looking for
    /// anchors nested within it, which there would never be.
    ///
    /// An empty list searches the whole document.
    ///
    /// # Errors
    ///
    /// Fails on a selector that does not parse, as [`Error::Selector`].
    pub fn restrict_css<I, S>(mut self, selectors: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.restrict_css = selectors
            .into_iter()
            .map(|selector| css(selector.as_ref()))
            .collect::<Result<Vec<_>>>()?;
        Ok(self)
    }

    /// Sets the element names that may carry a link.
    ///
    /// Defaults to `a` and `area`, the two elements HTML gives a plain
    /// `href` to. Widen it to reach links that are not navigation — `link`
    /// for a feed, `iframe` for an embed — remembering that each added tag is
    /// another thing the crawl will try to download.
    ///
    /// # Errors
    ///
    /// Fails when a name cannot appear in a selector, as [`Error::Selector`].
    /// Checking here rather than during extraction is what keeps a typo from
    /// turning into a page that silently yields no links at all.
    pub fn tags<I, S>(mut self, tags: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let tags = owned(tags);
        // Compiling and discarding the selector is the check: the extraction
        // path builds the same one, so anything that parses here parses
        // there.
        Self::elements(&tags, &self.attrs)?;
        self.tags = tags;
        Ok(self)
    }

    /// Sets the attribute names read from the matched elements.
    ///
    /// Defaults to `href`. An element carrying several of the named
    /// attributes yields one link per attribute, in the order given here.
    ///
    /// A name is matched the way the markup matches it: without regard to
    /// ASCII case on an HTML element, whose attribute names are
    /// case-insensitive, so `HREF` reads `href`; exactly on the SVG and `MathML`
    /// a page embeds, whose names keep their case, such as `definitionURL`.
    /// Two spellings of one attribute read it once.
    ///
    /// # Errors
    ///
    /// Fails when a name cannot appear in an attribute selector, as
    /// [`Error::Selector`].
    pub fn attrs<I, S>(mut self, attrs: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let attrs = owned(attrs);
        Self::elements(&self.tags, &attrs)?;
        self.attrs = attrs;
        Ok(self)
    }

    /// Whether to normalise each URL before filtering and de-duplicating.
    ///
    /// Normalising sorts the query parameters and drops an empty query, so
    /// `?b=2&a=1` and `?a=1&b=2` become one URL and are fetched once. The
    /// fragment is always removed, canonicalising or not, because two
    /// references differing only in their fragment are one download.
    ///
    /// The canonical form is the one the request fingerprint uses, from one
    /// shared routine, so two URLs this hands back are never one download to
    /// the duplicate filter, and one URL it hands back is never two.
    ///
    /// Off by default: see [`LinkExtractor::default`] for why re-ordering a
    /// query is not always safe.
    #[must_use]
    pub fn canonicalize(mut self, canonicalize: bool) -> Self {
        self.canonicalize = canonicalize;
        self
    }

    /// Whether to drop repeated URLs, keeping the first occurrence outside
    /// every `<template>`, or the first a template holds when there is none
    /// outside.
    ///
    /// On by default. Turn it off when the page's structure is the point —
    /// counting how many times a target is linked, or pairing each link with
    /// the text of the particular anchor it came from.
    #[must_use]
    pub fn unique(mut self, unique: bool) -> Self {
        self.unique = unique;
        self
    }

    /// Extracts the links from `response`, parsing its body.
    ///
    /// Parsing HTML is the expensive part of handling a page, so a caller
    /// that already has the document — almost every spider does, since it is
    /// also scraping the page — should call [`LinkExtractor::extract_in`]
    /// instead and not pay for it twice. This is the same split as
    /// [`Response::links`](crate::response::Response::links) and
    /// [`Response::links_in`](crate::response::Response::links_in).
    ///
    /// Like [`Response::html`](crate::response::Response::html), it parses
    /// whatever it is given, inline and with no guard against a document
    /// built to be slow to parse; a caller facing arbitrary pages should
    /// check [`markup_depth`](crate::response::markup_depth) first.
    #[must_use]
    pub fn extract(&self, response: &Response) -> Vec<Link> {
        self.extract_in(response, &response.html())
    }

    /// [`LinkExtractor::extract`] over an already parsed document.
    ///
    /// The response is still needed: it carries the URL that relative
    /// references resolve against when the document declares no
    /// `<base href>`.
    #[must_use]
    pub fn extract_in(&self, response: &Response, doc: &Html) -> Vec<Link> {
        // `let Ok(Some(..)) = .. else` handles both "the selector did not
        // compile" and "there is nothing to select". The first cannot happen
        // — every setter that can change the selector compiled it already —
        // and the second means the caller asked for no tags or no
        // attributes, for which no links is the right answer.
        let Ok(Some(elements)) = Self::elements(&self.tags, &self.attrs) else {
            return Vec::new();
        };
        // Computed once per page, not per link: finding the `<base>` walks
        // the tree.
        let base = response.base_in(doc);
        // Every link with whether a template holds it, deduplicated below.
        let mut links: Vec<(Link, bool)> = Vec::new();
        // The names as an HTML element's attributes are spelled, computed
        // once per page rather than once per element. See `is_html`.
        let lowered: Vec<String> = self
            .attrs
            .iter()
            .map(|attr| attr.to_ascii_lowercase())
            .collect();
        for element in doc.select(&elements) {
            if !self.within_restricted_region(element) {
                continue;
            }
            let templated = is_template_content(element);
            // Read once per element rather than once per attribute: both are
            // properties of the element, not of the link. A link inside a
            // template is still extracted, but no link's text includes what
            // a template holds: `<a>Read<template>…</template></a>` reads
            // "Read", as a browser shows it.
            let text = link_text(element);
            let text = text.as_str();
            let nofollow = has_nofollow(element);
            // The attribute the selector matched, spelled the way it matched
            // it, so the attribute selected is the attribute read.
            let names = if is_html(element) {
                &lowered
            } else {
                &self.attrs
            };
            for (index, name) in names.iter().enumerate() {
                // `href` and `HREF` name one attribute of an HTML element, so
                // it is read once however many spellings name it: one link per
                // attribute, as `attrs` promises.
                if names[..index].contains(name) {
                    continue;
                }
                let Some(value) = element.value().attr(name) else {
                    continue;
                };
                let Some(link) = self.link_for(&base, value, text, nofollow) else {
                    continue;
                };
                links.push((link, templated));
            }
        }
        if !self.unique {
            return links.into_iter().map(|(link, _)| link).collect();
        }
        Self::unique_links(links)
    }

    /// `links` each URL once, in document order: the first copy outside
    /// every `<template>`, or the first a template holds when no copy is
    /// outside one.
    ///
    /// The first copy alone once won wherever it was: `<template><a
    /// href="/s/1" rel="nofollow">Hidden</a></template>` before the page's
    /// own `<a href="/s/1">Kept</a>` gave one link, "Hidden" and nofollow,
    /// and a rule spider stored that text with the request.
    fn unique_links(links: Vec<(Link, bool)>) -> Vec<Link> {
        // A `HashSet` of the string form gives O(1) duplicate checks while
        // the `Vec` keeps document order, which the set alone would lose.
        let outside: HashSet<String> = links
            .iter()
            .filter(|(_, templated)| !templated)
            .map(|(link, _)| link.url.to_string())
            .collect();
        let mut seen = HashSet::new();
        links
            .into_iter()
            .filter(|(link, templated)| !templated || !outside.contains(link.url.as_str()))
            // `HashSet::insert` returns `false` for a value already present,
            // so this both records and tests in one call.
            .filter(|(link, _)| seen.insert(link.url.to_string()))
            .map(|(link, _)| link)
            .collect()
    }

    /// Resolves one attribute value into a [`Link`], or `None` if any rule
    /// rejects it.
    fn link_for(&self, base: &Url, href: &str, text: &str, nofollow: bool) -> Option<Link> {
        // `ok()?` turns "this reference does not parse" into `None`: a page
        // with one broken href is still a page whose other links are wanted.
        let mut url = host::join(base, href).ok()?;
        // `unwrap_or_default` on `Option<&str>` gives `""`, which is what an
        // absent fragment should read as.
        let fragment = url.fragment().unwrap_or_default().to_owned();
        url.set_fragment(None);
        // Asked before the user's own filters, because a `javascript:` or
        // `mailto:` URL is not something a pattern should have to exclude:
        // the downloader cannot fetch it at all.
        if !host::is_fetchable(&url) {
            return None;
        }
        if self.canonicalize {
            canonical::canonicalize(&mut url);
        }
        if !self.allows(&url) {
            return None;
        }
        Some(Link {
            url,
            text: text.to_owned(),
            fragment,
            nofollow,
        })
    }

    /// Whether the configured pattern rules accept this URL.
    fn allows(&self, url: &Url) -> bool {
        let text = url.as_str();
        // An empty `allow` is no restriction, so the emptiness is tested
        // before the match rather than relying on `any` over nothing.
        if !self.allow.is_empty() && !self.allow.iter().any(|pattern| pattern.is_match(text)) {
            return false;
        }
        !self.deny.iter().any(|pattern| pattern.is_match(text))
    }

    /// Whether `element` lies inside one of the `restrict_css` regions.
    ///
    /// Walks up from the element rather than selecting downwards from each
    /// region. Both find the same elements, but this way the candidates are
    /// produced by one `select` over the whole document, which yields them in
    /// document order no matter how many regions there are or how they
    /// overlap. Selecting per region would concatenate the regions' results
    /// and report a later region's links before an earlier one's.
    fn within_restricted_region(&self, element: ElementRef<'_>) -> bool {
        if self.restrict_css.is_empty() {
            return true;
        }
        let mut current = Some(element);
        while let Some(node) = current {
            if self.restrict_css.iter().any(|region| region.matches(&node)) {
                return true;
            }
            // `ElementRef` dereferences to the underlying tree node, so
            // `parent()` is the tree's. `wrap` returns `None` for a node that
            // is not an element, which ends the walk at the document root.
            current = node.parent().and_then(ElementRef::wrap);
        }
        false
    }

    /// The selector matching every element that could carry a link.
    ///
    /// `Ok(None)` means the configuration selects nothing, because it names
    /// no tags or no attributes. That is distinct from an error and distinct
    /// from a selector that happens to match nothing on a given page, and it
    /// has to be, because a CSS selector list cannot be empty: there is no
    /// selector text that expresses "match no element".
    fn elements(tags: &[String], attrs: &[String]) -> Result<Option<Selector>> {
        if tags.is_empty() || attrs.is_empty() {
            return Ok(None);
        }
        let mut groups = Vec::with_capacity(tags.len() * attrs.len());
        for tag in tags {
            for attr in attrs {
                groups.push(format!("{tag}[{attr}]"));
            }
        }
        css(&groups.join(", ")).map(Some)
    }
}

/// Copies each item of an iterator of string-like values into a `String`.
///
/// The bound is `AsRef<str>` so a caller can pass `["a", "b"]`, a
/// `Vec<String>`, or a slice of either, without the call site converting
/// anything first.
fn owned<I, S>(values: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    values
        .into_iter()
        .map(|value| value.as_ref().to_owned())
        .collect()
}

/// Compiles each pattern, failing on the first that does not.
///
/// Collecting an iterator of `Result` into a `Result<Vec<_>>` stops at the
/// first error and yields it, which is how the whole list is validated in one
/// expression.
fn compile<I, S>(patterns: I) -> Result<Vec<Regex>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    patterns
        .into_iter()
        .map(|pattern| Regex::new(pattern.as_ref()).map_err(|err| Error::Regex(err.to_string())))
        .collect()
}

/// Whether the element's `rel` lists `nofollow`.
///
/// `rel` is a space-separated token list, so `rel="nofollow noopener"` must
/// match while `rel="nofollowers"` must not: a substring search would get the
/// second one wrong. Tokens are compared without regard to ASCII case,
/// because HTML keyword attributes are case-insensitive and `rel="NoFollow"`
/// is markup a crawler meets.
fn has_nofollow(element: ElementRef<'_>) -> bool {
    element.value().attr("rel").is_some_and(|rel| {
        rel.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("nofollow"))
    })
}

/// The namespace the HTML parser puts HTML markup in, as opposed to the SVG
/// and `MathML` a page may embed.
const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// Whether `element` is HTML rather than SVG or `MathML` inside the page.
///
/// # Why the attribute lookup has to ask
///
/// The candidates are found by a selector, `a[href]`, and each link is then
/// read with `attr`. The two must mean the same attribute, and they compare
/// names differently unless told. The parser lower-cases every attribute name
/// of an HTML element, and the selector engine, following CSS, compares the
/// name in an attribute selector without regard to ASCII case there, so
/// `a[HREF]` selects `<a href>`. `attr` compares exactly. Looking up the name
/// as configured therefore read nothing from an element the selector had just
/// matched: `attrs(["HREF"])` passed every check and yielded no link on any
/// page.
///
/// Lower-casing every name is not the answer, because SVG and `MathML` keep
/// case-sensitive names: the parser spells `MathML`'s `definitionURL` that way,
/// and on those elements the selector compares names exactly too, so
/// `[definitionurl]` selects nothing. The lookup asks what the selector asks,
/// one element at a time: an HTML element is read by the lower-cased name, any
/// other by the name as written.
fn is_html(element: ElementRef<'_>) -> bool {
    &*element.value().name.ns == XHTML
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::html_response;
    use crate::request::Request;

    /// The page every test extracts from, at a URL with a directory so that
    /// relative resolution has something to get wrong.
    const PAGE: &str = "https://example.com/dir/page";

    /// Extracts with `extractor` and returns the URLs as strings.
    ///
    /// Comparing strings rather than `Url` values keeps a failure readable:
    /// a mismatched `Vec<Url>` prints as a wall of parsed components, while
    /// this prints the URLs as a person wrote them.
    /// Proves a page cannot make the extractor build more than it sent: a
    /// `<base href>` past `host::MAX_URL_BYTES` is not the base, a reference
    /// that would resolve past it is no link, and a link's text is cut at
    /// `MAX_LINK_TEXT_BYTES` however many anchors nest around it.
    ///
    /// Before, the first page here built 2,000 URLs of 1 MB each, 2 GB, and
    /// the second 300 links of 1 MB text each.
    #[test]
    fn a_page_cannot_make_links_longer_than_it_is() -> Result<()> {
        let long_base = format!("<base href=\"https://h.test/{}/\">", "a".repeat(1 << 20));
        let anchors = (0..2000)
            .map(|n| format!("<a href=?{n}>x</a>"))
            .collect::<Vec<_>>()
            .concat();
        let found = urls(&LinkExtractor::new(), &format!("{long_base}{anchors}"))?;
        assert_eq!(found.len(), 2000, "the links resolve against the page URL");
        assert!(
            found.iter().all(|url| url.len() <= host::MAX_URL_BYTES),
            "no URL is built from the oversized base"
        );

        let near = format!("<base href=\"https://h.test/{}/\">", "b".repeat(6000));
        let body = format!(
            "{near}<a href=\"{}\">x</a><a href=short>y</a>",
            "c".repeat(4000)
        );
        let found = urls(&LinkExtractor::new(), &body)?;
        assert_eq!(
            found.len(),
            1,
            "the reference past the cap is dropped: {}",
            found.len()
        );
        assert!(found[0].ends_with("/short"));

        let text = "é".repeat(1 << 19);
        let nested = format!(
            "<svg>{}{text}</svg>",
            (0..300)
                .map(|n| format!("<a href=/{n}>"))
                .collect::<Vec<_>>()
                .concat()
        );
        let response = html_response(PAGE, &nested)?;
        let links = LinkExtractor::new().extract(&response);
        assert_eq!(links.len(), 300, "every nested anchor is a link");
        assert!(
            links
                .iter()
                .all(|link| link.text.len() <= MAX_LINK_TEXT_BYTES && link.text.starts_with('é')),
            "each link's text is cut at the cap, on a character boundary"
        );
        Ok(())
    }

    fn urls(extractor: &LinkExtractor, body: &str) -> Result<Vec<String>> {
        let response = html_response(PAGE, body)?;
        Ok(extractor
            .extract(&response)
            .into_iter()
            .map(|link| link.url.to_string())
            .collect())
    }

    /// Proves the no-argument extractor reads `href` from both `<a>` and
    /// `<area>`, keeps document order, drops repeats, and returns the
    /// element's trimmed text alongside each URL.
    ///
    /// The text is the half a plain `Vec<Url>` cannot carry, and it is what
    /// a rule-based spider uses to tell one same-shaped link from another.
    #[test]
    fn defaults_read_href_from_anchors_and_areas_in_document_order() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<a href="/b"> beta <b>two</b> </a>
               <map><area href="/a" alt="alpha"></map>
               <a href="/b">again</a>
               <a>no href</a>"#,
        )?;
        let links = LinkExtractor::new().extract(&response);
        let seen: Vec<(&str, &str)> = links
            .iter()
            .map(|link| (link.url.as_str(), link.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            vec![
                ("https://example.com/b", "beta two"),
                ("https://example.com/a", ""),
            ],
            "expected both tags in document order, de-duplicated, with the \
             anchor's trimmed text and an empty text for the void <area>"
        );
        Ok(())
    }

    /// Proves a link's text leaves out what a `<template>` inside it holds,
    /// while a link inside a template is still extracted, with its own text.
    ///
    /// A browser keeps a template's contents out of the page, so
    /// `<a>Read<template>HIDDEN</template> more</a>` shows `Read more`. The
    /// text was read with `inner_text`, which reads every text node below the
    /// element, and came out `ReadHIDDEN more`.
    #[test]
    fn a_links_text_leaves_out_what_a_template_holds() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<a href="/read">Read<template>HIDDEN</template> more</a>
               <template><a href="/row">Row <template>HIDDEN</template></a></template>"#,
        )?;
        let links = LinkExtractor::new().extract(&response);
        let seen: Vec<(&str, &str)> = links
            .iter()
            .map(|link| (link.url.as_str(), link.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            vec![
                ("https://example.com/read", "Read more"),
                ("https://example.com/row", "Row"),
            ],
            "a template's contents are no link's text, and a templated link is still extracted"
        );
        Ok(())
    }

    /// Proves a URL linked both inside a `<template>` and in the page's own
    /// markup is one link, the page's: its text and its `rel`, in its place;
    /// and that with `unique` off both copies are kept.
    ///
    /// Measured before: the templated copy came first and won, so the link
    /// read "Hidden" and nofollow.
    #[test]
    fn a_link_outside_a_template_wins_over_a_templated_copy() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<template><a href="/s/1" rel="nofollow">Hidden</a></template>
               <a href="/s/2">Two</a>
               <a href="/s/1">Kept</a>
               <template><a href="/s/3">Only</a></template>"#,
        )?;
        let links = LinkExtractor::new().extract(&response);
        let seen: Vec<(&str, &str, bool)> = links
            .iter()
            .map(|link| (link.url.as_str(), link.text.as_str(), link.nofollow))
            .collect();
        assert_eq!(
            seen,
            vec![
                ("https://example.com/s/2", "Two", false),
                ("https://example.com/s/1", "Kept", false),
                ("https://example.com/s/3", "Only", false),
            ],
            "the page's own copy wins, and a link only a template holds is kept"
        );
        let all = LinkExtractor::new().unique(false).extract(&response);
        assert_eq!(all.len(), 4, "unique off keeps every copy");
        Ok(())
    }

    /// Proves `allow` and `deny` are matched against the absolute URL, that
    /// an empty `allow` restricts nothing, and that `deny` beats `allow`.
    ///
    /// Matching the relative `href` instead would make every pattern that
    /// names a host useless, and would silently change meaning the moment a
    /// page started writing its links absolutely.
    #[test]
    fn allow_and_deny_match_the_absolute_url() -> Result<()> {
        let body = r#"<a href="/product/12">a</a>
                      <a href="/product/12/reviews">b</a>
                      <a href="/about">c</a>"#;

        assert_eq!(
            urls(&LinkExtractor::new(), body)?.len(),
            3,
            "an extractor with no patterns must not filter anything"
        );
        assert_eq!(
            urls(
                &LinkExtractor::new().allow([r"^https://example\.com/product/"])?,
                body
            )?,
            vec![
                "https://example.com/product/12".to_owned(),
                "https://example.com/product/12/reviews".to_owned(),
            ],
            "allow must be matched against the resolved absolute URL"
        );
        assert_eq!(
            urls(
                &LinkExtractor::new()
                    .allow([r"/product/\d+"])?
                    .deny([r"/reviews$"])?,
                body
            )?,
            vec!["https://example.com/product/12".to_owned()],
            "deny must remove a URL that allow accepted"
        );
        Ok(())
    }

    /// Proves `restrict_css` narrows the search to the named regions, that a
    /// region's own element counts as inside it, and that the result stays
    /// in document order however the selectors were ordered.
    ///
    /// The order is the part worth pinning: collecting each region's links
    /// in turn would report the second region's before the first's, and a
    /// spider that takes the first link as "next page" would then walk the
    /// site backwards.
    #[test]
    fn restrict_css_narrows_to_regions_and_keeps_document_order() -> Result<()> {
        let body = r#"<nav><a href="/nav">nav</a></nav>
                      <div id="first"><a href="/1">one</a></div>
                      <div id="second"><p><a href="/2">two</a></p></div>
                      <a class="next" href="/3">three</a>"#;

        assert_eq!(
            urls(
                &LinkExtractor::new().restrict_css(["div#second", "div#first"])?,
                body
            )?,
            vec![
                "https://example.com/1".to_owned(),
                "https://example.com/2".to_owned(),
            ],
            "links must come out in document order and the navigation must \
             be left out, whatever order the regions were given in"
        );
        assert_eq!(
            urls(&LinkExtractor::new().restrict_css(["a.next"])?, body)?,
            vec!["https://example.com/3".to_owned()],
            "a region that is itself the link must count as inside itself"
        );
        Ok(())
    }

    /// Proves `tags` and `attrs` decide what carries a link: a non-default
    /// element, an attribute that is not `href`, several attributes on one
    /// element in the order they were configured, and a configuration that
    /// names none.
    #[test]
    fn tags_and_attrs_choose_what_carries_a_link() -> Result<()> {
        let body = r#"<a href="/h" data-url="/d">x</a>
                      <img src="/i.png" alt="pic">
                      <iframe src="/frame"></iframe>"#;

        assert_eq!(
            urls(
                &LinkExtractor::new()
                    .tags(["img", "iframe"])?
                    .attrs(["src"])?,
                body
            )?,
            vec![
                "https://example.com/i.png".to_owned(),
                "https://example.com/frame".to_owned(),
            ],
            "tags and attrs must reach elements the defaults do not"
        );
        assert_eq!(
            urls(
                &LinkExtractor::new()
                    .tags(["a"])?
                    .attrs(["data-url", "href"])?,
                body
            )?,
            vec![
                "https://example.com/d".to_owned(),
                "https://example.com/h".to_owned(),
            ],
            "one element carrying several configured attributes must yield \
             one link each, in the order the attributes were given"
        );
        assert!(
            urls(&LinkExtractor::new().tags::<_, &str>([])?, body)?.is_empty(),
            "an extractor that names no tags must find nothing rather than \
             falling back to the defaults"
        );
        Ok(())
    }

    /// Proves an attribute name finds the attribute the markup means by it:
    /// on an HTML element `HREF` and `data-URL` read `href` and `data-url`,
    /// because HTML attribute names ignore case, while `MathML` inside the page
    /// keeps its case-sensitive `definitionURL`; and two spellings of one
    /// attribute yield one link.
    ///
    /// The selector finding the candidates already ignored case on HTML
    /// elements and the lookup did not, so an upper-case name selected every
    /// anchor on the page and read nothing from any of them.
    #[test]
    fn an_attribute_name_is_matched_the_way_the_markup_matches_it() -> Result<()> {
        let body = r#"<a href="/x">x</a><a data-url="/y">y</a>"#;
        let x = vec!["https://example.com/x".to_owned()];
        for attr in ["HREF", "Href"] {
            assert_eq!(
                urls(&LinkExtractor::new().attrs([attr])?, body)?,
                x,
                "attrs([{attr:?}]) must read `href` from an HTML element, whose \
                 attribute names ignore case"
            );
        }
        assert_eq!(
            urls(&LinkExtractor::new().attrs(["data-URL"])?, body)?,
            vec!["https://example.com/y".to_owned()],
            "attrs([\"data-URL\"]) must read `data-url` from an HTML element"
        );
        assert_eq!(
            urls(&LinkExtractor::new().tags(["A"])?.attrs(["HREF"])?, body)?,
            x,
            "upper-case tag and attribute names together must find the link"
        );
        assert_eq!(
            urls(
                &LinkExtractor::new().attrs(["href", "HREF"])?.unique(false),
                body
            )?,
            x,
            "two spellings of one attribute must read it once, even without \
             de-duplication"
        );

        let math = r#"<math><csymbol definitionURL="/m">c</csymbol></math>"#;
        assert_eq!(
            urls(
                &LinkExtractor::new()
                    .tags(["csymbol"])?
                    .attrs(["definitionURL"])?,
                math
            )?,
            vec!["https://example.com/m".to_owned()],
            "a `MathML` attribute must be read by its name as written"
        );
        assert!(
            urls(
                &LinkExtractor::new()
                    .tags(["csymbol"])?
                    .attrs(["definitionurl"])?,
                math
            )?
            .is_empty(),
            "`MathML` names keep their case, so a differently cased name is \
             another attribute, as the selector finding the element sees it"
        );
        Ok(())
    }

    /// Proves canonicalisation sorts the query and removes an empty one, so
    /// that two spellings of one page are fetched once, and proves it is off
    /// unless asked for.
    ///
    /// Without it the duplicate set treats `?b=2&a=1` and `?a=1&b=2` as two
    /// pages, which on a site that builds its links from an unordered map is
    /// the difference between a crawl that ends and one that does not.
    #[test]
    fn canonicalize_sorts_the_query_and_drops_an_empty_one() -> Result<()> {
        let body = r#"<a href="/p?b=2&amp;a=1">1</a>
                      <a href="/p?a=1&amp;b=2">2</a>
                      <a href="/q?">3</a>
                      <a href="/q">4</a>"#;

        assert_eq!(
            urls(&LinkExtractor::new().canonicalize(true), body)?,
            vec![
                "https://example.com/p?a=1&b=2".to_owned(),
                "https://example.com/q".to_owned(),
            ],
            "a re-ordered query and an empty one must canonicalise to the \
             same URL and be de-duplicated"
        );
        assert_eq!(
            urls(&LinkExtractor::new(), body)?.len(),
            4,
            "canonicalisation must be off unless asked for, because a server \
             is free to treat a re-ordered query as a different resource"
        );
        Ok(())
    }

    /// Proves canonicalisation keeps the bytes of every parameter and changes
    /// only their order.
    ///
    /// The canonical URL is the one the crawl requests. Decoding the query
    /// and re-encoding it as a form turned the Latin-1 escape in `M%FCnchen`
    /// into the UTF-8 for U+FFFD, a request for a city that does not exist,
    /// and turned `%20` into `+`, which a server reading the raw query sees
    /// as a plus sign.
    #[test]
    fn canonicalize_keeps_the_bytes_of_every_parameter() -> Result<()> {
        let body = r#"<a href="/s?city=M%FCnchen">1</a>
                      <a href="/s?q=a%20b">2</a>"#;
        assert_eq!(
            urls(&LinkExtractor::new().canonicalize(true), body)?,
            vec![
                "https://example.com/s?city=M%FCnchen".to_owned(),
                "https://example.com/s?q=a%20b".to_owned(),
            ],
            "canonicalisation must request the resource the page linked to: \
             a percent-escape that is not UTF-8 must survive, and %20 must not \
             become +"
        );
        Ok(())
    }

    /// Proves the extractor's canonical URL and the request fingerprint agree
    /// on which links are one download.
    ///
    /// The rule spider claims a link by the fingerprint of the URL an
    /// extractor hands back (`claim_key` in `spiders/rule.rs`), and the
    /// duplicate filter drops a request whose fingerprint it has seen. When
    /// the two were separate routines they drifted: the extractor kept
    /// `M%FCnchen` and `M%FEnchen` apart while the fingerprint decoded both
    /// to U+FFFD, so the extractor handed back two links and the crawl
    /// fetched one. Both sides are reached through their public entry points
    /// rather than through the shared function, so a copy of the rule
    /// reintroduced on either side fails here.
    #[test]
    fn the_extractor_and_the_fingerprint_agree_on_what_is_one_download() -> Result<()> {
        // Spellings that are one download, spellings only a form decoder
        // would call one, and the cases the sort and the escape rewriting
        // have to get right. `&amp;` is how HTML writes `&` in an attribute.
        let hrefs = [
            "/s?b=2&amp;a=1",
            "/s?a=1&amp;b=2#top",
            "/s?&amp;&amp;a=1&amp;b=2&amp;",
            "/s?city=M%FCnchen",
            "/s?city=M%fcnchen",
            "/s?city=M%FEnchen",
            "/s?q=a+b",
            "/s?q=a%20b",
            "/s?flag",
            "/s?flag=",
            "/s?flag&amp;flag=",
            "/s?flag=&amp;flag",
            "/s?",
            "/s",
            "/s?a=1",
            "/s?%61=1",
            "/s?a=1;b=2",
            "/s?q=é",
            "/s?q=%c3%a9",
            "/s?u=http://h/p",
            "/s?u=http%3A%2F%2Fh%2Fp",
        ];
        // `flat_map` turns each href into the three pieces of its anchor, and
        // collecting `&str` pieces into a `String` appends them in order, so
        // the page is built without a `format!` allocation per link.
        let body: String = hrefs
            .iter()
            .flat_map(|href| [r#"<a href=""#, *href, r#"">link</a>"#])
            .collect();
        let response = html_response(PAGE, &body)?;
        // `unique(false)` keeps every anchor, so the n-th link of each list
        // came from the n-th href.
        let raw = LinkExtractor::new().unique(false).extract(&response);
        let canonical = LinkExtractor::new()
            .unique(false)
            .canonicalize(true)
            .extract(&response);
        assert!(
            raw.len() == hrefs.len() && canonical.len() == hrefs.len(),
            "every href must yield one link in each list, or the pairs below are misaligned"
        );
        // The fingerprint a plain `GET` for a URL has, built the way the rule
        // spider's `claim_key` builds it.
        let fingerprint = |url: &Url| Request::from_url(url.clone()).fingerprint();
        // One row per href: what the page wrote, the fingerprint of the link
        // as found, and the URL the extractor requests when canonicalising.
        // `zip` walks two iterators in step, pairing their items.
        let rows: Vec<(&str, blake3::Hash, &Url)> = hrefs
            .iter()
            .zip(raw.iter().zip(&canonical))
            .map(|(href, (plain, canon))| (*href, fingerprint(&plain.url), &canon.url))
            .collect();
        for (href, found, canon) in &rows {
            assert_eq!(
                *found,
                fingerprint(canon),
                "{href:?}: canonicalising the link to {canon} must not change which \
                 download its fingerprint names"
            );
        }
        for (left_href, left_fingerprint, left_url) in &rows {
            for (right_href, right_fingerprint, right_url) in &rows {
                assert_eq!(
                    left_url == right_url,
                    left_fingerprint == right_fingerprint,
                    "{left_href:?} and {right_href:?}: the extractor canonicalises them \
                     to {left_url} and {right_url}, and the fingerprint must call them \
                     one download exactly when those are equal"
                );
            }
        }
        Ok(())
    }

    /// Proves an extractor that does not canonicalise hands back the query
    /// exactly as `Url` parsed it: unsorted, lower-case escapes, empty
    /// parameters and an empty query all intact.
    ///
    /// Canonicalisation is opt-in because it assumes parameter order does
    /// not matter. If any of its rewriting leaked into the default path, a
    /// crawl that never asked for that assumption would be making it.
    #[test]
    fn without_canonicalize_the_query_is_left_as_parsed() -> Result<()> {
        let body = r#"<a href="/s?b=2&amp;a=1&amp;&amp;flag">1</a>
                      <a href="/s?city=M%fcnchen&amp;q=a%20b">2</a>
                      <a href="/s?">3</a>"#;
        assert_eq!(
            urls(&LinkExtractor::new(), body)?,
            vec![
                "https://example.com/s?b=2&a=1&&flag".to_owned(),
                "https://example.com/s?city=M%fcnchen&q=a%20b".to_owned(),
                "https://example.com/s?".to_owned(),
            ],
            "without canonicalize(true) the URL must be the parsed link, \
             byte for byte"
        );
        Ok(())
    }

    /// Proves `unique` drops repeats keeping the first, that turning it off
    /// keeps every occurrence with its own anchor text, and that the text
    /// kept when it is on is the first occurrence's.
    #[test]
    fn unique_keeps_the_first_occurrence_and_can_be_turned_off() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<a href="/x">first</a><a href="/y">other</a><a href="/x">second</a>"#,
        )?;

        let deduplicated = LinkExtractor::new().extract(&response);
        assert_eq!(
            deduplicated
                .iter()
                .map(|link| link.text.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "other"],
            "de-duplication must keep the first occurrence, text and all"
        );

        let every = LinkExtractor::new().unique(false).extract(&response);
        assert_eq!(
            every
                .iter()
                .map(|link| link.text.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "other", "second"],
            "unique(false) must keep every occurrence, so a caller can pair \
             each URL with the text of the anchor it came from"
        );
        Ok(())
    }

    /// Proves the three rules the extractor inherits and must not lose:
    /// relative references resolve against a declared `<base href>`, the
    /// fragment is removed from the URL but kept on the [`Link`], and a
    /// scheme the downloader cannot fetch is dropped.
    ///
    /// Each of these is invisible until a crawl misbehaves. Resolving
    /// against the response URL instead of the base sends every link to a
    /// path that does not exist; keeping the fragment downloads one page
    /// once per section heading; scheduling `javascript:void(0)` costs a
    /// throttle slot and a crawl error for a control that is not a link.
    #[test]
    fn resolution_honours_base_fragments_and_fetchable_schemes() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<head><base href="/docs/"></head>
               <a href="intro.html#install">i</a>
               <a href="intro.html#usage">u</a>
               <a href="javascript:void(0)">j</a>
               <a href="mailto:a@example.com">m</a>"#,
        )?;
        let links = LinkExtractor::new().extract(&response);
        assert_eq!(
            links.len(),
            1,
            "the two fragments are one download and neither javascript: nor \
             mailto: can be fetched at all, so exactly one link is left"
        );
        assert_eq!(
            links[0].url.as_str(),
            "https://example.com/docs/intro.html",
            "a relative reference must resolve against the declared <base href>"
        );
        assert_eq!(
            links[0].fragment, "install",
            "the fragment must be reported on the link rather than discarded"
        );
        Ok(())
    }

    /// Proves `rel` is read as a token list, not searched as a substring.
    ///
    /// `rel="nofollowers"` contains `nofollow` and must not match, while
    /// `rel="noopener nofollow"` and `rel="NoFollow"` must: HTML keyword
    /// attributes are case-insensitive and `rel` holds several tokens.
    #[test]
    fn nofollow_is_read_as_a_token_list() -> Result<()> {
        let response = html_response(
            PAGE,
            r#"<a href="/a" rel="noopener nofollow">a</a>
               <a href="/b" rel="NoFollow">b</a>
               <a href="/c" rel="nofollowers">c</a>
               <a href="/d">d</a>"#,
        )?;
        let flags: Vec<bool> = LinkExtractor::new()
            .extract(&response)
            .iter()
            .map(|link| link.nofollow)
            .collect();
        assert_eq!(
            flags,
            vec![true, true, false, false],
            "nofollow must match a whole token in any case, and must not \
             match a longer word that merely contains it"
        );
        Ok(())
    }

    /// Proves a bad pattern or selector fails where the extractor is built,
    /// with the variant that says which kind it was.
    ///
    /// Deferring the check to extraction would turn a typo into an
    /// extractor that quietly returns nothing on every page of a crawl,
    /// which looks exactly like a site with no links.
    #[test]
    fn bad_configuration_fails_where_the_extractor_is_built() {
        assert!(
            matches!(LinkExtractor::new().allow(["("]), Err(Error::Regex(_))),
            "an unbalanced group must be reported as Error::Regex"
        );
        assert!(
            matches!(LinkExtractor::new().deny(["a{2,1}"]), Err(Error::Regex(_))),
            "an impossible repetition must be reported as Error::Regex"
        );
        assert!(
            matches!(
                LinkExtractor::new().restrict_css(["div[["]),
                Err(Error::Selector(_))
            ),
            "a malformed selector must be reported as Error::Selector"
        );
        assert!(
            matches!(LinkExtractor::new().tags(["1"]), Err(Error::Selector(_))),
            "a tag name that cannot appear in a selector must be reported \
             as Error::Selector"
        );
        assert!(
            matches!(LinkExtractor::new().attrs(["a b"]), Err(Error::Selector(_))),
            "an attribute name that cannot appear in a selector must be \
             reported as Error::Selector"
        );
    }
}
