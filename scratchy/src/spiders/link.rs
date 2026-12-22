//! A generic spider that follows links and records every page it visits.
//!
//! This is the spider the command-line tool runs, and the simplest complete
//! example of the `Spider` trait in the crate: it seeds the crawl with the
//! URLs it was given, and for every page it emits one `PageItem` plus one
//! `Request` per link on that page, the item holding what the schemas it
//! was given ([`LinkSpider::with_schemas`], `crate::extract`) find on the
//! page. It contains no crawl policy of its own.
//! Staying on the start domains is delegated to the offsite middleware via
//! `allowed_domains`, and depth and page limits come from `Settings`, so the
//! engine and middlewares do the limiting while the spider only describes
//! what to fetch.
//!
//! Read `spider.rs` for the trait being implemented and `engine.rs` for how
//! the outputs produced here are turned into pipeline calls and scheduler
//! entries.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use crate::error::Result;
use crate::extract::{Extractor, Page, Schema};
use crate::markup;
use crate::request::{RedactedUrl, Request};
use crate::response::Response;
use crate::spider::{Output, Spider};

/// What [`LinkSpider`] records for each page.
///
/// Plain data: `Serialize` lets `Output::item` turn it into JSON for the
/// pipelines, `Deserialize` lets consumers read it back, and `PartialEq, Eq`
/// let tests compare items directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageItem {
    /// Final URL of the page.
    ///
    /// After redirects, so it may differ from the URL that was requested,
    /// and without a user name or password, which an exported item would
    /// hand to everyone who reads the feed; see `RedactedUrl`.
    pub url: String,
    /// HTTP status code.
    pub status: u16,
    /// `<title>` text, if any.
    ///
    /// `None` when the page has no title element or the title is empty.
    pub title: Option<String>,
    /// `Content-Type` header, if any.
    pub content_type: Option<String>,
    /// Link depth from the start URL.
    ///
    /// Start pages are depth `0`; maintained by the depth middleware.
    pub depth: u32,
    /// Number of distinct outgoing links.
    ///
    /// Always `0` when link following is disabled with `with_follow(false)`.
    pub links: usize,
    /// What each schema [`LinkSpider::with_schemas`] was given found on the
    /// page, under the schema's name: its one record, or, for a schema
    /// whose root takes every match, the list of them; a schema that found
    /// nothing is left out. Not written when the spider has no schemas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<Map<String, Value>>,
}

/// Crawls outward from a set of start URLs, staying on their domains by
/// default, and yields a [`PageItem`] for every page. Depth and page limits
/// come from [`Settings`](crate::settings::Settings).
///
/// The struct holds only configuration, so it is trivially `Send + Sync`
/// and can be shared between worker tasks without any locking.
pub struct LinkSpider {
    /// Seed URLs, already parsed so that bad input fails in `new` rather
    /// than mid-crawl.
    start_urls: Vec<Url>,
    /// Hosts the offsite middleware should allow. Derived from `start_urls`
    /// in `new`; empty means every host is allowed.
    allowed_domains: Vec<String>,
    /// Whether `parse` extracts links. When `false` only the seeds are
    /// fetched.
    follow: bool,
    /// The schemas each page's item is extracted with, compiled once.
    extractors: Arc<[Extractor]>,
}

impl LinkSpider {
    /// Creates a spider restricted to the hosts of `start_urls`.
    ///
    /// Generic over `S: AsRef<str>` so callers can pass `&[&str]`,
    /// `&[String]`, or `&Vec<String>` alike. Fails if any URL does not parse.
    pub fn new<S: AsRef<str>>(start_urls: &[S]) -> Result<Self> {
        // An iterator chain: borrow each element, parse it, then collect.
        // Collecting an iterator of `Result<Url, E>` into a
        // `Result<Vec<Url>, E>` stops at the first error, which `?` then
        // returns from `new`. The full `std::result::Result` path is spelled
        // out because this file's `Result` alias fixes the error type.
        let start_urls = start_urls
            .iter()
            .map(|url| Url::parse(url.as_ref()))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // The seeds' hosts, by the rule every ready-made spider shares; its
        // documentation says what it does with ports, case and hostless
        // seeds. `&start_urls` lends the vector, so it can still be moved
        // into the struct below.
        let allowed_domains = crate::host::default_allowed_domains(&start_urls);
        Ok(Self {
            start_urls,
            allowed_domains,
            follow: true,
            extractors: Arc::new([]),
        })
    }

    /// Extracts each of `schemas` from every page (`crate::extract`): each
    /// is compiled here, once, and what it finds lands in the page's item
    /// under its name ([`PageItem::props`]). A stage that does not compile
    /// never matches; check a schema first with `Extractor::check`.
    #[must_use]
    pub fn with_schemas(mut self, schemas: &[Schema]) -> Self {
        self.extractors = schemas.iter().map(Extractor::new).collect();
        self
    }

    /// Replaces the allowed domains; an empty list allows every host.
    ///
    /// Consuming builder style: takes `self` by value and returns it so the
    /// call can be chained after `new`.
    #[must_use]
    pub fn with_allowed_domains(mut self, domains: Vec<String>) -> Self {
        self.allowed_domains = domains;
        self
    }

    /// Whether to follow links at all. When `false`, only the start URLs are
    /// fetched.
    #[must_use]
    pub fn with_follow(mut self, follow: bool) -> Self {
        self.follow = follow;
        self
    }
}

// `#[async_trait]` is required on the impl block as well as on the trait
// definition, because the macro must rewrite `async fn parse` into the boxed
// future shape the trait declares.
#[async_trait]
impl Spider for LinkSpider {
    /// A fixed name; the CLI runs at most one of these per process.
    fn name(&self) -> &str {
        "link"
    }

    /// The trait asks for an owned `Vec`, so the stored list is cloned.
    fn allowed_domains(&self) -> Vec<String> {
        self.allowed_domains.clone()
    }

    /// Start requests bypass the duplicate filter, as in Scrapy, so a crawl
    /// resumed from a persistent scheduler re-checks its seeds.
    fn start_requests(&self) -> Result<Vec<Request>> {
        // `.iter().cloned()` produces owned `Url`s from the borrowed slice,
        // because `Request::from_url` takes the URL by value.
        Ok(self
            .start_urls
            .iter()
            .cloned()
            .map(|url| Request::from_url(url).without_filter())
            .collect())
    }

    /// Emits one `PageItem` for the page and one request per extracted link.
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        // Parse the body into a DOM once; both the link extraction and the
        // title lookup below query the same document, off the async worker.
        // `markup::read` decides whether the body is markup and safe to parse
        // at all, and says why the reading goes with the parse. Not markup, or not parseable within the guards: still report the
        // page, so the crawl's record of what it fetched stays complete, but
        // with no title and no links.
        let follow = self.follow;
        let extractors = Arc::clone(&self.extractors);
        let (links, title, props) = markup::read(&response, move |response, doc| {
            // `links_in` resolves relative `href`s against the document's
            // base and drops duplicates, so `links.len()` counts distinct
            // targets.
            let links = if follow {
                response.links_in(doc)
            } else {
                Vec::new()
            };
            // The schemas, over the one parse, within one budget.
            let props = (!extractors.is_empty()).then(|| {
                let page = Page::html(response, doc);
                extractors
                    .iter()
                    .filter_map(|extractor| {
                        let mut records = extractor
                            .apply(&page)
                            .records
                            .into_iter()
                            .map(|record| Value::Object(record.value));
                        // A listing's records as a list, one record alone.
                        let found = if extractor.many() {
                            Value::Array(records.collect())
                        } else {
                            records.next()?
                        };
                        (found != Value::Array(Vec::new()))
                            .then(|| (extractor.name().to_owned(), found))
                    })
                    .collect()
            });
            // The title a browser shows, by the one rule the crate reads a
            // page title with; `markup::title` says why neither `title` nor
            // `head > title` as a selector is that.
            (links, markup::title(doc), props)
        })
        .await
        .unwrap_or_default();
        // Pre-size the vector: one item plus one request per link.
        let mut outputs = Vec::with_capacity(links.len() + 1);
        outputs.push(Output::item(&PageItem {
            url: RedactedUrl(&response.url).to_string(),
            status: response.status.as_u16(),
            title,
            content_type: response.content_type().map(ToOwned::to_owned),
            depth: response.request.depth(),
            links: links.len(),
            props,
        })?);
        // `into_iter()` consumes `links`, moving each `Url` through
        // `Request::from_url` and then into an `Output::Request` without any
        // cloning. Enum variants and functions are passed by name to `map`.
        outputs.extend(
            links
                .into_iter()
                .map(Request::from_url)
                .map(Output::Request),
        );
        Ok(outputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::markup::MAX_NESTING;
    use crate::response::Response;
    use bytes::Bytes;
    use http::{HeaderMap, StatusCode, header};

    /// Builds a response with the given body and `Content-Type`.
    fn response(body: &[u8], content_type: &str) -> Result<Response> {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, content_type.parse()?);
        let request = Request::get("https://example.com/page")?;
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body),
        ))
    }

    /// Proves each schema the spider is given is extracted into the page's
    /// item under its name, typed, and that without one the item holds no
    /// `props` at all.
    #[tokio::test]
    async fn a_schema_given_is_extracted_into_each_pages_item() -> Result<()> {
        let schema: Schema = serde_json::from_value(serde_json::json!({
            "name": "article",
            "props": [{"name": "published", "kind": "date", "selectors": [{
                "kind": "css", "value": "time",
                "then": [{"kind": "attr", "value": "datetime"}]
            }]}],
        }))?;
        let body = br#"<time datetime="2026-10-28T12:00:00+02:00">today</time>"#;
        let spider = LinkSpider::new(&["https://example.com/"])?.with_schemas(&[schema]);
        let outputs = spider.parse(response(body, "text/html")?).await?;
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        assert_eq!(
            item.get("props"),
            Some(&serde_json::json!({"article": {"published": "2026-10-28T10:00:00Z"}}))
        );

        let plain = LinkSpider::new(&["https://example.com/"])?;
        let outputs = plain.parse(response(body, "text/html")?).await?;
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        assert_eq!(item.get("props"), None);
        Ok(())
    }

    /// Proves a document nested beyond any sane depth is not parsed.
    ///
    /// The parser's cost is quadratic in nesting depth, so a page of nothing
    /// but opening tags is a cheap way to make one fetch cost minutes of
    /// CPU. Measured in release against this crate's parser, 640 KB of
    /// nested `<div>` took thirty-four seconds and a megabyte did not finish
    /// in twenty-five minutes, all far below the body size cap. The page is
    /// still reported, so the crawl's record of what it fetched is complete.
    ///
    /// The test itself must stay fast, which is the point: if the guard
    /// stops working this test does not fail, it hangs, so the body is kept
    /// just past the limit rather than at a size that would take minutes.
    #[tokio::test]
    async fn a_document_nested_past_the_limit_is_not_parsed() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let mut body = "<div>".repeat(MAX_NESTING + 1).into_bytes();
        body.extend_from_slice(br#"<a href="/deep">deep</a>"#);
        let outputs = spider.parse(response(&body, "text/html")?).await?;

        assert_eq!(
            outputs.len(),
            1,
            "the page is reported, but nothing is extracted from it"
        );
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        assert_eq!(item.get("links"), Some(&serde_json::json!(0)));

        // One level shallower is ordinary markup and is parsed as usual.
        let mut shallow = "<div>".repeat(MAX_NESTING - 1).into_bytes();
        shallow.extend_from_slice(br#"<a href="/ok">ok</a>"#);
        assert_eq!(
            spider.parse(response(&shallow, "text/html")?).await?.len(),
            2,
            "the limit must not refuse documents just under it"
        );
        Ok(())
    }

    /// Proves a page whose markup the parser closes implicitly is read, not
    /// refused as too deep.
    ///
    /// A year dropdown of 600 `<option>` with no `</option>`, as form
    /// generators and hand-written archives both write it, was counted 602
    /// levels deep by a scan that counted tags. The page was refused and
    /// every link on it lost, with nothing but a log line to say so, though
    /// the parser closes each option at the next and reads the page in
    /// milliseconds.
    #[tokio::test]
    async fn a_long_dropdown_does_not_cost_the_page_its_links() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let years = (1400..2000)
            .map(|year| format!("<option value={year}>{year}"))
            .collect::<Vec<_>>()
            .concat();
        let page = format!(
            "<html><head><title>Archive</title></head><body>\
             <form><select name=year>{years}</select></form>\
             <a href=\"/1999\">1999</a><a href=\"/2000\">2000</a></body></html>"
        );
        let outputs = spider
            .parse(response(page.as_bytes(), "text/html")?)
            .await?;

        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        assert_eq!(
            item.get("links"),
            Some(&serde_json::json!(2)),
            "the page must be parsed, not refused as hundreds of levels deep: {item:?}"
        );
        assert_eq!(item.get("title"), Some(&serde_json::json!("Archive")));
        assert_eq!(outputs.len(), 3, "the item, then a request per link");
        Ok(())
    }

    /// Proves links are not extracted from a body that is not markup.
    ///
    /// Anything else means bytes inside an uploaded image or a minified
    /// script become scheduled requests, so anyone able to put a file on the
    /// target host can put URLs into the crawl's frontier. The page is still
    /// reported as an item; only the link extraction is skipped.
    #[tokio::test]
    async fn links_are_only_extracted_from_markup() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let binary = response(b"\x89PNGjunk<a href=/evil>\xff\xfe more", "image/png")?;
        let outputs = spider.parse(binary).await?;
        assert_eq!(
            outputs.len(),
            1,
            "an image yields its item and no requests: {outputs:?}"
        );

        // The same bytes served as HTML are extracted, so the gate is what
        // made the difference and not something else about the body.
        let markup = response(b"\x89PNGjunk<a href=/evil>\xff\xfe more", "text/html")?;
        assert_eq!(spider.parse(markup).await?.len(), 2);

        // A server that sends no Content-Type at all is still crawled:
        // plenty do for ordinary pages, and refusing those loses real links.
        let untyped = Response::new(
            Request::get("https://example.com/page")?,
            url::Url::parse("https://example.com/page")?,
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(b"<a href=/ok>ok</a>"),
        );
        assert_eq!(spider.parse(untyped).await?.len(), 2);
        Ok(())
    }

    /// Proves the links inside a `<noscript>` are followed, and that a
    /// tracking pixel's `<noscript>` in the head does not cost the page its
    /// title.
    ///
    /// Pages were parsed as if scripts ran, which keeps a `<noscript>`'s
    /// contents as text, so the "Next page" link a listing offers clients
    /// without JavaScript was never requested, though this crawler is such a
    /// client and Scrapy follows it. Parsed with scripting off, the Facebook
    /// pixel's `<noscript><img></noscript>` ends the head, and the parser
    /// moves the `<title>` after it into the body.
    #[tokio::test]
    async fn noscript_links_are_followed() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let page = br#"<html><head><meta charset="utf-8">
            <noscript><img height="1" width="1" src="https://www.facebook.com/tr?id=1&ev=PageView"></noscript>
            <title>List page 1</title></head><body>
            <a href="/item1.html">Item 1</a>
            <noscript><a href="/page2.html">Next page</a></noscript>
            </body></html>"#;
        let outputs = spider.parse(response(page, "text/html")?).await?;
        let requested: Vec<&str> = outputs
            .iter()
            .filter_map(|output| match output {
                Output::Request(request) => Some(request.url.as_str()),
                Output::Item(_) => None,
            })
            .collect();
        assert_eq!(
            requested,
            [
                "https://example.com/item1.html",
                "https://example.com/page2.html"
            ],
            "the link inside <noscript> is followed like any other"
        );
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        assert_eq!(item.get("title"), Some(&serde_json::json!("List page 1")));
        assert_eq!(item.get("links"), Some(&serde_json::json!(2)));
        Ok(())
    }

    /// The `title` of the item `spider` records for `body`.
    async fn recorded_title(spider: &LinkSpider, body: &str) -> Result<serde_json::Value> {
        let outputs = spider
            .parse(response(body.as_bytes(), "text/html")?)
            .await?;
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(crate::Error::other("expected an item"));
        };
        item.get("title")
            .cloned()
            .ok_or_else(|| crate::Error::other(format!("the item has no title key: {item:?}")))
    }

    /// Proves the recorded title is the one a browser shows: the first HTML
    /// `<title>`, wherever the parser put it, and never an SVG, `MathML` or
    /// template one.
    ///
    /// The title was read with `head > title`, and the parser moves `<title>`
    /// into `<body>` when anything only a body may hold comes before it in
    /// the head: a Facebook `<div id="fb-root">`, a tracking pixel, stray
    /// text. Each of those pages recorded `null` while a browser showed
    /// "Real". Before that it was read with `title`, and an icon's
    /// `<title>Menu icon</title>` became the title of a page with none.
    #[tokio::test]
    async fn the_title_is_the_one_a_browser_shows() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let real = serde_json::json!("Real");
        for page in [
            r#"<html><head><meta charset="utf-8"><title>Real</title></head><body></body></html>"#,
            r#"<html><head><meta charset="utf-8"><div id="fb-root"></div><title>Real</title></head><body><a href="/a">a</a></body></html>"#,
            r#"<!DOCTYPE html><html><head><meta charset="utf-8"><img src="/pixel.gif"><title>Real</title></head><body></body></html>"#,
            "<!DOCTYPE html>\nStray text<html><head><title>Real</title></head><body></body></html>",
            "<html><head></head><body><svg><title>Icon</title></svg><div></div><title>Real</title></body></html>",
            "<html><head><title>Real</title></head><body><svg><title>Icon</title></svg></body></html>",
            "<body><math><title>Formula</title></math><template><title>Row</title></template><title>Real</title></body>",
        ] {
            assert_eq!(
                recorded_title(&spider, page).await?,
                real,
                "the page title of {page}"
            );
        }
        for untitled in [
            "<html><head></head><body><svg><title>Menu icon</title></svg><h1>Heading</h1></body></html>",
            "<body><math><title>Formula</title></math></body>",
            "<body><template><title>Row</title></template></body>",
            "<html><head><title>  </title></head></html>",
        ] {
            assert_eq!(
                recorded_title(&spider, untitled).await?,
                serde_json::Value::Null,
                "no page title in {untitled}"
            );
        }
        Ok(())
    }

    /// Proves that `new` derives the allowed-domain list from the seeds and
    /// normalises it: the two `a.test` URLs collapse to a single entry and
    /// the result is sorted, while every seed (including the duplicate host)
    /// still becomes its own start request. The test returns `Result` so
    /// `?` can be used instead of `unwrap`.
    #[test]
    fn derives_allowed_domains_from_start_urls() -> Result<()> {
        let spider = LinkSpider::new(&["https://a.test/x", "https://b.test/", "https://a.test/y"])?;
        assert_eq!(spider.allowed_domains(), ["a.test", "b.test"]);
        assert_eq!(spider.start_requests()?.len(), 3);
        Ok(())
    }
}
