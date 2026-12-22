//! A generic spider that records what every page it visits publishes about
//! itself: Open Graph, Twitter Cards, Dublin Core, JSON-LD, microdata and
//! `RDFa`.
//!
//! # What it is for
//!
//! Crawling a site for its structured metadata is a job in its own right:
//! auditing what a site tells search engines and social networks, building a
//! catalogue from product pages, collecting articles with their authors and
//! dates. The extraction lives in `metadata`, where any spider's `parse` can
//! call it. This spider is the thin wrapper that runs it on every page and
//! decides where to go next, so that job needs no code of its own.
//!
//! # Where it goes next
//!
//! Following is delegated to a
//! [`LinkExtractor`](crate::linkextractor::LinkExtractor) rather than to
//! `Response::links`, because a metadata crawl nearly always wants a say in
//! it: an audit of a shop wants the product pages, not the ten thousand
//! filter combinations of every category, and the extractor's `allow`,
//! `deny` and `restrict_css` are where that is said. The default extractor
//! follows every `<a href>` and `<area href>`. The offsite and depth
//! middlewares apply afterwards, as they do for any spider.
//!
//! A page's links are followed whether or not it had metadata, because a
//! site's home page often has none and is still the way in.
//!
//! # What it emits
//!
//! One [`Metadata`](crate::metadata::Metadata) item per page that published
//! anything, and nothing for a page that published nothing. The reasons for
//! both, and the item's JSON shape, are in the `metadata` module
//! documentation.
//!
//! # Hostile pages
//!
//! It reads pages through `markup::read`, the routine every site in the
//! crate that reads a response shares, rather than keeping copies of its
//! guards: a body that is not markup is neither read nor followed, a
//! document nested deeply enough to make parsing take minutes is not parsed,
//! and the parse and the reading both run off the async worker threads. The
//! extractors bound what each page can make them allocate.
//!
//! Read `spiders/link.rs` first: this file has the same structure, and the
//! comments there explain the parts that are the same.

use std::sync::Arc;

use async_trait::async_trait;
use url::Url;

use crate::error::Result;
use crate::linkextractor::LinkExtractor;
use crate::markup;
use crate::metadata::Metadata;
use crate::request::Request;
use crate::response::Response;
use crate::spider::{Output, Spider};

/// Crawls outward from a set of start URLs, staying on their domains by
/// default, and yields a [`Metadata`] item for every page that publishes
/// structured metadata.
///
/// ```
/// use scratchy::prelude::*;
/// use scratchy::spiders::MetaSpider;
///
/// # async fn demo() -> scratchy::Result<()> {
/// // Audit a news site's articles: follow dated article URLs and the
/// // section pages that list them, and nothing else.
/// let spider = MetaSpider::new(&["https://news.example.com/"])?.with_link_extractor(
///     LinkExtractor::new()
///         .allow([r"/20\d\d/\d\d/", r"/(environment|politics|science)$"])?
///         .deny([r"/login", r"\?page="])?,
/// );
///
/// let report = Crawler::builder(spider)
///     .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
///     .build()?
///     .run()
///     .await?;
/// eprintln!("{report}");
/// # Ok(())
/// # }
/// ```
///
/// Like `LinkSpider`, the struct holds only configuration, so it is `Send +
/// Sync` and shared between worker tasks without locking.
pub struct MetaSpider {
    /// Seed URLs, parsed in `new` so that a bad one fails before the crawl.
    start_urls: Vec<Url>,
    /// Hosts the offsite middleware allows; empty allows every host.
    allowed_domains: Vec<String>,
    /// Decides which of a page's links are followed.
    /// Shared so the page's reading, off the async worker, holds it without
    /// a copy per page.
    links: Arc<LinkExtractor>,
    /// Whether links are followed at all.
    follow: bool,
}

impl MetaSpider {
    /// Creates a spider restricted to the hosts of `start_urls`, following
    /// every link with the default [`LinkExtractor`].
    ///
    /// Fails if any URL does not parse.
    pub fn new<S: AsRef<str>>(start_urls: &[S]) -> Result<Self> {
        // Collecting into a `Result` stops at the first seed that does not
        // parse; `LinkSpider::new` walks through the iterator steps.
        let start_urls = start_urls
            .iter()
            .map(|url| Url::parse(url.as_ref()))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // The seeds' hosts, by the rule every ready-made spider shares.
        let allowed_domains = crate::host::default_allowed_domains(&start_urls);
        Ok(Self {
            start_urls,
            allowed_domains,
            links: Arc::new(LinkExtractor::new()),
            follow: true,
        })
    }

    /// Replaces the allowed domains; an empty list allows every host.
    #[must_use]
    pub fn with_allowed_domains(mut self, domains: Vec<String>) -> Self {
        self.allowed_domains = domains;
        self
    }

    /// Follows only the links `extractor` returns.
    ///
    /// This is the setting a metadata crawl most often needs, because the
    /// pages worth reading are usually a pattern (`/product/\d+`) inside a
    /// site full of pages that are not.
    #[must_use]
    pub fn with_link_extractor(mut self, extractor: LinkExtractor) -> Self {
        self.links = Arc::new(extractor);
        self
    }

    /// Whether to follow links at all. When `false`, only the start URLs are
    /// fetched, which is how to read the metadata of a known list of pages.
    #[must_use]
    pub fn with_follow(mut self, follow: bool) -> Self {
        self.follow = follow;
        self
    }
}

#[async_trait]
impl Spider for MetaSpider {
    /// A fixed name, as for `LinkSpider`.
    fn name(&self) -> &str {
        "meta"
    }

    /// The trait asks for an owned `Vec`, so the stored list is cloned.
    fn allowed_domains(&self) -> Vec<String> {
        self.allowed_domains.clone()
    }

    /// Start requests bypass the duplicate filter, as in Scrapy.
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(self
            .start_urls
            .iter()
            .cloned()
            .map(|url| Request::from_url(url).without_filter())
            .collect())
    }

    /// Emits the page's metadata, if it has any, and a request per link the
    /// extractor keeps.
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        // Not markup, refused as too deep, or the parse failed: there is
        // nothing to read. Unlike `LinkSpider`, which still reports such a
        // page, there is nothing to report about one here either.
        let extractor = self.follow.then(|| Arc::clone(&self.links));
        let Some((metadata, links)) = markup::read(&response, move |response, doc| {
            let links = extractor.map_or_else(Vec::new, |links| links.extract_in(response, doc));
            (Metadata::extract_in(response, doc), links)
        })
        .await
        else {
            return Ok(Vec::new());
        };
        let mut outputs = Vec::with_capacity(links.len() + 1);
        if !metadata.is_empty() {
            outputs.push(Output::item(&metadata)?);
        }
        outputs.extend(
            links
                .into_iter()
                .map(|link| Output::Request(Request::from_url(link.url))),
        );
        Ok(outputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::Error;
    use crate::middleware::builtin::testing::html_response;
    use bytes::Bytes;
    use http::{HeaderMap, StatusCode, header};

    /// The news article fixture the metadata tests use, served at its own
    /// URL so its relative links resolve.
    const NEWS_ARTICLE: &str = include_str!("../metadata/testdata/news-article.html");
    /// Where the article lives.
    const ARTICLE_URL: &str = "https://news.example.com/2026/09/rivers-running-dry";

    /// The URLs of the requests among `outputs`, in order.
    fn requested(outputs: &[Output]) -> Vec<&str> {
        outputs
            .iter()
            .filter_map(|output| match output {
                Output::Request(request) => Some(request.url.as_str()),
                Output::Item(_) => None,
            })
            .collect()
    }

    /// How many items are among `outputs`.
    fn item_count(outputs: &[Output]) -> usize {
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Item(_)))
            .count()
    }

    /// Builds a response with an explicit `Content-Type`.
    fn typed_response(body: &[u8], content_type: &str) -> Result<Response> {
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

    /// Proves a page yields exactly one item, first, carrying the page's
    /// metadata and URL, followed by requests for exactly the links the
    /// configured extractor allows.
    ///
    /// Following `Response::links` instead would schedule the sign-in page,
    /// the legal pages and the social network the extractor was told to
    /// leave alone.
    #[tokio::test]
    async fn a_page_yields_one_item_and_the_links_its_extractor_allows() -> Result<()> {
        let spider = MetaSpider::new(&["https://news.example.com/"])?.with_link_extractor(
            LinkExtractor::new().deny([
                r"/login",
                r"/privacy$",
                r"/terms$",
                r"^https://twitter\.com/",
            ])?,
        );
        let outputs = spider
            .parse(html_response(ARTICLE_URL, NEWS_ARTICLE)?)
            .await?;

        let Some(Output::Item(item)) = outputs.first() else {
            return Err(Error::other(format!(
                "the page's item must come first: {outputs:?}"
            )));
        };
        let metadata: Metadata = item.deserialize()?;
        assert_eq!(metadata.url, ARTICLE_URL, "the item must name its page");
        assert_eq!(
            metadata.json_ld.first().map(|node| &node["@type"]),
            Some(&serde_json::json!("NewsArticle")),
            "the item must carry the page's metadata"
        );
        assert_eq!(item_count(&outputs), 1, "one item per page");
        assert_eq!(
            requested(&outputs),
            vec![
                "https://news.example.com/",
                "https://news.example.com/environment",
                "https://news.example.com/staff/amina-okafor",
                "https://news.example.com/2026/09/hosepipe-ban-announced",
            ],
            "exactly the links the extractor allows must be followed, in page order"
        );
        Ok(())
    }

    /// Proves a page with no metadata yields no item and still has its
    /// links followed.
    ///
    /// An item per page would make a broad crawl's output mostly empty
    /// records. Not following a page with nothing on it would stop the crawl
    /// at the home page of every site whose home page says nothing about
    /// itself, which is most of them.
    #[tokio::test]
    async fn a_page_with_no_metadata_yields_no_item_but_is_still_followed() -> Result<()> {
        let spider = MetaSpider::new(&["https://example.com/"])?;
        let page = html_response(
            "https://example.com/",
            r#"<html><head><title>Home</title></head><body><a href="/about">About</a></body></html>"#,
        )?;
        let outputs = spider.parse(page).await?;
        assert_eq!(
            item_count(&outputs),
            0,
            "a page with no metadata yields no item: {outputs:?}"
        );
        assert_eq!(
            requested(&outputs),
            vec!["https://example.com/about"],
            "its links are still followed"
        );
        Ok(())
    }

    /// Proves a body that is not markup is neither read nor followed, and
    /// that the same bytes served as HTML are, so the content type is what
    /// made the difference.
    ///
    /// Without the check, text inside an uploaded image becomes both an item
    /// claiming to describe a page and a scheduled request, so anyone able
    /// to upload a file can inject records and URLs into the crawl.
    #[tokio::test]
    async fn a_body_that_is_not_markup_is_neither_read_nor_followed() -> Result<()> {
        let spider = MetaSpider::new(&["https://example.com/"])?;
        let bytes: &[u8] =
            b"\x89PNG\r\n<meta property=\"og:title\" content=\"Injected\"><a href=\"/evil\">x</a>\xff";

        let image = spider.parse(typed_response(bytes, "image/png")?).await?;
        assert!(
            image.is_empty(),
            "an image must yield neither an item nor a request: {image:?}"
        );

        let markup = spider.parse(typed_response(bytes, "text/html")?).await?;
        assert_eq!(
            (item_count(&markup), requested(&markup).len()),
            (1, 1),
            "the same bytes as HTML are read and followed, so the type was the gate"
        );
        Ok(())
    }

    /// Proves a document nested past `LinkSpider`'s limit is not parsed.
    ///
    /// The parser's cost grows with the square of nesting depth, so a page
    /// of nothing but opening tags costs minutes; this spider must refuse it
    /// exactly as `LinkSpider` does rather than parse it inline.
    #[tokio::test]
    async fn a_document_nested_past_the_limit_is_not_parsed() -> Result<()> {
        let spider = MetaSpider::new(&["https://example.com/"])?;
        let tail = r#"<meta property="og:title" content="Deep"><a href="/deep">deep</a>"#;

        let deep = format!("{}{tail}", "<div>".repeat(1_000));
        let outputs = spider
            .parse(typed_response(deep.as_bytes(), "text/html")?)
            .await?;
        assert!(
            outputs.is_empty(),
            "a document nested a thousand deep must not be parsed: {outputs:?}"
        );

        let shallow = format!("{}{tail}", "<div>".repeat(10));
        let outputs = spider
            .parse(typed_response(shallow.as_bytes(), "text/html")?)
            .await?;
        assert_eq!(
            outputs.len(),
            2,
            "the same content nested ten deep is read, so depth was the reason"
        );
        Ok(())
    }

    /// Proves `with_follow(false)` emits the item and nothing else, and that
    /// `new` derives and normalises the allowed domains from the seeds.
    #[tokio::test]
    async fn following_can_be_turned_off_and_domains_come_from_the_seeds() -> Result<()> {
        let spider = MetaSpider::new(&["https://b.test/x", "https://a.test/", "https://b.test/y"])?
            .with_follow(false);
        assert_eq!(
            spider.allowed_domains(),
            ["a.test", "b.test"],
            "the seeds' hosts, sorted and de-duplicated"
        );
        assert_eq!(
            spider.start_requests()?.len(),
            3,
            "every seed is its own request"
        );

        let outputs = spider
            .parse(html_response(ARTICLE_URL, NEWS_ARTICLE)?)
            .await?;
        assert_eq!(
            (item_count(&outputs), requested(&outputs).len()),
            (1, 0),
            "with following off, a page yields its item and no requests"
        );
        Ok(())
    }

    /// Proves the structured data and the links a page offers inside
    /// `<noscript>` are read and followed.
    ///
    /// That markup is for a client that runs no JavaScript, which this
    /// crawler is, and Scrapy's lxml reads it. Pages were parsed as if
    /// scripts ran, which makes the parser keep a `<noscript>`'s contents as
    /// one run of text: a product described only in the fallback was missing
    /// from the item, and the fallback's link was never requested.
    #[tokio::test]
    async fn noscript_fallback_markup_is_read_and_followed() -> Result<()> {
        let spider = MetaSpider::new(&["https://example.com/"])?;
        let page = html_response(
            "https://example.com/p",
            r#"<html><head><title>P</title></head><body>
               <noscript><div itemscope itemtype="https://schema.org/Product">
                 <span itemprop="name">Widget</span></div>
                 <a href="/fallback">fallback</a></noscript>
               <div itemscope itemtype="https://schema.org/Thing"><span itemprop="name">Visible</span></div>
               </body></html>"#,
        )?;
        let outputs = spider.parse(page).await?;
        let Some(Output::Item(item)) = outputs.first() else {
            return Err(Error::other(format!("expected an item first: {outputs:?}")));
        };
        let types: Vec<&str> = item.value()["microdata"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entity| entity["type"][0].as_str())
            .collect();
        assert_eq!(
            types,
            ["https://schema.org/Product", "https://schema.org/Thing"],
            "the fallback's product is read, in page order: {item:?}"
        );
        assert_eq!(
            requested(&outputs),
            vec!["https://example.com/fallback"],
            "and the fallback's link is followed"
        );
        Ok(())
    }
}
