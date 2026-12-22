//! The `Response` type and helpers for decoding and parsing bodies.
//!
//! # Where this fits in the crawl
//!
//! The downloader produces a `Response` for every `Request` it fetches. The
//! response travels back through the downloader middleware chain (which may
//! turn it into a redirect or a retry), then through the spider middleware
//! chain, and finally into the spider callback that parses it.
//!
//! # What a response holds
//!
//! The body is kept as raw `Bytes`, exactly as received, because the
//! framework cannot know whether a page is HTML, JSON, or a binary file. The
//! helper methods decode on demand: `text` honours the charset declared in
//! `Content-Type`, decoding once for every reader and clone (`read_once.rs`
//! says why), `html` parses the decoded text with the `scraper` crate,
//! `json` deserialises the raw bytes with `serde_json`, and `feed` parses
//! the raw bytes as RSS 2.0, Atom, RDF or JSON Feed with `feed-rs`.
//!
//! `feed`, unlike `html`, is never called automatically: nothing here
//! sniffs a response's `Content-Type` or body to guess it is a feed, the
//! same "no auto-inference" rule `service`'s own domain schema holds
//! itself to elsewhere. A caller that already knows a URL is a feed (a
//! `service::model::Path` marked as one, say) calls this directly.
//!
//! Every response also carries the `Request` that produced it, so spiders can
//! read the request's `meta` (depth, retries, custom values) while parsing.
//!
//! # Following links
//!
//! `follow` and `follow_all` resolve relative `href`s against the final
//! response URL (after redirects), so `../next` in a page fetched from
//! `https://x/a/b` becomes `https://x/next`. `links`, `links_in` and
//! `follow_in` resolve against `base_in` instead, which honours a document's
//! `<base href>`.
//!
//! # Read next
//!
//! `request.rs` for the request side, `markup.rs` for the page's base
//! `base_in` reads, `linkextractor.rs` for filtering the
//! links `links_in` returns all of, and `spider.rs` for how callbacks consume
//! responses.

use std::sync::Arc;

use bytes::Bytes;
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};
use http::{HeaderMap, StatusCode, header};
use scraper::Html;
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::{Error, Result};
use crate::linkextractor::LinkExtractor;
pub use crate::markup::{Markup, Unread};
use crate::read_once::{ReadFrom, Shared, TextSource};
use crate::request::{Purpose, RedactedUrl, Request, redacted_headers};
use crate::shown::shown;
use jsonpath_rust::JsonPath as _;

/// A downloaded HTTP response together with the request that produced it.
///
/// Only `Clone` is derived: responses are not serialised, they live for the
/// duration of one callback. Cloning is cheap for the body (`Bytes` is
/// reference counted) but copies the headers and request. `Debug` is written
/// by hand below, so it hides credentials by the rules `request.rs` holds.
#[derive(Clone)]
pub struct Response {
    /// Final URL after redirects. May differ from `request.url` when the
    /// downloader followed `Location` headers itself.
    pub url: Url,
    /// HTTP status code, for example `200` or `404`.
    pub status: StatusCode,
    /// Response headers as received, with names lower-cased by `http`.
    pub headers: HeaderMap,
    /// Raw response body. Undecoded so that binary content is preserved;
    /// use `text`, `html`, or `json` to interpret it.
    pub body: Bytes,
    /// The request that produced this response, including its `meta`.
    pub request: Request,
    /// The body decoded and parsed, once for every reader and every clone
    /// (`read_once.rs`).
    read: Shared,
}

/// Prints every field as a derived `Debug` would, with the credentials in
/// its headers shown as `Sensitive` and its request printed by `Request`'s
/// own `Debug`, both by `CREDENTIAL_HEADERS` and `CREDENTIAL_META` in
/// `request.rs`, and its URL without a user name or password, by
/// `RedactedUrl`. The body is printed as its length, `<n bytes>`, as a
/// request's is.
///
/// It used to be derived. A server's `Set-Cookie` was printed as it came, and
/// the request by a `Debug` that printed a proxy password serialisation left
/// out. The body was printed byte for byte after a request's no longer was: a
/// login response carrying a session token, or any page only a signed-in crawl
/// is served, reached every `{response:?}`.
impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("url", &RedactedUrl(&self.url))
            .field("status", &self.status)
            .field("headers", &redacted_headers(&self.headers, Purpose::Print))
            .field("body", &crate::request::BodyLength(self.body.len()))
            .field("request", &self.request)
            // What the readers share of the body is the body again, decoded
            // or parsed: printed as no more than the body is.
            .finish_non_exhaustive()
    }
}

impl Response {
    /// Assembles a response.
    ///
    /// Every argument is moved in; nothing is copied or validated because
    /// the downloader already has owned values for all of them.
    #[must_use]
    pub fn new(
        request: Request,
        url: Url,
        status: StatusCode,
        headers: HeaderMap,
        body: Bytes,
    ) -> Self {
        Self {
            url,
            status,
            headers,
            body,
            request,
            read: Shared::default(),
        }
    }

    /// Whether the status code is in the 2xx range.
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.status.is_success()
    }

    /// The callback name carried by the originating request.
    #[must_use]
    pub fn callback(&self) -> Option<&str> {
        // `as_deref` borrows the `String` inside the `Option` as a `&str`, so
        // the caller gets a view without the request giving up ownership.
        self.request.callback.as_deref()
    }

    /// The `Content-Type` header value, if present and valid UTF-8.
    #[must_use]
    pub fn content_type(&self) -> Option<&str> {
        // Header values are bytes, not strings, because HTTP allows
        // non-UTF-8 values. `to_str` fails on such values and `.ok()` turns
        // that failure into `None`.
        self.headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
    }

    /// The charset declared in the `Content-Type` header, if any.
    ///
    /// Handles `text/html; charset=utf-8`, quoted values, spaces around `=`,
    /// and any capitalisation of the parameter name.
    #[must_use]
    pub fn charset(&self) -> Option<&str> {
        // `?` works on `Option` too: if there is no `Content-Type` the
        // function returns `None` right here.
        self.content_type()?
            // A media type looks like `type/subtype; k=v; k2=v2`.
            .split(';')
            .map(str::trim)
            // `split_once` returns `None` for parts without `=`, such as the
            // leading `text/html`; `filter_map` drops those.
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
            // Strip surrounding quotes, which are allowed by the HTTP spec.
            .map(|(_, value)| value.trim().trim_matches('"'))
    }

    /// The body decoded as text, honouring the declared charset and any BOM,
    /// falling back to UTF-8 with replacement characters.
    ///
    /// The body is decoded once, the first time any reader asks, and the
    /// text shared by every later call and every clone of the response: the
    /// meta-refresh middleware, the guarded parse and a spider's own reads
    /// all read the one text. A response whose `body` or `Content-Type` was
    /// replaced since is decoded afresh.
    #[must_use]
    pub fn text(&self) -> Arc<str> {
        self.text_source().text()
    }

    /// What [`Response::text`] decodes, and where the text is shared: owned,
    /// for a reader on the blocking pool, where the response's headers do not
    /// go.
    pub(crate) fn text_source(&self) -> TextSource {
        TextSource {
            key: self.read_key(),
            shared: self.read.clone(),
        }
    }

    /// What is read from this response once is kept under: its body and the
    /// encoding it decodes with.
    pub(crate) fn read_key(&self) -> ReadFrom {
        ReadFrom::new(self.body.clone(), self.encoding())
    }

    /// The slot this response's readers share (`read_once.rs`).
    pub(crate) fn shared_read(&self) -> &Shared {
        &self.read
    }

    /// The encoding [`Response::text`] decodes the body with: the charset of
    /// the `Content-Type` header, else the one the document declares in its
    /// first kilobyte, else UTF-8.
    ///
    /// Separate from `text` for the readers that decode the body on the
    /// blocking pool ([`Response::text_source`]): the headers stay behind
    /// with the response.
    pub(crate) fn encoding(&self) -> &'static Encoding {
        // `Encoding::for_label` maps names like `iso-8859-1` or `latin1` to
        // an encoder; unknown labels yield `None`. The header is asked first,
        // then the document itself, and only then does UTF-8 stand in.
        self.charset()
            .and_then(|label| Encoding::for_label(label.as_bytes()))
            .or_else(|| declared_charset(&self.body))
            .unwrap_or(UTF_8)
    }

    /// Parses the body as an HTML document.
    ///
    /// Parsing is tolerant, like a browser: malformed markup still yields a
    /// tree. It is also relatively expensive, so parse once and reuse the
    /// `Html` value rather than calling this repeatedly.
    ///
    /// It parses whatever it is given, inline, with no guard against a
    /// document built to be slow to parse: the parser's cost is quadratic in
    /// nesting depth, so a page of nothing but opening tags can hold the
    /// calling task for minutes. A spider facing arbitrary pages calls
    /// [`Response::document`] instead, the guarded parse the crate's own
    /// spiders and middleware use, which also checks the `Content-Type` and
    /// moves the parse to tokio's blocking pool.
    ///
    /// The tree is the one those readers get: parsed with scripting off, as
    /// a browser without JavaScript parses it, since the crawler runs none.
    /// The contents of `<noscript>` are elements, so the links and structured
    /// data a page offers such a client are there to select, as they are to
    /// Scrapy's lxml. A parser that runs scripts keeps them as one run of
    /// text instead.
    #[must_use]
    pub fn html(&self) -> Html {
        crate::markup::parse_html(&self.text())
    }

    /// Parses the body as HTML the way the crate's own readers do, for a
    /// spider facing arbitrary pages: only when its `Content-Type` is markup
    /// (or absent), on tokio's blocking pool rather than the calling worker,
    /// and stopped, rather than finished, once the document nests or costs
    /// past the nesting guard's limits (see [`markup_depth`]).
    ///
    /// A refused document is logged, and counted in the crawl's
    /// `markup/refused_too_deep` statistic when called from inside a crawl,
    /// once per response however many readers refuse it. Parse once and read
    /// the tree with the `_in` methods ([`Response::links_in`],
    /// [`Response::follow_in`], `Metadata::extract_in`) rather than parsing
    /// again.
    ///
    /// The tree is the one [`Response::html`] builds, scripting off.
    pub async fn document(&self) -> Markup {
        crate::markup::parse(self).await
    }

    /// Parses the body as [`Response::document`] does and runs `read` over
    /// the tree, both on tokio's blocking pool, handing back what `read`
    /// returns: how the crate's own spiders read a page.
    ///
    /// Prefer it to [`Response::document`] for a spider facing arbitrary
    /// pages. The tree `document` returns is read on the calling worker, and
    /// a page can make a reader do far more work than its size: a URL built
    /// per link from a long `<base href>`, the text of nested anchors copied
    /// once per anchor. `read` is given this response and the tree.
    ///
    /// # Errors
    ///
    /// [`Unread`] says why nothing was read: the body is not markup, was
    /// refused, or the parse or `read` failed (each logged). The first two
    /// are what the page is; the last is a read that did not finish, which
    /// a caller recording the page as read must not take for one.
    ///
    /// ```
    /// # async fn run(response: scratchy::response::Response) {
    /// let links = response
    ///     .read_document(|response, doc| response.links_in(doc))
    ///     .await
    ///     .unwrap_or_default();
    /// # let _ = links;
    /// # }
    /// ```
    pub async fn read_document<T, F>(&self, read: F) -> std::result::Result<T, Unread>
    where
        T: Send + 'static,
        F: FnOnce(&Response, &Html) -> T + Send + 'static,
    {
        crate::markup::read_or_why(self, read).await
    }

    /// Parses the body as a feed: RSS 2.0, Atom, RDF or JSON Feed, all
    /// unified by `feed-rs` into one `feed_rs::model::Feed` — a `title`
    /// and a `Vec<Entry>`, each entry its own `title`/`summary`/
    /// `content`/`links`/`published`/`authors`/`categories`. Relative
    /// links inside the feed (an entry's own `<link>`, say) resolve
    /// against this response's URL.
    ///
    /// # Why raw bytes, not [`Response::text`]
    ///
    /// `feed-rs` reads an XML feed's own `encoding="…"` declaration to
    /// decode it, and documents that handing it *already-decoded* text
    /// (as `text()` would, from the `Content-Type` header or a guessed
    /// default) can make it misread an already-UTF-8 stream as a
    /// different charset. So this hands over `self.body` undecoded,
    /// exactly as [`Response::json`] already does, for the same class of
    /// reason: the format carries its own charset, so decoding first is
    /// one guess too many.
    ///
    /// # Errors
    ///
    /// [`Error::Feed`] if the body is not a feed
    /// `feed-rs` recognises.
    pub fn feed(&self) -> Result<feed_rs::model::Feed> {
        Ok(feed_rs::parser::Builder::new()
            .base_uri(Some(self.url.as_str()))
            .build()
            .parse(self.body.as_ref())?)
    }

    /// Deserialises the body as JSON.
    ///
    /// `T: DeserializeOwned` means `T` must not borrow from the input, which
    /// is required because the body would outlive the call anyway but serde
    /// cannot prove that through a generic bound.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        // Parses the raw bytes directly; JSON is defined as UTF-8 so there
        // is no charset step. `?` converts `serde_json::Error` to `Error`.
        Ok(serde_json::from_slice(&self.body)?)
    }

    /// Selects values out of a JSON body with a `JSONPath` expression.
    ///
    /// [`Response::json`] deserialises a whole body into a type you name.
    /// This is the other half: pulling pieces out of a document whose shape
    /// you do not want to describe, which is what an API response usually
    /// calls for.
    ///
    /// ```
    /// # use scratchy::prelude::*;
    /// # fn demo(response: &scratchy::response::Response) -> scratchy::Result<()> {
    /// for title in response.json_path("$.articles[*].title")? {
    ///     println!("{title}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The expression follows RFC 9535, so `$` is the document, `.name` a
    /// field, `[*]` every element, `[?@.n > 2]` a filter.
    ///
    /// # Errors
    ///
    /// Fails when the body is not JSON, and when the expression is not a
    /// valid `JSONPath`. An expression that simply matches nothing is not an
    /// error; it returns an empty vector.
    pub fn json_path(&self, path: &str) -> Result<Vec<serde_json::Value>> {
        let document: serde_json::Value = self.json()?;
        // The query borrows from `document`, which is local, so the matches
        // are cloned out before it is dropped. A match is usually a small
        // scalar; cloning a large subtree is the caller asking for one.
        let found = document
            .query(path)
            .map_err(|err| Error::JsonPath(format!("{path}: {}", shown(&err))))?;
        Ok(found.into_iter().cloned().collect())
    }

    /// Selects nodes out of the body with an `XPath` expression, returning the
    /// text of each match.
    ///
    /// Available with the `xpath` feature, which links libxml2, the same
    /// engine Scrapy reaches through lxml. It is off by default because it
    /// is a C library and the release build cross-compiles.
    ///
    /// The parser is the HTML one, so real-world tag soup is handled the way
    /// a browser handles it rather than rejected the way an XML parser would.
    ///
    /// ```no_run
    /// # #[cfg(feature = "xpath")]
    /// # fn demo(response: &scratchy::response::Response) -> scratchy::Result<()> {
    /// for heading in response.xpath("//article//h2/text()")? {
    ///     println!("{heading}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Use [`Response::xpath_attr`] when the attribute is what you want;
    /// the text of an element node is its text, not its attributes.
    ///
    /// # Errors
    ///
    /// Fails when the document cannot be parsed at all, and when the
    /// expression is not valid `XPath`. An expression matching nothing returns
    /// an empty vector.
    #[cfg(feature = "xpath")]
    pub fn xpath(&self, expression: &str) -> Result<Vec<String>> {
        self.xpath_nodes(expression, libxml::tree::Node::get_content)
    }

    /// [`Response::xpath`] returning one attribute of each matched node
    /// rather than its text, skipping matches that do not carry it.
    ///
    /// # Errors
    ///
    /// Same as [`Response::xpath`].
    #[cfg(feature = "xpath")]
    pub fn xpath_attr(&self, expression: &str, attribute: &str) -> Result<Vec<String>> {
        let found = self.xpath_nodes(expression, |node| node.get_attribute(attribute))?;
        Ok(found.into_iter().flatten().collect())
    }

    /// Runs `expression` and maps each matched node.
    ///
    /// The document and the query context borrow from libxml2's own memory
    /// and cannot leave this function, which is why the caller passes in
    /// what to take from each node rather than receiving the nodes.
    #[cfg(feature = "xpath")]
    fn xpath_nodes<T>(
        &self,
        expression: &str,
        mut take: impl FnMut(&libxml::tree::Node) -> T,
    ) -> Result<Vec<T>> {
        use libxml::parser::Parser;
        use libxml::xpath::Context;

        // The HTML parser, not the XML one: a real page is rarely well-formed
        // XML, and rejecting it would make this useless on the web.
        crate::markup::count_parse();
        let document = Parser::default_html()
            .parse_string(self.text().as_bytes())
            .map_err(|err| {
                Error::Selector(format!("could not parse the document: {}", shown(&err)))
            })?;
        let mut context = Context::new(&document)
            .map_err(|()| Error::Selector("could not open an XPath context".to_owned()))?;
        let nodes = context
            .findnodes(expression, None)
            .map_err(|()| Error::Selector(format!("invalid XPath expression: {expression}")))?;
        Ok(nodes.iter().map(&mut take).collect())
    }

    /// Resolves `href` against the response URL and returns a `GET` request
    /// for it.
    ///
    /// Resolution uses the response URL, so a document declaring
    /// `<base href>` needs [`Response::follow_in`] instead; this method
    /// cannot see the base without parsing the body.
    ///
    /// # Errors
    ///
    /// Fails when `href` is not a valid relative or absolute reference, and
    /// when it resolves to a scheme the downloader cannot fetch. The second
    /// case is why this returns an error for an ordinary-looking
    /// `href="javascript:void(0)"`: scheduling it would cost a throttle slot
    /// and produce a crawl error. [`Response::follow_all`] drops those
    /// silently, which is usually what a spider wants.
    pub fn follow(&self, href: &str) -> Result<Request> {
        // `host::join` is `Url::join`'s standard relative resolution, with
        // `self.url` (the final URL, after redirects) as the base.
        Self::request_for(crate::host::join(&self.url, href)?)
    }

    /// Resolves each `href` against the response URL, skipping unparsable
    /// ones.
    ///
    /// The lifetime `'a` says the borrowed strings in the iterator may live
    /// for any duration independent of `self`; the function only reads them.
    /// `impl IntoIterator` accepts a `Vec`, a slice, or any iterator.
    pub fn follow_all<'a>(&self, hrefs: impl IntoIterator<Item = &'a str>) -> Vec<Request> {
        // `filter_map` keeps only the `Some` values, so bad links are dropped
        // silently instead of aborting the whole batch.
        hrefs
            .into_iter()
            .filter_map(|href| self.follow(href).ok())
            .collect()
    }

    /// Absolute `http(s)` URLs of every `<a href>` in the document, in order,
    /// without duplicates. Parses the body; use [`Response::links_in`] when
    /// the document is already parsed.
    #[must_use]
    pub fn links(&self) -> Vec<Url> {
        self.links_in(&self.html())
    }

    /// The base every relative reference in `doc` resolves against.
    ///
    /// That is the response URL, unless the document declares
    /// `<base href>`, in which case the declared value wins, resolved
    /// against the response URL if it is itself relative. Scrapy's link
    /// extractor and `urljoin` do this too.
    ///
    /// Ignoring it is not a small error: a page at `/docs/guide/page.html`
    /// declaring `<base href="/docs/">` means its `intro.html` is
    /// `/docs/intro.html`, and resolving against the response URL instead
    /// sends the crawl to `/docs/guide/intro.html`, which usually does not
    /// exist. The crawl then fetches 404s for every link on the page and
    /// never reaches the real ones.
    ///
    /// Only the first `<base>` with an `href` in tree order counts, as in the
    /// HTML specification, and one that does not parse is ignored. A `<base>`
    /// inside a `<template>` is not part of the document, so it does not
    /// count, as in a browser: read as one, `<template><base
    /// href="https://elsewhere.example/"></template>` sent every relative link
    /// on the page to another site. Scrapy, which reads the markup without
    /// that distinction, still honours such a base.
    #[must_use]
    pub fn base_in(&self, doc: &Html) -> Url {
        crate::markup::base(doc, &self.url)
    }

    /// [`Response::follow`] resolved against the document's own base.
    ///
    /// Use this over [`Response::follow`] whenever the parsed document is
    /// already in hand: it honours `<base href>`, which `follow` cannot see
    /// without parsing the body itself.
    ///
    /// It looks for the document's base on every call, a walk of the whole
    /// page: for every link of a page, take [`Response::base_in`] once and
    /// use [`Response::follow_from`].
    ///
    /// # Errors
    ///
    /// Same as [`Response::follow`]: an unresolvable reference, or one whose
    /// scheme cannot be downloaded.
    pub fn follow_in(&self, doc: &Html, href: &str) -> Result<Request> {
        Self::follow_from(&self.base_in(doc), href)
    }

    /// [`Response::follow`] resolved against `base`, the document's own
    /// base as [`Response::base_in`] found it: the way to follow many links
    /// of one page, which a spider following every link of a page took a
    /// walk of the page for each.
    ///
    /// # Errors
    ///
    /// Same as [`Response::follow`]: an unresolvable reference, or one whose
    /// scheme cannot be downloaded.
    pub fn follow_from(base: &Url, href: &str) -> Result<Request> {
        Self::request_for(crate::host::join(base, href)?)
    }

    /// Turns a resolved URL into a request, refusing schemes the downloader
    /// cannot fetch.
    ///
    /// `javascript:`, `mailto:` and `data:` appear in ordinary markup all the
    /// time, most often as `href="javascript:void(0)"` on a control that is
    /// not really a link. Scheduling one costs a throttle slot and a crawl
    /// error every time, so they are refused at the point a request would be
    /// built rather than somewhere downstream.
    fn request_for(url: Url) -> Result<Request> {
        if !crate::host::is_fetchable(&url) {
            return Err(Error::other(format!(
                "cannot follow {}: only http and https can be downloaded",
                url.scheme()
            )));
        }
        Ok(Request::from_url(url))
    }

    /// [`Response::links`] over an already parsed document.
    ///
    /// Relative references resolve against [`Response::base_in`], fragments
    /// are stripped, and only `http` and `https` schemes are kept, because
    /// `mailto:`, `javascript:`, and friends cannot be downloaded.
    ///
    /// # Why this delegates
    ///
    /// Walking the anchors, resolving each against the base, dropping the
    /// fragment, refusing an unfetchable scheme and de-duplicating is
    /// exactly what [`LinkExtractor`] does, and a second copy of it here is
    /// a second place for one of those steps to go missing — which is the
    /// mistake `host.rs` was created to stop being repeated. This method is
    /// the extractor with `<a href>` as its only tag, which is what it has
    /// always meant; it keeps `<area>` out of the answer, unlike the
    /// extractor's own default, because widening what an existing method
    /// returns would change every crawl that calls it.
    #[must_use]
    pub fn links_in(&self, doc: &Html) -> Vec<Url> {
        // `let ... else` binds the pattern or runs the `else` block, which
        // must diverge (return, continue, break). `"a"` is a literal that
        // always parses, but the `Result` still has to be handled somehow,
        // and returning an empty list is the graceful choice.
        let Ok(extractor) = LinkExtractor::new().tags(["a"]) else {
            return Vec::new();
        };
        extractor
            .extract_in(self, doc)
            .into_iter()
            .map(|link| link.url)
            .collect()
    }
}

/// How deeply the HTML parser nests the elements of `body`, found by parsing
/// it within budgets that stop the parse once it grows costly, and
/// `usize::MAX` when they do.
///
/// # Why a caller asks this before parsing
///
/// The HTML parser's cost is quadratic in nesting depth, and a document of
/// nothing but opening tags is trivial to produce: measured against this
/// crate's own parser in a release build, 80 KB of nested `<div>` took
/// 0.45 seconds, 320 KB took 7 seconds and 640 KB took 34, quadrupling with
/// every doubling. A megabyte did not finish in twenty-five minutes. Every
/// one of those is far below the default body size cap, so size alone does
/// not tell you that a document is dangerous, and once [`Response::html`] is
/// running it is too late to ask.
///
/// # What is counted
///
/// The depth of the tree the parser builds, not counting the `<html>` and
/// `<body>` every document is built inside, and not tags. A tag count gets
/// both kinds of page wrong: a dropdown of 600 `<option>` with no
/// `</option>` counts 600 levels, though the parser closes each option at
/// the next and nests the list two deep, so an ordinary page was refused and
/// lost its links; and 12 000 `<div/>` count none, though HTML ignores the
/// slash on an element that is not void and the parser nests all of them.
///
/// The count once came from a hand-written model of the parser's rules, and
/// counted pages shallow wherever the model missed one: a `<noscript>` at the
/// head of a document holding `<svg>`, or `</p>` inside SVG, let through
/// pages the parser built twelve thousand deep. It is the parser's own tree
/// builder that counts now, so the depth is the depth it builds.
///
/// # When the answer is `usize::MAX`
///
/// Some markup is expensive without being deep. The parser keeps a list of
/// formatting elements still in effect (`<b>`, `<font>`, `<a>` and the like),
/// and re-creates the ones a block closed inside the next text: five hundred
/// distinct `<b>` closed by one `</div>`, then `<p>x</p>` repeated, is never
/// more than 502 levels deep, yet 165 KB of it took the parser 1.6 seconds
/// and ten million elements. A document that makes the parser create more
/// elements and attributes than its body spells out, by more than 65 536 or
/// by as many again, is reported as `usize::MAX`, deeper than any limit a
/// caller picks.
///
/// So is a document that makes the parser search its open elements over and
/// over. Before it opens a `<p>` the parser looks for an open `<p>` to close,
/// down the stack to the first element that bounds the search, which a
/// `<div>` does not: five hundred `<div>` and then `<p>x</p>` repeated is 501
/// levels deep, and every paragraph searches all five hundred, 2.4 seconds
/// for 10 MB. The parse counts every step the parser takes through its
/// elements, and a document past a budget that grows with the body is
/// reported as `usize::MAX` too.
///
/// This parses the body and throws the tree away, so on an ordinary page it
/// costs what [`Response::html`] costs, and on any other no more than the
/// budgets allow, in proportion to the body. The crate's own readers do not
/// call it: they run one guarded parse and read its tree, on tokio's
/// blocking pool, as [`Response::document`] does for any caller. A caller
/// that wants the depth alone, on an async worker, should run this there too.
#[must_use]
pub fn markup_depth(body: &[u8]) -> usize {
    crate::nesting::depth(body)
}

/// The charset a document declares about itself, from the start of its body.
///
/// # Why the header is not enough
///
/// Plenty of servers send `Content-Type: text/html` with no charset while the
/// document names one in a `<meta>` tag, which is where a browser then reads
/// it from. Decoding such a page as UTF-8 does not merely mangle the text: a
/// path containing non-ASCII characters becomes a run of replacement
/// characters, and the crawler then percent-encodes those and issues an HTTP
/// request for a URL that never existed. The real page is unreachable and
/// nothing in the report says why.
///
/// Both spellings are recognised, `<meta charset="shift_jis">` and
/// `<meta http-equiv="content-type" content="text/html; charset=shift_jis">`,
/// by looking for the label rather than parsing the markup: this runs before
/// the document can be parsed, since parsing needs the encoding.
///
/// Only the first kilobyte is examined, as the specification's own
/// pre-scan does, so a body that merely mentions the word later is not
/// mistaken for a declaration. A byte order mark still wins over whatever is
/// found here, because `encoding_rs` checks it while decoding.
///
/// As in the specification's pre-scan, a label no encoding answers to is
/// passed over for the next `charset`, and a document that declares itself
/// UTF-16, or `x-user-defined`, is read as UTF-8, or windows-1252: markup
/// that can be scanned in ASCII is in neither. Taking the first label found,
/// `var charset = pick()` in an inline script made the page UTF-8 whatever its
/// `<meta>` said after it, and `<meta charset="utf-16">` decoded an ASCII page
/// as UTF-16, which has no `<a href>` in it at all.
fn declared_charset(body: &[u8]) -> Option<&'static Encoding> {
    /// How far into the body a declaration is looked for.
    const PRESCAN: usize = 1024;

    let head = &body[..body.len().min(PRESCAN)];
    // Lossy is right here: the point is to find an ASCII keyword, and
    // whatever the real encoding turns out to be, `charset` is spelled in
    // ASCII in every encoding this could be.
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    let mut from = 0;
    while let Some(offset) = text[from..].find("charset") {
        let after = from + offset + "charset".len();
        from = after;
        // Skip the spaces, the `=` and any opening quote between the keyword
        // and the label itself.
        let label: String = text[after..]
            .chars()
            .skip_while(|c| c.is_whitespace() || *c == '=' || *c == '"' || *c == '\'')
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
            .collect();
        let Some(encoding) = Encoding::for_label(label.as_bytes()) else {
            continue;
        };
        return Some(if encoding == UTF_16BE || encoding == UTF_16LE {
            UTF_8
        } else if encoding == X_USER_DEFINED {
            WINDOWS_1252
        } else {
            encoding
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::css;

    /// Builds a `200 OK` response for `https://example.com/dir/page` with the
    /// given body and `Content-Type`, so each test can focus on one behaviour.
    fn html_response(body: &str, content_type: &str) -> Result<Response> {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, content_type.parse()?);
        let request = Request::get("https://example.com/dir/page")?;
        // The request is cloned because `Response::new` takes ownership of
        // it, while `request.url` is also moved out for the `url` argument.
        Ok(Response::new(
            request.clone(),
            request.url,
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body.as_bytes()),
        ))
    }

    /// Proves that a quoted `charset` parameter is extracted and that UTF-8
    /// bodies decode unchanged.
    #[test]
    fn extracts_charset_and_decodes() -> Result<()> {
        let response = html_response("caf\u{e9}", "text/html; charset=\"utf-8\"")?;
        assert_eq!(response.charset(), Some("utf-8"));
        assert_eq!(&*response.text(), "caf\u{e9}");
        Ok(())
    }

    /// Proves that `Charset`, `CHARSET`, and spaces around `=` are all
    /// accepted, since servers are inconsistent about them.
    #[test]
    fn charset_parameter_name_is_case_insensitive() -> Result<()> {
        let response = html_response("caf\u{e9}", "text/html; Charset=UTF-8")?;
        assert_eq!(response.charset(), Some("UTF-8"));
        let response = html_response("", "text/html;CHARSET = \"iso-8859-1\"")?;
        assert_eq!(response.charset(), Some("iso-8859-1"));
        Ok(())
    }

    /// Proves that a non-UTF-8 charset is honoured: the single byte `0xE9`
    /// is `e` with an acute accent in Latin-1 but invalid on its own in UTF-8.
    #[test]
    fn decodes_latin1() -> Result<()> {
        let request = Request::get("https://example.com/")?;
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            "text/html; charset=iso-8859-1".parse()?,
        );
        let response = Response::new(
            request.clone(),
            request.url,
            StatusCode::OK,
            headers,
            Bytes::from_static(&[0x63, 0x61, 0x66, 0xE9]),
        );
        assert_eq!(&*response.text(), "caf\u{e9}");
        Ok(())
    }

    /// Proves the depth separates ordinary markup from a document built to
    /// be expensive to parse, and survives the shapes real pages contain.
    #[test]
    fn markup_depth_counts_the_depth_the_parser_builds() {
        assert_eq!(markup_depth(b""), 0);
        assert_eq!(markup_depth(b"<p>hello</p>"), 1);
        // `<html>` and `<body>` are built around every document, written or
        // not, and not counted.
        assert_eq!(markup_depth(b"<html><body><p>hi</p></body></html>"), 1);
        // Void elements never stay open, so a run of them is one level.
        assert_eq!(markup_depth(b"<div><br><br><br><img src=x></div>"), 2);
        // So is a self-closing tag, whatever its attributes contain.
        assert_eq!(markup_depth(br#"<div><img src="http://a/b" /></div>"#), 2);
        // Stray closing tags are ordinary in real markup.
        assert_eq!(markup_depth(b"</div></div><p>x</p>"), 1);
        // Comments, doctypes and a bare `<` in text are not elements.
        assert_eq!(markup_depth(b"<!DOCTYPE html><!-- c --><p>a < b</p>"), 1);
        // And the shape this exists for: deep, and past a few thousand levels
        // more costly than any budget, since every `<div>` searches the ones
        // before it.
        assert_eq!(markup_depth(&b"<div>".repeat(500)), 500);
        assert_eq!(markup_depth(&b"<div>".repeat(5_000)), usize::MAX);
    }

    /// Proves the shapes ordinary pages take are counted as the parser nests
    /// them, not as their tags add up.
    ///
    /// Each is 600 elements whose end tags the page leaves out, or which the
    /// parser closes for it. Counting tags put every one past the limit of
    /// 512, so the page was refused and its links lost, though the parser
    /// reads each of them in under ten milliseconds.
    #[test]
    fn markup_the_parser_closes_implicitly_is_shallow() {
        let many = |unit: &str| unit.repeat(600);
        let anchors = (0..600)
            .map(|item| format!("<li><a href=/{item}>item {item}"))
            .collect::<Vec<_>>()
            .concat();
        for (shape, body, deepest) in [
            (
                "a dropdown without </option>",
                format!("<select>{}</select>", many("<option>1999")),
                2,
            ),
            (
                "options in groups",
                format!(
                    "<select>{}</select>",
                    many("<optgroup label=g><option>a<option>b")
                ),
                3,
            ),
            (
                "a list without </li>",
                format!("<ul>{}</ul>", many("<li>item")),
                2,
            ),
            ("paragraphs without </p>", many("<p>text"), 1),
            (
                "paragraphs closed by blocks",
                many("<p>text<div>block</div>"),
                1,
            ),
            (
                "a table without </tr> or </td>",
                format!("<table>{}</table>", many("<tr><td>a<td>b")),
                4,
            ),
            (
                "a definition list without end tags",
                format!("<dl>{}</dl>", many("<dt>term<dd>definition")),
                2,
            ),
            (
                "ruby without end tags",
                format!("<ruby>{}</ruby>", many("<rb>base<rt>text")),
                2,
            ),
            // The parser re-creates the bold in every paragraph, but keeps
            // no more than three identical ones.
            (
                "a bold left open in every paragraph",
                many("<p><b>text</p>"),
                5,
            ),
            (
                "an anchor left open in every item",
                format!("<ul>{anchors}</ul>"),
                3,
            ),
            (
                "inline icons",
                many(r#"<svg viewBox="0 0 1 1"><g><path d="M0"/><title>icon</title></g></svg>"#),
                3,
            ),
        ] {
            let depth = markup_depth(body.as_bytes());
            assert!(
                depth <= deepest,
                "{shape}: counted {depth} levels, where the parser nests it {deepest}"
            );
        }
    }

    /// Proves markup built to be slow to parse is counted past the limit,
    /// including the shapes a count of tags let through.
    ///
    /// Each shape took the parser from a hundred milliseconds to half a
    /// second at twelve thousand elements, in a release build, and its cost
    /// grows with the square of that. A thousand is past the limit and
    /// quick to scan.
    #[test]
    fn markup_built_to_be_slow_to_parse_is_deep() {
        let limit = crate::markup::MAX_NESTING;
        let many = |unit: &str| unit.repeat(1_000);
        for (shape, body) in [
            ("nested blocks", many("<div>")),
            ("nested lists", many("<ul><li>")),
            ("nested tables", many("<table><tr><td>")),
            ("nested inline elements", many("<span>")),
            ("nested formatting elements", many("<b><i>")),
            // HTML ignores the slash on an element that is not void.
            ("self-closed blocks", many("<div/>")),
            // Outside SVG and `MathML`, `<![CDATA[` is a declaration that
            // ends at the first `>`.
            (
                "blocks after an HTML CDATA marker",
                format!("<![CDATA[{}]]>", many("<div>")),
            ),
            // An SVG `<title>` holds HTML, not text.
            (
                "blocks in an SVG title",
                format!("<svg><title>{}", many("<div>")),
            ),
            // In `MathML`, neither `<title>` nor `<style>` holds raw text.
            (
                "blocks in a MathML style",
                format!("<math><title><style>{}", many("<div>")),
            ),
            // `<div>` leaves SVG, where its slash would have closed it.
            (
                "self-closed blocks in SVG",
                format!("<svg>{}", many("<div/>")),
            ),
            // An inline end tag stops at the first block opened inside it.
            (
                "blocks inside a closed span",
                format!("<span>{}</span>", "<div>".repeat(400)).repeat(3),
            ),
            // The adoption agency leaves the block open.
            ("formatting closed around a block", many("<b><div>x</b>")),
        ] {
            let depth = markup_depth(body.as_bytes());
            assert!(
                depth > limit,
                "{shape}: counted {depth}, within the limit of {limit}"
            );
        }
    }

    /// Proves markup that makes the parser re-create formatting elements
    /// over and over is reported as past any limit, while a page that
    /// leaves a few open is not.
    ///
    /// The cost is not depth. Each paragraph re-creates every distinct
    /// formatting element left open before it: 94 KB of the first shape took
    /// the parser 2.7 seconds and 12.5 million elements, and the third,
    /// never deeper than 502, took 1.6 seconds for 165 KB.
    #[test]
    fn markup_that_keeps_re_creating_formatting_is_refused() {
        let distinct = (0..1_000)
            .map(|id| format!("<p><b id={id}>x</p>"))
            .collect::<Vec<_>>()
            .concat();
        let without_text = (0..1_000)
            .map(|id| format!("<p><b id={id}></p>"))
            .collect::<Vec<_>>()
            .concat();
        let open = (0..500)
            .map(|id| format!("<b id={id}>"))
            .collect::<Vec<_>>()
            .concat();
        let closed_once = format!("<div>{open}</div>{}", "<p>x</p>".repeat(20_000));
        // Attributes differing only in case are different to the parser.
        let cased = (0..1_000_u32)
            .map(|id| {
                let id: String = (0..12)
                    .map(|bit| if (id >> bit) & 1 == 1 { 'A' } else { 'a' })
                    .collect();
                format!("<p><b id={id}>x</p>")
            })
            .collect::<Vec<_>>()
            .concat();
        for (shape, body) in [
            ("a distinct bold in every paragraph", distinct),
            ("the same with no text", without_text),
            ("five hundred closed at once", closed_once),
            ("ids differing in case", cased),
        ] {
            assert_eq!(markup_depth(body.as_bytes()), usize::MAX, "{shape}");
        }

        // Identical ones: the parser keeps three, whatever the page's length.
        assert_eq!(markup_depth("<p><b>x</p>".repeat(20_000).as_bytes()), 5);
    }

    /// Proves markup that makes the parser search its open elements over and
    /// over is reported as past any limit, while ordinary pages several
    /// megabytes long are not.
    ///
    /// Each refused shape keeps five hundred `<div>` open, under the depth
    /// limit, then repeats a tag whose handling searches all of them: 50 to
    /// 100 steps down the stack for every byte, where 34 263 real HTML files
    /// never passed 0.33. The parser spends about 4 ns a step; 10 MB of the
    /// paragraphs took it 2.4 seconds.
    #[test]
    fn markup_that_searches_its_open_elements_over_and_over_is_refused() {
        let under_open_blocks = |unit: &str| {
            format!(
                "{}{}",
                "<div>".repeat(500),
                unit.repeat(200_000 / unit.len())
            )
        };
        for (shape, body) in [
            ("paragraphs", under_open_blocks("<p>x</p>")),
            ("list items", under_open_blocks("<li>x")),
            ("headings", under_open_blocks("<h2>x</h2>")),
        ] {
            assert_eq!(markup_depth(body.as_bytes()), usize::MAX, "{shape}");
        }

        // Ordinary shapes several megabytes long stay within the budget, and
        // so does a badly generated page two hundred levels deep holding a
        // long list, the costliest ordinary shape found.
        let many = |unit: &str, times: usize| unit.repeat(times);
        let items = (0..40_000)
            .map(|item| format!("<li><a href=/{item}>item {item}</a></li>"))
            .collect::<Vec<_>>()
            .concat();
        for (shape, body, deepest) in [
            (
                "a table without end tags",
                format!("<table>{}</table>", many("<tr><td>a<td>b", 200_000)),
                4,
            ),
            (
                "a bold left open in every paragraph",
                many("<p><b>text</p>", 200_000),
                5,
            ),
            (
                "a dropdown without </option>",
                format!("<select>{}</select>", many("<option>1999", 200_000)),
                2,
            ),
            (
                "a long list two hundred levels deep",
                format!("{}<ul>{items}</ul>", "<div>".repeat(200)),
                203,
            ),
        ] {
            let depth = markup_depth(body.as_bytes());
            assert!(
                depth <= deepest,
                "{shape}: counted {depth} levels, where the parser nests it {deepest}"
            );
        }
    }

    /// Proves text that only looks like markup is not counted: only the
    /// element holding it is.
    ///
    /// Scripts, style sheets, text areas, titles and comments routinely hold
    /// markup as text: a template in a script string, a snippet in a code
    /// sample. Counting it refused pages the parser reads in milliseconds.
    #[test]
    fn text_that_looks_like_markup_is_not_counted() {
        let tags = "<div>".repeat(5_000);
        for (shape, body, depth) in [
            (
                "a script string",
                format!(r#"<script>var t = "{tags}";</script><p>x</p>"#),
                1,
            ),
            (
                "a script template",
                format!("<script>let t = `{tags}`;</SCRIPT >"),
                1,
            ),
            ("a style sheet", format!("<style>/* {tags} */</style>"), 1),
            ("a text area", format!("<textarea>{tags}</textarea>"), 1),
            ("a title", format!("<title>{tags}</title>"), 1),
            ("a comment", format!("<!-- {tags} -->"), 0),
            ("CDATA in SVG", format!("<svg><![CDATA[{tags}]]></svg>"), 1),
            ("an attribute value", format!(r#"<img alt="{tags}">"#), 1),
        ] {
            assert_eq!(markup_depth(body.as_bytes()), depth, "{shape}");
        }
    }

    /// Proves `XPath` selection over real-world markup: text, attributes, a
    /// query that matches nothing, and a malformed expression.
    ///
    /// The document is deliberately not well-formed XML, because the pages a
    /// crawler meets are not: an unclosed paragraph and an unquoted
    /// attribute would stop an XML parser dead, and the HTML parser handles
    /// them the way a browser does.
    #[cfg(feature = "xpath")]
    #[test]
    fn xpath_selects_over_tag_soup() -> Result<()> {
        let response = html_response(
            r#"<html><body><article>
                 <h2>First</h2><p>one
                 <a href=/a class=link>link a</a>
               </article><article>
                 <h2>Second</h2><p>two
                 <a href="/b">link b</a>
               </article></body></html>"#,
            "text/html",
        )?;

        assert_eq!(
            response.xpath("//article/h2/text()")?,
            vec!["First".to_owned(), "Second".to_owned()]
        );
        assert_eq!(
            response.xpath_attr("//a", "href")?,
            vec!["/a".to_owned(), "/b".to_owned()],
            "an unquoted attribute is read the way a browser reads it"
        );
        // Only one of the two anchors carries the class, and the one that
        // does not is skipped rather than yielding an empty string.
        assert_eq!(
            response.xpath_attr("//a", "class")?,
            vec!["link".to_owned()]
        );
        // Matching nothing is an ordinary answer.
        assert_eq!(
            response.xpath("//nonexistent")?,
            [] as [std::string::String; 0]
        );
        // A malformed expression is not.
        assert!(response.xpath("//[[").is_err());
        Ok(())
    }

    /// Proves selecting out of a JSON body: fields, wildcards, filters, a
    /// query that matches nothing, and the two ways it can fail.
    #[test]
    fn json_path_selects_out_of_a_json_body() -> Result<()> {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, "application/json".parse()?);
        let request = Request::get("https://example.com/api")?;
        let response = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::from_static(
                br#"{"articles":[{"title":"one","votes":5},{"title":"two","votes":1}]}"#,
            ),
        );

        assert_eq!(
            response.json_path("$.articles[*].title")?,
            vec![serde_json::json!("one"), serde_json::json!("two")]
        );
        assert_eq!(
            response.json_path("$.articles[0].votes")?,
            vec![serde_json::json!(5)]
        );
        // A filter, which is the reason to have a query language rather than
        // an index.
        assert_eq!(
            response.json_path("$.articles[?@.votes > 2].title")?,
            vec![serde_json::json!("one")]
        );
        // Matching nothing is an ordinary answer, not a failure.
        {
            let json_path = response.json_path("$.missing")?;
            assert!(json_path.is_empty(), "{json_path:?}");
        }
        // A malformed expression is.
        assert!(response.json_path("$.articles[").is_err());

        // So is a body that is not JSON at all.
        let html = html_response("<p>not json</p>", "text/html")?;
        assert!(html.json_path("$.anything").is_err());
        Ok(())
    }

    /// Proves the document's own charset declaration is used when the
    /// header omits one, and that the links it produces are real.
    ///
    /// Decoding a `Shift_JIS` page as UTF-8 turns a path with Japanese
    /// characters into replacement characters, which are then percent-encoded
    /// into a URL that never existed. The crawler fetched those, never
    /// reached the real page, and nothing in the report said why.
    #[test]
    fn a_charset_declared_in_the_document_is_honoured() -> Result<()> {
        // `<a href="/検索">` encoded in Shift_JIS, with the declaration the
        // header does not carry.
        let mut body: Vec<u8> = br#"<meta charset="shift_jis"><a href="/"#.to_vec();
        body.extend_from_slice(&[0x8C, 0x9F, 0x8D, 0xF5]); // 検索
        body.extend_from_slice(br#"">s</a>"#);

        let mut headers = HeaderMap::new();
        // No charset parameter, which is the case this exists for.
        headers.insert(header::CONTENT_TYPE, "text/html".parse()?);
        let request = Request::get("https://example.com/dir/page")?;
        let response = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::from(body),
        );

        assert!(
            response.text().contains('\u{691c}'),
            "the body must decode with the declared encoding: {}",
            response.text()
        );
        let links = response.links();
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].as_str(),
            "https://example.com/%E6%A4%9C%E7%B4%A2",
            "the link must be the real path, not a run of replacement characters"
        );

        // A header charset still wins over the document's own claim.
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, "text/html; charset=utf-8".parse()?);
        let utf8 = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::from_static("<meta charset=\"shift_jis\">caf\u{e9}".as_bytes()),
        );
        assert!(
            utf8.text().contains('\u{e9}'),
            "the header is authoritative"
        );
        Ok(())
    }

    /// Proves the document's declaration is read as the specification's
    /// pre-scan reads it: a `charset` whose label names no encoding, as in an
    /// inline script, is passed over for the `<meta>` after it, and UTF-16
    /// and `x-user-defined` declared in ASCII markup read as UTF-8 and
    /// windows-1252.
    #[test]
    fn a_declaration_is_read_as_the_pre_scan_reads_it() {
        let rows: &[(&[u8], &Encoding)] = &[
            (
                b"<script>var charset = pick();</script><meta charset=\"shift_jis\">",
                encoding_rs::SHIFT_JIS,
            ),
            (b"<meta charset=\"utf-16\"><a href=/x>x</a>", UTF_8),
            (b"<meta charset=\"UTF-16BE\">", UTF_8),
            (b"<meta charset=\"x-user-defined\">", WINDOWS_1252),
            (b"<meta charset=\"latin1\">", WINDOWS_1252),
        ];
        for &(body, expected) in rows {
            assert_eq!(
                declared_charset(body),
                Some(expected),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        assert_eq!(declared_charset(b"<meta charset=\"nonsense\">"), None);
    }

    /// Proves `<base href>` decides what a relative link means.
    ///
    /// A page at `/dir/page` declaring `<base href="/docs/">` means its
    /// `intro.html` is `/docs/intro.html`. Resolving against the response URL
    /// instead sends the crawl to `/dir/intro.html`, which usually does not
    /// exist, so every link on the page 404s and the real ones are never
    /// reached. A browser, Scrapy's link extractor and `urljoin` all honour
    /// the base.
    #[test]
    fn a_declared_base_decides_what_a_relative_link_means() -> Result<()> {
        let response = html_response(
            r#"<head><base href="/docs/"></head><body><a href="intro.html">i</a></body>"#,
            "text/html",
        )?;
        assert_eq!(
            response.links().iter().map(Url::as_str).collect::<Vec<_>>(),
            ["https://example.com/docs/intro.html"]
        );

        // An absolute base on another host, which is what a CDN does.
        let cdn = html_response(
            r#"<head><base href="https://cdn.example.com/v2/"></head><a href="a.html">a</a>"#,
            "text/html",
        )?;
        assert_eq!(
            cdn.links().iter().map(Url::as_str).collect::<Vec<_>>(),
            ["https://cdn.example.com/v2/a.html"]
        );

        // No base: the response URL, exactly as before.
        let plain = html_response(r#"<a href="intro.html">i</a>"#, "text/html")?;
        assert_eq!(
            plain.links().iter().map(Url::as_str).collect::<Vec<_>>(),
            ["https://example.com/dir/intro.html"]
        );

        // A `data:` or `javascript:` base is no base, as in a browser: the
        // links resolve against the page, rather than to nothing.
        for base in ["data:text/html,x", "javascript:void(0)"] {
            let ignored = html_response(
                &format!(r#"<head><base href="{base}"></head><a href="intro.html">i</a>"#),
                "text/html",
            )?;
            assert_eq!(
                ignored.links().iter().map(Url::as_str).collect::<Vec<_>>(),
                ["https://example.com/dir/intro.html"],
                "{base}"
            );
        }
        Ok(())
    }

    /// Proves `follow` refuses a scheme the downloader cannot fetch.
    ///
    /// `links_in` has always filtered these, but `follow` is what the quick
    /// start in the README and the tutorial tell a spider author to use, and
    /// it built the request anyway. `href="javascript:void(0)"` on a control
    /// that is not really a link is everyday markup, and each one cost a
    /// throttle slot and a crawl error.
    #[test]
    fn follow_refuses_a_scheme_that_cannot_be_downloaded() -> Result<()> {
        let response = html_response("", "text/html")?;
        for href in [
            "javascript:void(0)",
            "mailto:a@example.com",
            "data:text/plain,x",
        ] {
            assert!(response.follow(href).is_err(), "follow must refuse {href}");
        }
        assert!(
            response.follow("/ok").is_ok(),
            "and still allow a real link"
        );
        // `follow_all` drops the refused ones rather than failing the batch.
        let batch = response.follow_all(["javascript:void(0)", "/ok"]);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].url.as_str(), "https://example.com/ok");
        Ok(())
    }

    /// Proves that `links` resolves relative hrefs, strips fragments, drops
    /// repeated URLs while keeping first-seen order, and ignores `mailto:`.
    #[test]
    fn links_are_absolute_deduplicated_and_http_only() -> Result<()> {
        let response = html_response(
            r#"<a href="a">A</a><a href="/b#x">B</a><a href="a">dup</a>
               <a href="mailto:x@y">mail</a><a href="https://other.org/">O</a>"#,
            "text/html",
        )?;
        let links: Vec<String> = response.links().iter().map(ToString::to_string).collect();
        assert_eq!(
            links,
            vec![
                "https://example.com/dir/a",
                "https://example.com/b",
                "https://other.org/"
            ]
        );
        Ok(())
    }

    /// Proves the parsing primitives a spider author calls see what a
    /// `<noscript>` holds as elements, the tree the crate's spiders read.
    ///
    /// They parsed as if scripts ran, which keeps those contents as text, so
    /// `links`, `LinkExtractor::extract` and `Metadata::extract` all missed
    /// the fallback a page offers clients without JavaScript.
    #[test]
    fn noscript_contents_are_elements_to_the_parsing_primitives() -> Result<()> {
        let response = html_response(
            r#"<a href="/a">A</a><noscript><a href="/next">Next</a>
               <div itemscope itemtype="https://schema.org/Product">
                 <span itemprop="name">Widget</span></div></noscript>"#,
            "text/html",
        )?;
        let expected = ["https://example.com/a", "https://example.com/next"];
        let links: Vec<String> = response.links().iter().map(ToString::to_string).collect();
        assert_eq!(links, expected, "Response::links");
        let extracted: Vec<String> = crate::linkextractor::LinkExtractor::new()
            .extract(&response)
            .into_iter()
            .map(|link| link.url.to_string())
            .collect();
        assert_eq!(extracted, expected, "LinkExtractor::extract");
        assert_eq!(
            crate::metadata::Metadata::extract(&response)
                .microdata
                .len(),
            1,
            "Metadata::extract"
        );
        assert_eq!(
            response.html().select(&css("noscript a")?).count(),
            1,
            "Response::html"
        );
        Ok(())
    }

    /// Proves that `follow` applies `..` path resolution against the
    /// response URL's directory.
    #[test]
    fn follow_resolves_relative_urls() -> Result<()> {
        let response = html_response("", "text/html")?;
        assert_eq!(
            response.follow("../up?q=1")?.url.as_str(),
            "https://example.com/up?q=1"
        );
        Ok(())
    }

    /// Proves `feed` reads an RSS 2.0 feed's entries, and resolves an
    /// entry's relative link against the response URL.
    #[test]
    fn feed_parses_rss() -> Result<()> {
        let response = html_response(
            r#"<?xml version="1.0"?>
            <rss version="2.0"><channel>
                <title>News</title>
                <item>
                    <title>Rivers are running dry</title>
                    <link>/articles/1</link>
                    <description>A river report.</description>
                </item>
            </channel></rss>"#,
            "application/rss+xml",
        )?;
        let feed = response.feed()?;
        assert_eq!(feed.entries.len(), 1);
        let entry = &feed.entries[0];
        assert_eq!(
            entry.title.as_ref().map(|t| t.content.as_str()),
            Some("Rivers are running dry")
        );
        // `feed-rs` resolves a relative `<link>` against the `base_uri`
        // `Response::feed` passes it, RSS included, so a caller never
        // has to redo that resolution itself.
        assert_eq!(entry.links[0].href, "https://example.com/articles/1");
        Ok(())
    }

    /// Proves `feed` reads an Atom feed too — the same method, the same
    /// `feed_rs::model::Feed`, no branching on which of the two formats a
    /// response turned out to hold.
    #[test]
    fn feed_parses_atom() -> Result<()> {
        let response = html_response(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom">
                <title>News</title>
                <id>urn:uuid:1</id>
                <updated>2024-01-01T00:00:00Z</updated>
                <entry>
                    <title>Rivers are running dry</title>
                    <id>urn:uuid:2</id>
                    <updated>2024-01-01T00:00:00Z</updated>
                    <link href="https://example.com/articles/1"/>
                </entry>
            </feed>"#,
            "application/atom+xml",
        )?;
        let feed = response.feed()?;
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(
            feed.entries[0].links[0].href,
            "https://example.com/articles/1"
        );
        Ok(())
    }

    /// Proves a body that is not a feed at all fails with `Error::Feed`,
    /// and that a secret embedded in it never survives into what is shown
    /// of the failure.
    #[test]
    fn feed_rejects_non_feed_bodies_without_quoting_them() -> Result<()> {
        let secret = crate::export::creds::generated_secret();
        let response = html_response(&format!("not a feed at all: {secret}"), "text/plain")?;
        let Err(err) = response.feed() else {
            panic!("plain text is not a feed");
        };
        let text = err.to_string();
        assert!(
            !text.contains(&secret),
            "the generated secret survived in what is shown of a feed error: {text}"
        );
        Ok(())
    }
}
