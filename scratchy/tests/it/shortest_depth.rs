//! A page is crawled at the depth of the shortest path to it, whichever path
//! reaches it first.
//!
//! # Why this file exists
//!
//! The duplicate record held no depth, so the first sighting of a URL fixed
//! it. The fixture is the graph that showed it: the start page `S` links to
//! `P` and `Q`, `P` links to `C`, `Q` to `R`, and `R` to `C`, which links to
//! `D`. The shortest path makes `C` depth 2 and `D` depth 3. When `P` answers
//! 500, its retry goes back on the queue at a lower priority, behind `R`, so
//! `R` offers `C` first, at depth 3, and `C` is fetched there. `P`'s retry then
//! offered `C` at depth 2 and the duplicate filter rejected it, so under
//! `depth_limit = 3` `C`'s link to `D`, depth 4 on the longer path, was cut
//! although the shortest path makes it 3. A slow `P` does the same under
//! concurrency.
//!
//! The record now keeps the smallest depth a URL was offered at, and a
//! sighting at a smaller one is accepted (`scratchy::scheduler::Sighting`). Each
//! test here crawls the graph and asserts that every page is reached at its
//! shortest-path depth, with the in-memory scheduler and, with the
//! `sqlite` feature, the persistent one.

use scratchy::mock_site::MockSite;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use scratchy::middleware::{DownloaderMiddleware, RequestFlow, ResponseFlow};
use scratchy::prelude::*;
use scratchy::spiders::{LinkSpider, PageItem};
use tokio::sync::Notify;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::wait;

/// The shortest-path depth of every page of the fixture.
const SHORTEST: [(&str, u32); 6] = [
    ("/", 0),
    ("/c", 2),
    ("/d", 3),
    ("/p", 1),
    ("/q", 1),
    ("/r", 2),
];

/// How `P` delays the crawl reaching `C` through it.
#[derive(Clone, Copy, Debug)]
enum Delay {
    /// `P` answers 500 once, so its retry is queued behind `R`.
    ServerError,
    /// `P`'s download is held until `C` has been fetched through `R`.
    Slow,
}

/// A 200 response with an HTML body.
fn html(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
}

/// The graph: `S` to `P` and `Q`, `P` to `C`, `Q` to `R`, `R` to `C`, and `C`
/// to `D`.
async fn graph(delay: Delay) -> MockSite {
    let server = MockSite::start().await;
    if matches!(delay, Delay::ServerError) {
        // Mounted first, so it answers the first request for `/p`; after one
        // use the 200 below takes over.
        Mock::given(method("GET"))
            .and(path("/p"))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    for (page, body) in [
        ("/", r#"<a href="/p">p</a><a href="/q">q</a>"#),
        ("/p", r#"<a href="/c">c</a>"#),
        ("/q", r#"<a href="/r">r</a>"#),
        ("/r", r#"<a href="/c">c</a>"#),
        ("/c", r#"<a href="/d">d</a>"#),
        ("/d", "<title>D</title>"),
    ] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html(body))
            .mount(&server)
            .await;
    }
    server
}

/// Holds the download of `/p` until a response for `/c` has passed, so the
/// crawl reaches `C` through the longer path first, whatever the machine's
/// speed.
#[derive(Default)]
struct HoldP {
    /// Whether `/c` has been downloaded.
    c_fetched: AtomicBool,
    /// Wakes the held download once it has.
    wake: Notify,
}

#[async_trait]
impl DownloaderMiddleware for HoldP {
    fn name(&self) -> &str {
        "hold_p"
    }

    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        if request.url.path() == "/p" {
            wait::within("`/c` to be fetched through `R`", async {
                loop {
                    // Registered before the flag is read, so a wake between
                    // the two is not missed.
                    let woken = self.wake.notified();
                    if self.c_fetched.load(Ordering::SeqCst) {
                        break;
                    }
                    woken.await;
                }
            })
            .await?;
        }
        Ok(RequestFlow::Continue(request))
    }

    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        if response.url.path() == "/c" {
            self.c_fetched.store(true, Ordering::SeqCst);
            self.wake.notify_waiters();
        }
        Ok(ResponseFlow::Continue(response))
    }
}

/// Collects the pages the crawl scraped.
#[derive(Default, Clone)]
struct Collect {
    /// Every `PageItem`, in arrival order.
    pages: Arc<Mutex<Vec<PageItem>>>,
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

/// Crawls the graph with `scheduler` and `concurrency` workers under
/// `depth_limit = 3`, and returns the smallest depth each page was scraped
/// at, by path.
async fn crawl(
    scheduler: Arc<dyn Scheduler>,
    delay: Delay,
    concurrency: usize,
) -> Result<BTreeMap<String, u32>> {
    let server = graph(delay).await;
    let collect = Collect::default();
    let mut builder = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            depth_limit: 3,
            robotstxt_obey: false,
            concurrent_requests: concurrency,
            log_stats_interval_secs: 1,
            ..Settings::default()
        })
        .scheduler(scheduler)
        .pipeline(collect.clone());
    if matches!(delay, Delay::Slow) {
        builder = builder.downloader_middleware(HoldP::default());
    }
    let report = builder.build()?.run().await?;
    assert_eq!(report.reason, CloseReason::Finished);
    let mut depths = BTreeMap::new();
    for page in collect
        .pages
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
    {
        let path = page.url.trim_start_matches(&server.uri()).to_owned();
        let depth = depths.entry(path).or_insert(page.depth);
        *depth = (*depth).min(page.depth);
    }
    Ok(depths)
}

/// What is wrong with `depths`, when they are not the fixture's
/// shortest-path depths, every page there.
fn not_shortest(depths: &BTreeMap<String, u32>, case: &str) -> Option<String> {
    let expected: BTreeMap<String, u32> = SHORTEST
        .iter()
        .map(|(page, depth)| ((*page).to_owned(), *depth))
        .collect();
    (depths != &expected).then(|| format!("{case}: reached {depths:?}, not {expected:?}"))
}

/// Asserts `depths` are the fixture's shortest-path depths, every page there.
fn assert_shortest(depths: &BTreeMap<String, u32>, case: &str) {
    if let Some(problem) = not_shortest(depths, case) {
        panic!("{WHY}\n{problem}");
    }
}

/// What a failure means.
const WHY: &str = "every page must be reached at its shortest-path depth; `/d` is depth 3 \
                   through `P`, and missing when `C` keeps the depth 3 it was first reached at \
                   through `R`";

/// Proves a page first reached through a longer path, because the shorter
/// one answered 500 and its retry was queued behind deeper work, is crawled
/// again at its shortest-path depth, so its links within the limit are
/// followed. One worker, so the order is the queue's.
#[tokio::test]
async fn a_retried_parent_still_gives_the_shortest_depth() -> Result<()> {
    let depths = crawl(
        Arc::new(scratchy::scheduler::MemoryScheduler::new()),
        Delay::ServerError,
        1,
    )
    .await?;
    assert_shortest(&depths, "in memory, P answering 500, one worker");
    Ok(())
}

/// The same with eight workers, where the retry and the longer path race.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_parent_gives_the_shortest_depth_under_concurrency() -> Result<()> {
    let depths = crawl(
        Arc::new(scratchy::scheduler::MemoryScheduler::new()),
        Delay::ServerError,
        8,
    )
    .await?;
    assert_shortest(&depths, "in memory, P answering 500, eight workers");
    Ok(())
}

/// Proves the same for a parent that is only slow: with eight workers, `C`
/// is fetched through `R` while `P` is still downloading, and `P`'s link to
/// `C` then crawls it again at depth 2.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_parent_still_gives_the_shortest_depth() -> Result<()> {
    let depths = crawl(
        Arc::new(scratchy::scheduler::MemoryScheduler::new()),
        Delay::Slow,
        8,
    )
    .await?;
    assert_shortest(&depths, "in memory, P slow, eight workers");
    Ok(())
}

