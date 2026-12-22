//! Whether a response is read as HTML, and reading it without letting one
//! page stop the crawl.
//!
//! # Why this module exists
//!
//! Two questions come up every time the crate reads a page: *is this body
//! markup at all*, and *is it safe to parse here*. They were first answered
//! inside `spiders/link.rs`, and the other ready-made spiders borrowed the
//! answer from there. The default meta-refresh middleware did not: it kept
//! a test of its own (a `Content-Type` containing `text/html`) and called
//! `Response::html` inline, with no depth guard and no blocking pool.
//!
//! The two answers then drifted, and the one that drifted runs on every
//! response of every crawl. A 60 KB page of twelve thousand nested `<div>`
//! followed by a `<meta http-equiv="refresh">` was refused by `LinkSpider`
//! in a few milliseconds, and cost the middleware seven seconds of an async
//! worker, during which a 5 ms timer on the same runtime did not tick once,
//! so every other request on that thread stalled with it. It then followed
//! the refresh. The two also disagreed about which pages were markup: a page
//! with no `Content-Type`, or served as `application/xhtml+xml`, had its
//! links followed by the spider while its refresh was ignored by the
//! middleware.
//!
//! So both answers live here, once. [`parse`] applies the markup test, then
//! hands the body to [`untrusted::parse`], which runs the nesting guard and
//! the parse together on the blocking pool; every place in the crate that
//! decides on its own to parse a response calls it. **A new such place must
//! call it too.** It parses a response once: the tree, or the refusal, is
//! kept with the response (`read_once.rs`), and the next reader, the spider
//! after the meta-refresh middleware, is handed it rather than parsing again. `tests/it/markup_sites.rs` reads the source and fails on a
//! call that parses a body anywhere but inside `untrusted::parse`.
//!
//! # Counting what is refused
//!
//! A refused page yields no links, no title, no metadata and no refresh, and
//! the only trace of that was a `warn!` line: a crawl whose frontier stopped
//! growing because its pages were refused showed nothing amiss in its
//! statistics. Each refusal now counts in [`REFUSED_TOO_DEEP`].
//!
//! [`parse`] has no statistics handle, and most of its callers are spiders,
//! whose `parse` is given the response and nothing else. Rather than widen
//! the `Spider` trait, or every caller, for one counter, the engine runs each
//! request's worker inside [`counting_refusals`], which lends the crawl's
//! `Stats` to everything running in that task: the downloader middlewares,
//! then the spider. A response both refuse, as the meta-refresh middleware
//! and the spider refuse every page they share, is counted once. Outside a
//! crawl, such as a test calling a spider directly, nothing is counted.
//!
//! # What does not go through it
//!
//! `Response::html`, `Response::links`, `Response::xpath`,
//! `LinkExtractor::extract` and `Metadata::extract` parse whatever they are
//! given, inline. They are the parser offered to a spider author, who calls
//! them on a page they chose, not a decision by the framework to parse one;
//! each says so in its documentation and points at
//! [`markup_depth`](crate::response::markup_depth) for a caller facing
//! arbitrary pages, and at [`Response::document`], which is [`parse`] made
//! public: the guarded parse for a spider facing arbitrary pages. The
//! framework's own code uses the `_in` variants over a document this module
//! produced.

use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use html5ever::{LocalName, local_name, ns};
use scraper::{ElementRef, Html};
use tracing::warn;

use crate::nesting::{self, Refused};
use crate::read_once::Parsed;
use crate::request::RedactedUrl;
use crate::response::Response;
use crate::stats::Stats;
use crate::untrusted;

/// The HTML documents this process has parsed: every tree the parser built
/// ([`nesting`]'s one build, behind [`parse_html`], the guarded parse and the
/// depth a guard measures), and every document an `XPath` query parsed with
/// libxml2, a parser of its own. Readability reads a copy of a page's tree,
/// which is no parse (`extract/readable.rs`). A metric, not state any
/// reader depends on: one increment per parse, always on.
static HTML_PARSES: AtomicU64 = AtomicU64::new(0);

/// Counts one HTML document parsed (see [`HTML_PARSES`]).
pub(crate) fn count_parse() {
    HTML_PARSES.fetch_add(1, Ordering::Relaxed);
}

/// How many HTML documents this process has parsed so far: each tree the
/// crate's parser built, a page's guard measuring its depth included. A
/// crawl parses an HTML page once, however many readers it has
/// (`read_once.rs`). A process crawling one crawl at a time
/// (a service's crawl worker) divides it by its pages for the parses per
/// page; crawls sharing a process share the count.
#[must_use]
pub fn html_parses() -> u64 {
    HTML_PARSES.load(Ordering::Relaxed)
}

/// How deeply markup may nest before it is refused rather than parsed.
///
/// Real documents nest tens of levels; a few badly generated ones reach a
/// couple of hundred. A thousand is not a document anybody wrote. The depth
/// is that of the tree the parser builds, not counting the `<html>` and
/// `<body>` every document is built inside, and not a count of tags:
/// [`nesting::guarded`] stops the parse at the element that passes it.
pub(crate) const MAX_NESTING: usize = 512;

/// The statistic counting responses [`parse`] refused as too costly to
/// parse: one per response, however many readers in the crawl refused it.
pub(crate) const REFUSED_TOO_DEEP: &str = "markup/refused_too_deep";

tokio::task_local! {
    /// Where the worker running in this task counts refusals.
    static WORKER: Refusals;
}

/// What a worker counts refusals with.
struct Refusals {
    /// The crawl's statistics.
    stats: Arc<Stats>,
    /// The body counted last. Held rather than remembered by address, so
    /// its buffer cannot be freed and another body allocated in its place
    /// while it is still being compared against.
    counted: Cell<Option<Bytes>>,
}

/// What the guarded parse, [`Response::document`], made of a response.
///
/// An outcome rather than an `Option` so a test can tell *refused* apart
/// from *not markup* and from a parse that ran, without timing anything.
///
/// Public as what [`Response::document`] returns: the one guarded parse a
/// spider author reaches, the same one the crate's own readers call.
/// A refused or failed document is already logged, and a refused one counted
/// in the crawl's `markup/refused_too_deep` statistic.
#[derive(Debug)]
pub enum Markup {
    /// The body, parsed.
    Document(Html),
    /// The `Content-Type` names something that is not markup, so the body
    /// was not parsed.
    WrongType,
    /// The body nests deeper than 512 levels, or makes the parser
    /// create elements, or search its open elements, past a budget, so its
    /// parse was stopped and nothing was read from it.
    TooDeep,
    /// The parse task panicked or was cancelled.
    Failed,
}

/// Parses a response as HTML if it is markup, off the async worker thread
/// and only when it is safe to.
///
/// # Why parsing is not simply called inline
///
/// Two separate problems, both of which a single hostile page could use to
/// stop a whole crawl rather than just its own fetch.
///
/// The parser's cost grows faster than the page in some shapes: with the
/// square of its nesting depth, so a small page of nothing but opening tags
/// can take minutes, and in the shapes `nesting.rs` describes that stay
/// shallow. [`nesting::guarded`] parses while counting that work, and stops
/// a document the moment it passes [`MAX_NESTING`] or one of its budgets.
/// It is the parser itself counting, not a model of it, so no insertion mode
/// can make it count less than the parser builds.
///
/// Even for ordinary pages, parsing is pure computation with no `await` in
/// it, so calling it inline pins a tokio worker for its whole duration. With
/// the default of sixteen concurrent requests, sixteen slow pages stop the
/// crawl from making any progress at all, including on the other hosts it
/// was fetching. [`untrusted::parse`] moves the work to the pool tokio keeps
/// for exactly this, so a slow parse costs one page rather than the crawl.
///
/// # Why the whole body is given
///
/// The blocking task is given the whole body, with no byte cap: the guard's
/// budgets already bound the parse in proportion to the body, and a cap would
/// cost a long page the links at its end. A refused body costs what its
/// parse cost up to the refusal, which the budgets bound the same way.
///
/// A refused or failed document is logged here, and a refused one counted in
/// [`REFUSED_TOO_DEEP`], so callers need not.
pub(crate) async fn parse(response: &Response) -> Markup {
    if !is_markup(response) {
        return Markup::WrongType;
    }
    // A reader before this one parsed the body already: its tree, or its
    // refusal, is this reader's too (`read_once.rs`).
    let key = response.read_key();
    match response.shared_read().take_parsed(&key) {
        Some(Parsed::Document(doc)) => return Markup::Document(doc),
        Some(Parsed::TooDeep) => return Markup::TooDeep,
        None => {}
    }
    // The encoding is decided on this side, from the headers and the first
    // kilobyte of the body: the headers stay with the response, and only the
    // body, and the slot its text is shared through, go. The whole body is
    // decoded, as the cap is none.
    let source = response.text_source();
    let parsed = untrusted::parse(&response.body, untrusted::UNCAPPED, move |_| {
        nesting::guarded(&source.text(), MAX_NESTING)
    })
    .await;
    match parsed {
        Ok(Ok(doc)) => Markup::Document(doc),
        Ok(Err(refused)) => {
            // Kept, so a later reader of this response is refused at once.
            response.shared_read().keep_parsed(&key, Parsed::TooDeep);
            // Counted here, on the worker: the statistics are lent to the
            // task running the request, not to the blocking pool.
            count_refusal(&response.body);
            match refused {
                Refused::Rebuilds => warn!(
                    url = %RedactedUrl(&response.url),
                    "not parsing a document that makes the parser re-create its formatting \
                     elements over and over; it would cost minutes of CPU and gigabytes of memory"
                ),
                Refused::Walks => warn!(
                    url = %RedactedUrl(&response.url),
                    "not parsing a document that makes the parser search its open elements \
                     over and over; it would cost seconds of CPU"
                ),
                Refused::Depth(depth) => warn!(
                    url = %RedactedUrl(&response.url),
                    depth,
                    limit = MAX_NESTING,
                    "not parsing a document this deeply nested; it would cost minutes of CPU"
                ),
            }
            Markup::TooDeep
        }
        // A parser that panicked read nothing: the page is reported as
        // failed, with no links, metadata or refresh taken from it.
        Err(untrusted::Panicked) => {
            warn!(url = %RedactedUrl(&response.url), "parsing the document failed");
            Markup::Failed
        }
    }
}

/// Parses a response as [`parse`] does and runs `read` over the document, all
/// off the async worker: the one way the crate's own readers read a page.
///
/// # Why the reading goes with the parse
///
/// [`parse`] moved the parse to the blocking pool, and each reader then
/// walked the tree it returned on the async worker: `LinkSpider`'s links,
/// `MetaSpider`'s metadata, one walk per rule in `RuleSpider`, the meta
/// refresh middleware's search. The walks are bounded by the tree, which
/// the guard bounds, but they are computation with no `await` in them, and
/// each held a worker for as long as the page took: the amplifications a
/// page could make them do (a URL built per link from a long base, a link's
/// text copied per nested anchor, an `RDFa` IRI copied per term) all landed
/// on the worker because of it. `read` is given the response and the tree on
/// the blocking pool, and hands back only what it read.
///
/// `None` when the body is not markup, was refused, or its parse or `read`
/// failed; each is logged, as [`parse`] logs its own.
pub(crate) async fn read<T, F>(response: &Response, read: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&Response, &Html) -> T + Send + 'static,
{
    read_or_why(response, read).await.ok()
}

/// [`read`], saying why nothing was read: what
/// [`Response::read_document`] answers, so a caller can tell a page that
/// has nothing to read (not markup, refused) from a read that did not
/// finish.
pub(crate) async fn read_or_why<T, F>(response: &Response, read: F) -> Result<T, Unread>
where
    T: Send + 'static,
    F: FnOnce(&Response, &Html) -> T + Send + 'static,
{
    let doc = match parse(response).await {
        Markup::Document(doc) => doc,
        Markup::WrongType => return Err(Unread::WrongType),
        Markup::TooDeep => return Err(Unread::TooDeep),
        Markup::Failed => return Err(Unread::Failed),
    };
    // A `Response` clone shares its body; the blocking pool needs an owned
    // one, as it needs the tree.
    let owned = response.clone();
    // A reader that panicked read nothing: a read that did not finish.
    let (read, doc) = untrusted::off_worker(move || (read(&owned, &doc), doc))
        .await
        .map_err(|_| {
            warn!(url = %RedactedUrl(&response.url), "reading the document failed");
            Unread::Failed
        })?;
    // Put back for the response's next reader: the spider after the
    // meta-refresh middleware reads the tree the middleware built.
    response
        .shared_read()
        .keep_parsed(&response.read_key(), Parsed::Document(doc));
    Ok(read)
}

/// Why [`Response::read_document`] read nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// The `Content-Type` names something that is not markup: there is no
    /// document to read, and never will be for this response.
    WrongType,
    /// The document was refused by the nesting guard (see
    /// [`Markup::TooDeep`]): nothing is read from it, as nothing would be
    /// from the same body again.
    TooDeep,
    /// The parse or the read panicked or was cancelled: the read did not
    /// finish, and says nothing about the page.
    Failed,
}

/// Parses `text` as an HTML document with scripting disabled: the one place
/// the crate builds an HTML tree, for its own readers through [`parse`] and
/// for a spider author through [`Response::html`].
///
/// # Why not `Html::parse_document`
///
/// `scraper`'s `Html::parse_document` runs html5ever with its default
/// options, which parse as a browser with JavaScript on. The contents of a
/// `<noscript>` are then one run of text: its `<a href>`, its `itemscope`
/// and everything else in it never become elements. This crawler runs no
/// JavaScript, so it is the client those fallbacks are written for, and
/// Scrapy's lxml reads them. The "Next page" link an infinite-scroll listing
/// offers clients without scripts was never followed, and a product
/// described only for them was missing from `MetaSpider`'s item.
///
/// The options are set once, in `nesting.rs`, for this parse and for the
/// guarded one [`parse`] runs, because every reader must see one tree: a
/// spider author calling [`Response::html`] selects from the tree the crate's
/// spiders read, and the guard refuses a document by the tree the parser
/// builds, `<noscript>` contents included. `tests/it/markup_sites.rs` fails on a
/// call to the parser's own entry points anywhere else.
pub(crate) fn parse_html(text: &str) -> Html {
    nesting::parse(text)
}

/// The page title of `doc`, as a browser takes it for the tab and the
/// history: the text of the first HTML `<title>` element in the document, in
/// tree order. `None` when there is none, or its text is empty.
///
/// # Why this is not a selector
///
/// `title` as a CSS selector names no namespace, so it matches SVG's
/// `<title>` too, and an inline icon carrying `<title>Menu icon</title>` is
/// ordinary markup: every page with such an icon ahead of its real title, or
/// with no real title, recorded the icon's accessibility label as its title.
///
/// `head > title` fixed that and lost real titles instead. The parser puts
/// `<title>` inside `<body>` whenever something only a body may hold comes
/// before it in the head: a `<div id="fb-root">`, a tracking `<img>`, stray
/// text before `<html>`. The item's `title` was then `null`, while a browser
/// still showed the title, because `document.title` is the first `<title>`
/// in the document wherever the parser put it.
///
/// So the rule is the specification's, and it is kept here, once, for every
/// reader of a page title in the crate. A `<title>` in SVG or `MathML` is not
/// in the HTML namespace and is passed over, and so is one inside a
/// `<template>`, whose contents a browser keeps out of the document: the walk
/// is [`page_nodes`], and the title's text is read through [`subtree_nodes`].
pub(crate) fn title(doc: &Html) -> Option<String> {
    page_nodes(doc)
        .filter_map(ElementRef::wrap)
        .find(|element| is_html(element, &local_name!("title")))
        .map(|element| {
            let text: String = subtree_nodes(element)
                .filter_map(|node| node.value().as_text().map(|text| &**text))
                .collect();
            text.trim().to_owned()
        })
        .filter(|title| !title.is_empty())
}

/// The base every relative reference in `doc`, the page fetched from `url`,
/// resolves against: `url`, unless the document declares `<base href>`, in
/// which case the declared value wins, resolved against `url` if it is
/// itself relative. The one way the crate and the service have a page's
/// base: [`Response::base_in`] and `extract::Page::base` call it.
///
/// Only the first HTML `<base>` with an `href` in tree order counts, as in
/// the HTML specification, and one that does not parse is ignored. A
/// `<base>` inside a `<template>` is not part of the document ([`page_nodes`]).
/// The specification's frozen base URL falls back to the document URL for a
/// `data:` or `javascript:` base, against which no relative link resolves
/// to anything a crawl can fetch.
///
/// # Why this is one function
///
/// Every reader of a relative URL on a page must resolve it against this
/// base, as a browser does. Feed discovery and the `absolute_url` transform
/// resolved against the response URL instead, while the links beside them
/// honoured `<base href>`: on `/dir/page` declaring `<base href="/kept/">`,
/// its feed `kept.xml` was read as `/dir/kept.xml`, where a browser reads
/// `/kept/kept.xml`. `tests/it/page_bases.rs` fails on a join against a
/// page's own URL anywhere else.
///
/// [`Response::base_in`]: crate::response::Response::base_in
pub(crate) fn base(doc: &Html, url: &url::Url) -> url::Url {
    page_nodes(doc)
        .filter_map(ElementRef::wrap)
        .find(|element| {
            is_html(element, &local_name!("base")) && element.value().attr("href").is_some()
        })
        .and_then(|element| element.value().attr("href"))
        .and_then(|href| crate::host::join(url, href).ok())
        .filter(|base| !matches!(base.scheme(), "data" | "javascript"))
        .unwrap_or_else(|| url.clone())
}

/// A node of a parsed tree, as `scraper` hands them out: what an
/// [`ElementRef`] dereferences to.
///
/// Named through the dereference because the type belongs to `ego_tree`, a
/// crate this one does not depend on and so cannot name directly.
pub type TreeNode<'a> = <ElementRef<'a> as std::ops::Deref>::Target;

/// Every node of the page, in tree order: every node of every tree the parser
/// built, but what a `<template>` holds. The one way the crate reads a fact
/// about a page: its base, a refresh, its title, its metadata.
///
/// # Why this exists
///
/// A browser parses the markup inside `<template>` into a separate document
/// fragment, the template's contents, and leaves the element itself empty:
/// nothing in it is part of the page until a script copies it in, so a
/// `<base href>`, a `<meta http-equiv="refresh">`, a JSON-LD block or an
/// `itemscope` inside one does nothing. `scraper` keeps the contents in the
/// tree instead, below a fragment node that is the template element's child,
/// and both [`Html::select`] and `descendants` walk into it. So
/// `<template><base href="https://elsewhere.example/"></template>` became the
/// base every relative link on the page resolved against, a refresh a browser
/// never fires was followed, and markup a page keeps for its scripts was
/// reported as its metadata. `title` had been fixed for the same thing on its
/// own, and nothing else had.
///
/// # Why every tree the parser built
///
/// The parser builds more than one tree for a page whose implicit `<body>` a
/// `<frameset>` replaces: it detaches that `<body>`, with everything built
/// inside it, and a browser had acted on what it held while it was in the
/// document, such as a refresh, which fires when its tag is inserted. Readers
/// walking down from the document's root never saw that tree, and the ones
/// that selected over the document always had. Leaving templates out was once
/// two routines, one walking a subtree from a root the caller chose and one
/// over every tree, and the readers picked differently: on such a page the
/// JSON-LD extractor found an entity and the microdata and `RDFa` extractors,
/// which started from the document's root, found none, and the page title
/// was read from the document's tree alone.
///
/// So the choice of root is not the caller's. A reader of the page calls this
/// and nothing else; a reader of one element's contents, such as a property's
/// text or a link's, calls [`subtree_nodes`]. `tests/it/inert_templates.rs`
/// reads the source and fails on a walk over a parsed tree anywhere else, but
/// for the reasoned list it keeps, and holds every caller of either to one
/// page read by all of them. The selectors a spider author runs, and
/// `ElementExt::inner_text`, are theirs: they still find what a template
/// holds when asked to.
pub fn page_nodes(doc: &Html) -> impl Iterator<Item = TreeNode<'_>> {
    doc.tree
        .nodes()
        .filter(|node| node.parent().is_none())
        .flat_map(document_nodes)
}

/// Every node below `element`, itself included, in tree order, but what a
/// `<template>` holds: what the DOM's `textContent` reads.
///
/// For reading an element's own contents, such as a link's text or a
/// property's value. A reader of the page as a whole calls [`page_nodes`],
/// which says why the two are the only ways in.
pub fn subtree_nodes(element: ElementRef<'_>) -> impl Iterator<Item = TreeNode<'_>> {
    document_nodes(*element)
}

/// Every node of the subtree at `root`, `root` included, in tree order, but
/// what a `<template>` holds. Private: a caller choosing the root is how the
/// readers came to disagree; [`page_nodes`] says how.
///
/// # The rule
///
/// The children of an HTML `<template>` element, which the parser gives only
/// its contents, are not visited; the element itself is. A `<template>` in
/// SVG or `MathML` is an ordinary foreign element, holding its children as
/// any element does, and is walked through. The rule is on the tree the
/// parser built, so the markup's own mistakes are already resolved: a
/// `<template>` inside another is inside its contents and skipped with it,
/// and a `</template>` with no `<template>` open, which the parser ignores,
/// changes nothing. The walk keeps no stack, so it costs one step per node
/// visited however deeply the page nests.
fn document_nodes(root: TreeNode<'_>) -> impl Iterator<Item = TreeNode<'_>> {
    std::iter::successors(Some(root), move |&node| {
        let holds_contents = ElementRef::wrap(node)
            .is_some_and(|element| is_html(&element, &local_name!("template")));
        if !holds_contents && let Some(child) = node.first_child() {
            return Some(child);
        }
        // Up to the nearest node with a following sibling, never past `root`.
        let mut at = node;
        loop {
            if at == root {
                return None;
            }
            if let Some(sibling) = at.next_sibling() {
                return Some(sibling);
            }
            at = at.parent()?;
        }
    })
}

/// Whether `element` is the HTML element named `local`: in the HTML
/// namespace, not an SVG or `MathML` element of the same name.
fn is_html(element: &ElementRef<'_>, local: &LocalName) -> bool {
    let name = &element.value().name;
    name.ns == ns!(html) && name.local == *local
}

/// Runs `work` with the refusals of [`parse`] counted into `stats`.
///
/// The engine runs each request's worker inside this; the module
/// documentation says why the statistics are lent rather than passed.
pub(crate) fn counting_refusals<F: Future>(
    stats: Arc<Stats>,
    work: F,
) -> impl Future<Output = F::Output> {
    let refusals = Refusals {
        stats,
        counted: Cell::new(None),
    };
    WORKER.scope(refusals, work)
}

/// Counts a refused body into the running worker's statistics, unless it is
/// the body counted last: the same response, refused by a second reader.
fn count_refusal(body: &Bytes) {
    // `try_with` fails outside a worker, where there is nothing to count
    // into, and that is not an error.
    let _ = WORKER.try_with(|refusals| {
        let previous = refusals.counted.replace(Some(body.clone()));
        let again = previous.is_some_and(|previous| {
            previous.as_ptr() == body.as_ptr() && previous.len() == body.len()
        });
        if !again {
            refusals.stats.inc(REFUSED_TOO_DEEP);
        }
    });
}

/// Whether a response is markup, judged by its `Content-Type`.
///
/// # Why this check exists
///
/// Without it every body was decoded as text and parsed as HTML, including
/// binaries. The bytes `<a href=/evil>` sitting inside an uploaded image, a
/// minified script or a text asset then became a scheduled request, which
/// means anyone who can put a file on the target host can put URLs into the
/// crawl's frontier. It also fed the HTML parser megabytes of data that
/// could never contain a link.
///
/// A response with no `Content-Type` at all is treated as markup, because
/// servers do omit it for ordinary pages and refusing those would lose real
/// links. The header is matched on its media type only, so a charset or any
/// other parameter after a semicolon, and the capitalisation, make no
/// difference.
pub(crate) fn is_markup(response: &Response) -> bool {
    let Some(content_type) = response.content_type() else {
        return true;
    };
    let media_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        media_type.as_str(),
        "text/html" | "application/xhtml+xml" | "application/xml" | "text/xml"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use bytes::Bytes;
    use http::{HeaderMap, StatusCode, header};

    use crate::error::Result;
    use crate::request::Request;

    /// A `200 OK` response with `body`, typed as `content_type` or untyped.
    fn typed(body: &[u8], content_type: Option<&str>) -> Result<Response> {
        let mut headers = HeaderMap::new();
        if let Some(content_type) = content_type {
            headers.insert(header::CONTENT_TYPE, content_type.parse()?);
        }
        let request = Request::get("https://example.com/page")?;
        Ok(Response::new(
            request.clone(),
            request.url,
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body),
        ))
    }

    /// Proves which media types are markup: the four markup types in any
    /// capitalisation and with parameters, and an untyped body, but nothing
    /// else.
    #[test]
    fn the_markup_test_reads_the_media_type_only() -> Result<()> {
        for markup in [
            None,
            Some("text/html"),
            Some("TEXT/HTML; charset=ISO-8859-1"),
            Some("application/xhtml+xml"),
            Some("application/xml"),
            Some("text/xml ; charset=utf-8"),
        ] {
            assert!(is_markup(&typed(b"", markup)?), "{markup:?} is markup");
        }
        for other in [
            "image/png",
            "text/plain",
            "application/json",
            "text/css",
            // Contains `text/html`, which the meta-refresh middleware's own
            // test once accepted, but is not that type.
            "application/vnd.text/html-report",
        ] {
            assert!(!is_markup(&typed(b"", Some(other))?), "{other} is not");
        }
        Ok(())
    }

    /// Proves the three outcomes that are not a document, and that each is
    /// reached without the body being parsed.
    ///
    /// The hostile document is twelve thousand nested `<div>`, the shape
    /// that cost the meta-refresh middleware seven seconds before it came
    /// through here. If the guard stops working this test does not fail
    /// quickly, it takes those seconds and then fails on the outcome.
    #[tokio::test]
    async fn a_refused_document_is_reported_as_refused() -> Result<()> {
        let hostile = "<div>".repeat(12_000);
        assert!(matches!(
            parse(&typed(hostile.as_bytes(), Some("text/html"))?).await,
            Markup::TooDeep
        ));

        // Just past the limit is refused, just under it is parsed.
        let past = "<div>".repeat(MAX_NESTING + 1);
        assert!(matches!(
            parse(&typed(past.as_bytes(), None)?).await,
            Markup::TooDeep
        ));
        let under = "<div>".repeat(MAX_NESTING - 1);
        assert!(matches!(
            parse(&typed(under.as_bytes(), None)?).await,
            Markup::Document(_)
        ));

        // A non-markup type is refused before depth is even measured.
        assert!(matches!(
            parse(&typed(hostile.as_bytes(), Some("image/png"))?).await,
            Markup::WrongType
        ));
        Ok(())
    }

    /// Proves a document that nests shallowly, but makes the parser search
    /// its open elements for every tag, is refused and counted.
    ///
    /// Five hundred `<div>` and then `<p>x</p>` over and over never nests
    /// deeper than 501, under the limit. Every `<p>` makes the parser search
    /// all five hundred for a `<p>` to close: 37 ms of parsing for these
    /// 162 KB, and 2.4 s for 10 MB, in a release build. If the budget stops
    /// working this test does not time out; it parses the body, then fails
    /// on the outcome.
    #[tokio::test]
    async fn a_document_that_searches_its_open_elements_over_and_over_is_refused() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let mut body = "<div>".repeat(500);
        while body.len() < 162_000 {
            body.push_str("<p>x</p>");
        }
        let page = typed(body.as_bytes(), Some("text/html"))?;
        let outcome = counting_refusals(Arc::clone(&stats), async { parse(&page).await }).await;
        assert!(matches!(outcome, Markup::TooDeep), "{outcome:?}");
        assert_eq!(stats.get_int(REFUSED_TOO_DEEP), 1);

        // The same paragraphs with nothing left open around them are an
        // ordinary page.
        let ordinary = "<p>x</p>".repeat(20_000);
        assert!(matches!(
            parse(&typed(ordinary.as_bytes(), None)?).await,
            Markup::Document(_)
        ));
        Ok(())
    }

    /// Proves a refusal is counted once per response, and only inside a
    /// worker that lends the crawl's statistics.
    ///
    /// Every page reaches the meta-refresh middleware and then the spider,
    /// and both read it through [`parse`], so counting per call would
    /// report each refused page twice. The spider's copy is a clone sharing
    /// the middleware's body, which is how the second refusal is recognised.
    #[tokio::test]
    async fn a_refusal_is_counted_once_per_response() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let deep = "<div>".repeat(MAX_NESTING + 1);
        let page = typed(deep.as_bytes(), Some("text/html"))?;
        let another_page = typed(deep.as_bytes(), Some("text/html"))?;
        let shallow = typed(b"<p>fine</p>", Some("text/html"))?;

        let (after_one_page, outcomes) = counting_refusals(Arc::clone(&stats), async {
            let middleware = parse(&page).await;
            let spider = parse(&page.clone()).await;
            let after_one_page = stats.get_int(REFUSED_TOO_DEEP);
            let another = parse(&another_page).await;
            let parsed = parse(&shallow).await;
            (after_one_page, [middleware, spider, another, parsed])
        })
        .await;

        assert!(matches!(
            outcomes,
            [
                Markup::TooDeep,
                Markup::TooDeep,
                Markup::TooDeep,
                Markup::Document(_)
            ]
        ));
        assert_eq!(after_one_page, 1, "two readers refusing one response");
        assert_eq!(
            stats.get_int(REFUSED_TOO_DEEP),
            2,
            "a second response is a second refusal; a parsed one is none"
        );

        // Outside a worker there is nothing to count into, and no failure.
        assert!(matches!(parse(&another_page).await, Markup::TooDeep));
        assert_eq!(stats.get_int(REFUSED_TOO_DEEP), 2);
        Ok(())
    }

    /// The deepest any element of `doc` sits, itself included: how deep the
    /// parser's stack of open elements went to build it.
    fn tree_depth(doc: &Html) -> usize {
        doc.tree
            .nodes()
            .filter(|node| node.value().is_element())
            .map(|node| {
                node.ancestors()
                    .filter(|ancestor| ancestor.value().is_element())
                    .count()
                    + 1
            })
            .max()
            .unwrap_or(0)
    }

    /// Proves the nesting guard and the parser read a `<noscript>` as the
    /// same tree: elements, not text.
    ///
    /// Pages are parsed with scripting off, so the parser builds what a
    /// `<noscript>` holds as elements. A guard still skipping it as text
    /// would admit a document nested thousands deep inside one and hand it to
    /// the parser; a parser still running with scripting on would lose the
    /// links the guard let through. So the depth the scan reports is compared
    /// with the depth of the tree the parser builds, in both directions, and
    /// both are checked at the limit, at the budget and on an ordinary page.
    #[tokio::test]
    async fn the_guard_and_the_parser_read_noscript_as_the_same_tree() -> Result<()> {
        /// `<html>` and `<body>`, which the parser implies and the scan
        /// counts only when they are written.
        const IMPLIED: usize = 2;
        /// How far past the parser's depth the scan may count: it errs
        /// towards leaving elements open, by a few levels at most here.
        const SLACK: usize = 4;
        let divs = "<div>".repeat(100);
        for (shape, body) in [
            (
                "in the body",
                format!(r#"<noscript>{divs}<a href="/x">x</a></noscript>"#),
            ),
            (
                "in the head",
                format!("<html><head><noscript>{divs}</noscript></head><body></body></html>"),
            ),
            (
                "an end tag the parser ignores",
                format!("<noscript><div></noscript>{divs}"),
            ),
        ] {
            let scanned = crate::response::markup_depth(body.as_bytes());
            let built = tree_depth(&parse_html(&body));
            assert!(
                scanned + IMPLIED >= built,
                "{shape}: the scan counts {scanned} levels where the parser builds {built}; \
                 a scan counting fewer admits documents the parser nests past the limit"
            );
            assert!(
                built + SLACK >= scanned + IMPLIED,
                "{shape}: the scan counts {scanned} levels where the parser builds only \
                 {built}; the two do not read <noscript> as the same tree"
            );
        }

        let deep = format!(
            r#"<noscript>{}<a href="/deep">deep</a></noscript>"#,
            "<div>".repeat(MAX_NESTING + 1)
        );
        assert!(
            matches!(
                parse(&typed(deep.as_bytes(), Some("text/html"))?).await,
                Markup::TooDeep
            ),
            "a document nested past the limit inside <noscript> is refused"
        );

        let mut walks = format!("<noscript>{}", "<div>".repeat(500));
        while walks.len() < 162_000 {
            walks.push_str("<p>x</p>");
        }
        assert!(
            matches!(
                parse(&typed(walks.as_bytes(), Some("text/html"))?).await,
                Markup::TooDeep
            ),
            "a document searching its open elements over and over inside <noscript> is refused"
        );

        let shallow = typed(
            br#"<a href="/item/1">1</a><noscript><a href="/page/2">Next page</a></noscript>"#,
            Some("text/html"),
        )?;
        let Markup::Document(doc) = parse(&shallow).await else {
            return Err(crate::Error::other(
                "an ordinary page with a <noscript> must be parsed",
            ));
        };
        let links: Vec<String> = shallow
            .links_in(&doc)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            links,
            ["https://example.com/item/1", "https://example.com/page/2"],
            "the links inside <noscript> are read"
        );
        Ok(())
    }

    /// The pieces of markup the differential test builds documents from:
    /// what decides how the parser's tree is built. The document, head and
    /// body; `<noscript>`, which a head reads differently from a body;
    /// `<template>`; SVG and `MathML` and the elements that lead back out of
    /// them; table parts; `<select>`; the end tags the parser supplies or
    /// reads oddly (`</p>` and `</br>`); formatting elements, which it
    /// re-creates; elements holding raw text, opened and closed apart so one
    /// can swallow what follows; comments and declarations; stray end tags;
    /// and text.
    const GRAMMAR: &[&str] = &[
        "<html>",
        "</html>",
        "<head>",
        "</head>",
        "<body>",
        "</body>",
        "<noscript>",
        "</noscript>",
        "<template>",
        "</template>",
        "<svg>",
        "</svg>",
        "<math>",
        "</math>",
        "<foreignObject>",
        "</foreignObject>",
        "<desc>",
        "<title>",
        "</title>",
        "<mi>",
        "</mi>",
        "<mtext>",
        "<annotation-xml encoding=\"text/html\">",
        "<g/>",
        "<table>",
        "</table>",
        "<caption>",
        "</caption>",
        "<colgroup>",
        "<col>",
        "<tbody>",
        "</tbody>",
        "<tr>",
        "</tr>",
        "<td>",
        "</td>",
        "<th>",
        "<select>",
        "</select>",
        "<option>",
        "<optgroup>",
        "<input>",
        "<p>",
        "</p>",
        "<p/>",
        "<br>",
        "</br>",
        "<li>",
        "</li>",
        "<ul>",
        "</ul>",
        "<dd>",
        "<dt>",
        "<dl>",
        "<div>",
        "</div>",
        "<div/>",
        "<section>",
        "<span>",
        "</span>",
        "<button>",
        "</button>",
        "<form>",
        "</form>",
        "<h1>",
        "</h1>",
        "<object>",
        "</object>",
        "<ruby>",
        "<rt>",
        "<a href=x>",
        "</a>",
        "<b>",
        "</b>",
        "<b id=1>",
        "<i>",
        "</i>",
        "<nobr>",
        "</nobr>",
        "<font color=red>",
        "</font>",
        "<img>",
        "<hr>",
        "<meta>",
        "<link>",
        "<frameset>",
        "<frame>",
        "<plaintext>",
        "<style>",
        "</style>",
        "<script>",
        "</script>",
        "<textarea>",
        "</textarea>",
        "<xmp>",
        "</xmp>",
        "<iframe>",
        "</iframe>",
        "<noframes>",
        "</noframes>",
        "<!-- c -->",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE html>",
        "<?pi?>",
        "</x>",
        "<custom-el>",
        "</custom-el>",
        "x",
        " ",
        "<",
    ];

    /// How many documents the differential test generates. Each is parsed
    /// once as written and once repeated, and the whole run takes a few
    /// seconds in a debug build.
    const DOCUMENTS: usize = 3_000;

    /// How many times each generated document is repeated to see whether
    /// the guard's shortfall grows with the document.
    const REPEATS: usize = 6;

    /// A fixed-seed xorshift generator, so a failure is the same on every
    /// run and on every machine.
    struct Generator(u64);

    impl Generator {
        /// A number below `bound`.
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            let bound = u64::try_from(bound).unwrap_or(u64::MAX);
            usize::try_from(self.0 % bound).unwrap_or(0)
        }
    }

    /// How many levels fewer than the parser builds the guard counts for
    /// `doc`: zero when it counts as many or more, or refuses the document.
    fn shortfall(doc: &str) -> usize {
        /// `<html>` and `<body>`, which the parser builds around every
        /// document, and a void element such as `<br>` at the bottom of the
        /// tree, which it builds but never leaves open.
        const IMPLIED: usize = 3;
        let guarded = crate::response::markup_depth(doc.as_bytes());
        if guarded == usize::MAX {
            return 0;
        }
        tree_depth(&parse_html(doc)).saturating_sub(guarded.saturating_add(IMPLIED))
    }

    /// What is wrong with the guard's count of `doc`, if anything: it counts
    /// fewer levels than the parser builds, or its shortfall grows when the
    /// document is repeated.
    fn disagreement(doc: &str) -> Option<String> {
        let once = shortfall(doc);
        if once > 0 {
            return Some(format!(
                "the guard counts {once} levels fewer than the parser builds"
            ));
        }
        let repeated = shortfall(&doc.repeat(REPEATS));
        (repeated > once).then(|| {
            format!(
                "repeated {REPEATS} times, the guard counts {repeated} levels fewer than the \
                 parser builds, where once it counts {once} fewer"
            )
        })
    }

    /// The smallest part of `tokens` that still makes [`disagreement`] find
    /// something, found by leaving out one token at a time.
    fn minimise(mut tokens: Vec<&'static str>) -> Vec<&'static str> {
        let mut shrunk = true;
        while shrunk {
            shrunk = false;
            let mut at = 0;
            while at < tokens.len() {
                let mut fewer = tokens.clone();
                fewer.remove(at);
                if disagreement(&fewer.concat()).is_some() {
                    tokens = fewer;
                    shrunk = true;
                } else {
                    at += 1;
                }
            }
        }
        tokens
    }

    /// Proves the guard never counts fewer levels than the parser builds, on
    /// tag soup generated from what drives tree construction.
    ///
    /// The guard's one promise is to err towards counting more: a document it
    /// counts shallower than the parser builds is admitted, and the parser's
    /// cost on a deep document grows with the square of its depth. Every
    /// hand-picked case above held while the guard, a hand-written model of
    /// the parser, disagreed with it in modes nobody wrote a case for:
    /// `<noscript><svg></noscript><style>` then twelve thousand `<div>` was
    /// counted two deep and took seven seconds to parse, and so did
    /// `<svg></p><section><br>` repeated. So each generated document is
    /// checked against the tree the parser builds, as written and repeated,
    /// since a shortfall that grows with repetition is one a page can make as
    /// large as it likes. A failure prints the smallest document found.
    #[test]
    fn the_guard_never_counts_fewer_levels_than_the_parser_builds() {
        let mut generator = Generator(0x9E37_79B9_7F4A_7C15);
        let mut failures = Vec::new();
        for _ in 0..DOCUMENTS {
            let length = 2 + generator.below(23);
            let tokens: Vec<&'static str> = (0..length)
                .map(|_| GRAMMAR[generator.below(GRAMMAR.len())])
                .collect();
            if disagreement(&tokens.concat()).is_some() {
                failures.push(tokens);
            }
        }
        let Some(smallest) = failures
            .iter()
            .take(12)
            .map(|tokens| minimise(tokens.clone()))
            .min_by_key(|tokens| (tokens.len(), tokens.concat().len()))
        else {
            return;
        };
        let doc = smallest.concat();
        panic!(
            "{} of {DOCUMENTS} generated documents are counted shallower than the parser builds \
             them, which admits pages the parser spends seconds on. The smallest found, {doc:?}: \
             {}",
            failures.len(),
            disagreement(&doc).unwrap_or_default()
        );
    }

    /// Proves the pages that got past the guard because it read them in a
    /// different insertion mode from the parser are refused, and an ordinary
    /// page using the same elements is parsed.
    ///
    /// At the head of a document the parser closes a `<noscript>` at the first
    /// element a head may not hold, so in `<noscript><svg></noscript>` the
    /// end tag is ignored and the parser stays in SVG, where `<style>` is not
    /// raw text and a `<div>` leads back to nesting HTML. `</p>` and `</br>`
    /// close SVG and `MathML` outright. The guard counted each two deep; with
    /// twelve thousand repetitions the first took seven seconds to parse and
    /// the second fourteen. A thousand is past the limit and quick to parse
    /// if the guard lets it through, so this fails on the outcome rather than
    /// on a timeout, and reports every page it got wrong.
    #[tokio::test]
    async fn pages_the_guard_once_read_in_the_wrong_mode_are_refused() -> Result<()> {
        let repeated = |unit: &str| unit.repeat(1_000);
        let mut wrong = Vec::new();
        for (shape, body) in [
            (
                "a <noscript> at the head holding <svg>",
                format!(
                    "<noscript><svg></noscript><style>{}</style>",
                    repeated("<div>")
                ),
            ),
            ("</p> inside SVG", repeated("<svg></p><section><br>")),
            ("</br> inside MathML", repeated("<math></br><section><br>")),
        ] {
            let outcome = parse(&typed(body.as_bytes(), Some("text/html"))?).await;
            if !matches!(outcome, Markup::TooDeep) {
                wrong.push(format!(
                    "{shape}: parsed rather than refused, and the parser nests it {} deep",
                    tree_depth(&parse_html(&body))
                ));
            }
        }

        let ordinary = typed(
            br##"<!DOCTYPE html><html><head><title>Shop</title>
            <noscript><link rel="stylesheet" href="/nojs.css"></noscript>
            <noscript><img src="/pixel.gif" alt=""></noscript></head>
            <body><header><a href="/"><svg viewBox="0 0 10 10"><title>Home</title>
            <path d="M0 0h10v10z"/></svg></a></header>
            <p>Items <svg><use href="#star"/></svg></p><br>
            <math><mi>x</mi></math>
            <noscript><p><a href="/page/2">Next page</a></p></noscript>
            </body></html>"##,
            Some("text/html"),
        )?;
        match parse(&ordinary).await {
            Markup::Document(doc) => {
                let links: Vec<String> = ordinary
                    .links_in(&doc)
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                if links != ["https://example.com/", "https://example.com/page/2"] {
                    wrong.push(format!("the ordinary page's links are read as {links:?}"));
                }
            }
            other => wrong.push(format!(
                "an ordinary page with <noscript>, inline SVG and MathML: {other:?} rather \
                 than parsed"
            )),
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }
}
