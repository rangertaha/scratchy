//! End-to-end crawls of a site that sets a new cookie on every page.
//!
//! # Why this file exists
//!
//! A news site commonly remembers what a visitor read with one cookie per
//! article (`recently_viewed_article_000123=1`). A jar that keeps every
//! cookie sends all of them back, so the `Cookie` header grows by one cookie
//! per page until the server refuses the request: after 242 pages it was
//! 8,226 bytes, the server answered `400 Request Header Too Large`, and the
//! crawl of that site ended with 242 of 400 pages. Nothing failed loudly; the
//! crawl simply finished early.
//!
//! The tests here crawl such a site to the end and check three things: every
//! page is scraped, no request carried a header the server refused, and the
//! login cookie the site set first was sent with every page even while
//! hundreds of newer cookies were being evicted around it. That last check is
//! the one that matters for a long crawl: a bound that evicted the session
//! cookie would log the crawler out and, on a site that logs in again, loop.
//!
//! They live in their own file because tests appended to `crawl.rs`
//! conflict with every other branch that touches it.

use scratchy::mock_site::MockSite;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use scratchy::middleware::builtin::cookies::MAX_COOKIE_HEADER_BYTES;
use scratchy::prelude::*;
use scratchy::spiders::LinkSpider;
use wiremock::matchers::method;
use wiremock::{Mock, ResponseTemplate};

/// The request header size common servers refuse above: nginx's default
/// `large_client_header_buffers` line and Apache's `LimitRequestFieldSize`
/// are both about 8 KiB.
const SERVER_HEADER_LIMIT: usize = 8192;

/// Articles on the mock site; the last one links nowhere, so the crawl ends
/// by itself once every article has been fetched.
const ARTICLES: usize = 400;

/// Collects the URL of every item that reached the end of the pipelines.
#[derive(Default, Clone)]
struct Urls(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl ItemPipeline for Urls {
    fn name(&self) -> &str {
        "urls"
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        if let Some(url) = item.get("url").and_then(|v| v.as_str()) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(url.to_owned());
        }
        Ok(PipelineFlow::Continue(item))
    }
}

/// What the mock server saw over one crawl.
#[derive(Default)]
struct Observed {
    /// The longest `Cookie` header any request carried, in bytes.
    largest_header: AtomicUsize,
    /// Article requests that arrived without the session cookie.
    without_session: AtomicUsize,
    /// Requests refused for carrying too large a header.
    refused: AtomicUsize,
}

/// What one crawl of the mock site produced.
struct Outcome {
    /// Pages that reached the pipeline, the home page included.
    scraped: usize,
    /// The `cookies/evicted` statistic at the end of the crawl.
    evicted: i64,
    /// What the server saw.
    observed: Arc<Observed>,
}

/// Crawls a site whose home page sets a session cookie and whose every
/// article sets one more cookie, named after the article, with a value of
/// `value_len` bytes. The server refuses any request whose `Cookie` header
/// is over [`SERVER_HEADER_LIMIT`], and records whether each article request
/// still carried the session cookie.
async fn crawl_growing_cookies(value_len: usize) -> Result<Outcome> {
    let server = MockSite::start().await;
    let observed = Arc::new(Observed::default());
    let seen = Arc::clone(&observed);
    let value = "v".repeat(value_len);
    Mock::given(method("GET"))
        .respond_with(move |request: &wiremock::Request| {
            let cookie = request
                .headers
                .get("cookie")
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            seen.largest_header
                .fetch_max(cookie.len(), Ordering::SeqCst);
            if cookie.len() > SERVER_HEADER_LIMIT {
                seen.refused.fetch_add(1, Ordering::SeqCst);
                return ResponseTemplate::new(400).set_body_string("Request Header Too Large");
            }
            let path = request.url.path();
            if path == "/" {
                return ResponseTemplate::new(200)
                    .insert_header("set-cookie", "session=logged-in; Path=/")
                    .set_body_raw(r#"<a href="/article/0">first</a>"#, "text/html");
            }
            if !cookie.split("; ").any(|pair| pair == "session=logged-in") {
                seen.without_session.fetch_add(1, Ordering::SeqCst);
            }
            let n: usize = path
                .trim_start_matches("/article/")
                .parse()
                .unwrap_or(ARTICLES);
            let next = if n + 1 < ARTICLES {
                format!(r#"<a href="/article/{}">next</a>"#, n + 1)
            } else {
                String::new()
            };
            ResponseTemplate::new(200)
                .insert_header(
                    "set-cookie",
                    format!("recently_viewed_article_{n:06}={value}; Path=/").as_str(),
                )
                .set_body_raw(format!("<title>{n}</title>{next}"), "text/html")
        })
        .mount(&server)
        .await;

    let urls = Urls::default();
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            log_stats_interval_secs: 1,
            robotstxt_obey: false,
            concurrent_requests: 1,
            // The pages are one chain, each linking the next: every one of
            // them is a link deeper than the last.
            depth_limit: 0,
            ..Settings::default()
        })
        .pipeline(urls.clone())
        .build()?;
    let stats = crawler.stats();
    crawler.run().await?;
    let scraped = urls.0.lock().unwrap_or_else(PoisonError::into_inner).len();
    Ok(Outcome {
        scraped,
        evicted: stats.get_int("cookies/evicted"),
        observed,
    })
}

/// Checks what every scenario must show, whichever limit did the bounding.
fn assert_whole_site_crawled(outcome: &Outcome) {
    let largest = outcome.observed.largest_header.load(Ordering::SeqCst);
    let refused = outcome.observed.refused.load(Ordering::SeqCst);
    assert_eq!(
        outcome.scraped,
        ARTICLES + 1,
        "every page must be scraped; the server refused {refused} requests and the largest \
         Cookie header was {largest} bytes, so the jar grew without bound"
    );
    assert!(
        largest <= MAX_COOKIE_HEADER_BYTES,
        "the Cookie header reached {largest} bytes, over the {MAX_COOKIE_HEADER_BYTES}-byte bound"
    );
    assert_eq!(
        outcome.observed.without_session.load(Ordering::SeqCst),
        0,
        "the session cookie was evicted to make room for newer cookies, which logs a crawl out"
    );
    assert!(
        outcome.evicted > 0,
        "the site sets {ARTICLES} cookies, so some must have been evicted and counted"
    );
}

/// Short cookies: 180 of them fit well inside the header bound, so the
/// per-domain cap is the limit that keeps the header small.
#[tokio::test]
async fn a_cookie_per_page_is_capped_per_domain() -> Result<()> {
    let outcome = crawl_growing_cookies(1).await?;
    assert_whole_site_crawled(&outcome);
    Ok(())
}

/// Cookies of 200 bytes: the per-domain cap alone would allow a header of
/// about 40 KiB, so the header bound is the limit that keeps the site
/// crawlable.
#[tokio::test]
async fn large_cookies_are_bounded_by_header_size() -> Result<()> {
    let outcome = crawl_growing_cookies(200).await?;
    assert_whole_site_crawled(&outcome);
    Ok(())
}
