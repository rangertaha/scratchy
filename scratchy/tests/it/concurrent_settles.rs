//! Pages settle concurrently, each in its own order.
//!
//! # Why this file exists
//!
//! The crawl loop settled one page at a time: it awaited a page's enqueue,
//! its exporters' flush and its acknowledgement before it looked at the next
//! finished worker, so a store that took a moment per write held up every
//! page behind it, and an exporter wrote one page's items at a time. Pages
//! now settle concurrently. What must not change is each page's own order:
//! its links stored, then its items made durable, then its row acknowledged,
//! so a crash between any two steps leaves the row claimed with nothing lost
//! and nothing written twice. The test crawls pages whose exporter's first
//! flush waits for a second to begin, which only concurrent settles can
//! satisfy, and checks every page's order and that every item is written
//! once.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use scratchy::export::{Durability, ExportFlow, Exporter};
use scratchy::mock_site::MockSite;
use scratchy::prelude::*;
use tokio::sync::Notify;
use wiremock::matchers::method;
use wiremock::{Mock, ResponseTemplate};

use crate::wait;

/// How many pages under the start page yield an item, and how many settle
/// at once.
const PAGES: usize = 8;

/// The start page links to `/p0` .. `/p{pages - 1}`; each of those yields
/// one item naming it and links to its leaf, `/leafN`, which yields nothing.
struct Pages {
    url: String,
    pages: usize,
}

#[async_trait]
impl Spider for Pages {
    fn name(&self) -> &str {
        "pages"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(&self.url)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        let page = response.url.path().to_owned();
        if page == "/" {
            return (0..self.pages)
                .map(|n| {
                    Ok(Output::request(Request::get(&format!(
                        "{}/p{n}",
                        self.url
                    ))?))
                })
                .collect();
        }
        let Some(n) = page.strip_prefix("/p") else {
            return Ok(Vec::new());
        };
        Ok(vec![
            Output::item(&serde_json::json!({ "page": page }))?,
            Output::request(Request::get(&format!("{}/leaf{n}", self.url))?),
        ])
    }
}

/// A persistent queue in memory that logs each request offered and each
/// acknowledgement in `calls`.
struct Recorder {
    inner: scratchy::scheduler::MemoryScheduler,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Recorder {
    fn log(&self, call: String) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

#[async_trait]
impl Scheduler for Recorder {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.log(format!("enqueue {}", request.url.path()));
        self.inner.enqueue(request).await
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn ack(&self, request: &Request) -> Result<()> {
        self.log(format!("ack {}", request.url.path()));
        Ok(())
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
    fn persistent(&self) -> bool {
        true
    }
}

/// An exporter buffering what it accepts and writing the buffer at each
/// flush, logging `write <page>` per item in `calls`. The first flush waits
/// for a second to begin before it writes, which only a second page settling
/// meanwhile can do; the second notes in `overlapped` that it came.
struct Buffering {
    buffer: Mutex<Vec<String>>,
    /// How many flushes have begun.
    begun: AtomicUsize,
    /// Told by the second flush.
    second: Notify,
    overlapped: Arc<AtomicBool>,
    calls: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Exporter for Buffering {
    fn name(&self) -> &str {
        "buffering"
    }

    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        let page = item
            .get("page")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        self.buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(page);
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        match self.begun.fetch_add(1, Ordering::SeqCst) {
            0 => {
                // A settle awaited before the next page's began would wait
                // here until the deadline, and fail the flush.
                wait::within("a second page's flush to begin", self.second.notified()).await?;
            }
            1 => {
                self.overlapped.store(true, Ordering::SeqCst);
                self.second.notify_one();
            }
            _ => {}
        }
        let batch =
            std::mem::take(&mut *self.buffer.lock().unwrap_or_else(PoisonError::into_inner));
        {
            let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            calls.extend(batch.into_iter().map(|page| format!("write {page}")));
        }
        Ok(Durability::Durable)
    }
}

/// Proves pages settle concurrently and each keeps its order: two flushes
/// were under way at once, every item is written exactly once, and every
/// page's links are offered, then its item written, then the page
/// acknowledged.
#[tokio::test]
async fn pages_settle_concurrently_each_in_its_own_order() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("<title>page</title>", "text/html"))
        .mount(&server)
        .await;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let overlapped = Arc::new(AtomicBool::new(false));
    Crawler::builder(Pages {
        url: server.uri(),
        pages: PAGES,
    })
    .settings(Settings {
        robotstxt_obey: false,
        concurrent_requests: PAGES,
        ..Settings::default()
    })
    .scheduler(Arc::new(Recorder {
        inner: scratchy::scheduler::MemoryScheduler::new(),
        calls: Arc::clone(&calls),
    }))
    .exporter(Buffering {
        buffer: Mutex::new(Vec::new()),
        begun: AtomicUsize::new(0),
        second: Notify::new(),
        overlapped: Arc::clone(&overlapped),
        calls: Arc::clone(&calls),
    })
    .build()?
    .run()
    .await?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        overlapped.load(Ordering::SeqCst),
        "no two pages' flushes were ever under way at once: {calls:?}"
    );
    let first: HashMap<&str, usize> = calls
        .iter()
        .enumerate()
        .rev()
        .map(|(at, call)| (call.as_str(), at))
        .collect();
    for n in 0..PAGES {
        let page = format!("/p{n}");
        let writes = calls
            .iter()
            .filter(|call| **call == format!("write {page}"))
            .count();
        assert_eq!(
            writes, 1,
            "{page}'s item is written exactly once: {calls:?}"
        );
        let at = |call: String| {
            first
                .get(call.as_str())
                .copied()
                .unwrap_or_else(|| panic!("no `{call}`: {calls:?}"))
        };
        let enqueued = at(format!("enqueue /leaf{n}"));
        let written = at(format!("write {page}"));
        let acked = at(format!("ack {page}"));
        assert!(
            enqueued < acked && written < acked,
            "{page}: its link is stored and its item written before it is acknowledged: \
             {calls:?}"
        );
    }
    Ok(())
}

/// How long the stalling store of the test below takes for every call: a
/// sixth of the engine's limit on one call, so sixteen pages waiting their
/// turn one after another add up to well past it.
const STALL: std::time::Duration = std::time::Duration::from_secs(10);

/// A downloader that answers every request at once, with no network, so
/// the crawl below runs on paused time.
struct Canned;

#[async_trait]
impl scratchy::downloader::Downloader for Canned {
    async fn fetch(&self, request: &Request) -> Result<Response> {
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            http::StatusCode::OK,
            http::HeaderMap::new(),
            bytes::Bytes::from_static(b"<html><title>page</title></html>"),
        ))
    }
}

/// A persistent queue in memory that takes [`STALL`] to store each call's
/// requests, as a store under load does.
struct Stalling {
    inner: scratchy::scheduler::MemoryScheduler,
}

#[async_trait]
impl Scheduler for Stalling {
    async fn enqueue(&self, request: Request) -> Result<bool> {
        self.inner.enqueue(request).await
    }
    async fn enqueue_many(&self, requests: Vec<Request>) -> Result<Vec<bool>> {
        tokio::time::sleep(STALL).await;
        self.inner.enqueue_many(requests).await
    }
    async fn next(&self) -> Result<Option<Request>> {
        self.inner.next().await
    }
    async fn len(&self) -> usize {
        self.inner.len().await
    }
    fn persistent(&self) -> bool {
        true
    }
}

/// An exporter that takes [`STALL`] to make what it accepted durable.
struct SlowFlush;

#[async_trait]
impl Exporter for SlowFlush {
    fn name(&self) -> &str {
        "slow-flush"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        Ok(ExportFlow::Written)
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        tokio::time::sleep(STALL).await;
        Ok(Durability::Durable)
    }
}

/// Proves the time a page waits for another page's call to the scheduler
/// does not count against the engine's limit on one call: sixteen pages
/// settling at once over a store taking ten seconds a call wait up to 160
/// seconds for their turn, and the crawl still finishes, gives up on no
/// call, and acknowledges every page. Only the call itself is timed.
#[tokio::test(start_paused = true)]
async fn waiting_for_another_pages_call_does_not_count_against_the_limit() -> Result<()> {
    let report = Crawler::builder(Pages {
        url: "http://stalling.invalid".to_owned(),
        pages: 16,
    })
    .settings(Settings {
        robotstxt_obey: false,
        concurrent_requests: 16,
        ..Settings::default()
    })
    .downloader(Arc::new(Canned))
    .scheduler(Arc::new(Stalling {
        inner: scratchy::scheduler::MemoryScheduler::new(),
    }))
    .exporter(SlowFlush)
    .build()?
    .run()
    .await?;
    let given_up = match report.stats.get("engine/hooks_given_up") {
        Some(scratchy::stats::StatValue::Int(count)) => *count,
        _ => 0,
    };
    assert_eq!(report.reason, CloseReason::Finished, "{report}");
    assert_eq!(given_up, 0, "a call was given up on: {report}");
    let settles = match report.stats.get(scratchy::engine::SETTLES) {
        Some(scratchy::stats::StatValue::Int(count)) => *count,
        _ => 0,
    };
    // The start page, its sixteen pages and their sixteen leaves.
    assert_eq!(settles, 33, "{report}");
    Ok(())
}
