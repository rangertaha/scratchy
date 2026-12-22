//! A redirect or meta refresh whose target is the page itself, spelled
//! another way, keeps the page.
//!
//! # Why this file exists
//!
//! The engine exempted a request going back on the queue from the duplicate
//! filter only when both its fingerprint and its redirect count matched the
//! popped request, and the redirect middleware gave a hop `dont_filter` only
//! on a chain that began at a start request. So for any other page, a hop
//! whose target canonicalises to the page itself was dropped as a duplicate
//! of the page it came from, and the page was lost: a cookie check that
//! answers `302 Location: /a` on `/a`, a redirect that only reorders the
//! query or changes the case of a percent-escape, and a meta refresh to
//! `#main`, which the meta refresh middleware compared as a raw URL,
//! fragment included, and so took for a hop to another page.
//!
//! Both now ask one question, `Request::is_same_resource`, by fingerprint,
//! as the duplicate filter does. A hop to the same resource is followed, and
//! a true loop still ends at `max_redirects`.
//!
//! Both sides are asked as the queue holds them: a hop that only adds a key
//! `Settings::strip_query` names is stripped before the question, or it is
//! judged another page and then dropped by the filter as the page itself.

use scratchy::mock_site::MockSite;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use scratchy::prelude::*;
use scratchy::spiders::{LinkSpider, PageItem};
use wiremock::matchers::{header_exists, method, path};
use wiremock::{Mock, ResponseTemplate};

/// A 200 response with an HTML body.
fn html(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
}

/// A 302 to `location`.
fn found(location: &str) -> ResponseTemplate {
    ResponseTemplate::new(302).insert_header("location", location)
}

/// Collects the pages the crawl scraped.
#[derive(Default, Clone)]
struct Collect {
    /// Every `PageItem`, in arrival order.
    pages: Arc<Mutex<Vec<PageItem>>>,
}

impl Collect {
    /// The titles of the pages scraped.
    fn titles(&self) -> Vec<String> {
        self.pages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|page| page.title.clone())
            .collect()
    }
}

#[async_trait]
impl ItemPipeline for Collect {
    fn name(&self) -> &str {
        "collect"
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        if let Ok(page) = item.deserialize::<PageItem>() {
            self.pages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(page);
        }
        Ok(PipelineFlow::Continue(item))
    }
}

/// How many times `server` was asked for `page`.
async fn fetches(server: &MockSite, page: &str) -> usize {
    server.received_requests().await.map_or(0, |requests| {
        requests.iter().filter(|r| r.url.path() == page).count()
    })
}

/// Crawls `server` from its start page with `max_redirects` hops allowed,
/// and returns what it collected and the report.
async fn crawl(server: &MockSite, max_redirects: usize) -> Result<(Collect, CrawlReport)> {
    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            max_redirects,
            log_stats_interval_secs: 1,
            ..Settings::default()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);
    Ok((collect, report))
}

/// Proves each way of spelling a page's own URL in a hop from it fetches the
/// page and yields its item, for pages that are not start requests.
#[tokio::test]
async fn a_hop_to_the_page_itself_keeps_the_page() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<a href="/a">cookie check</a>
               <a href="/b?x=1&amp;y=2">query order</a>
               <a href="/e?q=%c3%a9">escape case</a>
               <a href="/m">fragment</a>"#,
        ))
        .mount(&server)
        .await;
    // A cookie check: without the cookie, a 302 to the same URL that sets it;
    // with it, the page.
    Mock::given(method("GET"))
        .and(path("/a"))
        .and(header_exists("cookie"))
        .respond_with(html("<title>A</title>"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .respond_with(found("/a").insert_header("set-cookie", "checked=1; Path=/"))
        .mount(&server)
        .await;
    // Mounted first so each answers the first request for its path, once;
    // the page answers every later one.
    for (page, location) in [("/b", "/b?y=2&x=1"), ("/e", "/e?q=%C3%A9")] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(found(location))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    for (page, title) in [("/b", "B"), ("/e", "E")] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html(&format!("<title>{title}</title>")))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/m"))
        .respond_with(html(
            r#"<title>M</title><meta http-equiv="refresh" content="0; url=#main">"#,
        ))
        .mount(&server)
        .await;

    let (collect, _) = crawl(&server, 10).await?;
    let titles = collect.titles();
    let lost: Vec<&str> = [
        ("A", "a `302 Location: /a` on `/a` (a cookie check)"),
        ("B", "a redirect that only reorders the query"),
        ("E", "a redirect that only changes a percent-escape's case"),
        ("M", "a meta refresh to `#main`"),
    ]
    .into_iter()
    .filter(|(title, _)| !titles.iter().any(|scraped| scraped == title))
    .map(|(_, case)| case)
    .collect();
    assert!(
        lost.is_empty(),
        "each hop to the page itself must fetch the page and yield its item; lost the page \
         after: {lost:?}"
    );
    assert_eq!(
        fetches(&server, "/m").await,
        1,
        "a meta refresh to the page itself is the page, not a hop to fetch it again"
    );
    Ok(())
}

/// Proves a hop to the page itself that never stops still ends at
/// `max_redirects`: the page is asked for once, then once per hop allowed.
#[tokio::test]
async fn a_true_self_loop_still_stops_at_the_limit() -> Result<()> {
    const LIMIT: usize = 3;
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(r#"<a href="/loop">loop</a>"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/loop"))
        .respond_with(found("/loop"))
        .mount(&server)
        .await;
    let (_, report) = crawl(&server, LIMIT).await?;
    assert_eq!(
        fetches(&server, "/loop").await,
        LIMIT + 1,
        "a self-loop is followed up to the limit and no further"
    );
    assert_eq!(
        report.stats.get("redirect/max_reached"),
        Some(&scratchy::stats::StatValue::Int(1))
    );
    Ok(())
}

/// Proves a hop to the page itself that only adds a query key the crawl
/// strips (`Settings::strip_query`) keeps the page, by redirect and by meta
/// refresh.
///
/// The hop was judged by its unstripped URL: another page, so it was
/// followed without `dont_filter`, then stripped back to the page on the way
/// into the queue and dropped as a duplicate of it. The popped row was
/// acknowledged and the page never fetched.
#[tokio::test]
async fn a_hop_adding_only_a_stripped_key_keeps_the_page() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<a href="/s">session</a><a href="/r">refresh</a><a href="/c">custom</a>"#,
        ))
        .mount(&server)
        .await;
    // The first request for `/s` is sent to `/s?sid=123`, every later one
    // answers the page.
    Mock::given(method("GET"))
        .and(path("/s"))
        .respond_with(found("/s?sid=123"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/s"))
        .respond_with(html("<title>S</title>"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/r"))
        .respond_with(html(
            r#"<title>R</title><meta http-equiv="refresh" content="0; url=/r?sid=9">"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .respond_with(html("<title>C</title>"))
        .mount(&server)
        .await;

    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            max_redirects: 10,
            strip_query: vec!["sid".to_owned()],
            log_stats_interval_secs: 1,
            ..Settings::default()
        })
        .pipeline(collect.clone())
        .downloader_middleware(AddSession::default())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);
    let titles = collect.titles();
    for (title, case) in [
        ("S", "a redirect to `/s?sid=123` on `/s`"),
        ("R", "a meta refresh to `/r?sid=9` on `/r`"),
        ("C", "a middleware's reschedule of `/c` as `/c?sid=7`"),
    ] {
        assert!(
            titles.iter().any(|scraped| scraped == title),
            "a hop that only adds a stripped key is the page itself and must keep it; \
             lost the page after {case}: scraped {titles:?}"
        );
    }
    assert_eq!(
        fetches(&server, "/r").await,
        1,
        "a meta refresh to the page itself is the page, not a hop to fetch it again"
    );
    Ok(())
}

/// A downloader middleware of a spider's own that sends the first response
/// for `/c` back as a request for `/c?sid=7`: a hop the built-in redirect
/// middlewares never built, which the engine must judge on the URL it
/// queues.
#[derive(Default)]
struct AddSession {
    /// Whether the hop was made, so it is made once.
    sent: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl DownloaderMiddleware for AddSession {
    fn name(&self) -> &str {
        "add-session"
    }

    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        if response.url.path() != "/c" || self.sent.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(ResponseFlow::Continue(response));
        }
        let mut request = response.request.clone();
        request.url.set_query(Some("sid=7"));
        Ok(ResponseFlow::Reschedule(request))
    }
}
