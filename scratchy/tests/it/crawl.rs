//! End-to-end crawls against a local mock server, exercising the engine,
//! default middlewares, custom plug-ins, and pipelines together.
//!
//! # What lives here
//!
//! Integration tests. `tests/it` is compiled as a crate of its own that
//! links against `crawl` the way a user's program would, so it can
//! only reach the public API; that is deliberate, it proves the public
//! surface is enough to build and observe a crawl. Nothing here is mocked
//! inside the framework: real HTTP requests go over the loopback interface
//! to a `wiremock` server.
//!
//! # How the wiremock mocks work
//!
//! `MockSite::start()` binds a real HTTP server on a random free port on
//! `127.0.0.1`; `server.uri()` gives its base URL, which is why every test
//! builds URLs from it rather than hard-coding a host. A `Mock` pairs a set
//! of matchers (`method("GET")`, `path("/a")`, `header(...)`) with a
//! `ResponseTemplate` (status, headers, body, optional delay). `mount`
//! registers it; when a request arrives, wiremock checks the mounted mocks
//! in mount order and the first one whose matchers all pass answers, so a
//! more specific mock must be mounted before a catch-all for the same path.
//! Anything no mock matches gets a 404. `up_to_n_times(n)` makes a mock
//! stop matching after `n` uses, which is how `site` produces "503 twice,
//! then 200". `server.received_requests()` returns everything the server
//! saw, so a test can assert that a request was (or was not) made at all.
//!
//! # How the tests assert
//!
//! Most tests assert on two things: the items that reached the end of the
//! pipeline chain (collected by the `Collect` pipeline below and reduced to
//! sorted URL paths) and the statistics in the `CrawlReport`. The stats are
//! counters that the middlewares and extensions increment (`retry/count`,
//! `offsite/filtered`, ...), so reading them back is the cheapest way to
//! prove that a given middleware ran and made the expected decision without
//! reaching into its internals. The shared `site()` fixture is one small
//! web site whose links exercise every default middleware at once.
//!
//! # Rust idioms you will meet here
//!
//! Every test is `#[tokio::test]`, which builds a small async runtime for
//! that one test so `.await` can be used inside it, and returns `Result<()>`
//! so setup steps can use `?` instead of `unwrap` (the workspace lints
//! forbid `unwrap` and `expect`). Test doubles for the framework's traits
//! (`ItemPipeline`, `DownloaderMiddleware`, `Scheduler`, `Spider`) are
//! implemented with `#[async_trait]`, exactly as a user would; shared
//! mutable state inside them lives in `Arc<Mutex<_>>` or an atomic, because
//! the trait methods take `&self` and may run on several tokio worker
//! threads at once.

use crate::source;
use crate::wait;
use scratchy::mock_site::MockSite;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use scratchy::export::{ExportFlow, Exporter};
use scratchy::middleware::{DownloaderMiddleware, RequestFlow};
use scratchy::prelude::*;
use scratchy::spiders::rule::LINK_TEXT_KEY;
use scratchy::spiders::{LinkSpider, PageItem, Rule, RuleSpider};
use http::HeaderMap;
use wait::{DEADLINE, until, within};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// Collects every item that reaches the end of the pipeline chain.
///
/// The crawler takes one clone of this (as its last pipeline) and the test
/// keeps another. `#[derive(Clone)]` clones the `Arc`, not the vector, so
/// both handles push into and read from the same `Vec<Item>`; that is the
/// whole trick that lets a test see what a crawl produced after `run` has
/// consumed the crawler. `Default` gives an empty collector.
#[derive(Default, Clone)]
struct Collect {
    /// The items, behind a `std::sync::Mutex` because `process_item` takes
    /// `&self` and runs concurrently on several workers. A `std` mutex is
    /// fine here since the lock is never held across an `.await`.
    items: Arc<Mutex<Vec<Item>>>,
}

impl Collect {
    /// Every collected item that parses as a `PageItem` (the record the
    /// `LinkSpider` emits), in arrival order.
    fn pages(&self) -> Vec<PageItem> {
        // `lock()` returns `Err` only if a thread panicked while holding the
        // lock; `unwrap_or_else(PoisonError::into_inner)` takes the guard out
        // of that error and carries on, because the data is still intact and
        // a poisoned lock should surface the original panic, not a second.
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            // `filter_map` keeps the `Ok` values and drops the `Err`s in one
            // pass, so items of another shape (see `Reseed`) are skipped.
            .filter_map(|item| item.deserialize().ok())
            .collect()
    }

    /// The URL paths of the collected pages, sorted.
    ///
    /// The mock server's base URL is stripped so the expected values can be
    /// literal paths despite the random port, and the list is sorted
    /// because concurrent workers finish in no fixed order.
    fn paths(&self, server: &MockSite) -> Vec<String> {
        let mut paths: Vec<String> = self
            .pages()
            .iter()
            // `trim_start_matches(prefix)` removes the base URL, leaving the
            // path; `to_owned` copies the borrowed `&str` into a `String`
            // that can outlive `pages()`'s temporary vector.
            .map(|page| page.url.trim_start_matches(&server.uri()).to_owned())
            .collect();
        paths.sort();
        paths
    }
}

// `#[async_trait]` rewrites the `async fn` into a method returning a boxed
// future so it can be called through `dyn ItemPipeline`; every trait impl
// in this file needs it for the same reason.
#[async_trait]
impl ItemPipeline for Collect {
    /// The name shown in logs and in the pipeline chain listing.
    fn name(&self) -> &str {
        "collect"
    }

    /// Records a copy of the item and passes the original on unchanged.
    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        // `item.clone()` is stored because `item` itself is moved into
        // `Continue` below; a pipeline that kept the original could not
        // hand it on.
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(item.clone());
        Ok(PipelineFlow::Continue(item))
    }
}

/// A 200 response with an HTML body.
///
/// The content type matters: the link spider only extracts links from
/// responses it recognises as HTML.
fn html(body: &str) -> ResponseTemplate {
    // `set_body_raw` takes owned bytes, hence `to_owned` on the borrowed
    // `&str`.
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
}

/// The shared fixture: a small site whose links exercise every default
/// middleware.
///
/// The home page links to: two ordinary pages (`/a`, `/b`) and a duplicate
/// link (`/a` again, for the duplicate filter); a page `robots.txt` forbids
/// (`/private`); a page that fails twice before succeeding (`/flaky`, for
/// the retry middleware); a 404 (`/missing`, for `httperror`); an off-site
/// link (for `offsite`); two redirects to the same landing page (`/moved`,
/// `/also-landing`, for `redirect` plus the duplicate filter); a redirect
/// to the forbidden page (`/hop`); and a redirect off-site (`/away`). `/a`
/// links on to `/c`, which links to `/d`, giving a chain three deep for
/// the depth middleware, and back to `/` for another duplicate.
async fn site() -> MockSite {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /private\n"),
        )
        .mount(&server)
        .await;
    // `r#"..."#` is a raw string: no escape sequences, so the HTML's double
    // quotes can be written as they are.
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<title>Home</title>
               <a href="/a">a</a><a href="/b">b</a><a href="/a">dup</a>
               <a href="/private">secret</a><a href="/flaky">flaky</a>
               <a href="/missing">404</a><a href="http://offsite.invalid/">off</a>
               <a href="/moved">moved</a><a href="/hop">hop</a>
               <a href="/also-landing">again</a><a href="/away">away</a>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .respond_with(html(
            r#"<title>A</title><a href="/c">c</a><a href="/">home</a>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/b"))
        .respond_with(html("<title>B</title>"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .respond_with(html(r#"<title>C</title><a href="/d">d</a>"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/d"))
        .respond_with(html("<title>D</title>"))
        .mount(&server)
        .await;
    // Served fine by the server; only `robots.txt` keeps the crawler away.
    Mock::given(method("GET"))
        .and(path("/private"))
        .respond_with(html("<title>Private</title>"))
        .mount(&server)
        .await;
    // Redirects are plain 302s with a `Location` header; the framework's
    // redirect middleware, not the HTTP client, follows them.
    Mock::given(method("GET"))
        .and(path("/moved"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/landing"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/landing"))
        .respond_with(html("<title>Landing</title>"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hop"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/private"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/also-landing"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/landing"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/away"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "http://offsite.invalid/x"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/missing"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    // Two mocks for `/flaky`, mounted in this order on purpose: the first
    // answers 503 and expires after two uses, after which it no longer
    // matches and the second (a 200) takes over. That is how the fixture
    // simulates a server that recovers, without any state in the test.
    Mock::given(method("GET"))
        .and(path("/flaky"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/flaky"))
        .respond_with(html("<title>Flaky</title>"))
        .mount(&server)
        .await;
    server
}

/// The settings every crawl in this file starts from.
///
/// `retry_times: 2` is exactly the number of 503s `/flaky` serves, so the
/// page succeeds on its last allowed attempt; one fewer and it would be
/// given up on. The short stats interval keeps the periodic log line from
/// being a multi-second wait in any test that idles. `..Settings::default()`
/// is struct update syntax: every field not named takes its default.
fn settings() -> Settings {
    Settings {
        log_stats_interval_secs: 1,
        retry_times: 2,
        ..Settings::default()
    }
}

/// Proves that a full crawl of the fixture applies every default middleware
/// as expected: the right pages are scraped and the counters show which
/// middleware dropped, retried or redirected what.
#[tokio::test]
async fn full_crawl_applies_default_middlewares() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    // The builder chain: the spider and settings go in, `build` assembles
    // the components, `run` consumes the crawler and resolves when the crawl
    // is over. `collect.clone()` shares the item vector with the test.
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    assert_eq!(report.reason, CloseReason::Finished);
    // Absent on purpose: `/private` (robots), `/missing` (404), the
    // off-site pages (offsite), and the redirect sources themselves, whose
    // targets appear instead. `/landing` shows up once although two pages
    // redirect to it, thanks to the duplicate filter.
    assert_eq!(
        collect.paths(&server),
        ["/", "/a", "/b", "/c", "/d", "/flaky", "/landing"]
    );
    let stats = &report.stats;
    // A small closure that reads one integer counter, treating a missing or
    // non-integer stat as 0 so the assertions below stay one-liners. The
    // `*value` dereferences the `&i64` that `get` hands out.
    let int = |key: &str| match stats.get(key) {
        Some(scratchy::stats::StatValue::Int(value)) => *value,
        _ => 0,
    };
    assert_eq!(int("retry/count"), 2, "flaky page retried twice");
    // `/hop` redirects to `/private`, but that URL was already seen through
    // the home page's direct link, so the redirect target is filtered as a
    // duplicate before the robots check could count it a second time.
    assert_eq!(
        int("robotstxt/forbidden"),
        1,
        "private page blocked once; the redirect to it is a duplicate"
    );
    // `/moved`, `/hop` and `/also-landing`; the off-site `/away` redirect is
    // dropped by the offsite rule before it is counted as a redirect.
    assert_eq!(
        int("redirect/count"),
        3,
        "on-site redirects followed as new requests; /landing fetched once"
    );
    assert_eq!(
        int("offsite/filtered"),
        2,
        "the offsite link and the offsite redirect are both dropped"
    );
    assert_eq!(int("httperror/response_ignored_count"), 1, "404 ignored");
    // At least one, not exactly one: how many duplicates are seen depends
    // on scheduling order (a link may be filtered or may be the first
    // sighting), so an exact count would make the test flaky.
    assert!(int("dupefilter/filtered") >= 1, "duplicate links filtered");
    assert_eq!(int("item_scraped_count"), 7);
    // `/` (0) -> `/a` (1) -> `/c` (2) -> `/d` (3).
    assert_eq!(int("request_depth_max"), 3);
    Ok(())
}

/// Proves `depth_limit` cuts the crawl off: with a limit of 1 only the home
/// page and the pages it links to directly are scraped. `/landing` is still
/// present because a redirect keeps the depth of the request it replaces,
/// while `/c` (depth 2) and `/d` (depth 3) are gone.
#[tokio::test]
async fn depth_limit_bounds_the_crawl() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    // `..settings()` layers one override on top of the shared settings.
    let settings = Settings {
        depth_limit: 1,
        ..settings()
    };
    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings)
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(
        collect.paths(&server),
        ["/", "/a", "/b", "/flaky", "/landing"]
    );
    Ok(())
}

/// Proves that `close_spider_page_count` ends the crawl with the
/// `PageLimit` reason. `concurrent_requests: 1` keeps this test about the
/// reason alone: with one worker there is never more than one page in
/// flight, so the limit is reached in the simplest possible way. The
/// interaction with many workers is covered separately by
/// `page_limit_counts_in_flight_requests`.
#[tokio::test]
async fn page_limit_stops_early() -> Result<()> {
    let server = site().await;
    let settings = Settings {
        close_spider_page_count: 1,
        concurrent_requests: 1,
        ..settings()
    };
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings)
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::PageLimit);
    Ok(())
}

/// A downloader middleware that fails the first request it sees with a
/// retryable error, the way a proxy pool momentarily exhausted would.
struct FlakyProxy {
    /// Whether the one failure has been served. An `AtomicBool` rather than
    /// a `bool` because `process_request` takes `&self` and may be called
    /// from several worker threads; atomics allow mutation through a shared
    /// reference without a lock.
    failed: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl DownloaderMiddleware for FlakyProxy {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "flaky_proxy"
    }

    /// Errors once, then passes every request through.
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        // `swap(true, ...)` stores `true` and returns the previous value in
        // one atomic step, so exactly one caller ever sees `false`, even if
        // two workers race. `SeqCst` is the strictest memory ordering; it is
        // the safe default when the cost does not matter, as in a test.
        if !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            // `Timeout` is one of the errors `Error::is_retryable` accepts,
            // which is what makes the retry middleware pick it up.
            return Err(Error::Timeout(std::time::Duration::from_secs(1)));
        }
        Ok(RequestFlow::Continue(request))
    }
}

/// Proves that an error raised by a downloader middleware's `process_request`
/// (not just by the downloader itself) is offered to the `process_error`
/// hooks, so the retry middleware can reschedule the request. `with_follow
/// (false)` limits the crawl to the start page: one request, one failure,
/// one retry, and the page still arrives.
#[tokio::test]
async fn middleware_request_errors_are_offered_to_retry() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    // User middlewares are appended after the defaults, so `FlakyProxy`
    // runs after the retry middleware on the request path and its error
    // travels back through retry's `process_error`.
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(settings())
        .downloader_middleware(FlakyProxy {
            failed: std::sync::atomic::AtomicBool::new(false),
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);
    assert_eq!(
        collect.paths(&server),
        ["/"],
        "the start page was retried and fetched"
    );
    Ok(())
}

/// Proves that the `robots.txt` fetch follows redirects: the rules live at
/// `/rules.txt` behind a 301, and the forbidden page is still skipped. This
/// uses its own tiny site rather than `site()` because the fixture's
/// `robots.txt` is served directly.
#[tokio::test]
async fn robots_txt_is_read_through_a_redirect() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/rules.txt"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/rules.txt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /private\n"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<title>Home</title><a href="/private">p</a><a href="/open">o</a>"#,
        ))
        .mount(&server)
        .await;
    // Both pages exist and would be served; only the rules tell them apart.
    for p in ["/private", "/open"] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(html("<title>x</title>"))
            .mount(&server)
            .await;
    }
    let collect = Collect::default();
    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(
        collect.paths(&server),
        ["/", "/open"],
        "rules behind the redirect applied"
    );
    Ok(())
}

/// A scheduler that fails on the second enqueue, as a shared database
/// might, while an in-flight request must not be lost.
///
/// It wraps the real in-memory scheduler and forwards everything except
/// the one injected failure, so the rest of the engine sees normal
/// behaviour. Only the required trait methods are implemented; `open`,
/// `close`, `ack` and `persistent` keep their default bodies from the trait.
struct FailingScheduler {
    /// The scheduler doing the real work.
    inner: scratchy::scheduler::MemoryScheduler,
    /// How many times `enqueue` has been called. An `AtomicUsize` for the
    /// same reason as `FlakyProxy::failed`: mutation through `&self`.
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Scheduler for FailingScheduler {
    /// Fails the second call, forwards the rest.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        // `fetch_add(1, ...)` increments and returns the value before the
        // increment, so `n` is the zero-based call number.
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 1 {
            // `.into()` converts the `&str` into the `String` the variant
            // holds.
            // A failure of the store, not a conflict: a conflict is
            // `Error::SchedulerConflict`, which the engine asks again after.
            return Err(Error::Scheduler("simulated storage failure".into()));
        }
        self.inner.enqueue(request).await
    }
    /// Forwarded unchanged.
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    /// Forwarded unchanged.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// A scheduler that answers `next` with a transaction conflict a set number
/// of times, as a queue shared with another crawl does when both reach for
/// the same request, and forwards everything else to the in-memory scheduler.
struct ConflictingScheduler {
    /// The scheduler doing the real work.
    inner: scratchy::scheduler::MemoryScheduler,
    /// Conflicts still to answer; `usize::MAX` for a store that answers
    /// nothing else. An atomic for mutation through `&self`.
    conflicts: std::sync::atomic::AtomicUsize,
}

impl ConflictingScheduler {
    /// A scheduler that conflicts `conflicts` times before it hands anything
    /// out.
    fn new(conflicts: usize) -> Self {
        Self {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            conflicts: std::sync::atomic::AtomicUsize::new(conflicts),
        }
    }
}

#[async_trait]
impl Scheduler for ConflictingScheduler {
    /// Forwarded unchanged.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// Conflicts while conflicts remain, then forwards.
    async fn next(&self) -> Result<Option<Request>> {
        // `try_update` decrements only while the count is above zero and
        // leaves `usize::MAX` alone, so "for ever" never runs out.
        let conflicted = self.conflicts.try_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |left| match left {
                0 => None,
                usize::MAX => Some(usize::MAX),
                left => Some(left - 1),
            },
        );
        if conflicted.is_ok() {
            return Err(Error::SchedulerConflict(
                "simulated: another crawl claimed the same request".into(),
            ));
        }
        self.inner.next().await
    }
    /// Forwarded unchanged.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// A queue that holds back what it has while a request it handed out is
/// not yet settled: `next` answers `None` then, "nothing to hand out now",
/// as a queue spending a per-host budget does when its own crawl holds
/// the host's permits.
struct HoldingBack {
    inner: scratchy::scheduler::MemoryScheduler,
    /// Requests handed out and not yet acknowledged.
    out: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Scheduler for HoldingBack {
    /// Forwarded unchanged.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// `None` while a request is out, else forwarded.
    async fn next(&self) -> Result<Option<Request>> {
        if self.out.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            return Ok(None);
        }
        let next = self.inner.next().await?;
        if next.is_some() {
            self.out.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(next)
    }
    /// Settles the request out.
    async fn ack(&self, _request: &Request) -> Result<()> {
        self.out.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    /// The queue's and the one out.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves a `None` from `next` while a request is in flight is "nothing
/// now", not "drained": the engine asks again as each request it handed
/// out is settled, so a queue holding requests back until then is
/// drained before the crawl finishes, as one that never holds back is.
#[tokio::test]
async fn a_queue_holding_back_while_a_request_is_out_is_asked_again() -> Result<()> {
    let server = site().await;
    let crawl = |scheduler: Arc<dyn Scheduler>| {
        let uri = server.uri();
        async move {
            let collect = Collect::default();
            let report = Crawler::builder(LinkSpider::new(&[uri])?)
                .settings(Settings {
                    concurrent_requests: 2,
                    ..settings()
                })
                .scheduler(scheduler)
                .pipeline(collect.clone())
                .build()?
                .run()
                .await?;
            Ok::<_, Error>((report, collect.pages().len()))
        }
    };
    let (_, expected) = crawl(Arc::new(scratchy::scheduler::MemoryScheduler::new())).await?;
    let (report, collected) = crawl(Arc::new(HoldingBack {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        out: std::sync::atomic::AtomicUsize::new(0),
    }))
    .await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "{:?}",
        report.reason
    );
    assert!(expected > 2, "the fixture has pages enough: {expected}");
    assert_eq!(
        collected, expected,
        "every page queued is fetched, though the queue held some back"
    );
    Ok(())
}

/// A queue that, asked for its first request, stops the crawl and answers
/// `None` though it holds one: a wait ended by the crawl's stop, as the
/// service's per-host budget ends one.
struct StoppedWhileWaiting {
    inner: scratchy::scheduler::MemoryScheduler,
    /// The crawler's token, set once it is built.
    crawl: Arc<std::sync::OnceLock<tokio_util::sync::CancellationToken>>,
}

#[async_trait]
impl Scheduler for StoppedWhileWaiting {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// Stops the crawl, then answers `None`.
    async fn next(&self) -> Result<Option<Request>> {
        if let Some(token) = self.crawl.get() {
            token.cancel();
        }
        Ok(None)
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves a crawl stopped as its queue answers `None`, with nothing in
/// flight, closes as cancelled: a stop is read before the empty answer is
/// taken for a drained queue that finished.
#[tokio::test]
async fn a_crawl_stopped_as_its_queue_answers_none_closes_as_cancelled() -> Result<()> {
    let server = site().await;
    let token = Arc::new(std::sync::OnceLock::new());
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .scheduler(Arc::new(StoppedWhileWaiting {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            crawl: Arc::clone(&token),
        }))
        .build()?;
    let _ = token.set(crawler.cancellation_token());
    let report = crawler.run().await?;
    assert!(
        matches!(report.reason, CloseReason::Cancelled),
        "a stopped crawl is not finished: {}",
        report.reason
    );
    Ok(())
}

/// A queue that answers `None` to its first `refusals` asks while it holds
/// requests, saying so in `len`, then hands them out: a queue whose
/// requests wait on something outside the crawl.
struct NotYet {
    inner: scratchy::scheduler::MemoryScheduler,
    refusals: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Scheduler for NotYet {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// `None` while refusals remain and something is queued.
    async fn next(&self) -> Result<Option<Request>> {
        let queued = self.inner.len().await > 0;
        let refused = self.refusals.try_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |left| (queued && left > 0).then(|| left - 1),
        );
        if refused.is_ok() {
            return Ok(None);
        }
        self.inner.next().await
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// A spider of two pages, counting the pages it parses.
struct TwoPages(Arc<std::sync::atomic::AtomicUsize>);

#[async_trait]
impl Spider for TwoPages {
    fn name(&self) -> &str {
        "two-pages"
    }
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![
            Request::get("https://two.test/1")?,
            Request::get("https://two.test/2")?,
        ])
    }
    async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Vec::new())
    }
}

/// A downloader that answers every request at once, with no network.
struct NoNetwork;

#[async_trait]
impl scratchy::downloader::Downloader for NoNetwork {
    async fn fetch(&self, request: &Request) -> Result<Response> {
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            http::StatusCode::OK,
            HeaderMap::new(),
            bytes::Bytes::from_static(b"<html><title>page</title></html>"),
        ))
    }
}

/// Proves a `None` from `next` while the queue's `len` says it holds
/// requests, nothing in flight, is waited out and asked again, not taken
/// for a drained queue: the crawl fetches every page.
#[tokio::test(start_paused = true)]
async fn a_none_while_the_queue_holds_requests_is_asked_again() -> Result<()> {
    let parsed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let report = Crawler::builder(TwoPages(Arc::clone(&parsed)))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .downloader(Arc::new(NoNetwork))
        .scheduler(Arc::new(NotYet {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            refusals: std::sync::atomic::AtomicUsize::new(3),
        }))
        .build()?
        .run()
        .await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "{}",
        report.reason
    );
    assert_eq!(parsed.load(std::sync::atomic::Ordering::SeqCst), 2);
    Ok(())
}

/// Proves a crawl waiting on a queue whose `len` says it holds requests
/// keeps its heartbeat: progress lines and the service's progress events
/// go on while it waits.
#[tokio::test(start_paused = true)]
async fn a_crawl_waiting_on_its_queue_keeps_its_heartbeat() -> Result<()> {
    let parsed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let crawler = Crawler::builder(TwoPages(Arc::clone(&parsed)))
        .settings(Settings {
            robotstxt_obey: false,
            idle_poll_interval_ms: 5000,
            ..settings()
        })
        .downloader(Arc::new(NoNetwork))
        .scheduler(Arc::new(NotYet {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            refusals: std::sync::atomic::AtomicUsize::new(2),
        }))
        .build()?;
    let mut signals = crawler.context().signals.subscribe();
    let report = crawler.run().await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "{}",
        report.reason
    );
    let mut beats = 0;
    while let Ok(signal) = signals.try_recv() {
        if matches!(*signal, Signal::Heartbeat) {
            beats += 1;
        }
    }
    // Two waits of 5 s, a heartbeat every second.
    assert!(beats >= 8, "{beats} heartbeats in 10 s of waiting");
    Ok(())
}

/// Proves the crawler's stopping token is cancelled when the engine stops
/// the crawl itself, here at its end, and that the owner's is not.
#[tokio::test(start_paused = true)]
async fn the_stopping_token_follows_the_engines_stop() -> Result<()> {
    let crawler = Crawler::builder(NothingToDo).settings(settings()).build()?;
    let stopping = crawler.stopping_token();
    let owner = crawler.cancellation_token();
    assert!(!stopping.is_cancelled());
    crawler.run().await?;
    assert!(stopping.is_cancelled(), "the engine stopped the crawl");
    assert!(!owner.is_cancelled(), "nobody cancelled the owner's token");
    Ok(())
}

/// Crawls the fixture site with `scheduler`, one request at a time, and
/// returns the report and how many pages were collected.
async fn crawl_with(scheduler: Arc<dyn Scheduler>) -> Result<(CrawlReport, usize)> {
    let server = site().await;
    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            concurrent_requests: 1,
            ..settings()
        })
        .scheduler(scheduler)
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    Ok((report, collect.pages().len()))
}

/// Proves a transaction conflict from the scheduler is asked again after,
/// not taken as a reason to end the crawl, and is counted.
///
/// Two crawls sharing a queue reach for the same request at the same moment
/// and one of them loses. `SqliteScheduler` retries, and reports a conflict
/// that outlasts its retries; the engine ended the crawl with an error on
/// that, as on any scheduler error, so two crawls sharing a queue ended each
/// other on a lost race. The same crawl run with a scheduler that never
/// conflicts says how many pages the fixture has.
#[tokio::test]
async fn a_scheduler_conflict_is_asked_again_instead_of_ending_the_crawl() -> Result<()> {
    let (_, expected) = crawl_with(Arc::new(ConflictingScheduler::new(0))).await?;
    let (report, collected) = crawl_with(Arc::new(ConflictingScheduler::new(3))).await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "a scheduler conflict must be asked again, not end the crawl: {:?}",
        report.reason
    );
    let three = scratchy::stats::StatValue::Int(3);
    assert_eq!(
        report.stats.get("engine/scheduler_conflicts"),
        Some(&three),
        "each conflict must be counted"
    );
    assert_eq!(
        collected, expected,
        "the crawl must go on to collect every page, as one with no conflict does"
    );
    Ok(())
}

/// A scheduler whose writes, `enqueue_many` and `ack_outcome`, each answer
/// a transaction conflict on their first `conflicts` calls, as a queue
/// busy under load on the machine does past its own retries, and which
/// forwards everything else, and every later call, to the in-memory
/// scheduler.
struct ConflictingWrites {
    /// The scheduler doing the real work.
    inner: scratchy::scheduler::MemoryScheduler,
    /// Conflicts still to answer from `enqueue_many`.
    enqueues: std::sync::atomic::AtomicUsize,
    /// Conflicts still to answer from `ack_outcome`.
    acks: std::sync::atomic::AtomicUsize,
}

impl ConflictingWrites {
    /// A scheduler whose writes each conflict `conflicts` times first.
    fn new(conflicts: usize) -> Self {
        Self {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            enqueues: std::sync::atomic::AtomicUsize::new(conflicts),
            acks: std::sync::atomic::AtomicUsize::new(conflicts),
        }
    }

    /// Whether this call of the method counting `left` conflicts: it does
    /// while `left` is above zero, counting it down.
    fn conflicts(left: &std::sync::atomic::AtomicUsize) -> bool {
        left.try_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |left| left.checked_sub(1),
        )
        .is_ok()
    }
}

#[async_trait]
impl Scheduler for ConflictingWrites {
    /// Forwarded unchanged.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// Conflicts while conflicts remain, having stored nothing, then
    /// forwards.
    async fn enqueue_many(&self, requests: Vec<Request>) -> Result<Vec<bool>> {
        if Self::conflicts(&self.enqueues) {
            return Err(Error::SchedulerConflict(
                "simulated: the store lost a write conflict".into(),
            ));
        }
        self.inner.enqueue_many(requests).await
    }
    /// Forwarded unchanged.
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    /// Conflicts while conflicts remain, then forwards.
    async fn ack_outcome(&self, request: &Request) -> Result<scratchy::scheduler::AckOutcome> {
        if Self::conflicts(&self.acks) {
            return Err(Error::SchedulerConflict(
                "simulated: the store lost a write conflict".into(),
            ));
        }
        self.inner.ack_outcome(request).await
    }
    /// Forwarded unchanged.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves a transaction conflict answered by a write to the scheduler, a
/// page's links offered or its acknowledgement, is asked again as one
/// answered by `next` is, and the crawl collects every page.
///
/// Only `next` was asked again. A conflict from `enqueue_many` failed the
/// page's settle, and the crawl ended with "scheduler conflict": `make bench`
/// at 2,000 pages on a machine at load 46 failed so, its queue's
/// transactions losing conflicts to the claims and acknowledgements of
/// the pages settling with it for longer than its own retries.
#[tokio::test]
async fn a_conflict_from_a_write_to_the_scheduler_is_asked_again() -> Result<()> {
    let (_, expected) = crawl_with(Arc::new(ConflictingWrites::new(0))).await?;
    let (report, collected) = crawl_with(Arc::new(ConflictingWrites::new(3))).await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "a conflict from a write must be asked again, not end the crawl: {:?}",
        report.reason
    );
    assert_eq!(
        report.stats.get("engine/scheduler_conflicts"),
        Some(&scratchy::stats::StatValue::Int(6)),
        "each conflict, three of each write, must be counted"
    );
    assert_eq!(
        collected, expected,
        "the crawl must go on to collect every page, as one with no conflict does"
    );
    Ok(())
}

/// An exporter whose close writes what it holds, which takes `writing`: a
/// sink whose last batch reads its articles' sentiment from a model worker
/// on a machine under load.
struct SlowClose {
    /// How long the close's write takes.
    writing: std::time::Duration,
    /// Whether the write finished.
    wrote: Arc<std::sync::atomic::AtomicBool>,
}

#[async_trait]
impl Exporter for SlowClose {
    fn name(&self) -> &str {
        "slow-close"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Ok(scratchy::export::Durability::AtClose)
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        tokio::time::sleep(self.writing).await;
        self.wrote.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// A spider of one page that scrapes one item from it.
struct OneItem;

#[async_trait]
impl Spider for OneItem {
    fn name(&self) -> &str {
        "one-item"
    }
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get("https://one.test/")?])
    }
    async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
        Ok(vec![Output::Item(Item::from_value(
            serde_json::json!({"n": 1}),
        ))])
    }
}

/// Runs [`OneItem`] with no network into an exporter whose close takes
/// `writing`, under `settings` over the test defaults: the report, and
/// whether the close's write finished.
async fn closing_in(
    writing: std::time::Duration,
    settings: Settings,
) -> Result<(CrawlReport, bool)> {
    let wrote = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let report = Crawler::builder(OneItem)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings
        })
        .downloader(Arc::new(NoNetwork))
        .exporter(SlowClose {
            writing,
            wrote: Arc::clone(&wrote),
        })
        .build()?
        .run()
        .await?;
    Ok((report, wrote.load(std::sync::atomic::Ordering::SeqCst)))
}

/// Proves an exporter's close is waited for as long as
/// `Settings::exporter_close_limit_secs`, not the engine's one-call limit,
/// so a close slower than a minute but within its bound completes its
/// crawl; and is still given up on past that bound, failing the crawl.
///
/// The close was always given `engine::PLUGIN_CALL_LIMIT`. `make bench` at
/// 2,000 pages with the sentiment model, on a machine at load 46, failed
/// with "exporter close failed": the service's sink, writing its last
/// batch, waited over a minute for the articles' sentiment, which the
/// model worker may take `[models] request_secs` to read.
#[tokio::test(start_paused = true)]
async fn an_exporter_close_is_waited_for_as_long_as_its_close_limit() -> Result<()> {
    let limit = scratchy::engine::PLUGIN_CALL_LIMIT;
    let slow = limit + std::time::Duration::from_secs(30);
    let (report, wrote) = closing_in(
        slow,
        Settings {
            exporter_close_limit_secs: (slow * 2).as_secs(),
            ..settings()
        },
    )
    .await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "a close within its limit must complete the crawl: {}",
        report.reason
    );
    assert!(wrote, "the close's write finished");
    let (report, wrote) = closing_in(
        slow,
        Settings {
            exporter_close_limit_secs: limit.as_secs(),
            ..settings()
        },
    )
    .await?;
    assert!(
        matches!(report.reason, CloseReason::Error(_)),
        "a close past its limit must fail the crawl: {}",
        report.reason
    );
    assert!(!wrote, "the close past its limit was given up on");
    Ok(())
}

/// Runs the crawl of [`TwoPages`] over `scheduler`, with no network and
/// `settings` over the test defaults, and answers its report, how many pages
/// it parsed, and how long it took on tokio's clock, which a test on paused
/// time advances only through the engine's own waits.
async fn two_pages_over(
    scheduler: Arc<dyn Scheduler>,
    settings: Settings,
) -> Result<(CrawlReport, usize, std::time::Duration)> {
    let parsed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let crawler = Crawler::builder(TwoPages(Arc::clone(&parsed)))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings
        })
        .downloader(Arc::new(NoNetwork))
        .scheduler(scheduler)
        .build()?;
    let started = tokio::time::Instant::now();
    let report = tokio::time::timeout(std::time::Duration::from_hours(1), crawler.run())
        .await
        .map_err(|_| Error::other("the crawl had not ended an hour later"))??;
    Ok((
        report,
        parsed.load(std::sync::atomic::Ordering::SeqCst),
        started.elapsed(),
    ))
}

/// Proves a store busy with conflicts for a while, but for less than
/// `engine::SCHEDULER_CONFLICT_LIMIT`, does not end the crawl: it is asked
/// again until it hands the requests out, and the crawl finishes.
///
/// `next` once ended the crawl after ten conflicts in a row, under three
/// seconds of asking with the waits between them, and a store busy under
/// load on the machine for about fifteen failed its run. A hundred in a row
/// is about 48 s of asking here, on paused time.
#[tokio::test(start_paused = true)]
async fn a_store_busy_with_conflicts_for_under_the_conflict_limit_completes_its_crawl() -> Result<()>
{
    let (report, parsed, took) =
        two_pages_over(Arc::new(ConflictingScheduler::new(100)), settings()).await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "conflicts for under the limit must be asked again, not end the crawl: {}",
        report.reason
    );
    assert_eq!(parsed, 2, "every page is fetched once the store answers");
    assert_eq!(
        report.stats.get("engine/scheduler_conflicts"),
        Some(&scratchy::stats::StatValue::Int(100)),
        "each conflict must be counted"
    );
    assert!(
        took < scratchy::engine::SCHEDULER_CONFLICT_LIMIT,
        "the hundred conflicts took {took:?}, past the limit the test means to stay under"
    );
    Ok(())
}

/// Proves a scheduler that answers every request for work with a conflict
/// ends the crawl with an error once conflicts alone have come for
/// `engine::SCHEDULER_CONFLICT_LIMIT`, and not before, instead of holding it
/// open for ever.
///
/// Asking again after a conflict is right for a busy store and wrong for a
/// stuck one: a store that answers nothing else would keep a crawl waiting,
/// doing nothing, with no end. A count of conflicts ended it after under
/// three seconds; a minute of nothing but conflicts ends it now.
#[tokio::test(start_paused = true)]
async fn a_scheduler_that_only_conflicts_ends_the_crawl_after_the_conflict_limit() -> Result<()> {
    let limit = scratchy::engine::SCHEDULER_CONFLICT_LIMIT;
    let (report, parsed, took) =
        two_pages_over(Arc::new(ConflictingScheduler::new(usize::MAX)), settings()).await?;
    assert!(
        matches!(report.reason, CloseReason::Error(_)),
        "a store that answers nothing but conflicts must end the crawl with an error: {}",
        report.reason
    );
    assert_eq!(parsed, 0, "nothing was handed out");
    assert!(
        took >= limit,
        "the crawl ended {took:?} after it started, before {limit:?} of conflicts"
    );
    assert!(
        took < limit + std::time::Duration::from_secs(1),
        "the crawl ended {took:?} after it started, long after {limit:?} of conflicts"
    );
    Ok(())
}

/// A scheduler whose first `slow` calls to `next` take `takes` before they
/// answer, `None` for never, and which forwards everything else to the
/// in-memory scheduler: a store slow under load on the machine.
struct SlowScheduler {
    /// The scheduler doing the real work.
    inner: scratchy::scheduler::MemoryScheduler,
    /// Slow calls still to make; `usize::MAX` for every call.
    slow: std::sync::atomic::AtomicUsize,
    /// How long a slow call takes; `None` for one that never answers.
    takes: Option<std::time::Duration>,
}

impl SlowScheduler {
    /// A scheduler whose first `slow` calls to `next` take `takes`.
    fn new(slow: usize, takes: Option<std::time::Duration>) -> Self {
        Self {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            slow: std::sync::atomic::AtomicUsize::new(slow),
            takes,
        }
    }
}

#[async_trait]
impl Scheduler for SlowScheduler {
    /// Forwarded unchanged.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// Slow while slow calls remain, then forwarded. The wait comes before
    /// the request is taken, so a call given up on takes nothing.
    async fn next(&self) -> Result<Option<Request>> {
        let slow = self.slow.try_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |left| match left {
                0 => None,
                usize::MAX => Some(usize::MAX),
                left => Some(left - 1),
            },
        );
        if slow.is_ok() {
            match self.takes {
                Some(takes) => tokio::time::sleep(takes).await,
                None => std::future::pending().await,
            }
        }
        self.inner.next().await
    }
    /// Forwarded unchanged.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves a scheduler slow past `engine::PLUGIN_CALL_LIMIT` for some calls,
/// but answering others, completes its crawl.
///
/// One call given up on once marked the scheduler stalled for good: every
/// later call got no wait at all, and the next `next` ended the crawl with
/// an error. A store slow under load answers the next call, and its run
/// failed all the same. Three calls in a row each given up on here are
/// three minutes of silence, under the default budget of five.
#[tokio::test(start_paused = true)]
async fn a_scheduler_slow_past_the_call_limit_for_some_calls_completes_its_crawl() -> Result<()> {
    let limit = scratchy::engine::PLUGIN_CALL_LIMIT;
    let slow = SlowScheduler::new(3, Some(limit + std::time::Duration::from_secs(30)));
    let (report, parsed, _) = two_pages_over(Arc::new(slow), settings()).await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "a scheduler that answers after some calls were given up on must not end the crawl: {}",
        report.reason
    );
    assert_eq!(parsed, 2, "every page is fetched once the store answers");
    assert_eq!(
        report.stats.get("engine/hooks_given_up"),
        Some(&scratchy::stats::StatValue::Int(3)),
        "each call given up on is counted"
    );
    Ok(())
}

/// A spider whose start page links to three pages, recording the path of
/// every page it parses; with `true`, links exempt from the duplicate
/// filter (`dont_filter`), as a retry or a request handed back is.
struct FanOut(Arc<Mutex<Vec<String>>>, bool);

#[async_trait]
impl Spider for FanOut {
    fn name(&self) -> &str {
        "fan-out"
    }
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get("https://fan.test/")?])
    }
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        let path = response.url.path().to_owned();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.clone());
        if path != "/" {
            return Ok(Vec::new());
        }
        ["a", "b", "c"]
            .iter()
            .map(|page| {
                let mut link = Request::get(&format!("https://fan.test/{page}"))?;
                link.dont_filter = self.1;
                Ok(Output::Request(link))
            })
            .collect()
    }
}

/// A store that stores a page's links and then, the first time, takes past
/// the engine's limit on a call to say so: the call the engine gives up on
/// did commit, as a slow store's transaction may.
struct StoredThenSlow {
    /// The scheduler doing the real work.
    inner: scratchy::scheduler::MemoryScheduler,
    /// Whether the slow call has been made.
    slowed: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl Scheduler for StoredThenSlow {
    /// Forwarded unchanged.
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    /// Stores the requests; the first call with the start page's links then
    /// outlasts the engine's limit before it answers.
    async fn enqueue_many(&self, requests: Vec<Request>) -> Result<Vec<bool>> {
        let links = requests.iter().any(|request| request.url.path() != "/");
        let answers = self.inner.enqueue_many(requests).await?;
        if links && !self.slowed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(
                scratchy::engine::PLUGIN_CALL_LIMIT + std::time::Duration::from_secs(30),
            )
            .await;
        }
        Ok(answers)
    }
    /// Forwarded unchanged.
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    /// Forwarded unchanged.
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves an enqueue of a page's links given up on at the engine's limit
/// on a call is offered again, and the crawl completes with every link
/// crawled once.
///
/// Under load a store slow to answer one page's enqueue failed its run: the
/// call given up on failed the page, and that ended the crawl. Here the call
/// given up on had stored the links, so the call made again finds them all
/// duplicates; each is still crawled, and none twice.
#[tokio::test(start_paused = true)]
async fn an_enqueue_given_up_on_is_offered_again_and_its_links_are_crawled() -> Result<()> {
    for exempt in [false, true] {
        offered_again_crawls_each_link_once(exempt).await?;
    }
    Ok(())
}

/// `an_enqueue_given_up_on_is_offered_again_and_its_links_are_crawled`,
/// its links `dont_filter` or not. Exempt links once went past the
/// duplicate filter on the second offer, and each was crawled twice: the
/// offer id each request carries (`request::OFFER_KEY`) is what stores
/// them once.
async fn offered_again_crawls_each_link_once(exempt: bool) -> Result<()> {
    let parsed = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(FanOut(Arc::clone(&parsed), exempt))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .downloader(Arc::new(NoNetwork))
        .scheduler(Arc::new(StoredThenSlow {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            slowed: std::sync::atomic::AtomicBool::new(false),
        }))
        .build()?
        .run()
        .await?;
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "an enqueue given up on before the silence budget must be offered again, not end the \
         crawl: {}",
        report.reason
    );
    assert_eq!(
        report.stats.get("engine/hooks_given_up"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the call given up on is counted"
    );
    let mut parsed = parsed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    parsed.sort();
    assert_eq!(
        parsed,
        ["/", "/a", "/b", "/c"],
        "every link is crawled, and none twice (dont_filter: {exempt})"
    );
    Ok(())
}

/// Proves a scheduler that answers nothing for its silence budget
/// (`scheduler_silence_limit_secs`) ends the crawl with an error, once that
/// budget has passed and no later than one more call's limit after it.
///
/// The budget here is two and a half minutes, so the crawl must outlast two
/// calls given up on and end at the third. It once ended at the first.
#[tokio::test(start_paused = true)]
async fn a_scheduler_silent_for_its_budget_ends_the_crawl() -> Result<()> {
    let limit = scratchy::engine::PLUGIN_CALL_LIMIT;
    let budget = std::time::Duration::from_secs(150);
    let (report, parsed, took) = two_pages_over(
        Arc::new(SlowScheduler::new(usize::MAX, None)),
        Settings {
            scheduler_silence_limit_secs: budget.as_secs(),
            ..settings()
        },
    )
    .await?;
    let reason = report.reason.to_string();
    assert!(
        matches!(report.reason, CloseReason::Error(_)) && reason.contains("answered no call"),
        "a scheduler silent for its budget must end the crawl with an error saying so: {reason}"
    );
    assert_eq!(parsed, 0, "nothing was handed out");
    assert!(
        took >= budget,
        "the crawl ended {took:?} after it started, before the silence budget of {budget:?}"
    );
    assert!(
        took < budget + limit + std::time::Duration::from_secs(1),
        "the crawl ended {took:?} after it started, more than one call's limit after the \
         silence budget of {budget:?}"
    );
    Ok(())
}

/// Proves a `Scheduler` that does not write `persistent` still compiles and
/// is taken for one that does not persist.
///
/// `FailingScheduler` implements only the required methods, as a scheduler
/// written before `persistent` was added does. This file is compiled as a
/// separate crate, so it sees the trait exactly as a program outside
/// `crawl` would. A method added without a default would stop it
/// compiling; a default of `true` would have every such scheduler's file
/// feeds appended to and its bucket feeds refused, as if it could resume.
#[test]
fn a_scheduler_that_does_not_say_is_not_persistent() {
    let scheduler = FailingScheduler {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        calls: std::sync::atomic::AtomicUsize::new(0),
    };
    assert!(
        !scheduler.persistent(),
        "a scheduler that does not override `persistent` must be taken for one whose queue \
         goes with the process"
    );
}

/// Proves that a scheduler error ends the crawl with `CloseReason::Error`
/// but does not abort running workers. The first enqueue is the start
/// request; the second is the first link found on the home page, which is
/// offered only after the home page has been through the whole pipeline,
/// so its item must be in `collect` even though the crawl then fails.
/// `concurrent_requests: 1` makes the sequence deterministic: with one
/// worker there is exactly one page in flight when the failure hits.
#[tokio::test]
async fn scheduler_errors_drain_workers_instead_of_aborting_them() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            concurrent_requests: 1,
            ..settings()
        })
        // The builder takes `Arc<dyn Scheduler>`; `Arc::new` of the concrete
        // type coerces to the trait object at the call site.
        .scheduler(Arc::new(FailingScheduler {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }))
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    // `matches!` tests a value against a pattern and yields a `bool`; the
    // error message is not compared because its exact wording is not the
    // point. `{:?}` in the failure message shows the reason if it is wrong.
    assert!(
        matches!(report.reason, CloseReason::Error(_)),
        "{:?}",
        report.reason
    );
    assert_eq!(
        collect.paths(&server),
        ["/"],
        "the in-flight page still completed its pipeline"
    );
    Ok(())
}

/// Proves that the cookies and referer middlewares act on follow-up
/// requests in a real crawl: `/a` is served with the title "Both" only when
/// the request carries the cookie the home page set and a `Referer` naming
/// the home page. The two mocks for `/a` rely on mount order: the strict
/// one is mounted first, so it wins whenever its header matchers pass, and
/// the lenient one catches the request otherwise, making the title a
/// yes/no answer instead of a 404.
#[tokio::test]
async fn cookies_and_referer_travel_with_follow_up_requests() -> Result<()> {
    // A `use` inside a function scopes the import to this test only.
    use wiremock::matchers::header;
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(
            html(r#"<title>Home</title><a href="/a">a</a>"#)
                .insert_header("set-cookie", "session=abc; Path=/"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .and(header("cookie", "session=abc"))
        // The referer is the home page's full URL, port included, so it has
        // to be built from `server.uri()` at run time.
        .and(header("referer", format!("{}/", server.uri()).as_str()))
        .respond_with(html("<title>Both</title>"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .respond_with(html("<title>Neither</title>"))
        .mount(&server)
        .await;
    let collect = Collect::default();
    // No `robots.txt` mock exists on this server; disabling the check saves
    // a request that would only get a 404.
    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    // `find` returns the first page whose URL ends with `/a`, or `None`;
    // `ok_or_else` turns that `None` into an error so `?` can report it.
    let a = collect
        .pages()
        .into_iter()
        .find(|page| page.url.ends_with("/a"))
        .ok_or_else(|| Error::other("page /a missing"))?;
    // `as_deref` turns `Option<String>` into `Option<&str>` so it can be
    // compared with a literal without allocating.
    assert_eq!(a.title.as_deref(), Some("Both"));
    Ok(())
}

/// Proves that an HTML `<meta http-equiv="refresh">` is treated like a
/// redirect: the target is fetched and the refreshing page itself produces
/// no item, and the meta refresh middleware counts the hop.
#[tokio::test]
async fn meta_refresh_is_followed_like_a_redirect() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<title>Old</title><meta http-equiv="refresh" content="0; url=/new">"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/new"))
        .respond_with(html("<title>New</title>"))
        .mount(&server)
        .await;
    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(
        collect.paths(&server),
        ["/new"],
        "the refreshing page itself is not an item"
    );
    // The stats map hands out references, so the expected value is written
    // as `Some(&...)`.
    assert_eq!(
        report.stats.get("metarefresh/count"),
        Some(&scratchy::stats::StatValue::Int(1))
    );
    Ok(())
}

/// Proves a page refused as too costly to parse is counted, once.
///
/// A refused page yields no links, no title and no refresh, and the refusal
/// was only a log line, so a crawl that lost its frontier this way reported
/// nothing wrong. Every page is read by the meta-refresh middleware and then
/// by the spider, and both refuse this one: it must count as one response.
#[tokio::test]
async fn a_page_too_deep_to_parse_is_counted_once() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(&format!(
            r#"{}<a href="/lost">lost</a>"#,
            "<div>".repeat(12_000)
        )))
        .mount(&server)
        .await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .build()?
        .run()
        .await?;
    assert_eq!(
        report.stats.get("markup/refused_too_deep"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "one refused response, though two readers refused it"
    );
    assert_eq!(
        report.stats.get("item_scraped_count"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the page itself is still reported"
    );
    Ok(())
}

/// Proves the on-disk HTTP cache across two whole crawls: both runs scrape
/// the start page, but the mock server sees only one request for it, so
/// the second run must have been answered from the cache directory.
#[tokio::test]
async fn http_cache_serves_the_second_crawl() -> Result<()> {
    let server = site().await;
    // A temporary directory that is deleted when `dir` is dropped at the end
    // of the test; the cache goes in a subdirectory the middleware creates.
    let dir = tempfile::tempdir()?;
    let settings = Settings {
        robotstxt_obey: false,
        httpcache_enabled: true,
        // `httpcache_dir` is a `String` (it comes from a settings file), so
        // the path is converted; `to_string_lossy` handles non-UTF-8 paths
        // by substituting characters, and `into_owned` makes it a `String`.
        httpcache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
        ..settings()
    };
    // Two crawls with the same settings and cache directory. `settings` is
    // cloned because the builder takes it by value each time. `with_follow
    // (false)` keeps each run to the start page only.
    for run in 0..2 {
        let collect = Collect::default();
        Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
            .settings(settings.clone())
            .pipeline(collect.clone())
            .build()?
            .run()
            .await?;
        assert_eq!(collect.paths(&server), ["/"], "run {run}");
    }
    // `received_requests` is `None` if request recording is off (it is on
    // by default); `map_or(0, ...)` treats that as zero hits. The count is
    // restricted to `/` so any other request could not skew it.
    let hits = server.received_requests().await.map_or(0, |requests| {
        requests.iter().filter(|r| r.url.path() == "/").count()
    });
    assert_eq!(hits, 1, "the second run was answered from the cache");
    Ok(())
}

/// Proves that the page limit counts requests in flight, not just pages
/// already scraped: with 16 workers and a limit of 3, a naive engine would
/// start up to 16 downloads and overshoot to as many items, but this one
/// stops at exactly 3. Compare `page_limit_stops_early`, which uses one
/// worker to test the reason alone.
/// A scheduler that records the order of `enqueue` and `ack` calls, so a
/// test can assert on the crash-safety ordering rather than on timing.
struct RecordingScheduler {
    /// The real queue; this double only observes, it does not change
    /// behaviour.
    inner: scratchy::scheduler::MemoryScheduler,
    /// One entry per call, in the order the engine made them.
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Scheduler for RecordingScheduler {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("enqueue {}", request.url.path()));
        self.inner.enqueue(request).await
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn ack(&self, request: &Request) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("ack {}", request.url.path()));
        Ok(())
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// A scheduler that refuses every request except the start page, so a test
/// can see what the engine does when storing a page's links fails.
struct RefusingScheduler {
    inner: scratchy::scheduler::MemoryScheduler,
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Scheduler for RefusingScheduler {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        if request.url.path() == "/" {
            return self.inner.enqueue(request).await;
        }
        Err(Error::other("storage is down"))
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn ack(&self, request: &Request) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("ack {}", request.url.path()));
        Ok(())
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
}

/// Proves the engine does not acknowledge a page whose links failed to
/// reach the scheduler.
///
/// Enqueueing before acknowledging only protects the links if the
/// acknowledgement is also skipped when the enqueue fails. Acknowledging
/// anyway deletes the one row that recorded the links were ever found,
/// which is precisely the loss the ordering exists to prevent. Left
/// claimed, the page is handed out again after the stale claim is released.
#[tokio::test]
async fn a_page_is_not_acknowledged_when_storing_its_links_failed() -> Result<()> {
    let server = site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let outcome = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            concurrent_requests: 1,
            robotstxt_obey: false,
            ..settings()
        })
        .scheduler(Arc::new(RefusingScheduler {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: Arc::clone(&calls),
        }))
        .build()?
        .run()
        .await;
    // The crawl may end in either state depending on where the failure is
    // noticed; what matters is the row, so the outcome is only consumed.
    drop(outcome);
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        !calls.iter().any(|call| call == "ack /"),
        "the start page must stay claimed when its links were not stored: {calls:?}"
    );
    Ok(())
}

/// Proves that the engine enqueues a page's follow-up requests before it
/// acknowledges the page itself. A persistent scheduler deletes the popped
/// row on `ack`, so acknowledging first would leave a window in which a
/// crash loses the links outright: the parent row is already gone and its
/// children were never stored. Concurrency is pinned to 1 so the recorded
/// sequence belongs to one page and cannot interleave with another worker.
#[tokio::test]
async fn follow_up_requests_are_enqueued_before_the_page_is_acknowledged() -> Result<()> {
    let server = site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            concurrent_requests: 1,
            close_spider_page_count: 1,
            robotstxt_obey: false,
            ..settings()
        })
        .scheduler(Arc::new(RecordingScheduler {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: Arc::clone(&calls),
        }))
        .build()?
        .run()
        .await?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let ack_root = calls
        .iter()
        .position(|call| call == "ack /")
        .ok_or_else(|| Error::other("the start page was never acknowledged"))?;
    let first_child = calls
        .iter()
        .position(|call| call.starts_with("enqueue /") && call != "enqueue /")
        .ok_or_else(|| Error::other("no follow-up request was enqueued"))?;
    assert!(
        first_child < ack_root,
        "links must be stored before the page they came from is forgotten: {calls:?}"
    );
    Ok(())
}

/// A pipeline whose `close` fails, standing in for an exporter whose final
/// flush hits a full disk. `process_item` succeeds, so the crawl looks
/// healthy right up until the buffered items fail to reach storage.
struct FailingClose;

/// A spider that records the reason its `closed` hook was given, so a test
/// can check the hook is told the same thing the report says.
struct RecordsCloseReason {
    inner: LinkSpider,
    seen: Arc<Mutex<Option<CloseReason>>>,
}

#[async_trait]
impl Spider for RecordsCloseReason {
    fn name(&self) -> &str {
        "records_close_reason"
    }
    fn allowed_domains(&self) -> Vec<String> {
        self.inner.allowed_domains()
    }
    fn start_requests(&self) -> Result<Vec<Request>> {
        self.inner.start_requests()
    }
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        self.inner.parse(response).await
    }
    async fn closed(&self, reason: &CloseReason) -> Result<()> {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason.clone());
        Ok(())
    }
}

#[async_trait]
impl ItemPipeline for FailingClose {
    fn name(&self) -> &str {
        "failing_close"
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        Ok(PipelineFlow::Continue(item))
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        Err(Error::other("no space left on device"))
    }
}

/// An exporter for the fan-out tests: it records what it was given, or
/// misbehaves in one specific way.
///
/// One struct with a switch rather than three, so every variant is the same
/// exporter apart from the one thing under test.
struct Probe {
    /// Name, so a log line and an assertion can tell the three apart.
    name: &'static str,
    /// What `export` does with an item.
    behaviour: Probing,
    /// Items this exporter actually received.
    seen: Arc<Mutex<Vec<Item>>>,
}

/// The ways a probe exporter can misbehave.
enum Probing {
    /// Records the item and reports success.
    Record,
    /// Returns an error about the item; its destination is still healthy.
    Fail,
    /// Panics, the way one bad `unwrap` in somebody's exporter would.
    Panic,
    /// Fails to close, the way a buffer that never reached the disk does.
    FailClose,
    /// Says its destination is gone, the way a full disk or a closed pipe
    /// does, for every item.
    Stop,
}

#[async_trait]
impl Exporter for Probe {
    fn name(&self) -> &str {
        self.name
    }

    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        match self.behaviour {
            Probing::Record | Probing::FailClose => {
                self.seen
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(item.clone());
                Ok(ExportFlow::Written)
            }
            Probing::Fail => Err(Error::other("this destination refused the item")),
            Probing::Panic => panic!("this exporter is broken"),
            Probing::Stop => Ok(ExportFlow::Stop {
                reason: "the destination is gone".to_owned(),
            }),
        }
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        if matches!(self.behaviour, Probing::FailClose) {
            return Err(Error::other("no space left on device"));
        }
        Ok(())
    }

    /// What it records is in `seen` as `export` answers, so nothing waits.
    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Ok(scratchy::export::Durability::Durable)
    }
}

/// Proves the exporter stage is a fan-out that isolates its members: every
/// item the pipelines accept reaches every exporter, and the one that fails
/// and the one that panics cost only themselves.
///
/// This is the whole reason exporting is not a chain of pipelines. As a
/// chain, an exporter that failed or panicked stood between the item and
/// every exporter after it, so one bad destination silently emptied the
/// others — and a panic took the worker with it. Here the three run at once,
/// each in its own task, and the recorder must end up with exactly what the
/// pipelines let through.
#[tokio::test]
async fn a_failing_or_panicking_exporter_costs_only_itself() -> Result<()> {
    let server = site().await;
    let collected = Collect::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .pipeline(collected.clone())
        .exporter(Probe {
            name: "fails",
            behaviour: Probing::Fail,
            seen: Arc::clone(&seen),
        })
        .exporter(Probe {
            name: "panics",
            behaviour: Probing::Panic,
            seen: Arc::clone(&seen),
        })
        .exporter(Probe {
            name: "records",
            behaviour: Probing::Record,
            seen: Arc::clone(&seen),
        })
        .build()?
        .run()
        .await?;

    let items = collected.pages().len();
    assert!(items > 1, "the fixture site should yield several items");
    assert_eq!(
        seen.lock().unwrap_or_else(PoisonError::into_inner).len(),
        items,
        "the healthy exporter must receive every item the pipelines accepted, \
         whatever the other two did"
    );
    // The stats map hands out references, so the expected value is written
    // as `Some(&...)`; one count per item, because each item met each probe.
    // Bound to a name first: borrowing straight out of the expression relies
    // on a temporary lifetime the minimum supported compiler does not extend.
    let expected = scratchy::stats::StatValue::Int(i64::try_from(items).unwrap_or(-1));
    let per_item = Some(&expected);
    assert_eq!(
        report.stats.get("exporter/errors"),
        per_item,
        "each failure is counted against its own exporter, not hidden"
    );
    assert_eq!(
        report.stats.get("exporter/panics"),
        per_item,
        "and so is each panic, rather than taking the stage down"
    );
    // One destination having the item is enough for it to be scraped. This
    // is the half of the delivery rule that must not over-reach: Scrapy does
    // not un-scrape an item because one feed's storage failed, and neither
    // does this.
    assert_eq!(
        report.stats.get("item_scraped_count"),
        per_item,
        "an item one exporter wrote counts as scraped whatever the others did"
    );
    assert!(
        !report.stats.contains_key("item_undelivered_count"),
        "and none is undelivered, because the recorder has every one"
    );
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "neither is about the crawl as a whole: {}",
        report.reason
    );
    Ok(())
}

/// Proves an exporter that fails to close fails the crawl.
///
/// Closing is where a buffered file is flushed, so a failure there means
/// scraped items never reached their destination. Reporting `Finished` would
/// tell a caller, and the CLI's exit status, that everything was written when
/// up to a buffer's worth of items was lost.
#[tokio::test]
async fn an_exporter_that_fails_to_close_fails_the_crawl() -> Result<()> {
    let server = site().await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .exporter(Probe {
            name: "unflushable",
            behaviour: Probing::FailClose,
            seen: Arc::new(Mutex::new(Vec::new())),
        })
        .build()?
        .run()
        .await?;
    match &report.reason {
        CloseReason::Error(message) => {
            assert!(
                message.contains("no space left on device"),
                "the underlying cause must survive into the reason: {message}"
            );
            assert!(
                message.contains("unflushable"),
                "and must name the exporter, since several may be running: {message}"
            );
        }
        other => {
            return Err(Error::other(format!(
                "expected an error reason, got {other}"
            )));
        }
    }
    Ok(())
}

/// Proves that a pipeline failing to close makes the crawl report an error.
///
/// The exporter flushes its buffer in `close`, so a failure there means
/// scraped items never reached the file. Reporting `Finished` would tell a
/// caller, and the CLI's exit status, that everything was written when up to
/// a buffer's worth of items was lost.
#[tokio::test]
async fn a_pipeline_that_fails_to_close_fails_the_crawl() -> Result<()> {
    let server = site().await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(FailingClose)
        .build()?
        .run()
        .await?;
    match &report.reason {
        CloseReason::Error(message) => {
            assert!(
                message.contains("no space left on device"),
                "the underlying cause must survive into the reason: {message}"
            );
        }
        other => {
            return Err(Error::other(format!(
                "expected an error reason, got {other}"
            )));
        }
    }
    Ok(())
}

/// Proves the spider's `closed` hook is told the same reason the report
/// carries, including when closing itself is what failed.
///
/// The exporter flushes in `close`, so a failure there turns a
/// successful-looking crawl into a failed one. If the hook and the signals
/// were handed the reason computed before that flush, an extension that
/// alerts only on failure would record success for a run that lost items,
/// while the report and the exit status said otherwise.
#[tokio::test]
async fn the_close_hook_sees_the_same_reason_as_the_report() -> Result<()> {
    let server = site().await;
    let seen = Arc::new(Mutex::new(None));
    let spider = RecordsCloseReason {
        inner: LinkSpider::new(&[server.uri()])?.with_follow(false),
        seen: Arc::clone(&seen),
    };
    let report = Crawler::builder(spider)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(FailingClose)
        .build()?
        .run()
        .await?;
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        seen.as_ref(),
        Some(&report.reason),
        "the hook must not be told the crawl succeeded when the report says it failed"
    );
    assert!(matches!(report.reason, CloseReason::Error(_)));
    Ok(())
}

/// Proves every extracted diagram still carries the stylesheet's own rules.
///
/// The diagrams are standalone files referenced with `<img>`, and a browser
/// sandboxes an `<img>`-loaded SVG from the page's stylesheet, so each file
/// has to carry the rules it needs. That is the palette in every diagram
/// file, which is how stylesheets drift: somebody edits the CSS, the built
/// site looks right in every respect except the diagrams, and nothing says
/// why.
///
/// So the CSS is the source and the copies are generated. This fails when
/// they no longer agree, and the fix is one command:
/// `python3 docs/tools/embed_diagram_styles.py`.
#[test]
fn every_diagram_carries_the_current_styles() -> Result<()> {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| Error::other("the workspace root must be the crate's parent"))?
        .join("docs");
    let css = std::fs::read_to_string(docs.join("_static/architecture.css"))?;

    // Every diagram rule in the stylesheet, as it appears once the selector
    // prefix that only applies to an inline diagram is stripped.
    let expected: Vec<String> = css
        .lines()
        .filter_map(|line| line.strip_prefix("figure.dgm svg"))
        .filter_map(|rest| rest.split_once('{'))
        .map(|(selector, body)| format!("svg {}{{{body}", selector.trim()))
        .collect();
    assert!(
        expected.len() > 10,
        "the stylesheet's diagram rules should have been found, not {}",
        expected.len()
    );

    let mut stale = Vec::new();
    let mut checked = 0;
    for entry in std::fs::read_dir(docs.join("_static/imgs"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "svg") {
            checked += 1;
            let svg = std::fs::read_to_string(&path)?;
            // Whitespace differs between the two forms; compare on the
            // declarations themselves.
            let squashed: String = svg.split_whitespace().collect();
            if let Some(rule) = expected.iter().find(|rule| {
                let wanted: String = rule.split_whitespace().collect();
                !squashed.contains(&wanted)
            }) {
                stale.push(format!("{}: missing {rule}", path.display()));
            }
        }
    }

    assert!(
        checked > 20,
        "the diagrams should have been found: {checked}"
    );
    stale.sort();
    assert!(
        stale.is_empty(),
        "these diagrams no longer carry the stylesheet's rules; run \
         `python3 docs/tools/embed_diagram_styles.py`: {stale:?}"
    );
    Ok(())
}

/// Proves every statistic a crawl actually produces is in the reference.
///
/// The key set is written out by hand in three places: the emission sites,
/// the module headers, and `docs/crawler/stats.rst`. Nothing reconciled them,
/// and they drifted every time a key was added. This closes the loop for
/// anything the suite exercises: a new counter that reaches a report and not
/// the reference fails the build.
///
/// The reference is read at compile time, so the test carries no path
/// handling and cannot silently pass by failing to find the file.
#[tokio::test]
async fn every_statistic_a_crawl_produces_is_documented() -> Result<()> {
    const REFERENCE: &str = include_str!("../../../docs/crawler/stats.rst");

    let server = site().await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .build()?
        .run()
        .await?;

    let mut undocumented = Vec::new();
    for key in report.stats.keys() {
        // A key ending in a value, such as a status code or a depth, is
        // documented by its stem with a placeholder for the tail.
        let documented = REFERENCE.contains(key.as_str())
            || key
                .rsplit_once('/')
                .is_some_and(|(stem, _)| REFERENCE.contains(stem));
        if !documented {
            undocumented.push(key.clone());
        }
    }
    undocumented.sort();
    assert!(
        undocumented.is_empty(),
        "these statistics reach a report but are not in docs/crawler/stats.rst: {undocumented:?}"
    );
    Ok(())
}

/// Proves a destination named in the `feeds` setting receives every item the
/// crawl produces, in the format its extension names.
///
/// The setting is only worth having if the builder turns it into an exporter;
/// a key that parsed, validated and was then never read would leave the crawl
/// reporting success over a file that was never written.
#[tokio::test]
async fn a_feed_named_in_the_settings_receives_every_item() -> Result<()> {
    let server = site().await;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("items.csv");
    let uri = Url::from_file_path(&path)
        .map_err(|()| Error::other("a temporary directory has an absolute path"))?;
    let collect = Collect::default();

    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            feeds: vec![uri.to_string()],
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    let pages = collect.pages().len();
    let contents = std::fs::read_to_string(&path)?;
    assert!(
        pages > 0,
        "the fixture must yield items for this to prove anything"
    );
    assert_eq!(
        contents.lines().count(),
        pages + 1,
        "one CSV header, then one row per item that passed the pipelines:\n{contents}"
    );
    assert!(
        contents
            .lines()
            .next()
            .is_some_and(|header| header.contains("url")),
        "the extension must have picked CSV, header first:\n{contents}"
    );
    Ok(())
}

/// The `file://` URI of an absolute path, as a `feeds` entry names a file.
fn file_uri(path: &std::path::Path) -> Result<String> {
    Ok(Url::from_file_path(path)
        .map_err(|()| Error::other("a temporary directory has an absolute path"))?
        .to_string())
}

/// Proves feeds of one crawl on distinct files each receive every item, from
/// the `feeds` setting and from `CrawlerBuilder::feed` together, JSON Lines
/// and CSV side by side in one directory.
///
/// Two feeds on one destination are refused, and the test after this one
/// shows why; feeds that only look alike must lose nothing by it.
#[tokio::test]
async fn feeds_on_distinct_files_each_receive_every_item() -> Result<()> {
    let server = site().await;
    let dir = tempfile::tempdir()?;
    let jsonl = dir.path().join("items.jsonl");
    let csv = dir.path().join("items.csv");
    let added = dir.path().join("added.jsonl");
    let collect = Collect::default();

    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            feeds: vec![file_uri(&jsonl)?, file_uri(&csv)?],
            ..settings()
        })
        .feed(Feed::file(FeedFormat::JsonLines, &added, false))
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    let pages = collect.pages().len();
    assert!(
        pages > 0,
        "the fixture must yield items for this to prove anything"
    );
    for (path, expected) in [(&jsonl, pages), (&csv, pages + 1), (&added, pages)] {
        let contents = std::fs::read_to_string(path)?;
        assert_eq!(
            contents.lines().count(),
            expected,
            "every feed must hold every item ({pages}), CSV under its header:\n{contents}"
        );
    }
    Ok(())
}

/// Proves two feeds of one crawl on one file are refused before a page is
/// fetched, naming both entries by index.
///
/// Each feed is its own exporter, which empties the file and writes it from
/// its start, so the pair once crawled to a finish with one feed's items in
/// the file and the other's lost: JSON Lines beside CSV left the JSON lines
/// and no CSV. Should the pair be accepted, this crawls it and fails saying
/// what the file kept.
#[tokio::test]
async fn feeds_on_one_file_are_refused_before_a_page_is_fetched() -> Result<()> {
    let server = site().await;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("items.jsonl");
    let uri = file_uri(&path)?;
    let collect = Collect::default();

    let built = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            feeds: vec![format!("{uri}?format=jsonl"), format!("{uri}?format=csv")],
            ..settings()
        })
        .pipeline(collect.clone())
        .build();
    let crawler = match built {
        Err(err) => {
            let Error::Config(message) = err else {
                panic!("a refusal of the feeds is a configuration error: {err}");
            };
            assert!(
                message.starts_with("feeds[1] writes to the same file as feeds[0]"),
                "the refusal must name both entries by index: {message}"
            );
            assert!(
                fetched(&server).await.is_empty(),
                "no page may be fetched for a refused crawl"
            );
            assert!(!path.exists(), "nor the file made");
            return Ok(());
        }
        Ok(crawler) => crawler,
    };
    crawler.run().await?;
    let pages = collect.pages().len();
    let contents = std::fs::read_to_string(&path).unwrap_or_default();
    let json = contents
        .lines()
        .filter(|line| line.starts_with('{'))
        .count();
    let other = contents.lines().count() - json;
    panic!(
        "two feeds on one file were accepted: the crawl scraped {pages} items, which the JSON \
         Lines feed wrote as {pages} lines and the CSV feed as {pages} rows under a header, and \
         the file holds {json} JSON lines and {other} other lines"
    );
}

/// An extension that panics the first time it sees an item.
struct RudeExtension;

#[async_trait]
impl scratchy::extension::Extension for RudeExtension {
    fn name(&self) -> &str {
        "rude"
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        assert!(
            !matches!(signal, Signal::ItemScraped(_)),
            "the rude extension panicked"
        );
        Ok(())
    }
}

/// An extension that counts what it is told about.
struct CountingExtension {
    items: Arc<Mutex<usize>>,
    stopped: Arc<Mutex<bool>>,
}

#[async_trait]
impl scratchy::extension::Extension for CountingExtension {
    fn name(&self) -> &str {
        "counting"
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        match signal {
            Signal::ItemScraped(_) => {
                *self.items.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            }
            Signal::EngineStopped { .. } => {
                *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Proves one extension's panic does not silence the others.
///
/// Signals are delivered by a single task shared by every extension. A panic
/// there unwound that task, leaving the bus with no receivers, so every
/// later signal was a send into nothing: a progress logger or a metrics
/// shipper registered alongside the bad one went silent for the rest of the
/// crawl, through `SpiderClosed` and `EngineStopped` included, while the
/// crawl finished and reported success. One bad `unwrap` in one observer
/// blinded all of them.
#[tokio::test]
async fn one_extension_panicking_does_not_silence_the_others() -> Result<()> {
    let server = site().await;
    let items = Arc::new(Mutex::new(0));
    let stopped = Arc::new(Mutex::new(false));

    // The rude one is registered first, so it panics before the counter is
    // reached on the very first item.
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .extension(RudeExtension)
        .extension(CountingExtension {
            items: Arc::clone(&items),
            stopped: Arc::clone(&stopped),
        })
        .build()?
        .run()
        .await?;

    assert_eq!(report.reason, CloseReason::Finished);
    let counted = *items.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(
        counted > 0,
        "the well-behaved extension must keep receiving items"
    );
    assert!(
        *stopped.lock().unwrap_or_else(PoisonError::into_inner),
        "and must still be told the crawl ended"
    );
    assert!(
        report.stats.contains_key("extension/panics"),
        "the report must record that an extension panicked"
    );
    Ok(())
}

/// An extension that is too slow to keep up with the signal bus.
struct SlowExtension;

#[async_trait]
impl scratchy::extension::Extension for SlowExtension {
    fn name(&self) -> &str {
        "slow"
    }

    async fn on_signal(&self, _signal: &Signal) -> Result<()> {
        // Long enough, against a one-signal buffer, that the bus must drop
        // messages rather than wait for this extension.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        Ok(())
    }
}

/// Proves the crawl's own counters are exact even when the signal bus drops
/// messages.
///
/// The bus is a broadcast channel and drops messages when a subscriber falls
/// behind, deliberately, so that a slow extension cannot stall a crawl. The
/// core counters used to be produced by an extension listening on that bus,
/// so they were approximate while the ones middleware wrote directly were
/// exact, and nothing in the report said which was which. Here the buffer is
/// one signal and an extension sleeps on every one, so the bus certainly
/// lags; the response count must still match the pages actually fetched.
#[tokio::test]
async fn core_counters_are_exact_even_when_the_signal_bus_lags() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            signal_buffer: 1,
            ..settings()
        })
        .extension(SlowExtension)
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    let fetched = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(fetched > 0, "the crawl must have fetched something");
    assert_eq!(
        report.stats.get("downloader/response_count"),
        Some(&scratchy::stats::StatValue::Int(
            i64::try_from(fetched).unwrap_or(-1)
        )),
        "the response count must match what the server actually served"
    );
    assert_eq!(
        report.stats.get("item_scraped_count"),
        Some(&scratchy::stats::StatValue::Int(
            i64::try_from(
                collect
                    .items
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .len()
            )
            .unwrap_or(-1)
        )),
        "and the item count must match the items that reached the pipeline"
    );
    assert!(
        report.stats.contains_key("engine/signals_lagged"),
        "this test proves nothing unless the bus actually lagged"
    );
    Ok(())
}

/// A pipeline whose destination dies after the first item.
struct DeadAfterOne {
    seen: Arc<Mutex<usize>>,
}

#[async_trait]
impl scratchy::pipeline::ItemPipeline for DeadAfterOne {
    fn name(&self) -> &str {
        "dead-after-one"
    }

    async fn process_item(
        &self,
        item: scratchy::item::Item,
        _spider: &dyn Spider,
    ) -> Result<scratchy::pipeline::PipelineFlow> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        *seen += 1;
        if *seen > 1 {
            return Ok(scratchy::pipeline::PipelineFlow::Stop {
                item,
                reason: "the destination is gone".to_owned(),
            });
        }
        Ok(scratchy::pipeline::PipelineFlow::Continue(item))
    }
}

/// Proves a pipeline can stop a crawl whose output has nowhere to go.
///
/// Without it the exporter could only refuse each remaining item one at a
/// time, so `gns crawl start … | head -1` closed the pipe after one line and the
/// crawler went on to fetch every page of the site: the operator's bandwidth
/// and the site's, spent with nobody left to read a single item.
#[tokio::test]
async fn a_pipeline_can_stop_a_crawl_whose_output_is_gone() -> Result<()> {
    let server = site().await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            concurrent_requests: 1,
            download_delay_ms: 50,
            ..settings()
        })
        .pipeline(DeadAfterOne {
            seen: Arc::new(Mutex::new(0)),
        })
        .build()?
        .run()
        .await?;

    assert_eq!(
        report.stats.get("pipeline/stopped"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the report must say a pipeline stopped the crawl"
    );
    assert_eq!(report.reason, CloseReason::Cancelled);
    let fetched = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(
        fetched < 5,
        "the crawl must stop rather than finish the site: {fetched} pages fetched"
    );
    Ok(())
}

/// An exporter whose destination dies after the first item.
struct SinkDeadAfterOne {
    /// How many items it has been given.
    seen: Arc<Mutex<usize>>,
}

#[async_trait]
impl Exporter for SinkDeadAfterOne {
    fn name(&self) -> &str {
        "sink-dead-after-one"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        *seen += 1;
        if *seen > 1 {
            return Ok(ExportFlow::Stop {
                reason: "the destination is gone".to_owned(),
            });
        }
        Ok(ExportFlow::Written)
    }

    /// It only counts, so nothing waits.
    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Ok(scratchy::export::Durability::Durable)
    }
}

/// Proves an exporter can stop a crawl whose output has nowhere to go, the
/// same way a pipeline can and through the same mechanism.
///
/// Moving export out of the pipeline chain must not lose this: `gns crawl start …
/// | head -1` closes the pipe after one line, and without a way to say "this
/// destination is finished" the crawler went on to fetch every page of the
/// site, spending the operator's bandwidth and the site's with nobody left to
/// read a single item.
#[tokio::test]
async fn an_exporter_can_stop_a_crawl_whose_output_is_gone() -> Result<()> {
    let server = site().await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            concurrent_requests: 1,
            download_delay_ms: 50,
            ..settings()
        })
        .exporter(SinkDeadAfterOne {
            seen: Arc::new(Mutex::new(0)),
        })
        .build()?
        .run()
        .await?;

    assert_eq!(
        report.stats.get("exporter/stopped"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the report must say an exporter stopped the crawl"
    );
    assert_eq!(report.reason, CloseReason::Cancelled);
    let fetched = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(
        fetched < 5,
        "the crawl must stop rather than finish the site: {fetched} pages fetched"
    );
    Ok(())
}

/// A spider that panics while parsing one particular page.
struct PanicOnce {
    url: String,
    /// The path whose parse panics.
    poison: &'static str,
    /// Set the first time the poison page is parsed, so the retry after
    /// recovery succeeds and the crawl can finish.
    panicked: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl Spider for PanicOnce {
    fn name(&self) -> &str {
        "panic-once"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(&self.url)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        if response.url.path() == self.poison
            && !self
                .panicked
                .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            panic!("the spider panicked on {}", response.url);
        }
        Ok(vec![Output::item(
            &serde_json::json!({ "url": response.url.as_str() }),
        )?])
    }
}

/// Proves a small fingerprint limit cannot stop a finite crawl finishing.
///
/// Forgetting a fingerprint lets the URL be discovered again from any page
/// that links to it, fetched again, and its links enqueued again, which
/// evicts more fingerprints. Once the reachable set is larger than the
/// capacity, a crawl that should end never settles: measured on this very
/// fixture with a capacity of two, 2,671 fetches in eight seconds and still
/// going, against three fetches and a clean finish when the filter is
/// unlimited. So the bound applies only to `run_forever`, which has no
/// finish to protect.
#[tokio::test]
async fn a_tiny_fingerprint_limit_does_not_stop_a_crawl_finishing() -> Result<()> {
    let server = site().await;
    let report = tokio::time::timeout(
        DEADLINE,
        Crawler::builder(LinkSpider::new(&[server.uri()])?)
            .settings(Settings {
                robotstxt_obey: false,
                concurrent_requests: 1,
                // Far smaller than the site, which is the whole point.
                dupefilter_max_fingerprints: 2,
                ..settings()
            })
            .build()?
            .run(),
    )
    .await
    .map_err(|_| Error::other("the crawl never finished: the duplicate filter is thrashing"))??;

    assert_eq!(report.reason, CloseReason::Finished);
    let fetches = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(
        fetches < 20,
        "a finite crawl must not re-fetch its way round the site: {fetches} fetches"
    );
    Ok(())
}

/// A spider that panics every time it parses one particular page.
struct PanicAlways {
    url: String,
    poison: &'static str,
}

#[async_trait]
impl Spider for PanicAlways {
    fn name(&self) -> &str {
        "panic-always"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(&self.url)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        assert!(
            response.url.path() != self.poison,
            "the spider panicked on {}",
            response.url
        );
        Ok(Vec::new())
    }
}

/// Proves a worker that panics every time does not fetch the same URL for
/// ever.
///
/// Handing the request back so the URL is not lost is right; handing it back
/// without counting is not, because a panic is a bug rather than a transient
/// failure and will almost always happen again. Nothing else stops the loop:
/// a panicked worker produces no response, so the page limit never fires,
/// and the queue is never empty, so the idle hook is never reached. Measured
/// before the fix, a spider panicking deterministically on one page fetched
/// it thousands of times in five seconds and the crawl never returned: a
/// hang for the operator and an unthrottled flood for the site.
#[tokio::test]
async fn a_worker_that_always_panics_does_not_loop_for_ever() -> Result<()> {
    let server = site().await;
    let spider = PanicAlways {
        url: server.uri(),
        poison: "/",
    };
    // The point is that this returns at all, so it is given a deadline: a
    // regression makes the test hang, and the deadline turns that into a
    // failure with a message.
    let report = tokio::time::timeout(
        DEADLINE,
        Crawler::builder(spider)
            .settings(Settings {
                robotstxt_obey: false,
                concurrent_requests: 1,
                ..settings()
            })
            .build()?
            .run(),
    )
    .await
    .map_err(|_| Error::other("the crawl never finished: the recovery loop is unbounded"))??;

    let fetches = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(
        fetches <= 3,
        "one attempt plus one bounded retry, not a flood: {fetches} fetches"
    );
    // A URL the crawl took on and then gave up on is work it did not do, so
    // the run must not report success over it.
    assert_eq!(
        report.stats.get("engine/requests_abandoned"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the abandoned request must be counted"
    );
    let CloseReason::Error(message) = &report.reason else {
        return Err(Error::other(format!(
            "a crawl that abandoned a request must not report success: {:?}",
            report.reason
        )));
    };
    assert!(message.contains("abandoned"), "and must say why: {message}");
    Ok(())
}

/// Proves a panicking worker does not take its request with it.
///
/// The worker task owns the request while it runs, so when it panics the
/// engine used to substitute an empty result: the request was neither
/// acknowledged nor re-enqueued, the URL was gone for the rest of the run,
/// and `engine/worker_failures` was the only trace. A spider that panics on
/// one page is all it takes, and the loss is silent.
#[tokio::test]
async fn a_panicking_worker_does_not_lose_its_request() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    let spider = PanicOnce {
        url: server.uri(),
        poison: "/",
        panicked: std::sync::atomic::AtomicBool::new(false),
    };
    let report = Crawler::builder(spider)
        .settings(Settings {
            robotstxt_obey: false,
            concurrent_requests: 1,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    assert_eq!(
        report.stats.get("engine/worker_failures"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the panic must be recorded"
    );
    let scraped = collect
        .items
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len();
    assert_eq!(
        scraped, 1,
        "the request must come back and succeed on the second attempt"
    );
    assert_eq!(report.reason, CloseReason::Finished);
    Ok(())
}

/// An extension that records the statistics it can see when it is closed.
struct RecordAtClose {
    /// Taken in `open`, because `close` is given no context.
    stats: Mutex<Option<Arc<scratchy::stats::Stats>>>,
    /// What `close` saw, for the test to inspect afterwards.
    seen: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl scratchy::extension::Extension for RecordAtClose {
    fn name(&self) -> &str {
        "record-at-close"
    }

    async fn open(&self, context: &scratchy::context::CrawlContext) -> Result<()> {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Arc::clone(&context.stats));
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        let stats = self
            .stats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(stats) = stats {
            let keys = ["finish_reason", "finish_time", "elapsed_time_seconds"]
                .into_iter()
                .filter(|key| stats.get(key).is_some())
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>();
            *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = keys;
        }
        Ok(())
    }
}

/// Proves an extension sees the finishing statistics when it is closed.
///
/// `Extension::close` is the natural place to ship or persist the final
/// numbers, which is what Scrapy's stats mailer does. The three that say why
/// and when the crawl ended were written after the extensions were closed,
/// so such an extension emitted a summary with no finish reason, no finish
/// time and no elapsed seconds, disagreeing with the report the command line
/// printed from the same map a moment later.
#[tokio::test]
async fn an_extension_sees_the_finishing_stats_when_it_closes() -> Result<()> {
    let server = site().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .extension(RecordAtClose {
            stats: Mutex::new(None),
            seen: Arc::clone(&seen),
        })
        .build()?
        .run()
        .await?;

    let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    seen.sort();
    assert_eq!(
        seen,
        ["elapsed_time_seconds", "finish_reason", "finish_time"],
        "all three must be written before the extensions are closed"
    );
    Ok(())
}

/// Proves a `robots.txt` that redirects to itself is worked out once.
///
/// A verdict that cannot change on a retry must be cached. Running out of
/// redirect hops used to be reported as a download failure, and a download
/// failure means "the host is having a bad moment, try again next time", so
/// the answer was never cached. Every request to that origin re-entered the
/// six-download redirect loop, and a crawl sent a mis-configured site
/// several times more `robots.txt` traffic than page traffic, through the
/// same per-domain slot, so the crawl ran slower as well.
///
/// The test builds its own server rather than using `site`, whose fixture
/// already serves a real `robots.txt`.
#[tokio::test]
async fn a_robots_file_that_redirects_to_itself_is_fetched_once() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/robots.txt"))
        .mount(&server)
        .await;
    let html = |body: &str| {
        ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
    };
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(r#"<a href="/a">a</a><a href="/b">b</a>"#))
        .mount(&server)
        .await;
    for page in ["/a", "/b"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }

    let collect = Collect::default();
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: true,
            concurrent_requests: 1,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    assert_eq!(report.reason, CloseReason::Finished);
    assert_eq!(
        collect.paths(&server),
        ["/", "/a", "/b"],
        "an unreadable robots.txt allows the crawl, as a missing one does"
    );
    let robots = server.received_requests().await.map_or(0, |requests| {
        requests
            .iter()
            .filter(|request| request.url.path() == "/robots.txt")
            .count()
    });
    assert!(
        robots <= 6,
        "the loop must be walked once and the verdict cached, not re-walked per request: \
         {robots} robots.txt fetches for 3 pages"
    );
    assert_eq!(
        report.stats.get("robotstxt/redirect_loop"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "and the report must name what happened"
    );
    Ok(())
}

/// Proves a redirect loop starting at a seed is bounded by `max_redirects`.
///
/// A seed's whole redirect chain is exempt from the duplicate filter, which
/// is what lets an idle round re-poll a feed whose canonical URL takes more
/// than one hop. The cost of that exemption is that the filter cannot also
/// be what stops a loop between two seed URLs, so the redirect limit is, and
/// this test pins the bound: the crawl must stop at `max_redirects` hops and
/// record why, rather than fetching the pair for ever.
///
/// This is the same trade-off Scrapy makes, and it is the one that has to be
/// made in this direction: a bounded loop costs a handful of requests once,
/// while filtering the chain costs a long-running poller every page it was
/// started to watch.
#[tokio::test]
async fn a_redirect_loop_between_seeds_is_bounded_by_the_redirect_limit() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/loop-a"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/loop-b"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/loop-b"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/loop-a"))
        .mount(&server)
        .await;
    let max_redirects = 3;
    let report = Crawler::builder(LinkSpider::new(&[format!("{}/loop-a", server.uri())])?)
        .settings(Settings {
            robotstxt_obey: false,
            max_redirects,
            ..settings()
        })
        .build()?
        .run()
        .await?;
    let fetches = server
        .received_requests()
        .await
        .map_or(0, |requests| requests.len());
    assert!(
        fetches <= max_redirects + 1,
        "the loop must stop at the redirect limit: {fetches} fetches"
    );
    assert_eq!(
        report.stats.get("redirect/max_reached"),
        Some(&scratchy::stats::StatValue::Int(1)),
        "the crawl must say why it stopped following the loop"
    );
    Ok(())
}

/// A spider whose seed reaches its content page through two redirects, and
/// which re-seeds itself once when the crawl goes idle.
struct ReseedChain {
    url: String,
    reseeded: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl Spider for ReseedChain {
    fn name(&self) -> &str {
        "reseed-chain"
    }

    /// One seed, already exempt from the filter, as a poller's seed is.
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![
            Request::get(&format!("{}/feed", self.url))?.without_filter(),
        ])
    }

    async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
        Ok(Vec::new())
    }

    /// Re-polls the same feed URL once, then lets the crawl finish.
    async fn idle(&self) -> Result<Vec<Request>> {
        if self
            .reseeded
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(Vec::new());
        }
        Ok(vec![
            Request::get(&format!("{}/feed", self.url))?.without_filter(),
        ])
    }
}

/// Proves an idle re-seed reaches the content page again when the seed
/// canonicalises through more than one redirect.
///
/// `/feed` redirects to `/feed/`, which redirects to `/feed/index`. Over two
/// idle rounds the content page must be fetched twice. It was fetched once
/// while the redirect middleware decided "is this a seed" by looking at the
/// hop count: the second hop lost the exemption, so round two was dropped by
/// the duplicate filter and a `--forever` poller silently stopped seeing new
/// content after its first round.
#[tokio::test]
async fn an_idle_reseed_reaches_the_content_page_through_a_two_hop_chain() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/feed"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/feed/"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed/"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/feed/index"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed/index"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html><body>news</body></html>"))
        .mount(&server)
        .await;
    let spider = ReseedChain {
        url: server.uri(),
        reseeded: std::sync::atomic::AtomicBool::new(false),
    };
    let report = Crawler::builder(spider)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);
    let content = server.received_requests().await.map_or(0, |requests| {
        requests
            .iter()
            .filter(|request| request.url.path() == "/feed/index")
            .count()
    });
    assert_eq!(
        content, 2,
        "the second idle round must reach the content page again"
    );
    Ok(())
}

#[tokio::test]
async fn page_limit_counts_in_flight_requests() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    let settings = Settings {
        close_spider_page_count: 3,
        concurrent_requests: 16,
        ..settings()
    };
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings)
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::PageLimit);
    assert_eq!(collect.pages().len(), 3, "no overshoot with 16 workers");
    Ok(())
}

/// Proves that cancelling a crawl while a download is in flight hands the
/// request back to the scheduler, so a persistent queue would resume with
/// it.
///
/// The cancel lands once the server has the request, and the server holds its
/// answer for as long as any wait in a test lasts, so the request is in flight
/// at that moment however slowly the machine runs. The test used to cancel
/// 300 ms after the crawl started, on the guess that the download was under
/// way by then; on a loaded machine the crawl could still be opening, and the
/// cancel then proved nothing about a download.
#[tokio::test]
async fn cancelled_downloads_go_back_to_the_scheduler() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/slow"))
        .respond_with(html("<title>Slow</title>").set_delay(DEADLINE))
        .mount(&server)
        .await;
    // The scheduler is created here, not inside the builder, so the test
    // keeps a typed `Arc<MemoryScheduler>` handle to inspect afterwards.
    let scheduler = Arc::new(scratchy::scheduler::MemoryScheduler::new());
    let settings = Settings {
        robotstxt_obey: false,
        ..settings()
    };
    let crawler = Crawler::builder(LinkSpider::new(&[format!("{}/slow", server.uri())])?)
        .settings(settings)
        // `as Arc<dyn Scheduler>` is an explicit unsized coercion from the
        // concrete `Arc<MemoryScheduler>` clone to the trait object the
        // builder wants; the original `scheduler` binding stays typed.
        .scheduler(Arc::clone(&scheduler) as Arc<dyn Scheduler>)
        .build()?;
    // The token must be taken before `run` consumes the crawler.
    let cancel = crawler.cancellation_token();
    // `tokio::spawn` runs the crawl as a separate task so this test can keep
    // executing (wait for the request, then cancel) while the crawl is
    // blocked on `/slow`.
    let run = tokio::spawn(crawler.run());
    until("the server to receive /slow", async || {
        server
            .received_requests()
            .await
            .is_some_and(|seen| !seen.is_empty())
            .then_some(())
    })
    .await?;
    cancel.cancel();
    // Awaiting a `JoinHandle` yields `Result<T, JoinError>` where `T` is the
    // task's own `Result<CrawlReport>`, hence two layers: `map_err` turns a
    // panic into a crate error and the double `??` unwraps both.
    let report = run.await.map_err(|err| Error::other(err.to_string()))??;
    assert_eq!(report.reason, CloseReason::Cancelled);
    // The queue must now hold the request that was cut off.
    let returned = scheduler
        .next()
        .await?
        .ok_or_else(|| Error::other("in-flight request was not returned to the queue"))?;
    assert_eq!(returned.url.path(), "/slow");
    Ok(())
}

/// Adds a header to every request, standing for what a middleware adds for
/// one attempt: a proxy, a user agent, a credential.
struct Stamp;

#[async_trait]
impl DownloaderMiddleware for Stamp {
    fn name(&self) -> &str {
        "stamp"
    }
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        Ok(RequestFlow::Continue(
            request.with_header("x-stamped", "for this attempt")?,
        ))
    }
}

/// Proves a download cancelled while the server is still answering hands
/// back the request the queue gave out, not the one the middlewares made of
/// it.
///
/// The engine used to hand back the middlewares' request when the cancel
/// landed during the fetch, and a persistent queue stored whatever they had
/// added for that attempt. The test waits until the server has the request,
/// so the cancel lands mid-fetch rather than before the chain has run.
#[tokio::test]
async fn a_cancelled_download_hands_back_the_request_the_queue_gave_out() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/slow"))
        .respond_with(html("<title>Slow</title>").set_delay(DEADLINE))
        .mount(&server)
        .await;
    let scheduler = Arc::new(scratchy::scheduler::MemoryScheduler::new());
    let crawler = Crawler::builder(LinkSpider::new(&[format!("{}/slow", server.uri())])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .downloader_middleware(Stamp)
        .scheduler(Arc::clone(&scheduler) as Arc<dyn Scheduler>)
        .build()?;
    let cancel = crawler.cancellation_token();
    let run = tokio::spawn(crawler.run());
    let in_flight = until("the server to receive /slow", async || {
        server
            .received_requests()
            .await
            .is_some_and(|seen| !seen.is_empty())
            .then_some(())
    })
    .await;
    cancel.cancel();
    let report = run.await.map_err(|err| Error::other(err.to_string()))??;
    in_flight?;
    assert_eq!(report.reason, CloseReason::Cancelled);
    let returned = scheduler
        .next()
        .await?
        .ok_or_else(|| Error::other("in-flight request was not returned to the queue"))?;
    assert_eq!(returned.url.path(), "/slow");
    assert!(
        !returned.headers.contains_key("x-stamped"),
        "a cancelled download must hand back the request the queue gave out, not the \
         middlewares' output: {:?}",
        returned.headers
    );
    Ok(())
}

/// Proves a compressed response reaches the spider decoded.
///
/// This crate has no compression middleware: the HTTP client negotiates and
/// decodes, which is the one place it should happen. That only holds if the
/// client is actually built with the encodings enabled, and a silent failure
/// there does not look like an error: the body arrives as compressed bytes,
/// the page parses as nothing, no links are found, and the crawl reports
/// success.
///
/// The body is a literal rather than compressed here, so the test depends on
/// no compression crate of its own and cannot pass by compressing and
/// decompressing with the same wrong assumption. The title is the point: it
/// is the one field that can only be right if the bytes were decoded.
///
/// Covers gzip, which is what the web overwhelmingly serves. `deflate` is a
/// known gap; see the Scrapy comparison page for the measurements.
#[tokio::test]
async fn a_compressed_response_reaches_the_spider_decoded() -> Result<()> {
    // `<html><head><title>gzipped</title></head><body>ok</body></html>`
    const GZIPPED: &[u8] = &[
        31, 139, 8, 0, 182, 36, 164, 106, 2, 255, 179, 201, 40, 201, 205, 177, 179, 201, 72, 77,
        76, 177, 179, 41, 201, 44, 201, 73, 181, 75, 175, 202, 44, 40, 72, 77, 177, 209, 135, 112,
        109, 244, 33, 146, 73, 249, 41, 149, 118, 249, 217, 54, 250, 96, 6, 80, 20, 164, 17, 0,
        219, 221, 207, 112, 63, 0, 0, 0,
    ];

    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-encoding", "gzip")
                .set_body_raw(GZIPPED.to_vec(), "text/html"),
        )
        .mount(&server)
        .await;

    let collect = Collect::default();
    Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;

    let items = collect.items.lock().unwrap_or_else(PoisonError::into_inner);
    let item = items
        .first()
        .ok_or_else(|| Error::other("the page must have been scraped"))?;
    assert_eq!(
        item.get("title").and_then(serde_json::Value::as_str),
        Some("gzipped"),
        "a compressed body must reach the spider decoded: {item:?}"
    );
    Ok(())
}

/// Proves that `download_max_bytes` is enforced while the body streams in
/// rather than after it has been buffered: a 4096-byte body with a 1024
/// byte limit fails with `BodyTooLarge`, and that error is not retryable
/// (retrying an oversized page could never help). Only the downloader is
/// involved here, so no crawler is built.
#[tokio::test]
async fn oversized_bodies_are_rejected_before_buffering() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/big"))
        // `"x".repeat(4096)` builds the oversized body; `&` borrows it as a
        // `&str` for `html`.
        .respond_with(html(&"x".repeat(4096)))
        .mount(&server)
        .await;
    let settings = Settings {
        download_max_bytes: 1024,
        ..Settings::default()
    };
    let downloader = HttpDownloader::new(&settings)?;
    // `.err()` turns `Result<T, E>` into `Option<E>`, so a successful fetch
    // becomes `None` and `ok_or_else` reports it as the test failure.
    let err = downloader
        .fetch(&Request::get(&format!("{}/big", server.uri()))?)
        .await
        .err()
        .ok_or_else(|| Error::other("oversized body was accepted"))?;
    // A struct-variant pattern with a literal field value: matches only
    // `BodyTooLarge` with exactly this limit.
    assert!(matches!(err, Error::BodyTooLarge { limit: 1024 }), "{err}");
    assert!(!err.is_retryable());
    Ok(())
}

/// Proves a request's `BODY_READ_LIMIT_KEY` reads the start of a body and no
/// more, without an error, even past `download_max_bytes`, and that the limit
/// is the request's own: the same page without it is refused as before.
///
/// `robots.txt` is fetched with one, because only its first 500 KiB are
/// parsed; it was read up to `download_max_bytes`, a gibibyte by default.
#[tokio::test]
async fn a_body_read_limit_reads_the_start_and_no_more() -> Result<()> {
    use scratchy::request::BODY_READ_LIMIT_KEY;
    let server = MockSite::start().await;
    let body = format!("{}{}", "a".repeat(100), "b".repeat(8192));
    Mock::given(method("GET"))
        .and(path("/big"))
        .respond_with(html(&body))
        .mount(&server)
        .await;
    let settings = Settings {
        download_max_bytes: 1024,
        ..Settings::default()
    };
    let downloader = HttpDownloader::new(&settings)?;
    let url = format!("{}/big", server.uri());
    let limited = downloader
        .fetch(&Request::get(&url)?.with_meta(BODY_READ_LIMIT_KEY, &101_u64)?)
        .await?;
    assert_eq!(
        limited.body.as_ref(),
        format!("{}b", "a".repeat(100)).as_bytes(),
        "the body must be the first 101 bytes and no more"
    );
    let unlimited = downloader.fetch(&Request::get(&url)?).await;
    assert!(
        matches!(unlimited, Err(Error::BodyTooLarge { limit: 1024 })),
        "without the key the cap still refuses the body: {unlimited:?}"
    );
    Ok(())
}

/// Proves both halves of `run_forever`: an idle crawl stays alive instead
/// of finishing, and cancellation still stops it promptly.
///
/// A crawl of one page that is not `run_forever` ends at its first idle
/// round, so a crawl that has gone idle twice and is still running stays
/// alive while idle. The 20 ms idle poll keeps the rounds coming. The test
/// used to look 300 ms after the start instead, and on a loaded machine a
/// crawl that ends when idle could still be fetching its page then.
#[tokio::test]
async fn cancellation_stops_a_run_forever_crawl() -> Result<()> {
    let server = site().await;
    let settings = Settings {
        run_forever: true,
        idle_poll_interval_ms: 20,
        ..settings()
    };
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?.with_follow(false))
        .settings(settings)
        .build()?;
    let cancel = crawler.cancellation_token();
    // Subscribed before the crawl starts, so no idle round goes unseen.
    let mut signals = crawler.context().signals.subscribe();
    let mut run = tokio::spawn(crawler.run());
    let mut idle_rounds = 0;
    let ended = within("the crawl to go idle twice", async {
        while idle_rounds < 2 {
            // `select!` takes whichever is ready first: the next signal, or
            // the crawl ending, which a `run_forever` crawl must not do.
            tokio::select! {
                signal = signals.recv() => {
                    if signal.is_ok_and(|signal| matches!(*signal, Signal::SpiderIdle)) {
                        idle_rounds += 1;
                    }
                }
                ended = &mut run => return Some(ended),
            }
        }
        None
    })
    .await?;
    assert!(
        ended.is_none(),
        "run_forever crawl must stay alive while idle, and it ended after {idle_rounds} idle \
         rounds"
    );
    cancel.cancel();
    // Three fallible layers: the wait (a hang), the join (panic), and the
    // crawl's own result. Each is mapped to a crate error in turn.
    let report = within("the crawl to stop after cancellation", run)
        .await?
        .map_err(|err| Error::other(err.to_string()))??;
    assert_eq!(report.reason, CloseReason::Cancelled);
    Ok(())
}

/// A plug-in that answers one path from a cache instead of downloading it.
///
/// A unit struct (no fields) is enough because the behaviour is fixed.
struct Cached;

#[async_trait]
impl DownloaderMiddleware for Cached {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "cached"
    }

    /// Answers `/b` itself; lets everything else continue to the network.
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        if request.url.path() == "/b" {
            // The URL is cloned before `request` is moved into the response,
            // because a moved value cannot be read afterwards.
            let url = request.url.clone();
            // `Respond` short-circuits the download: the engine treats this
            // response as if the downloader had produced it.
            return Ok(RequestFlow::Respond(Response::new(
                request,
                url,
                http::StatusCode::OK,
                HeaderMap::new(),
                bytes::Bytes::from_static(b"<title>Cached B</title>"),
            )));
        }
        Ok(RequestFlow::Continue(request))
    }
}

/// Proves that a user-supplied downloader middleware can answer a request
/// with `RequestFlow::Respond`: the `/b` item carries the middleware's
/// title and the mock server never receives a request for `/b`. The depth
/// limit of 1 keeps the crawl to the home page and its direct links, which
/// is all the test needs.
#[tokio::test]
async fn custom_middleware_can_short_circuit_downloads() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            depth_limit: 1,
            ..settings()
        })
        .downloader_middleware(Cached)
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    let b = collect
        .pages()
        .into_iter()
        .find(|page| page.url.ends_with("/b"))
        .ok_or_else(|| Error::other("page /b missing"))?;
    assert_eq!(b.title.as_deref(), Some("Cached B"));
    // `is_some_and` runs the closure only when requests were recorded;
    // `all` checks that not one of them was for `/b`.
    assert!(
        server
            .received_requests()
            .await
            .is_some_and(|requests| { requests.iter().all(|request| request.url.path() != "/b") })
    );
    Ok(())
}

/// A spider whose idle hook re-seeds the crawl once, the way a feed poller
/// would.
struct Reseed {
    /// The mock server's base URL, from which the seed URL is built.
    url: String,
    /// Whether the one re-seed has happened; an atomic because `idle` takes
    /// `&self`.
    reseeded: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl Spider for Reseed {
    /// The spider's name, used in logs and signals.
    fn name(&self) -> &str {
        "reseed"
    }

    /// One seed: `/b`.
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(&format!("{}/b", self.url))?])
    }

    /// Emits one item per page holding just the URL. It is not a
    /// `PageItem`, so `Collect::pages` would skip it; the test counts the
    /// raw items instead.
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        Ok(vec![Output::item(
            &serde_json::json!({ "url": response.url.as_str() }),
        )?])
    }

    /// Called when the queue is empty and no worker is busy. The first
    /// call re-queues the seed, later calls return nothing so the crawl
    /// can finish.
    async fn idle(&self) -> Result<Vec<Request>> {
        // Same `swap` trick as `FlakyProxy`: only the first caller sees
        // `false` and gets past this check.
        if self
            .reseeded
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(Vec::new());
        }
        // `/b` was already fetched, so the duplicate filter would reject it;
        // `without_filter` marks the request as exempt, the same way a feed
        // poller re-fetches the same URL on every round.
        Ok(vec![
            Request::get(&format!("{}/b", self.url))?.without_filter(),
        ])
    }
}

/// Proves the idle hook: the crawl fetches `/b`, goes idle, is re-seeded
/// with the same URL, fetches it again, goes idle a second time with
/// nothing new, and finishes normally with two items in total.
#[tokio::test]
async fn idle_hook_can_reseed_the_crawl() -> Result<()> {
    let server = site().await;
    let collect = Collect::default();
    let spider = Reseed {
        url: server.uri(),
        reseeded: std::sync::atomic::AtomicBool::new(false),
    };
    let report = Crawler::builder(spider)
        .settings(settings())
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);
    // The raw item count, read through the lock directly, because these
    // items are not `PageItem`s (see `Reseed::parse`).
    assert_eq!(
        collect
            .items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        2
    );
    Ok(())
}

/// Proves every statistic in the reference has a Prometheus mapping.
///
/// The companion test drives a crawl and checks what it produced, which only
/// covers counters a healthy crawl actually emits. The three exporter
/// counters are written when an exporter fails, panics, or stops the crawl,
/// so a successful crawl never touches them and they reached `main` with no
/// mapping at all: invisible to the monitoring system precisely when
/// something has gone wrong, which is the only time anybody looks.
///
/// Driving this from the reference table instead closes that hole, because
/// the table lists every key whether or not one crawl happens to produce it.
#[cfg(feature = "prometheus")]
#[test]
fn every_documented_statistic_has_a_prometheus_mapping() {
    const REFERENCE: &str = include_str!("../../../docs/crawler/stats.rst");

    let mapped: std::collections::HashSet<&str> = scratchy::metrics::MAPPING
        .iter()
        .map(|rule| rule.key)
        .collect();

    // The reference lists keys as ``name`` literals, several to a row, in
    // the first cell of each list-table row (`* - ` and the lines indented
    // under it, up to the row's next `- ` cell), and writes a variable tail
    // as `<n>`, which is the stem plus a label. Only that cell is read. The
    // test once read every literal on the page and filtered out what did not
    // look like a key, so a note beside the table that named the setting
    // `close_spider_page_count` was taken for a statistic and failed it.
    let mut first_cells: Vec<String> = Vec::new();
    let mut in_first = false;
    for line in REFERENCE.lines() {
        let trimmed = line.trim_start();
        if let Some(cell) = trimmed.strip_prefix("* - ") {
            first_cells.push(cell.to_owned());
            in_first = true;
        } else if trimmed.starts_with("- ") || trimmed.is_empty() {
            in_first = false;
        } else if in_first && let Some(cell) = first_cells.last_mut() {
            cell.push(' ');
            cell.push_str(trimmed);
        }
    }
    let keys: Vec<&str> = first_cells
        .iter()
        .flat_map(|cell| cell.split("``").skip(1).step_by(2))
        .collect();
    // A guard on the guard: a change to how the table is written would
    // otherwise leave nothing to check, and the test would pass.
    assert!(
        keys.len() >= 40,
        "read only {} statistic keys from the reference table; the table's layout changed \
         and this test no longer understands it",
        keys.len()
    );
    let mut missing = Vec::new();
    for key in keys {
        let stem = key.split_once("/<").map_or(key, |(stem, _)| stem);
        if !mapped.contains(stem) && !missing.contains(&stem) {
            missing.push(stem);
        }
    }
    missing.sort_unstable();
    assert!(
        missing.is_empty(),
        "these statistics are documented but have no row in metrics::MAPPING, so \
         a Prometheus scrape would never show them: {missing:?}"
    );
}

/// Proves every statistic a real crawl produces has a row in the Prometheus
/// mapping table.
///
/// The reference table in `docs/crawler/stats.rst` is reconciled against a
/// live crawl by `every_statistic_a_crawl_produces_is_documented`; this is
/// the same reconciliation for the exporter. A counter added to the engine
/// or to a middleware and not to `MAPPING` would otherwise be missing from
/// every dashboard with nothing saying so: the metric would simply never
/// appear, which reads exactly like "this never happened".
///
/// It asserts on the rendered text rather than on the table, because the
/// exporter already reports the answer in `gns_stats_unexported_keys` and a
/// test that re-derived it could agree with a broken lookup.
#[cfg(feature = "prometheus")]
#[tokio::test]
async fn every_statistic_a_crawl_produces_reaches_the_exporter() -> Result<()> {
    let server = site().await;
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .build()?;
    // The handle is taken before `run`, which consumes the crawler; the
    // `Arc` is the same collector the crawl writes into.
    let stats = crawler.stats();
    crawler.run().await?;

    let body = scratchy::metrics::exposition(&stats)?;
    assert!(
        body.contains(&format!("{} 0", scratchy::metrics::UNEXPORTED_GAUGE)),
        "every statistic this crawl produced must have a row in MAPPING; any \
         that do not are named in the response below:\n{body}"
    );
    // A guard on the guard: had the crawl produced nothing, the assertion
    // above would have passed for the wrong reason.
    assert!(
        body.contains("gns_items_scraped_total 7"),
        "the crawl's own counters must have been exported:\n{body}"
    );
    Ok(())
}

/// Proves a crawl that is still running answers a scrape on the port it was
/// given, with numbers read at the moment of the scrape.
///
/// This is the case the extension exists for and the one no unit test
/// reaches: a `run_forever` crawl produces no report, so its counters are
/// only ever visible through this endpoint. Port `0` lets the operating
/// system choose, because a fixed port fails whenever two copies of the
/// suite run at once.
#[cfg(feature = "prometheus")]
#[tokio::test]
async fn a_running_crawl_can_be_scraped_over_http() -> Result<()> {
    use std::net::SocketAddr;

    use scratchy::metrics::PrometheusMetrics;

    let server = site().await;
    let settings = Settings {
        run_forever: true,
        idle_poll_interval_ms: 20,
        ..settings()
    };
    // Port 0: the operating system picks a free one and `bound_address`
    // reports it back once the extension has opened.
    let address: SocketAddr = ([127, 0, 0, 1], 0).into();
    let metrics = PrometheusMetrics::new(address);
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings)
        // The builder takes an extension by value; `PrometheusMetrics` is a
        // cheap handle around shared state, so the clone kept here sees what
        // the registered copy bound.
        .extension(metrics.clone())
        .build()?;
    let cancel = crawler.cancellation_token();
    let run = tokio::spawn(crawler.run());

    // Waiting for `open` to bind, rather than sleeping a fixed time, keeps
    // the test from being either slow or flaky depending on the machine.
    let bound = match until("the metrics endpoint to bind a port", async || {
        metrics.bound_address()
    })
    .await
    {
        Ok(bound) => bound,
        Err(err) => {
            cancel.cancel();
            return Err(err.into());
        }
    };
    assert_ne!(bound.port(), 0, "the bound port must be a real one");

    // Scrape until the crawl has got far enough to have scraped every page.
    // A scrape that fails ends the wait with its error.
    let scrape = until(
        "a scrape counting every page's item",
        async || match scrape_metrics(bound).await {
            Ok(scrape) if !scrape.contains("gns_items_scraped_total 7") => None,
            answer => Some(answer),
        },
    )
    .await??;
    assert!(
        scrape.starts_with("HTTP/1.1 200 OK"),
        "the scrape must succeed:\n{scrape}"
    );
    assert!(
        scrape.contains("text/plain; version=0.0.4"),
        "in the content type a Prometheus scraper asks for:\n{scrape}"
    );
    assert!(
        scrape.contains("gns_items_scraped_total 7"),
        "a crawl with no final report is still readable while it runs:\n{scrape}"
    );
    assert!(
        scrape.contains("gns_downloader_response_status_total{status=\"200\"}"),
        "and its status codes are one labelled metric:\n{scrape}"
    );

    cancel.cancel();
    within("the crawl to stop after cancellation", run)
        .await?
        .map_err(|err| Error::other(err.to_string()))??;
    Ok(())
}

/// One HTTP/1.1 GET of `/metrics`, returning the whole response including
/// its status line.
///
/// Written by hand rather than with an HTTP client so the test depends on
/// nothing but a socket: what it proves is that an ordinary scraper, which
/// is all Prometheus is, gets an answer.
#[cfg(feature = "prometheus")]
async fn scrape_metrics(address: std::net::SocketAddr) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(address).await?;
    stream
        .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut response = Vec::new();
    // `Connection: close` makes the server hang up when it is done, so
    // reading to the end returns the whole response and cannot block.
    stream.read_to_end(&mut response).await?;
    Ok(String::from_utf8_lossy(&response).into_owned())
}

/// Every path the server was asked for, sorted, and repeated as often as it
/// was asked, so a page fetched twice shows up twice.
async fn fetched(server: &MockSite) -> Vec<String> {
    let mut paths: Vec<String> = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    paths.sort();
    paths
}

/// One integer statistic from a finished crawl, `0` when it was never set.
fn stat(report: &CrawlReport, key: &str) -> i64 {
    match report.stats.get(key) {
        Some(scratchy::stats::StatValue::Int(value)) => *value,
        _ => 0,
    }
}

impl Collect {
    /// Every collected item as plain JSON, in arrival order, for spiders
    /// whose items are not `PageItem`s.
    fn values(&self) -> Vec<serde_json::Value> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|item| item.value().clone())
            .collect()
    }
}

/// A small shop for the rule spider to crawl.
///
/// `/` links the paging (`/page/2`, which links `/page/3`, which links
/// `/page/4`), three products, a product on another host, and `/about`,
/// which no rule matches. `/product/2` redirects to `/item/2`. The pages the
/// crawl must not ask for — linked from product pages, from too deep, from
/// the other host, or matched by no rule — are all served anyway, so an
/// assertion on what the server received shows the crawl chose not to ask,
/// not that the pages were missing.
///
/// The other host is this same server under the name `localhost`. The
/// offsite rule compares host names, so to the crawl it is another site, but
/// a request that got through would still be recorded here.
async fn shop() -> MockSite {
    let server = MockSite::start().await;
    let elsewhere = server.uri().replace("127.0.0.1", "localhost");
    let pages = [
        (
            "/",
            format!(
                r#"<a href="/page/2">Next</a><a href="/product/1">One</a>
                   <a href="/product/2">Two</a><a href="{elsewhere}/product/9">Nine</a>
                   <a href="/about">About</a>"#
            ),
        ),
        (
            "/page/2",
            r#"<a href="/page/3">Next</a><a href="/product/1">One again</a>
               <a href="/product/3">Three</a>"#
                .to_owned(),
        ),
        (
            "/page/3",
            r#"<a href="/page/4">Next</a><a href="/product/4">Four</a>"#.to_owned(),
        ),
        (
            "/product/1",
            r#"<h1>One</h1><a href="/page/9">Shop</a><a href="/product/5">Related</a>"#.to_owned(),
        ),
        (
            "/item/2",
            r#"<h1>Two</h1><a href="/product/6">Related</a>"#.to_owned(),
        ),
        ("/product/3", "<h1>Three</h1>".to_owned()),
    ];
    for (route, body) in pages {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(html(&body))
            .mount(&server)
            .await;
    }
    for route in [
        "/about",
        "/page/4",
        "/page/9",
        "/product/4",
        "/product/5",
        "/product/6",
        "/product/9",
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(html("<h1>Not for this crawl</h1>"))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/product/2"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/item/2"))
        .mount(&server)
        .await;
    server
}

/// Proves the requests a rule spider makes get no exemption from the
/// crawl's limits, and that the rules decide what is fetched and by which
/// callback, end to end.
///
/// A spider that builds its requests by hand is exactly where a
/// `without_filter` or a missing domain list slips in, and the unit tests
/// cannot see that: offsite, depth and duplicate filtering all happen in the
/// engine, after `parse` returns. So this asserts on what the server
/// received. Each page once shows the duplicate filter applied; no
/// `/product/9` shows the offsite filter did; no `/page/4` or `/product/4`
/// shows the depth limit did. No `/page/9`, `/product/5` or `/product/6`
/// shows a product page is a leaf, including `/item/2`, which is reached
/// through a redirect and so through `Request::reset_for_hop`: the callback
/// and the anchor text must both survive the hop.
///
/// The exact duplicate count is the end-to-end check on claiming. The
/// second rule accepts every product link too, and if it also requested
/// them, the scheduler would filter each one and the count would be five,
/// not one.
#[tokio::test]
async fn a_rule_spider_gets_no_exemption_from_offsite_depth_or_duplicates() -> Result<()> {
    let server = shop().await;
    let collect = Collect::default();
    let spider = RuleSpider::builder("shop")
        .start_urls([server.uri()])?
        .rule(Rule::new(LinkExtractor::new().allow([r"/product/\d+$"])?).callback("product"))
        .rule(Rule::new(
            LinkExtractor::new().allow([r"/page/\d+$", r"/product/\d+$"])?,
        ))
        .callback("product", |response| {
            let title = response
                .html()
                .select(&css("h1")?)
                .next()
                .map(|heading| heading.inner_text());
            Ok(vec![Output::item(&serde_json::json!({
                "path": response.url.path(),
                "title": title,
                "link_text": response.request.meta_value::<String>(LINK_TEXT_KEY),
            }))?])
        })
        .build()?;
    let report = Crawler::builder(spider)
        .settings(Settings {
            depth_limit: 2,
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);

    assert_eq!(
        fetched(&server).await,
        [
            "/",
            "/item/2",
            "/page/2",
            "/page/3",
            "/product/1",
            "/product/2",
            "/product/3"
        ],
        "each page once, and nothing off-site, too deep, unmatched or linked from a product"
    );
    let mut products = collect.values();
    products.sort_by_key(|product| product["path"].to_string());
    assert_eq!(
        products,
        [
            serde_json::json!({"path": "/item/2", "title": "Two", "link_text": "Two"}),
            serde_json::json!({"path": "/product/1", "title": "One", "link_text": "One"}),
            serde_json::json!({"path": "/product/3", "title": "Three", "link_text": "Three"}),
        ],
        "every product reaches its callback, with the text of the link that found it"
    );
    assert_eq!(
        stat(&report, "dupefilter/filtered"),
        1,
        "only /product/1 linked again from /page/2; no link is offered once per matching rule"
    );
    assert_eq!(
        stat(&report, "offsite/filtered"),
        1,
        "the product link on the other host"
    );
    assert_eq!(
        stat(&report, "depth/filtered"),
        2,
        "/page/4 and /product/4, both at depth 3"
    );
    Ok(())
}

/// Proves a rule spider's start URL is a seed, and that its page reaches
/// `parse_start_url` and the rules after a redirect.
///
/// `/start` redirects to this same server under another host name. Only a
/// seed's redirect may leave the allowed domains, and the engine marks a
/// start request as a seed only when it is exempt from the duplicate
/// filter, so a start URL built without that exemption loses the landing
/// page and everything reachable from it, with nothing in the output saying
/// why. The landing page's request has also been through
/// `Request::reset_for_hop`, which makes it the page on which "is this a
/// start page?" is easiest to answer wrongly.
#[tokio::test]
async fn a_rule_spiders_start_url_is_a_seed_whose_page_runs_through_the_rules() -> Result<()> {
    let server = MockSite::start().await;
    let elsewhere = server.uri().replace("127.0.0.1", "localhost");
    let landing = format!("{elsewhere}/home");
    Mock::given(method("GET"))
        .and(path("/start"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", landing.as_str()))
        .mount(&server)
        .await;
    // One link back to the allowed host, and one relative link, which
    // resolves against the landing page's host and so is off-site.
    let home = format!(
        r#"<a href="{}/product/1">One</a><a href="/product/2">Two</a>"#,
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/home"))
        .respond_with(html(&home))
        .mount(&server)
        .await;
    for route in ["/product/1", "/product/2"] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(html("<h1>Product</h1>"))
            .mount(&server)
            .await;
    }
    let collect = Collect::default();
    let spider = RuleSpider::builder("seeds")
        .start_urls([format!("{}/start", server.uri())])?
        .rule(Rule::new(LinkExtractor::new().allow([r"/product/\d+$"])?).callback("product"))
        .callback("product", |response| {
            Ok(vec![Output::item(
                &serde_json::json!({"product": response.url.path()}),
            )?])
        })
        .parse_start_url(|response| {
            Ok(vec![Output::item(
                &serde_json::json!({"start": response.url.path()}),
            )?])
        })
        .build()?;
    let report = Crawler::builder(spider)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .pipeline(collect.clone())
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);

    assert_eq!(
        fetched(&server).await,
        ["/home", "/product/1", "/start"],
        "the start URL's redirect to the other host is followed, and its page's links with it"
    );
    let mut items = collect.values();
    items.sort_by_key(ToString::to_string);
    assert_eq!(
        items,
        [
            serde_json::json!({"product": "/product/1"}),
            serde_json::json!({"start": "/home"}),
        ],
        "the landing page is a start page, and the product it links is claimed by the rule"
    );
    assert_eq!(
        stat(&report, "offsite/seed_allowed"),
        1,
        "the start URL's redirect to the other host is followed because it is a seed"
    );
    assert_eq!(
        stat(&report, "offsite/filtered"),
        1,
        "a link on that page back to the other host is not a seed and is filtered"
    );
    Ok(())
}

/// A spider for the delivery tests: the start page links to `/items`, and
/// `/items` yields the given items and nothing else.
///
/// Two pages rather than one so the page under test is an ordinary request.
/// A start request can be exempt from the duplicate filter, so a resumed
/// crawl might fetch it again whatever its row said; `/items` is fetched
/// again on resume only if its row survived, which is the thing under test.
struct ItemsPage {
    /// The site's base URL.
    url: String,
    /// What `/items` yields, in order.
    items: Vec<serde_json::Value>,
}

#[async_trait]
impl Spider for ItemsPage {
    fn name(&self) -> &str {
        "items-page"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(&self.url)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        if response.url.path() == "/items" {
            // `collect` into a `Result<Vec<_>>` stops at the first error, so
            // one item that fails to serialise fails the page.
            return self.items.iter().map(Output::item).collect();
        }
        Ok(vec![Output::request(Request::get(&format!(
            "{}/items",
            self.url
        ))?)])
    }
}

/// The two-page site `ItemsPage` crawls.
async fn items_site() -> MockSite {
    let server = MockSite::start().await;
    for page in ["/", "/items"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }
    server
}

/// Settings for the delivery tests: one worker, so the recorded scheduler
/// calls belong to one page at a time, and no `robots.txt` request to count.
fn delivery_settings() -> Settings {
    Settings {
        robotstxt_obey: false,
        concurrent_requests: 1,
        ..settings()
    }
}

/// How many times `server` was asked for `page`.
async fn fetches(server: &MockSite, page: &str) -> usize {
    server.received_requests().await.map_or(0, |requests| {
        requests.iter().filter(|r| r.url.path() == page).count()
    })
}

/// The `n` of every item an exporter was given, in arrival order.
fn numbers(seen: &Arc<Mutex<Vec<Item>>>) -> Vec<i64> {
    seen.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(|item| item.get("n").and_then(serde_json::Value::as_i64))
        .collect()
}

/// A pipeline that panics the first time it meets `{"n": 2}`, the way one bad
/// `unwrap` on a field only some items carry would.
struct PanicsOnTwo {
    /// Set on the first panic, so a refetched page would get through. The
    /// defect this guards against only shows when that recovery succeeds.
    panicked: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl ItemPipeline for PanicsOnTwo {
    fn name(&self) -> &str {
        "panics-on-two"
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        if item.get("n") == Some(&serde_json::json!(2))
            && !self
                .panicked
                .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            panic!("this pipeline panicked on {item:?}");
        }
        Ok(PipelineFlow::Continue(item))
    }
}

/// Proves a pipeline panic part-way through a page costs that one item and
/// nothing else: the page's earlier items are not exported twice, its later
/// items still arrive, and the page is not fetched again.
///
/// Items are exported one at a time inside the worker, so by the time a
/// pipeline meets the second item the first one is already written. An
/// unprotected pipeline panic killed the worker there, the engine's recovery
/// fetched the page again, and the first item was written a second time:
/// measured, `{"n":1}, {"n":1}, {"n":2}` from a page of two items, three
/// items scraped, and a crawl that finished.
#[tokio::test]
async fn a_pipeline_panic_does_not_export_a_pages_earlier_items_twice() -> Result<()> {
    let server = items_site().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(ItemsPage {
        url: server.uri(),
        items: vec![
            serde_json::json!({ "n": 1 }),
            serde_json::json!({ "n": 2 }),
            serde_json::json!({ "n": 3 }),
        ],
    })
    .settings(delivery_settings())
    .pipeline(PanicsOnTwo {
        panicked: std::sync::atomic::AtomicBool::new(false),
    })
    .exporter(Probe {
        name: "records",
        behaviour: Probing::Record,
        seen: Arc::clone(&seen),
    })
    .build()?
    .run()
    .await?;

    let written = numbers(&seen);
    assert_eq!(
        written,
        [1, 3],
        "an item exported before a pipeline panicked must not be exported again, \
         and the page's later items must still arrive: {written:?}"
    );
    assert_eq!(
        fetches(&server, "/items").await,
        1,
        "a pipeline panic costs one item, not a refetch of the page"
    );
    let one = scratchy::stats::StatValue::Int(1);
    let two = scratchy::stats::StatValue::Int(2);
    assert_eq!(report.stats.get("pipeline/panics"), Some(&one));
    assert_eq!(
        report.stats.get("item_error_count"),
        Some(&one),
        "the lost item is reported as a pipeline error"
    );
    assert_eq!(report.stats.get("item_scraped_count"), Some(&two));
    assert!(
        !report.stats.contains_key("engine/worker_failures"),
        "the worker must survive the panic: {:?}",
        report.stats
    );
    Ok(())
}

/// Which kind of destination goes away in `crawl_into_a_gone_destination`.
#[derive(Debug, Clone, Copy)]
enum Gone {
    /// An exporter returns `ExportFlow::Stop`.
    Exporter,
    /// A pipeline returns `PipelineFlow::Stop`.
    Pipeline,
}

/// Crawls `ItemsPage` into a destination that is gone for every item, and
/// returns the scheduler calls in order along with the final statistics.
async fn crawl_into_a_gone_destination(
    via: Gone,
) -> Result<(Vec<String>, scratchy::stats::StatsSnapshot)> {
    let server = items_site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let builder = Crawler::builder(ItemsPage {
        url: server.uri(),
        items: vec![serde_json::json!({ "n": 1 }), serde_json::json!({ "n": 2 })],
    })
    .settings(delivery_settings())
    .scheduler(Arc::new(RecordingScheduler {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        calls: Arc::clone(&calls),
    }));
    let builder = match via {
        Gone::Exporter => builder.exporter(Probe {
            name: "gone",
            behaviour: Probing::Stop,
            seen: Arc::new(Mutex::new(Vec::new())),
        }),
        // Starting the count at one makes the very first item "the second".
        Gone::Pipeline => builder.pipeline(DeadAfterOne {
            seen: Arc::new(Mutex::new(1)),
        }),
    };
    let report = builder.build()?.run().await?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    Ok((calls, report.stats))
}

/// Proves a page whose items a gone destination never received is left
/// claimed rather than acknowledged, and its items are not counted as
/// scraped, whether the destination is an exporter or a pipeline.
///
/// With the persistent queue, acknowledging deletes the row. The page was
/// acknowledged and its items counted as scraped even though the only
/// destination had refused them, so once the disk was cleared a resumed crawl
/// never fetched that page again and reported success over output missing
/// its items. Measured: scheduler calls `enqueue`, then `ack`, two items
/// "scraped", two `exporter/stopped`, nothing written.
#[tokio::test]
async fn a_page_whose_destination_is_gone_is_not_acknowledged() -> Result<()> {
    for via in [Gone::Exporter, Gone::Pipeline] {
        let (calls, stats) = crawl_into_a_gone_destination(via).await?;
        assert!(
            calls.iter().any(|call| call == "enqueue /items"),
            "{via:?}: the item page must have been reached for this to prove anything: {calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call == "ack /items"),
            "{via:?}: a page whose items a gone destination never received must stay \
             claimed, or a resumed crawl never writes them: {calls:?}"
        );
        assert!(
            calls.iter().any(|call| call == "ack /"),
            "{via:?}: the start page produced no items and must still be acknowledged: {calls:?}"
        );
        assert_eq!(
            stats.get("item_scraped_count"),
            None,
            "{via:?}: an item no destination has must not be counted as scraped"
        );
        let two = scratchy::stats::StatValue::Int(2);
        assert_eq!(
            stats.get("item_undelivered_count"),
            Some(&two),
            "{via:?}: both items must be counted as undelivered"
        );
    }
    Ok(())
}

/// Proves an item every exporter failed on is not counted as scraped, while
/// its page is still acknowledged.
///
/// The exporters' outcomes used to become error counters and nothing else:
/// an exporter failing every item gave a crawl that finished with every item
/// "scraped" and none written anywhere. The page is acknowledged all the
/// same, because a failure about the item would happen again on a refetch,
/// and holding the row would only fetch it on every resume.
#[tokio::test]
async fn an_item_no_exporter_wrote_is_not_scraped_but_its_page_is_acknowledged() -> Result<()> {
    let server = items_site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(ItemsPage {
        url: server.uri(),
        items: vec![serde_json::json!({ "n": 1 }), serde_json::json!({ "n": 2 })],
    })
    .settings(delivery_settings())
    .scheduler(Arc::new(RecordingScheduler {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        calls: Arc::clone(&calls),
    }))
    .exporter(Probe {
        name: "fails",
        behaviour: Probing::Fail,
        seen: Arc::clone(&seen),
    })
    .exporter(Probe {
        name: "panics",
        behaviour: Probing::Panic,
        seen: Arc::clone(&seen),
    })
    .build()?
    .run()
    .await?;

    assert_eq!(
        report.stats.get("item_scraped_count"),
        None,
        "an item every exporter failed on is written nowhere and must not be \
         counted as scraped: {:?}",
        report.stats
    );
    let two = scratchy::stats::StatValue::Int(2);
    assert_eq!(
        report.stats.get("item_undelivered_count"),
        Some(&two),
        "both items must be counted as undelivered"
    );
    assert_eq!(
        report.stats.get("item_dropped_count"),
        Some(&two),
        "and reported as dropped, so an extension still receives each item"
    );
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        calls.iter().any(|call| call == "ack /items"),
        "a failure about the item would recur on a refetch, so the page must \
         still be acknowledged: {calls:?}"
    );
    assert_eq!(report.reason, CloseReason::Finished);
    Ok(())
}






/// Proves a page linking to resources a form decoder would read alike gets
/// every one of them fetched.
///
/// The request fingerprint decoded the query before hashing it, and the
/// decode is lossy: `M%FCnchen` and `M%FEnchen`, Latin-1 spellings of two
/// different cities, both became `M\u{FFFD}nchen`. The second link to reach
/// the scheduler was dropped as a duplicate, the crawl finished reporting
/// success, and one city was simply missing. `+` against `%20` and `flag`
/// against `flag=` collapsed the same way, and a server reading the raw
/// query may answer each differently. The assertion is on what the server
/// received, so the test cannot pass by the crawl merely believing it asked.
#[tokio::test]
async fn links_that_only_a_form_decoder_would_merge_are_all_fetched() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<a href="/s?city=M%FCnchen">1</a><a href="/s?city=M%FEnchen">2</a>
               <a href="/s?q=a+b">3</a><a href="/s?q=a%20b">4</a>
               <a href="/s?flag">5</a><a href="/s?flag=">6</a>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/s"))
        .respond_with(html("<p>result</p>"))
        .mount(&server)
        .await;
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..settings()
        })
        .build()?
        .run()
        .await?;
    assert_eq!(report.reason, CloseReason::Finished);

    // The raw query of every request for `/s`, sorted because workers finish
    // in no fixed order.
    let mut queries: Vec<String> = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == "/s")
        .map(|request| request.url.query().unwrap_or_default().to_owned())
        .collect();
    queries.sort();
    assert_eq!(
        queries,
        [
            "city=M%FCnchen",
            "city=M%FEnchen",
            "flag",
            "flag=",
            "q=a%20b",
            "q=a+b"
        ],
        "each link names a different resource to a server reading the raw query, so each \
         must be fetched, once, exactly as the page wrote it"
    );
    assert_eq!(
        stat(&report, "dupefilter/filtered"),
        0,
        "none of them may be dropped as a duplicate of another"
    );
    Ok(())
}

/// An exporter whose destination cannot be reached, standing in for a NATS
/// server that refuses the connection: its `open` fails, which stops the
/// crawl before a page is fetched.
struct CannotOpen;

#[async_trait]
impl Exporter for CannotOpen {
    fn name(&self) -> &str {
        "unreachable"
    }

    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        Err(Error::other("cannot connect"))
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    /// It never opens, so it holds nothing.
    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Ok(scratchy::export::Durability::Durable)
    }
}

/// Runs a crawl of `server` with `first` registered ahead of an exporter
/// that cannot open, and checks that the crawl failed for that reason
/// without fetching anything, so what the test asserts next is about a crawl
/// that never started.
async fn crawl_that_never_starts(server: &MockSite, first: impl Exporter + 'static) -> Result<()> {
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .exporter(first)
        .exporter(CannotOpen)
        .build()?
        .run()
        .await?;
    match &report.reason {
        CloseReason::Error(message) => assert!(
            message.contains("cannot connect"),
            "the crawl must fail for the exporter that could not open: {message}"
        ),
        other => panic!("a crawl whose exporter cannot open must fail, not end {other}"),
    }
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "a crawl that failed to open must not have fetched anything"
    );
    Ok(())
}

/// Proves a crawl that never started leaves a file its feed would have
/// replaced exactly as it was.
///
/// The file feed opens before the exporter that fails. `FeedExporter::file`
/// used to empty its file at open, so a crawl that fetched no page had
/// already destroyed the previous run's output by the time it failed.
#[tokio::test]
async fn a_crawl_that_fails_to_open_leaves_the_file_it_would_replace_as_it_was() -> Result<()> {
    let server = MockSite::start().await;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("daily.jsonl");
    std::fs::write(&path, "{\"old\":1}\n")?;

    crawl_that_never_starts(
        &server,
        scratchy::export::FeedExporter::file(scratchy::export::JsonLinesFormat::new(), &path),
    )
    .await?;

    assert_eq!(
        std::fs::read_to_string(&path)?,
        "{\"old\":1}\n",
        "a crawl that never started must not empty the file its feed would have replaced"
    );
    Ok(())
}

/// Proves a crawl that ran and found nothing still empties the file its
/// feed replaces, so leaving a file alone is kept for a crawl that never
/// started.
///
/// Every path on the mock server answers 404, so the crawl fetches its start
/// page and yields no item.
#[tokio::test]
async fn a_crawl_that_ran_and_found_nothing_still_leaves_an_empty_file() -> Result<()> {
    let server = MockSite::start().await;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("daily.jsonl");
    std::fs::write(&path, "{\"old\":1}\n")?;

    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .exporter(scratchy::export::FeedExporter::file(
            scratchy::export::JsonLinesFormat::new(),
            &path,
        ))
        .build()?
        .run()
        .await?;

    assert!(
        matches!(report.reason, CloseReason::Finished),
        "the crawl must have run to the end: {}",
        report.reason
    );
    assert!(
        !server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "the crawl must have fetched its start page, or it did not run"
    );
    assert_eq!(
        std::fs::read_to_string(&path)?,
        "",
        "a crawl that ran and found nothing must leave an empty file, not the previous run's"
    );
    Ok(())
}

/// Where a lifecycle test's crawl stops opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stops {
    /// Nowhere: every plug-in opens, and the crawl, with no start request,
    /// finishes.
    Nowhere,
    /// The named opening hook fails.
    Fails(&'static str),
    /// The named opening hook never returns, and the owner cancels.
    Hangs(&'static str),
}

/// Every plug-in of a lifecycle test's crawl, in the order the engine opens
/// them, with the trait it is registered as.
const LIFECYCLE: [(&str, &str); 8] = [
    ("extension one", "Extension"),
    ("extension two", "Extension"),
    ("scheduler", "Scheduler"),
    ("pipeline one", "ItemPipeline"),
    ("pipeline two", "ItemPipeline"),
    ("exporter one", "Exporter"),
    ("exporter two", "Exporter"),
    ("spider", "Spider"),
];

/// What a method of a plug-in the engine opens is, to the lifecycle test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The hook that opens the plug-in.
    Opens,
    /// The hook that closes it: the one hook a plug-in whose open never began
    /// may be given, and one whose open began is given once, whether or not
    /// the open succeeded.
    Closes,
    /// `Exporter::abandon`: told, just before its close, that the crawl never
    /// started. A closing hook for a plug-in whose open began, and nothing a
    /// plug-in never opened is given.
    Abandons,
    /// Any other hook, which only a plug-in whose open succeeded is given.
    Works,
    /// Not a hook, with why, and not recorded.
    NotAHook(&'static str),
}

/// Why a plug-in's `name` is not a hook.
const NAME: &str = "a label: the engine names every plug-in in its logs and in the labels of \
                    its calls whatever state the plug-in is in, and every implementation \
                    answers a literal";

/// Every method of every trait whose plug-ins the engine opens, and what it
/// is to the lifecycle test.
///
/// `every_plug_in_the_engine_opens_has_a_row_for_every_hook` fails on a method
/// with no row and on a row with no method, and on a method the lifecycle
/// crawl's plug-ins do not implement, which would be a call the test cannot
/// see. So a hook added to one of these traits is held to the rule the day it
/// is added.
const HOOKS: &[(&str, &str, Part)] = &[
    ("Extension", "name", Part::NotAHook(NAME)),
    ("Extension", "open", Part::Opens),
    ("Extension", "on_signal", Part::Works),
    ("Extension", "close", Part::Closes),
    ("Scheduler", "open", Part::Opens),
    ("Scheduler", "close", Part::Closes),
    ("Scheduler", "enqueue", Part::Works),
    ("Scheduler", "enqueue_many", Part::Works),
    ("Scheduler", "next", Part::Works),
    ("Scheduler", "ack", Part::Works),
    ("Scheduler", "ack_outcome", Part::Works),
    ("Scheduler", "ack_many", Part::Works),
    ("Scheduler", "unhandled", Part::Works),
    ("Scheduler", "ack_deferred", Part::Works),
    ("Scheduler", "len", Part::Works),
    ("Scheduler", "is_empty", Part::Works),
    (
        "Scheduler",
        "persistent",
        Part::NotAHook(
            "answers what kind of queue it is, a constant of its type, which the builder asks \
             before any crawl opens",
        ),
    ),
    ("ItemPipeline", "name", Part::NotAHook(NAME)),
    ("ItemPipeline", "open", Part::Opens),
    ("ItemPipeline", "close", Part::Closes),
    ("ItemPipeline", "process_item", Part::Works),
    ("Exporter", "name", Part::NotAHook(NAME)),
    ("Exporter", "open", Part::Opens),
    ("Exporter", "close", Part::Closes),
    ("Exporter", "flush", Part::Works),
    ("Exporter", "abandon", Part::Abandons),
    ("Exporter", "export", Part::Works),
    ("Spider", "name", Part::NotAHook(NAME)),
    ("Spider", "allowed_domains", Part::Works),
    ("Spider", "start_requests", Part::Works),
    ("Spider", "parse", Part::Works),
    ("Spider", "idle", Part::Works),
    ("Spider", "opened", Part::Opens),
    ("Spider", "closed", Part::Closes),
];

/// What a field of `CrawlContext` holds, as far as opening goes.
#[derive(Clone, Copy, Debug)]
enum Holds {
    /// Plug-ins of this trait, which the engine opens and closes.
    Opened(&'static str),
    /// Plug-ins of this trait, which have no open and are never closed, so
    /// the rule has nothing to pair.
    NeverOpened(&'static str),
    /// Not a plug-in.
    NoPlugIn,
}

/// Every field of `CrawlContext`, which is where a crawl's plug-ins are.
///
/// A field added to the context fails the scan until it has a row, and a
/// trait here as never opened fails it once it gains an `open` or a `close`,
/// so a new kind of plug-in the engine opens cannot miss the lifecycle crawl.
const CONTEXT: &[(&str, Holds)] = &[
    ("spider", Holds::Opened("Spider")),
    ("settings", Holds::NoPlugIn),
    ("stats", Holds::NoPlugIn),
    ("signals", Holds::NoPlugIn),
    ("scheduler", Holds::Opened("Scheduler")),
    ("downloader", Holds::NeverOpened("Downloader")),
    (
        "downloader_middlewares",
        Holds::NeverOpened("DownloaderMiddleware"),
    ),
    ("sign_ins", Holds::NoPlugIn),
    ("spider_middlewares", Holds::NeverOpened("SpiderMiddleware")),
    ("pipelines", Holds::Opened("ItemPipeline")),
    ("exporters", Holds::Opened("Exporter")),
    ("extensions", Holds::Opened("Extension")),
    ("cancel", Holds::NoPlugIn),
];

/// What `HOOKS` says `method` of `kind` is; `Works` for a method it has no
/// row for, which the scan fails on separately.
fn part_of(kind: &str, method: &str) -> Part {
    HOOKS
        .iter()
        .find(|(trait_name, name, _)| *trait_name == kind && *name == method)
        .map_or(Part::Works, |(_, _, part)| *part)
}

/// The name of the custom signal each lifecycle extension emits from its
/// `open`, carrying its own name.
const OPENING: &str = "opening";

/// What every plug-in of one lifecycle test's crawl records, and where the
/// crawl stops opening.
struct Lifecycles {
    /// Where opening stops.
    stops: Stops,
    /// Every hook call as it begins, `(method, plug-in)`, in order.
    calls: Mutex<Vec<(&'static str, &'static str)>>,
    /// Each `OPENING` signal an extension was given: `(extension, emitter)`.
    told: Mutex<Vec<(&'static str, String)>>,
    /// Told when the hook that hangs begins to.
    hanging: tokio::sync::Notify,
}

impl Lifecycles {
    /// Adds a call of `method` on `name` to the record.
    fn record(&self, method: &'static str, name: &'static str) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((method, name));
    }

    /// Records that `name`'s opening hook, `method`, began, then fails or
    /// never returns when that is where the crawl stops.
    async fn open(&self, method: &'static str, name: &'static str) -> Result<()> {
        self.record(method, name);
        match self.stops {
            Stops::Fails(at) if at == name => Err(Error::other(format!("{name} cannot open"))),
            Stops::Hangs(at) if at == name => {
                self.hanging.notify_one();
                std::future::pending().await
            }
            _ => Ok(()),
        }
    }
}

/// One plug-in of a lifecycle test, of whichever kind it is registered as.
///
/// Every method but `name` records its call, so every hook the engine gives a
/// plug-in is in the record; `HOOKS` lists them and the scan holds the `impl`s
/// here to it.
struct Lifecycle {
    /// Its name in the record, one of [`LIFECYCLE`].
    name: &'static str,
    /// The record it writes.
    all: Arc<Lifecycles>,
}

#[async_trait]
impl Spider for Lifecycle {
    fn name(&self) -> &str {
        self.name
    }

    fn allowed_domains(&self) -> Vec<String> {
        self.all.record("allowed_domains", self.name);
        Vec::new()
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        self.all.record("start_requests", self.name);
        if self.all.stops == Stops::Fails("start requests") {
            return Err(Error::other("start requests cannot be made"));
        }
        Ok(Vec::new())
    }

    async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
        self.all.record("parse", self.name);
        Ok(Vec::new())
    }

    async fn idle(&self) -> Result<Vec<Request>> {
        self.all.record("idle", self.name);
        Ok(Vec::new())
    }

    async fn opened(&self) -> Result<()> {
        self.all.open("opened", self.name).await
    }

    async fn closed(&self, _reason: &CloseReason) -> Result<()> {
        self.all.record("closed", self.name);
        Ok(())
    }
}

#[async_trait]
impl scratchy::extension::Extension for Lifecycle {
    fn name(&self) -> &str {
        self.name
    }

    /// Emits an `OPENING` signal before it answers, as an extension that
    /// announces itself does, so the crawl has a signal to deliver while the
    /// extensions are still opening.
    async fn open(&self, context: &scratchy::context::CrawlContext) -> Result<()> {
        context.emit(Signal::Custom {
            name: OPENING.to_owned(),
            payload: serde_json::json!(self.name),
        });
        self.all.open("open", self.name).await
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        self.all.record("on_signal", self.name);
        if let Signal::Custom { name, payload, .. } = signal
            && name == OPENING
            && let Some(from) = payload.as_str()
        {
            self.all
                .told
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((self.name, from.to_owned()));
        }
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        self.all.record("close", self.name);
        Ok(())
    }
}

#[async_trait]
impl ItemPipeline for Lifecycle {
    fn name(&self) -> &str {
        self.name
    }

    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        self.all.open("open", self.name).await
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.all.record("close", self.name);
        Ok(())
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        self.all.record("process_item", self.name);
        Ok(PipelineFlow::Continue(item))
    }
}

#[async_trait]
impl Exporter for Lifecycle {
    fn name(&self) -> &str {
        self.name
    }

    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        self.all.open("open", self.name).await
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.all.record("close", self.name);
        Ok(())
    }

    fn abandon(&self) {
        self.all.record("abandon", self.name);
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        self.all.record("export", self.name);
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        self.all.record("flush", self.name);
        Ok(scratchy::export::Durability::Durable)
    }
}

/// The scheduler of a lifecycle test: an in-memory queue every call to which
/// is recorded.
struct LifecycleQueue {
    /// The queue itself.
    inner: scratchy::scheduler::MemoryScheduler,
    /// The record it writes.
    all: Arc<Lifecycles>,
}

#[async_trait]
impl Scheduler for LifecycleQueue {
    async fn open(&self) -> Result<()> {
        self.all.open("open", "scheduler").await
    }

    async fn close(&self) -> Result<()> {
        self.all.record("close", "scheduler");
        Ok(())
    }

    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.all.record("enqueue", "scheduler");
        self.inner.enqueue(request).await
    }

    async fn enqueue_many(&self, requests: Vec<Request>) -> Result<Vec<bool>> {
        self.all.record("enqueue_many", "scheduler");
        self.inner.enqueue_many(requests).await
    }

    async fn next(&self) -> Result<Option<Request>> {
        self.all.record("next", "scheduler");
        self.inner.next().await
    }

    async fn ack(&self, request: &Request) -> Result<()> {
        self.all.record("ack", "scheduler");
        self.inner.ack(request).await
    }

    async fn ack_outcome(&self, request: &Request) -> Result<scratchy::scheduler::AckOutcome> {
        self.all.record("ack_outcome", "scheduler");
        self.inner.ack_outcome(request).await
    }

    async fn ack_many(&self, requests: &[Request]) -> Result<Vec<scratchy::scheduler::AckOutcome>> {
        self.all.record("ack_many", "scheduler");
        self.inner.ack_many(requests).await
    }

    async fn ack_deferred(&self, request: &Request) -> Result<()> {
        self.all.record("ack_deferred", "scheduler");
        self.inner.ack_deferred(request).await
    }

    async fn unhandled(&self, request: &Request) -> Result<scratchy::scheduler::Disposition> {
        self.all.record("unhandled", "scheduler");
        self.inner.unhandled(request).await
    }

    async fn len(&self) -> usize {
        self.all.record("len", "scheduler");
        self.inner.len().await
    }

    async fn is_empty(&self) -> bool {
        self.all.record("is_empty", "scheduler");
        self.inner.is_empty().await
    }
}

/// Proves the engine closes a plug-in exactly when it began to open it,
/// wherever opening stops, and every exporter whatever happened.
///
/// The engine closed every plug-in however opening ended, so a plug-in whose
/// `open` was never called was closed all the same: the scheduler, the
/// pipelines and the spider when an extension failed, the extensions after the
/// one that failed. A close with no open undoes what another open did; a
/// directory scheduler shared by two crawls forgot the first crawl's claims on
/// the second crawl's unpaired close, and a page was fetched twice
/// (`tests/it/shared_queue.rs`). Each opening hook here fails in turn, and hangs
/// in turn with the owner cancelling, and every plug-in is checked: closed
/// once if its opening hook began, and never otherwise. Exporters are the
/// exception the engine documents: all of them are closed on every path, and
/// a crawl that did not open abandons the ones whose open began first.
///
/// # And given nothing else
///
/// Only closes were paired: extension one failing its `open` still led the
/// dispatcher to give extension two, never opened, `SpiderClosed` and
/// `EngineStopped`, and extension one, whose `open` had failed, the same. So
/// every plug-in here records every hook it is given, and one whose open did
/// not succeed may have been given its opening hook and its closing hooks
/// (`Part::Closes`, and `Part::Abandons` once its open began) and nothing
/// else. Each extension emits a signal from its `open`, so a signal is in
/// flight while the others are still opening.
///
/// When every extension opened, each was given both of those signals, its
/// own included, which is what the engine documents for a signal emitted
/// while the extensions open; checked when the report counts no undelivered
/// signal, since past the drain limit a signal is dropped on purpose.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawl_closes_exactly_the_plug_ins_it_began_to_open() -> Result<()> {
    let mut stops = vec![Stops::Nowhere, Stops::Fails("start requests")];
    for (name, _) in LIFECYCLE {
        stops.push(Stops::Fails(name));
        stops.push(Stops::Hangs(name));
    }
    let mut problems = Vec::new();
    for stop in stops {
        let all = Arc::new(Lifecycles {
            stops: stop,
            calls: Mutex::new(Vec::new()),
            told: Mutex::new(Vec::new()),
            hanging: tokio::sync::Notify::new(),
        });
        let one = |name| Lifecycle {
            name,
            all: Arc::clone(&all),
        };
        let crawler = Crawler::builder(one("spider"))
            .settings(settings())
            .without_defaults()
            .scheduler(Arc::new(LifecycleQueue {
                inner: scratchy::scheduler::MemoryScheduler::new(),
                all: Arc::clone(&all),
            }))
            .extension(one("extension one"))
            .extension(one("extension two"))
            .pipeline(one("pipeline one"))
            .pipeline(one("pipeline two"))
            .exporter(one("exporter one"))
            .exporter(one("exporter two"))
            .build()?;
        let cancel = crawler.cancellation_token();
        let run = tokio::spawn(crawler.run());
        if let Stops::Hangs(_) = stop {
            tokio::time::timeout(DEADLINE, all.hanging.notified())
                .await
                .map_err(|_| Error::other(format!("{stop:?}: the crawl never reached the hook")))?;
            cancel.cancel();
        }
        let report = tokio::time::timeout(DEADLINE, run)
            .await
            .map_err(|_| Error::other(format!("{stop:?}: the crawl did not return")))?
            .map_err(|err| Error::other(err.to_string()))??;

        problems.extend(lifecycle_problems(stop, &all, &report));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// What is wrong with what the plug-ins of one lifecycle crawl, stopped at
/// `stop`, recorded in `all`: a close too many or too few, a hook other than
/// its close given to a plug-in whose open did not succeed, and, when every
/// extension opened and `report` counts no undelivered signal, an extension
/// not given every signal emitted while the extensions opened.
fn lifecycle_problems(
    stop: Stops,
    all: &Lifecycles,
    report: &scratchy::engine::CrawlReport,
) -> Vec<String> {
    let mut problems = Vec::new();
    let calls = all
        .calls
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for (name, kind) in LIFECYCLE {
        let opens = HOOKS
            .iter()
            .find(|(trait_name, _, part)| *trait_name == kind && *part == Part::Opens)
            .map_or("open", |(_, method, _)| *method);
        let began = calls.contains(&(opens, name));
        let succeeded = began && stop != Stops::Fails(name) && stop != Stops::Hangs(name);
        let closes = calls
            .iter()
            .filter(|(method, called)| *called == name && part_of(kind, method) == Part::Closes)
            .count();
        let expected = if kind == "Exporter" {
            1
        } else {
            usize::from(began)
        };
        if closes != expected {
            problems.push(format!(
                "{stop:?}: {name} was closed {closes} time(s), {} its opening hook began; \
                 expected {expected}. Calls: {calls:?}",
                if began { "and" } else { "but never" }
            ));
        }
        if succeeded {
            continue;
        }
        // Each hook once, however many times it was given.
        let given: std::collections::BTreeSet<&str> = calls
            .iter()
            .filter(|(_, called)| *called == name)
            .map(|(method, _)| *method)
            .collect();
        for method in given {
            let allowed = match part_of(kind, method) {
                Part::Closes => true,
                Part::Opens | Part::Abandons => began,
                Part::Works | Part::NotAHook(_) => false,
            };
            if !allowed {
                problems.push(format!(
                    "{stop:?}: {name} was given `{kind}::{method}`, and its open {}. No hook but \
                     its close may reach a plug-in whose open did not succeed. Calls: {calls:?}",
                    if began {
                        "did not succeed"
                    } else {
                        "never began"
                    }
                ));
            }
        }
    }
    let undelivered = match report.stats.get("engine/signals_undelivered") {
        Some(scratchy::stats::StatValue::Int(count)) => *count,
        _ => 0,
    };
    if stop == Stops::Nowhere && undelivered == 0 {
        let mut told = all
            .told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        told.sort();
        let expected = [
            ("extension one", "extension one"),
            ("extension one", "extension two"),
            ("extension two", "extension one"),
            ("extension two", "extension two"),
        ]
        .map(|(to, from)| (to, from.to_owned()));
        if told != expected {
            problems.push(format!(
                "{stop:?}: every extension opened, so each must be given the signal each one \
                 emitted from its `open`, its own included, once. Given, as (extension, \
                 emitter): {told:?}"
            ));
        }
    }
    problems
}

/// Every `fn` of the definition of `name`, a trait, in the crate's source,
/// with the file it is in.
fn trait_methods(sources: &[source::Source], name: &str) -> anyhow::Result<(String, Vec<String>)> {
    for file in sources {
        let tokens = &file.tokens;
        let Some(start) = (0..tokens.len()).find(|&at| {
            tokens[at].is("trait")
                && source::is_at(tokens, at + 1, name)
                && (source::is_at(tokens, at + 2, ":") || source::is_at(tokens, at + 2, "{"))
        }) else {
            continue;
        };
        let methods = (start..source::end_of_item(tokens, start))
            .filter(|&at| tokens[at].is("fn"))
            .filter_map(|at| tokens.get(at + 1).and_then(source::Token::word))
            .map(ToOwned::to_owned)
            .collect();
        return Ok((file.path.clone(), methods));
    }
    anyhow::bail!("no `trait {name}` in crawl/src any more")
}

/// The fields of `struct name { .. }` in `tokens`.
fn struct_fields(tokens: &[source::Token], name: &str) -> Option<Vec<String>> {
    let start = (0..tokens.len())
        .find(|&at| tokens[at].is("struct") && source::is_at(tokens, at + 1, name))?;
    let open = (start..tokens.len()).find(|&at| tokens[at].is("{"))?;
    let end = source::closing(tokens, open);
    let mut depth = 0_usize;
    let mut fields = Vec::new();
    for at in open..end {
        let token = &tokens[at];
        if token.is("(") || token.is("[") || token.is("{") || token.is("<") {
            depth += 1;
        } else if token.is(")") || token.is("]") || token.is("}") || token.is(">") {
            depth = depth.saturating_sub(1);
        } else if depth == 1
            && let Some(word) = token.word()
            && source::is_at(tokens, at + 1, ":")
            && !source::is_at(tokens, at + 2, ":")
            && !tokens[at - 1].is(":")
        {
            fields.push(word.to_owned());
        }
    }
    Some(fields)
}

/// The `fn`s of each `impl <trait> for <type>` in `tokens`, by trait, for
/// the types in `types`.
fn impl_methods(
    tokens: &[source::Token],
    types: &[&str],
) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut found: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for at in 1..tokens.len() {
        if !tokens[at].is("for")
            || !types.iter().any(|name| source::is_at(tokens, at + 1, name))
            || !source::is_at(tokens, at + 2, "{")
        {
            continue;
        }
        // `impl Spider for Lifecycle` or `impl scratchy::extension::Extension
        // for Lifecycle`: the trait is the word just before `for`, and the
        // item is an `impl` whose `impl` keyword comes before it.
        let Some(trait_name) = tokens[at - 1].word() else {
            continue;
        };
        let body = at + 2;
        let methods = (body..source::closing(tokens, body))
            .filter(|&index| tokens[index].is("fn"))
            .filter_map(|index| tokens.get(index + 1).and_then(source::Token::word))
            .map(ToOwned::to_owned);
        found
            .entry(trait_name.to_owned())
            .or_default()
            .extend(methods);
    }
    found
}

/// Proves every kind of plug-in the engine opens is in the lifecycle crawl,
/// with a row in `HOOKS` for every method of its trait, implemented by that
/// crawl's plug-in so that its calls are recorded.
///
/// `a_crawl_closes_exactly_the_plug_ins_it_began_to_open` can only see a
/// hook it records. A hook added to a trait with a default body would be
/// called on a plug-in that did not open, and that test would pass. A field
/// added to `CrawlContext` holding a new kind of plug-in with an `open` would
/// not be in its crawl at all. Both fail here until they have a row.
///
/// What it reads: the fields of `CrawlContext` in `context.rs`, the trait
/// definitions in `crawl/src`, and the `impl`s for `Lifecycle` and
/// `LifecycleQueue` in this file. What it cannot see: a plug-in reached by
/// some route other than a `CrawlContext` field, and a trait's method
/// inherited from a supertrait.
#[test]
fn every_plug_in_the_engine_opens_has_a_row_for_every_hook() -> anyhow::Result<()> {
    let sources = source::sources()?;
    let context = source::find_source(&sources, "context.rs").map_err(anyhow::Error::msg)?;
    let fields = struct_fields(&context.tokens, "CrawlContext")
        .ok_or_else(|| anyhow::anyhow!("context.rs has no `struct CrawlContext` any more"))?;
    anyhow::ensure!(
        !fields.is_empty(),
        "no field of `CrawlContext` was found, so this test is not reading it right"
    );
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/crawl.rs"),
    )?;
    let tokens = source::tokens(&text)?;
    let implemented = impl_methods(&tokens, &["Lifecycle", "LifecycleQueue"]);
    let mut problems = Vec::new();
    for field in &fields {
        if !CONTEXT.iter().any(|(name, _)| name == field) {
            problems.push(format!(
                "`CrawlContext::{field}` has no row in CONTEXT: say whether it holds plug-ins the \
                 engine opens, and if so add their trait's hooks to HOOKS and a plug-in of it to \
                 the lifecycle crawl"
            ));
        }
    }
    for (name, holds) in CONTEXT {
        if !fields.iter().any(|field| field == name) {
            problems.push(format!(
                "CONTEXT has `{name}`, which `CrawlContext` no longer has"
            ));
        }
        match holds {
            Holds::NoPlugIn => {}
            Holds::NeverOpened(kind) => {
                let (file, methods) = trait_methods(&sources, kind)?;
                for method in methods {
                    if matches!(method.as_str(), "open" | "opened" | "close" | "closed") {
                        problems.push(format!(
                            "`{kind}` in crawl/src/{file} has `fn {method}` now, so the \
                             engine opens or closes it: make `{name}` Holds::Opened in CONTEXT, \
                             give `{kind}` its rows in HOOKS and a plug-in in the lifecycle crawl"
                        ));
                    }
                }
            }
            Holds::Opened(kind) => {
                if !LIFECYCLE.iter().any(|(_, registered)| registered == kind) {
                    problems.push(format!(
                        "no plug-in of the lifecycle crawl is registered as `{kind}`"
                    ));
                }
                let (file, methods) = trait_methods(&sources, kind)?;
                for method in &methods {
                    if !HOOKS
                        .iter()
                        .any(|(trait_name, name, _)| trait_name == kind && name == method)
                    {
                        problems.push(format!(
                            "`{kind}::{method}` in crawl/src/{file} has no row in HOOKS: say \
                             what it is, and record it in the lifecycle crawl's `impl {kind}`"
                        ));
                    }
                }
                let own = implemented.get(*kind).cloned().unwrap_or_default();
                for (trait_name, method, part) in HOOKS {
                    if trait_name != kind {
                        continue;
                    }
                    if !methods.iter().any(|name| name == method) {
                        problems.push(format!(
                            "HOOKS has `{kind}::{method}`, which the trait no longer has"
                        ));
                    }
                    if !matches!(part, Part::NotAHook(_)) && !own.iter().any(|name| name == method)
                    {
                        problems.push(format!(
                            "the lifecycle crawl's `impl {kind}` does not implement `{method}`, \
                             so a call to it is not recorded and cannot be seen reaching a \
                             plug-in that did not open"
                        ));
                    }
                }
            }
        }
    }
    for (trait_name, _, _) in HOOKS {
        if !CONTEXT
            .iter()
            .any(|(_, holds)| matches!(holds, Holds::Opened(kind) if kind == trait_name))
        {
            problems.push(format!(
                "HOOKS has rows for `{trait_name}`, which no CONTEXT row says the engine opens"
            ));
        }
    }
    anyhow::ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Stores `text` at `key` in an in-memory object store.
#[cfg(feature = "gcs")]
async fn put_object(store: &object_store::memory::InMemory, key: &str, text: &str) -> Result<()> {
    use object_store::ObjectStoreExt as _;
    store
        .put(
            &object_store::path::Path::from(key),
            object_store::PutPayload::from(text.to_owned()),
        )
        .await
        .map(|_| ())
        .map_err(|err| Error::other(err.to_string()))
}

/// The object at `key` as text, or `None` if there is none.
#[cfg(feature = "gcs")]
async fn object_text(store: &object_store::memory::InMemory, key: &str) -> Result<Option<String>> {
    use object_store::ObjectStoreExt as _;
    match store.get(&object_store::path::Path::from(key)).await {
        Ok(found) => {
            let bytes = found
                .bytes()
                .await
                .map_err(|err| Error::other(err.to_string()))?;
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        }
        Err(object_store::Error::NotFound { .. }) => Ok(None),
        Err(err) => Err(Error::other(err.to_string())),
    }
}

/// A JSON Lines feed of `key` in `store`.
#[cfg(feature = "gcs")]
fn bucket_feed(
    store: &Arc<object_store::memory::InMemory>,
    key: &str,
) -> Result<scratchy::export::FeedExporter> {
    Ok(scratchy::export::FeedExporter::new(
        scratchy::export::JsonLinesFormat::new(),
        // The type is named on `clone` so the copy is an `Arc<InMemory>`,
        // which the call then turns into the `Arc<dyn ObjectStore>` it takes.
        // Left to inference, `Arc::clone` would be asked for the `dyn` type
        // directly, and an `Arc<InMemory>` is not one.
        scratchy::export::GcsStorage::with_store(
            Arc::<object_store::memory::InMemory>::clone(store),
            key,
        )?,
    ))
}

/// Proves a crawl that never started leaves the object its bucket feed
/// would have replaced exactly as it was.
///
/// This is the defect as it was found. The bucket holds yesterday's
/// `daily.jsonl`; today's crawl has a feed on that key and then an exporter
/// that cannot connect. The crawl failed with `cannot connect` and fetched no
/// page, yet every exporter was closed as if it had run, and the bucket feed
/// committed its empty buffer: `daily.jsonl` became an empty object. Its own
/// documentation says an existing object keeps its old contents.
#[cfg(feature = "gcs")]
#[tokio::test]
async fn a_crawl_that_fails_to_open_leaves_the_bucket_object_as_it_was() -> Result<()> {
    let server = MockSite::start().await;
    let store = Arc::new(object_store::memory::InMemory::new());
    put_object(&store, "daily.jsonl", "{\"old\":1}\n").await?;

    crawl_that_never_starts(&server, bucket_feed(&store, "daily.jsonl")?).await?;

    assert_eq!(
        object_text(&store, "daily.jsonl").await?.as_deref(),
        Some("{\"old\":1}\n"),
        "a crawl that never started must not replace the object with an empty one"
    );
    Ok(())
}

/// Proves a crawl that ran and found nothing still commits an empty object,
/// as it leaves an empty file, so the fix above does not over-reach.
#[cfg(feature = "gcs")]
#[tokio::test]
async fn a_crawl_that_ran_and_found_nothing_still_commits_an_empty_object() -> Result<()> {
    let server = MockSite::start().await;
    let store = Arc::new(object_store::memory::InMemory::new());
    put_object(&store, "daily.jsonl", "{\"old\":1}\n").await?;

    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .exporter(bucket_feed(&store, "daily.jsonl")?)
        .build()?
        .run()
        .await?;

    assert!(
        matches!(report.reason, CloseReason::Finished),
        "the crawl must have run to the end: {}",
        report.reason
    );
    assert!(
        !server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "the crawl must have fetched its start page, or it did not run"
    );
    assert_eq!(
        object_text(&store, "daily.jsonl").await?.as_deref(),
        Some(""),
        "a crawl that ran and found nothing must commit an empty object, as it leaves an empty file"
    );
    Ok(())
}

/// Records the URL of every `RequestDropped` it is told of.
struct DropWatcher(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Extension for DropWatcher {
    fn name(&self) -> &str {
        "drop-watcher"
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        if let Signal::RequestDropped { url, .. } = signal {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(url.path().to_owned());
        }
        Ok(())
    }
}

/// Proves `Signal::RequestDropped` says what it is sent for: a request a
/// downloader middleware dropped, and not one a spider middleware dropped,
/// which only its own counter records.
///
/// The rustdoc on the variant said "a request was dropped by a middleware",
/// so an extension written from it to count every request the crawl left out
/// missed every offsite, depth and URL-length drop with no sign of it, as
/// `examples/extension_signals.rs` did. Measured: a page linking to a page
/// `robots.txt` forbids and to another host told the extension of the first
/// only, while the report counted both. The behaviour is the one the user
/// guide and Scrapy describe, so the documentation was what was wrong, and this
/// test holds the two together: the signal and the counters as the crawl sends
/// them, and the variant's documentation saying so.
#[tokio::test]
async fn request_dropped_is_sent_for_a_downloader_middlewares_drop_only() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /private\n"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<title>Home</title><a href="/a">a</a>
               <a href="/private">private</a><a href="http://offsite.invalid/">elsewhere</a>"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .respond_with(html("<title>A</title>"))
        .mount(&server)
        .await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .extension(DropWatcher(Arc::clone(&seen)))
        .build()?
        .run()
        .await?;

    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        seen,
        ["/private"],
        "only the request a downloader middleware dropped sends RequestDropped"
    );
    let one = scratchy::stats::StatValue::Int(1);
    assert_eq!(
        report.stats.get("downloader/request_dropped"),
        Some(&one),
        "the signal and its counter agree: {:?}",
        report.stats
    );
    assert_eq!(
        report.stats.get("offsite/filtered"),
        Some(&one),
        "the offsite drop is counted by its middleware, with no signal: {:?}",
        report.stats
    );

    // The variant's documentation, as `cargo doc` shows it to an extension
    // author: the comment lines directly above `RequestDropped {`.
    let source = include_str!("../../src/signals.rs");
    let variant = source
        .find("    RequestDropped {")
        .ok_or_else(|| Error::other("signals.rs no longer declares RequestDropped"))?;
    let documentation: Vec<&str> = source[..variant]
        .lines()
        .rev()
        .take_while(|line| line.trim_start().starts_with("///"))
        .collect();
    let documentation = documentation
        .into_iter()
        .rev()
        .map(|line| line.trim_start().trim_start_matches("///").trim())
        .collect::<Vec<_>>()
        .join(" ");
    for needed in [
        "downloader middleware",
        "spider middleware",
        "offsite/filtered",
    ] {
        assert!(
            documentation.contains(needed),
            "the documentation of Signal::RequestDropped must say which middlewares send it and \
             where the other drops are counted, but it does not mention `{needed}`: \
             {documentation}"
        );
    }
    Ok(())
}

/// A spider that asks for nothing, so a crawl of it opens, finds nothing to
/// do and closes without touching the network.
///
/// That is what lets the extension tests below run on paused time: with
/// nothing but timers to wait on, tokio moves the clock straight to the next
/// one, so a limit of seconds is reached at once and measured exactly.
struct NothingToDo;

#[async_trait]
impl Spider for NothingToDo {
    fn name(&self) -> &str {
        "nothing-to-do"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(Vec::new())
    }

    async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
        Ok(Vec::new())
    }
}

/// How an `Awkward` extension misbehaves.
#[derive(Clone, Copy)]
enum Awkwardness {
    /// Emits `burst` custom signals when it opens, and sleeps `per_signal`
    /// over every signal it is given, the way a webhook or a log shipper is
    /// slow.
    Slow {
        /// How many signals to emit at open.
        burst: usize,
        /// How long each signal takes.
        per_signal: std::time::Duration,
    },
    /// Never returns from `EngineStopped`, like a request with no timeout.
    HangsOnEngineStopped,
    /// Never returns from `close`.
    HangsOnClose,
}

/// An extension that is slow or hangs, and records what it got through.
struct Awkward {
    /// What it does.
    how: Awkwardness,
    /// Signals whose `on_signal` ran to the end.
    finished: Arc<std::sync::atomic::AtomicUsize>,
    /// Told when the extension starts to hang, so a test can act then.
    hanging: Arc<tokio::sync::Notify>,
}

impl Awkward {
    /// An extension behaving as `how`, with fresh counters.
    fn new(how: Awkwardness) -> Self {
        Self {
            how,
            finished: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            hanging: Arc::new(tokio::sync::Notify::new()),
        }
    }
}

#[async_trait]
impl Extension for Awkward {
    fn name(&self) -> &str {
        "awkward"
    }

    async fn open(&self, context: &scratchy::context::CrawlContext) -> Result<()> {
        if let Awkwardness::Slow { burst, .. } = self.how {
            for n in 0..burst {
                context.emit(Signal::Custom {
                    name: "burst".to_owned(),
                    payload: serde_json::json!(n),
                });
            }
        }
        Ok(())
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        match self.how {
            Awkwardness::Slow { per_signal, .. } => tokio::time::sleep(per_signal).await,
            Awkwardness::HangsOnEngineStopped if matches!(signal, Signal::EngineStopped { .. }) => {
                // `notify_one` keeps a permit when nobody waits yet, so a test
                // that starts waiting later still hears of it.
                self.hanging.notify_one();
                std::future::pending::<()>().await;
            }
            _ => {}
        }
        self.finished
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        if matches!(self.how, Awkwardness::HangsOnClose) {
            self.hanging.notify_one();
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}

/// An integer statistic from a report, `0` when the crawl never wrote it.
fn int_stat(report: &scratchy::engine::CrawlReport, key: &str) -> i64 {
    match report.stats.get(key) {
        Some(scratchy::stats::StatValue::Int(value)) => *value,
        _ => 0,
    }
}

/// Runs `crawler` to the end, failing rather than waiting for ever, and says
/// how long `run` took on the test's clock.
async fn run_bounded(
    crawler: Crawler,
) -> Result<(scratchy::engine::CrawlReport, std::time::Duration)> {
    let started = tokio::time::Instant::now();
    let report = tokio::time::timeout(std::time::Duration::from_hours(1), crawler.run())
        .await
        .map_err(|_| Error::other("run() had not returned an hour after the crawl started"))??;
    Ok((report, started.elapsed()))
}

/// Proves a slow extension holds `run` for no longer than the drain limit
/// once the crawl has closed, and that every signal it was not given is
/// counted.
///
/// `run` used to wait for every queued signal to reach every extension, with
/// no limit. Measured: an extension taking 20 ms per signal on a 151-page crawl
/// whose report said 47 ms held `run` for 13 seconds. Here the burst of 1,000
/// signals would take 20 seconds.
#[tokio::test(start_paused = true)]
async fn a_slow_extension_holds_run_no_longer_than_the_drain_limit() -> Result<()> {
    let extension = Awkward::new(Awkwardness::Slow {
        burst: 1000,
        per_signal: std::time::Duration::from_millis(20),
    });
    let finished = Arc::clone(&extension.finished);
    let crawler = Crawler::builder(NothingToDo)
        .settings(settings())
        .extension(extension)
        .build()?;
    // A second subscriber keeps every signal the dispatcher is sent, which is
    // how the test knows the total.
    let mut everything = crawler.context().signals.subscribe();

    let (report, waited) = run_bounded(crawler).await?;

    let limit = scratchy::engine::SIGNAL_DRAIN_LIMIT;
    assert!(
        waited < limit + std::time::Duration::from_secs(1),
        "run() returned {waited:?} after starting a crawl with nothing to do; a slow extension \
         must not hold it past the drain limit of {limit:?}"
    );
    assert!(
        waited >= limit,
        "run() returned after {waited:?}, before the drain limit of {limit:?}: the extension was \
         not given the time it is promised"
    );
    let mut emitted = 0_i64;
    while everything.try_recv().is_ok() {
        emitted += 1;
    }
    let finished = i64::try_from(finished.load(std::sync::atomic::Ordering::SeqCst)).unwrap_or(-1);
    let undelivered = int_stat(&report, "engine/signals_undelivered");
    assert!(
        undelivered > 0,
        "the signals the extension was not given must be counted: {:?}",
        report.stats
    );
    assert_eq!(
        finished + undelivered,
        emitted,
        "every signal is either delivered or counted as undelivered: {finished} delivered, \
         {undelivered} undelivered, {emitted} emitted"
    );
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "giving up on an extension does not change how the crawl ended: {}",
        report.reason
    );
    Ok(())
}

/// Proves an extension that never returns from `EngineStopped` no longer
/// keeps `run` from returning, and that the signal it hung on is counted.
///
/// Measured before: both pages scraped, and `run` still had not returned five
/// seconds after the crawl's token was cancelled. `gns` printed no report and
/// a second Ctrl-C ended a finished crawl with exit status 130.
#[tokio::test(start_paused = true)]
async fn an_extension_that_hangs_on_a_signal_does_not_keep_run_from_returning() -> Result<()> {
    let crawler = Crawler::builder(NothingToDo)
        .settings(settings())
        .extension(Awkward::new(Awkwardness::HangsOnEngineStopped))
        .build()?;

    let (report, waited) = run_bounded(crawler).await?;

    let limit = scratchy::engine::SIGNAL_DRAIN_LIMIT;
    assert!(
        waited < limit + std::time::Duration::from_secs(1),
        "run() returned only after {waited:?}; the drain limit is {limit:?}"
    );
    assert_eq!(
        int_stat(&report, "engine/signals_undelivered"),
        1,
        "EngineStopped, which the extension hung on, was not given to every extension: {:?}",
        report.stats
    );
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "the crawl finished: {}",
        report.reason
    );
    Ok(())
}

/// Proves cancelling the crawl's token while `run` waits for a hung extension
/// ends the wait at once, rather than doing nothing.
///
/// The engine cancels its own token when the crawl loop ends, so a cancel
/// from the owner could not be seen at this point. The owner's token is now
/// the parent of the engine's.
#[tokio::test(start_paused = true)]
async fn cancelling_ends_the_wait_for_a_hung_extension_at_once() -> Result<()> {
    let extension = Awkward::new(Awkwardness::HangsOnEngineStopped);
    let hanging = Arc::clone(&extension.hanging);
    let crawler = Crawler::builder(NothingToDo)
        .settings(settings())
        .extension(extension)
        .build()?;
    let cancel = crawler.cancellation_token();
    let run = tokio::spawn(crawler.run());

    hanging.notified().await;
    let cancelled_at = tokio::time::Instant::now();
    cancel.cancel();
    let report = tokio::time::timeout(std::time::Duration::from_hours(1), run)
        .await
        .map_err(|_| Error::other("run() had not returned an hour after the cancel"))?
        .map_err(|err| Error::other(format!("the crawl task failed: {err}")))??;
    let after = cancelled_at.elapsed();

    assert!(
        after < std::time::Duration::from_secs(1),
        "run() returned {after:?} after the cancel; a cancel must end the wait at once"
    );
    assert_eq!(
        int_stat(&report, "engine/signals_undelivered"),
        1,
        "the signal given up on is counted: {:?}",
        report.stats
    );
    Ok(())
}

/// Proves an extension whose `close` never returns holds `run` for no longer
/// than the close limit.
///
/// `close` was awaited inline with no limit, after the signals, so a hung
/// `close` kept `run` from returning just as a hung `on_signal` did.
#[tokio::test(start_paused = true)]
async fn an_extension_whose_close_hangs_does_not_keep_run_from_returning() -> Result<()> {
    let crawler = Crawler::builder(NothingToDo)
        .settings(settings())
        .extension(Awkward::new(Awkwardness::HangsOnClose))
        .build()?;

    let (report, waited) = run_bounded(crawler).await?;

    let limit = scratchy::engine::EXTENSION_CLOSE_LIMIT;
    assert!(
        waited < limit + std::time::Duration::from_secs(1),
        "run() returned only after {waited:?}; the close limit is {limit:?}"
    );
    assert!(
        matches!(report.reason, CloseReason::Finished),
        "the crawl finished: {}",
        report.reason
    );
    assert_eq!(
        int_stat(&report, "engine/signals_undelivered"),
        0,
        "every signal was delivered; only close hung: {:?}",
        report.stats
    );
    Ok(())
}

/// A queue that says it persists, over one that does not, recording every
/// enqueue and acknowledgement in a log it shares with the test's exporter.
///
/// `persistent` is what makes the engine treat an acknowledgement as the
/// deletion of the page's row, as `SqliteScheduler` on disk does.
struct PersistentRecorder {
    inner: scratchy::scheduler::MemoryScheduler,
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Scheduler for PersistentRecorder {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("enqueue {}", request.url.path()));
        self.inner.enqueue(request).await
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn ack(&self, request: &Request) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("ack {}", request.url.path()));
        Ok(())
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
    fn persistent(&self) -> bool {
        true
    }
    async fn ack_deferred(&self, request: &Request) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("deferred {}", request.url.path()));
        Ok(())
    }
    /// Records the call and how many it acknowledges, then each as `ack`
    /// does, so a test reading `ack <path>` sees every acknowledgement.
    async fn ack_many(&self, requests: &[Request]) -> Result<Vec<scratchy::scheduler::AckOutcome>> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("ack_many {}", requests.len()));
        let mut outcomes = Vec::new();
        for request in requests {
            self.ack(request).await?;
            outcomes.push(scratchy::scheduler::AckOutcome::Forgotten);
        }
        Ok(outcomes)
    }
}

/// A sink that takes every write into memory and fails every flush and the
/// shutdown, the way a full disk refuses the buffer an exporter hands it.
struct FullDisk;

impl tokio::io::AsyncWrite for FullDisk {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("no space left on device")))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("no space left on device")))
    }
}

impl scratchy::export::ByteSink for FullDisk {}

/// A storage whose document is a regular file on a full disk: it buffers, and
/// nothing it buffers ever reaches the disk.
struct FullDiskStorage;

#[async_trait]
impl scratchy::export::Storage for FullDiskStorage {
    fn name(&self) -> &str {
        "full-disk"
    }

    async fn open(&self) -> Result<scratchy::export::Opened> {
        Ok(scratchy::export::Opened {
            sink: Box::new(FullDisk),
            existing: None,
            stream: false,
        })
    }
}

/// Proves a persistent crawl does not acknowledge a page whose items were
/// accepted into a buffer that never reached the disk, and tells the
/// scheduler the page is settled all the same (`ack_deferred`).
///
/// The engine acknowledged a page as soon as every exporter had accepted its
/// items, which for a regular file means buffered until close. When the flush
/// at close then failed, the crawl failed, but every page whose items had
/// been in that buffer was already acknowledged, so a persistent queue had
/// deleted their rows and a crawl resumed once the disk was cleared finished
/// without their items. Now the exporters are flushed before a page is
/// acknowledged, and a page whose items could not be made durable waits for a
/// clean close, which a full disk never gives.
#[tokio::test]
async fn a_page_whose_items_never_reached_the_disk_is_not_acknowledged() -> Result<()> {
    let server = items_site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let report = Crawler::builder(ItemsPage {
        url: server.uri(),
        items: vec![serde_json::json!({ "n": 1 }), serde_json::json!({ "n": 2 })],
    })
    .settings(delivery_settings())
    .scheduler(Arc::new(PersistentRecorder {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        calls: Arc::clone(&calls),
    }))
    .exporter(scratchy::export::FeedExporter::new(
        scratchy::export::JsonLinesFormat::new(),
        FullDiskStorage,
    ))
    .build()?
    .run()
    .await?;

    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        calls.iter().any(|call| call == "enqueue /items"),
        "the item page must have been reached for this to prove anything: {calls:?}"
    );
    assert!(
        !calls.iter().any(|call| call == "ack /items"),
        "a page whose items never reached the disk must stay claimed for a resumed crawl, but it \
         was acknowledged: {calls:?}"
    );
    assert!(
        calls.iter().any(|call| call == "deferred /items"),
        "the scheduler is told the page is settled though its acknowledgement waits, so it \
         gives back what it holds for it: {calls:?}"
    );
    assert!(
        matches!(report.reason, CloseReason::Error(_)),
        "output that never reached the disk fails the crawl: {}",
        report.reason
    );
    Ok(())
}

/// A queue that persists, and whose every acknowledgement arrives after the
/// claim lapsed and another holder was handed the row, as `SqliteScheduler`
/// answers then.
struct LostEveryClaim {
    inner: scratchy::scheduler::MemoryScheduler,
}

#[async_trait]
impl Scheduler for LostEveryClaim {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn ack_outcome(&self, _request: &Request) -> Result<scratchy::scheduler::AckOutcome> {
        Ok(scratchy::scheduler::AckOutcome::NotHeld)
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
    fn persistent(&self) -> bool {
        true
    }
}

/// Proves an acknowledgement for a request the scheduler no longer held is
/// counted in `scheduler/acks_not_held`, once per page.
///
/// `Scheduler::ack` answered `Ok(())` whether or not it deleted anything, so
/// a page acknowledged after another holder was handed it counted as settled,
/// and nothing in the report showed that it was fetched twice.
#[tokio::test]
async fn an_acknowledgement_for_a_request_no_longer_held_is_counted() -> Result<()> {
    let server = items_site().await;
    let report = Crawler::builder(ItemsPage {
        url: server.uri(),
        items: vec![serde_json::json!({ "n": 1 })],
    })
    .settings(delivery_settings())
    .scheduler(Arc::new(LostEveryClaim {
        inner: scratchy::scheduler::MemoryScheduler::new(),
    }))
    .build()?
    .run()
    .await?;
    assert_eq!(
        report.reason,
        CloseReason::Finished,
        "a page fetched twice is counted, not a failure"
    );
    assert_eq!(
        int_stat(&report, "scheduler/acks_not_held"),
        2,
        "both pages, `/` and `/items`, were acknowledged after their claims lapsed"
    );
    Ok(())
}

/// An exporter that keeps everything it accepts until it closes, like an
/// upload committed at the end, and records its close in the queue's log.
struct CommitsAtClose {
    /// Whether committing at close fails.
    fails: bool,
    /// The log shared with `PersistentRecorder`.
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Exporter for CommitsAtClose {
    fn name(&self) -> &str {
        "commits-at-close"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Ok(scratchy::export::Durability::AtClose)
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("close exporter".to_owned());
        if self.fails {
            return Err(Error::other("the commit was refused"));
        }
        Ok(())
    }
}

/// Proves a page whose items an exporter publishes only at close is
/// acknowledged after that exporter has closed successfully, and not at all
/// when its close fails.
///
/// A killed crawl loses everything such an exporter accepted, so a page
/// acknowledged before the close would be missing from the output of the
/// crawl that resumes, and one acknowledged before a close that failed would
/// be missing for good.
#[tokio::test]
async fn a_page_whose_items_persist_at_close_is_acknowledged_after_a_clean_close() -> Result<()> {
    for fails in [false, true] {
        let server = items_site().await;
        let calls = Arc::new(Mutex::new(Vec::new()));
        Crawler::builder(ItemsPage {
            url: server.uri(),
            items: vec![serde_json::json!({ "n": 1 })],
        })
        .settings(delivery_settings())
        .scheduler(Arc::new(PersistentRecorder {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: Arc::clone(&calls),
        }))
        .exporter(CommitsAtClose {
            fails,
            calls: Arc::clone(&calls),
        })
        .build()?
        .run()
        .await?;

        let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let acked = calls.iter().position(|call| call == "ack /items");
        let closed = calls.iter().position(|call| call == "close exporter");
        if fails {
            assert_eq!(
                acked, None,
                "a page whose items a failed close never published must stay claimed: {calls:?}"
            );
        } else {
            assert!(
                matches!((acked, closed), (Some(acked), Some(closed)) if acked > closed),
                "a page whose items are published at close is acknowledged after the close, and \
                 only then: {calls:?}"
            );
        }
    }
    Ok(())
}

/// A spider whose first three start pages, `/a`, `/b` and `/c`, yield one
/// item each, so each of them is flushed, and whose last, `/d`, yields
/// nothing and answers slowly, so the crawl is still running when the
/// batch of the first three lands.
struct ThreeItemPages {
    /// The site's base URL.
    url: String,
}

#[async_trait]
impl Spider for ThreeItemPages {
    fn name(&self) -> &str {
        "three-item-pages"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        ["a", "b", "c", "d"]
            .iter()
            .map(|page| Request::get(&format!("{}/{page}", self.url)))
            .collect()
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        if response.url.path() == "/d" {
            return Ok(Vec::new());
        }
        Ok(vec![Output::item(&serde_json::json!({
            "page": response.url.path()
        }))?])
    }
}

/// The site `ThreeItemPages` crawls.
async fn three_item_pages_site() -> MockSite {
    let server = MockSite::start().await;
    for page in ["/a", "/b", "/c"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/d"))
        .respond_with(html("<title>page</title>").set_delay(std::time::Duration::from_millis(500)))
        .mount(&server)
        .await;
    server
}

/// An exporter that gathers every page's items in one batch: each flush
/// answers `Pending` of it, and the third settles it, landing it when
/// `lands` and dropping its lander otherwise, before it answers. It records
/// its close in the queue's log.
struct OneBatch {
    /// Whether the batch is written.
    lands: bool,
    /// The batch's lander, until it is settled.
    lander: Mutex<Option<scratchy::export::Lander>>,
    /// How many flushes have come.
    flushes: Mutex<usize>,
    /// The log shared with `PersistentRecorder`.
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Exporter for OneBatch {
    fn name(&self) -> &str {
        "one-batch"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        let mut lander = self.lander.lock().unwrap_or_else(PoisonError::into_inner);
        let landing = lander
            .get_or_insert_with(scratchy::export::Lander::new)
            .landing();
        let mut flushes = self.flushes.lock().unwrap_or_else(PoisonError::into_inner);
        *flushes += 1;
        if *flushes == 3
            && let Some(batch) = lander.take()
        {
            if self.lands {
                batch.land(true);
            } else {
                drop(batch);
            }
        }
        Ok(scratchy::export::Durability::Pending(landing))
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("close exporter".to_owned());
        Ok(())
    }
}

/// Proves pages whose items an exporter answered `Pending` for are settled
/// at once (`ack_deferred`) and acknowledged when their batch lands, all of
/// it in one `ack_many`, before the crawl closes; and, when the batch fails,
/// held until the exporters close cleanly, then acknowledged in one call.
///
/// Acknowledging a page before its batch is written would lose its items to
/// a crawl killed in between; acknowledging each page in a call of its own
/// was a store statement a page.
#[tokio::test]
async fn pages_whose_batch_lands_are_acknowledged_together() -> Result<()> {
    for lands in [true, false] {
        let server = three_item_pages_site().await;
        let calls = Arc::new(Mutex::new(Vec::new()));
        Crawler::builder(ThreeItemPages { url: server.uri() })
            .settings(delivery_settings())
            .scheduler(Arc::new(PersistentRecorder {
                inner: scratchy::scheduler::MemoryScheduler::new(),
                calls: Arc::clone(&calls),
            }))
            .exporter(OneBatch {
                lands,
                lander: Mutex::new(None),
                flushes: Mutex::new(0),
                calls: Arc::clone(&calls),
            })
            .build()?
            .run()
            .await?;

        let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let deferred = calls
            .iter()
            .filter(|call| call.starts_with("deferred "))
            .count();
        assert_eq!(
            deferred, 3,
            "every page is settled as it finishes: {calls:?}"
        );
        let batched: Vec<usize> = calls
            .iter()
            .enumerate()
            .filter(|(_, call)| *call == "ack_many 3")
            .map(|(at, _)| at)
            .collect();
        let closed = calls.iter().position(|call| call == "close exporter");
        for page in ["/a", "/b", "/c"] {
            assert!(
                calls.contains(&format!("ack {page}")),
                "{page} is acknowledged (lands: {lands}): {calls:?}"
            );
        }
        match (batched.as_slice(), closed) {
            ([acked], Some(closed)) if lands => assert!(
                *acked < closed,
                "a batch that landed has its pages acknowledged at once, before the close: \
                 {calls:?}"
            ),
            ([acked], Some(closed)) => assert!(
                *acked > closed,
                "the pages of a batch that failed wait for a clean close: {calls:?}"
            ),
            _ => panic!("the three pages are acknowledged in one call (lands: {lands}): {calls:?}"),
        }
    }
    Ok(())
}

/// An exporter whose every flush answers `Pending` of one batch, which
/// the test lands itself through `lander`.
struct LandsWhenTold {
    /// The batch's lander, until the test lands it.
    lander: Arc<Mutex<Option<scratchy::export::Lander>>>,
}

#[async_trait]
impl Exporter for LandsWhenTold {
    fn name(&self) -> &str {
        "lands-when-told"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        let landing = self
            .lander
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(scratchy::export::Lander::new)
            .landing();
        Ok(scratchy::export::Durability::Pending(landing))
    }
}

/// Proves a batch that lands while the crawl is idle has its pages
/// acknowledged then, not at the next page or the close.
///
/// The idle round goes back to asking the queue without reaching the wait
/// that hears a batch land, so a `run_forever` crawl with nothing to fetch
/// kept its pages unacknowledged for as long as it stayed idle, and a
/// queue holding a request back until its host's page was acknowledged
/// never handed it out.
#[tokio::test]
async fn a_batch_that_lands_while_the_crawl_is_idle_is_acknowledged() -> Result<()> {
    let server = three_item_pages_site().await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let lander = Arc::new(Mutex::new(None));
    let crawler = Crawler::builder(ThreeItemPages { url: server.uri() })
        .settings(Settings {
            run_forever: true,
            idle_poll_interval_ms: 20,
            ..delivery_settings()
        })
        .scheduler(Arc::new(PersistentRecorder {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: Arc::clone(&calls),
        }))
        .exporter(LandsWhenTold {
            lander: Arc::clone(&lander),
        })
        .build()?;
    let cancel = crawler.cancellation_token();
    let mut signals = crawler.context().signals.subscribe();
    let run = tokio::spawn(crawler.run());
    within("the crawl to go idle", async {
        while !signals
            .recv()
            .await
            .is_ok_and(|signal| matches!(*signal, Signal::SpiderIdle))
        {}
    })
    .await?;
    let batch = lander.lock().unwrap_or_else(PoisonError::into_inner).take();
    batch
        .ok_or_else(|| Error::other("no page was flushed before the crawl went idle"))?
        .land(true);
    let acknowledged = until("the idle crawl to acknowledge the batch", async || {
        calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|call| call == "ack_many 3")
            .then_some(())
    })
    .await;
    cancel.cancel();
    within("the crawl to stop after cancellation", run)
        .await?
        .map_err(|err| Error::other(err.to_string()))??;
    acknowledged?;
    Ok(())
}

/// An exporter that accepts every item and can make none of them durable
/// before it closes, because its flush fails, as a sink whose server is away
/// does; its close succeeds. It records its close in the queue's log.
struct FlushRefused {
    /// The log shared with `PersistentRecorder`.
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Exporter for FlushRefused {
    fn name(&self) -> &str {
        "flush-refused"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<scratchy::export::Durability> {
        Err(Error::other("the destination is not answering"))
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("close exporter".to_owned());
        Ok(())
    }
}

/// `ItemsPage`, telling the test each time the crawl is idle and asks it for
/// more work.
struct IdlesAfterItems {
    /// The spider whose pages are crawled.
    page: ItemsPage,
    /// Told on every call to `idle`.
    idle: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl Spider for IdlesAfterItems {
    fn name(&self) -> &str {
        self.page.name()
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        self.page.start_requests()
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        self.page.parse(response).await
    }

    async fn idle(&self) -> Result<Vec<Request>> {
        self.idle.notify_one();
        Ok(Vec::new())
    }
}

/// Proves a crawl that runs for ever over a persistent queue ends, with an
/// error naming why, at the first page it would hold for its exporters'
/// close, and that the close then acknowledges that page.
///
/// A page whose items the exporters could not make durable while the crawl
/// ran, because one publishes only at close or because the flush failed, was
/// held in memory until the crawl closed. A `run_forever` crawl never closes on
/// its own, so it kept one more request for every such page for as long as it
/// ran, and nothing refused it. Each crawl here has one such page and nothing
/// to fetch after it, so a crawl that held the page would go idle and stay
/// there; the spider tells the test when the crawl goes idle, and the test
/// cancels it then and fails.
#[tokio::test]
async fn a_crawl_that_runs_for_ever_holds_no_page_for_its_close() -> Result<()> {
    for at_close in [true, false] {
        let label = if at_close {
            "an exporter that publishes at close"
        } else {
            "an exporter whose flush fails"
        };
        let server = items_site().await;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let idle = Arc::new(tokio::sync::Notify::new());
        let builder = Crawler::builder(IdlesAfterItems {
            page: ItemsPage {
                url: server.uri(),
                items: vec![serde_json::json!({ "n": 1 })],
            },
            idle: Arc::clone(&idle),
        })
        .settings(Settings {
            run_forever: true,
            ..delivery_settings()
        })
        .scheduler(Arc::new(PersistentRecorder {
            inner: scratchy::scheduler::MemoryScheduler::new(),
            calls: Arc::clone(&calls),
        }));
        let builder = if at_close {
            builder.exporter(CommitsAtClose {
                fails: false,
                calls: Arc::clone(&calls),
            })
        } else {
            builder.exporter(FlushRefused {
                calls: Arc::clone(&calls),
            })
        };
        let crawler = builder.build()?;
        let cancel = crawler.cancellation_token();
        let mut run = tokio::spawn(crawler.run());
        // `&mut run` polls the handle without giving it up, so it can still be
        // awaited after the other arm wins.
        let finished = tokio::select! {
            biased;
            joined = &mut run => Some(joined),
            () = idle.notified() => None,
        };
        let went_idle = finished.is_none();
        let joined = if let Some(joined) = finished {
            joined
        } else {
            cancel.cancel();
            run.await
        };
        let report = joined.map_err(|err| Error::other(err.to_string()))??;
        assert!(
            !went_idle,
            "{label}: the crawl went idle holding a page for a close a crawl that runs for ever \
             never reaches"
        );
        assert!(
            matches!(&report.reason, CloseReason::Error(reason) if reason.contains("run_forever")),
            "{label}: the crawl must end with an error that says why: {:?}",
            report.reason
        );
        let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let acked = calls.iter().position(|call| call == "ack /items");
        let closed = calls.iter().position(|call| call == "close exporter");
        assert!(
            matches!((acked, closed), (Some(acked), Some(closed)) if acked > closed),
            "{label}: the page is acknowledged once the exporter has closed cleanly: {calls:?}"
        );
    }
    Ok(())
}

/// Proves a page's links are one `RequestsScheduled` signal, not one a
/// link: a home page of 300 links sends one signal holding them all, and
/// a crawl sends no more of them than it parsed pages. A signal a link
/// once outran the bus on a catalogue's pages (`missed=896`).
#[tokio::test]
async fn a_page_s_links_are_one_signal() -> Result<()> {
    let server = MockSite::start().await;
    let links = (0..300)
        .map(|n| format!(r#"<a href="/p{n}">{n}</a>"#))
        .collect::<Vec<_>>()
        .concat();
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(&format!("<title>Home</title>{links}")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(html("<title>Page</title>"))
        .mount(&server)
        .await;
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            signal_buffer: 8192,
            ..settings()
        })
        .build()?;
    let mut signals = crawler.context().signals.subscribe();
    let report = crawler.run().await?;
    let mut offers = Vec::new();
    while let Ok(signal) = signals.try_recv() {
        if let Signal::RequestsScheduled {
            scheduled,
            filtered,
        } = &*signal
        {
            offers.push(scheduled.len() + filtered.len());
        }
    }
    assert!(
        offers.contains(&300),
        "the home page's 300 links in one signal: {offers:?}"
    );
    let parsed = usize::try_from(stat(&report, "response_received_count")).unwrap_or(usize::MAX);
    assert!(
        offers.len() <= parsed + 1,
        "{} offers for {parsed} pages",
        offers.len()
    );
    Ok(())
}
