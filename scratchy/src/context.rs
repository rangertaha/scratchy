//! `CrawlContext`: the shared state every part of a running crawl reads.
//!
//! # Why this is its own module
//!
//! The context is the one value that both the assembly layer and the engine
//! need. `crawler.rs` builds it, `engine.rs` runs on it, and `extension.rs`
//! receives it in `Extension::open`. Keeping it in `crawler.rs` meant the
//! engine had to import from the module that calls the engine, an upward
//! dependency that made the layering hard to follow. It lives here instead,
//! below both, so the dependencies all point one way.
//!
//! # What is in it
//!
//! Everything a worker might need while a crawl runs, and nothing that
//! changes after `build()`: the spider, the settings, the statistics
//! collector, the signal bus, the scheduler, the downloader, the three
//! middleware and pipeline chains, the table of origins the crawl signs in
//! to, the exporters, the extensions, and the cancellation token. Each component is an `Arc` so the many tokio worker tasks can
//! share one instance rather than each holding a copy.
//!
//! The whole context is itself wrapped in an `Arc` by `CrawlerBuilder::build`
//! and cloned into every worker, so a clone costs one reference-count bump.
//!
//! # Read next
//!
//! `crawler.rs` for how the context is assembled, and `engine.rs` for the
//! loop that consumes it.

use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use url::Url;

use crate::downloader::Downloader;
use crate::error::Error;
use crate::export::ExporterSet;
use crate::extension::Extension;
use crate::middleware::{
    DownloadObserver, DownloaderMiddlewareChain, SignIns, SpiderMiddlewareChain,
};
use crate::pipeline::PipelineChain;
use crate::request::Request;
use crate::response::Response;
use crate::scheduler::Scheduler;
use crate::settings::Settings;
use crate::shown::shown;
use crate::signals::{Signal, SignalBus};
use crate::spider::Spider;
use crate::stats::Stats;

/// Everything a running crawl shares between its components.
///
/// The engine wraps one of these in an `Arc` and hands a clone of that `Arc`
/// to every worker task. Fields that are themselves `Arc<dyn Trait>` are
/// trait objects: the concrete type (for example `MemoryScheduler`) is
/// erased so the engine does not need to be generic over each component.
///
/// All fields are `pub` so that extensions, which receive `&Arc<CrawlContext>`
/// in their `open` hook, can reach whichever component they need.
pub struct CrawlContext {
    /// The spider being run.
    ///
    /// `dyn Spider` requires `Send + Sync` (part of the trait's bounds), so
    /// sharing it across tasks is safe.
    pub spider: Arc<dyn Spider>,
    /// Crawl configuration.
    ///
    /// Read-only after `build()`; the `Arc` exists so that components built
    /// before the context (the downloader, middlewares) can share it.
    pub settings: Arc<Settings>,
    /// Statistics collector.
    ///
    /// Internally synchronised, so every component increments counters
    /// through a shared `Arc<Stats>` without extra locking.
    pub stats: Arc<Stats>,
    /// Signal bus.
    ///
    /// A tokio broadcast sender; cheap to clone, and every `emit` call is
    /// fanned out to all subscribers (the dispatcher task in `engine.rs`).
    pub signals: SignalBus,
    /// Request queue.
    ///
    /// The engine only ever calls `open`, `enqueue`, `next`, `ack_outcome`,
    /// `unhandled`, `persistent` and `close` on it. A persistent
    /// implementation can survive restarts.
    pub scheduler: Arc<dyn Scheduler>,
    /// Transport.
    ///
    /// Turns a `Request` into a `Response`; by default `HttpDownloader`.
    pub downloader: Arc<dyn Downloader>,
    /// Downloader middleware chain.
    ///
    /// Runs in order on the way out (requests) and in reverse on the way
    /// back (responses and errors), like Scrapy.
    pub downloader_middlewares: DownloaderMiddlewareChain,
    /// The origins this crawl signs in to, each with the credentials a start
    /// URL, or the program, gave it.
    ///
    /// The engine takes the user name and password out of each start
    /// request's URL into this table before the scheduler sees the request.
    /// It takes them out of every other request URL too, and out of every
    /// request the scheduler hands back, and ignores those.
    /// `SignInMiddleware`, which `CrawlerBuilder::build` puts in every
    /// downloader chain, sends the table's sign-in to its origin.
    /// `SignIns::take_from` is how a program signs the crawl in itself: a
    /// program resuming a persistent queue without a start URL that carries
    /// the credentials gives them again with it before `Crawler::run`. See
    /// `middleware/builtin/signin.rs`.
    pub sign_ins: Arc<SignIns>,
    /// Spider middleware chain.
    ///
    /// Sits between the downloader and `Spider::parse`, filtering inputs and
    /// outputs.
    pub spider_middlewares: SpiderMiddlewareChain,
    /// Item pipeline chain.
    ///
    /// Every `Output::Item` a spider yields passes through this in order.
    pub pipelines: PipelineChain,
    /// The exporters, run as a fan-out after the pipelines.
    ///
    /// Unordered on purpose: an item the chain above accepted goes to all of
    /// them at once and the engine waits for every one. See `export/mod.rs`
    /// for why writing items out is a stage rather than more pipelines.
    pub exporters: ExporterSet,
    /// Registered extensions.
    ///
    /// Observers only; they see signals but do not sit on the request path.
    pub extensions: Vec<Arc<dyn Extension>>,
    /// Cancelling this token stops the crawl.
    ///
    /// A `CancellationToken` is a small shared flag with an async `cancelled()`
    /// future; cloning it yields another handle to the same flag. The engine
    /// checks it between scheduling rounds and races in-flight downloads
    /// against it.
    pub cancel: CancellationToken,
}

impl CrawlContext {
    /// Emits a signal and records the counter it stands for.
    ///
    /// # Why counting happens here and not in an extension
    ///
    /// The core counters used to be produced by an extension listening on
    /// the signal bus. That bus is a broadcast channel, and a broadcast
    /// channel drops messages when a subscriber falls behind, which is
    /// deliberate: a crawl must not stall because an extension is slow. The
    /// consequence was that the crawl's own numbers were approximate while
    /// the ones middleware wrote directly were exact, with nothing in the
    /// report saying which was which. A busy run could show fewer responses
    /// than it had items.
    ///
    /// It also meant two paths wrote into one map, so the same counter could
    /// be produced two different ways with no single place to look.
    ///
    /// Counting here fixes both. The increment happens synchronously, before
    /// the signal reaches the bus, so it cannot be lost, and **every
    /// emission counts exactly once because there is no other way to emit**.
    /// Extensions still receive signals, and a slow one may still miss some,
    /// but that now affects only the extension.
    pub fn emit(&self, signal: Signal) {
        record(&self.stats, &signal);
        self.signals.emit(signal);
    }
}

/// Translates one signal into the counters it stands for.
///
/// Names follow Scrapy's, so existing dashboards and expectations carry
/// over. A signal with no counter, such as a lifecycle one, records nothing.
///
/// **A new `Signal` variant that should be counted is added here**, which is
/// the one place this mapping lives.
fn record(stats: &Stats, signal: &Signal) {
    match signal {
        Signal::RequestsScheduled {
            scheduled,
            filtered,
        } => {
            // A count is an `i64`; a page never offers 2^63 links.
            let count = |urls: &Vec<_>| i64::try_from(urls.len()).unwrap_or(i64::MAX);
            if !scheduled.is_empty() {
                stats.add("scheduler/enqueued", count(scheduled));
            }
            if !filtered.is_empty() {
                stats.add("dupefilter/filtered", count(filtered));
            }
        }
        Signal::RequestDropped { .. } => stats.inc("downloader/request_dropped"),
        Signal::ResponseDownloaded { status, bytes, .. } => {
            stats.inc("downloader/response_count");
            // One counter per status code, for example
            // `downloader/response_status_count/200`.
            stats.inc(&format!("downloader/response_status_count/{status}"));
            // `bytes` is a `usize`, the counter an `i64`. `try_from` fails
            // only above 2^63 bytes; saturate rather than panic.
            stats.add(
                "downloader/response_bytes",
                i64::try_from(*bytes).unwrap_or(i64::MAX),
            );
        }
        Signal::DownloadError { .. } => stats.inc("downloader/exception_count"),
        Signal::ResponseReceived { .. } => stats.inc("response_received_count"),
        Signal::ResponseIgnored { .. } => stats.inc("response_ignored_count"),
        Signal::ItemScraped(_) => stats.inc("item_scraped_count"),
        Signal::ItemDropped { .. } => stats.inc("item_dropped_count"),
        Signal::ItemError { .. } => stats.inc("item_error_count"),
        Signal::SpiderError { .. } => stats.inc("spider_exceptions"),
        Signal::SpiderIdle => stats.inc("spider_idle_count"),
        // Required because `Signal` is `#[non_exhaustive]`, and because
        // lifecycle signals such as `EngineStarted` have no counter.
        _ => {}
    }
}

/// The signal for a response the downloader returned after `latency`.
pub(crate) fn downloaded(response: &Response, latency: Duration) -> Signal {
    Signal::ResponseDownloaded {
        url: response.url.clone(),
        status: response.status.as_u16(),
        // `body` is a `Bytes`; `len()` is O(1) and no data is copied.
        bytes: response.body.len(),
        latency,
    }
}

/// The signal for a request a downloader middleware discarded before it
/// was sent.
pub(crate) fn dropped(url: &Url, reason: &str) -> Signal {
    Signal::RequestDropped {
        url: url.clone(),
        reason: reason.to_owned(),
    }
}

/// The signal for a response a middleware discarded before the spider
/// read it.
pub(crate) fn ignored(response: &Response, reason: &str) -> Signal {
    Signal::ResponseIgnored {
        url: response.url.clone(),
        status: response.status.as_u16(),
        reason: reason.to_owned(),
    }
}

/// The signal for a download no downloader middleware recovered.
pub(crate) fn download_failed(request: &Request, error: &Error) -> Signal {
    Signal::DownloadError {
        url: request.url.clone(),
        error: shown(&error).to_text(),
        timed_out: matches!(error, Error::Timeout(_)),
    }
}

/// Counts a download that is not a page of the crawl straight into the
/// statistics, the way the engine's signals count a page's download.
///
/// For a fetch a downloader middleware makes on the side, such as
/// `robots.txt`, passed to `DownloaderMiddlewareChain::download`. Each event
/// is recorded through `record` as the signal the engine would emit for a
/// page, built by the same functions, so a download counts in the same
/// `downloader/*` keys whichever the fetch was. Scrapy counts `robots.txt`
/// there too: its download counters come from a downloader middleware.
///
/// Two things a page's download gets are left out, because they belong to
/// pages. A response a middleware discarded is not counted, since the
/// engine counts that in `response_ignored_count`, a page counter; the robots
/// middleware counts its own. And nothing is emitted, so no extension is told
/// of the download: the bus is how extensions follow the crawl's pages.
impl DownloadObserver for Stats {
    fn fetched(&self, response: &Response, latency: Duration) {
        record(self, &downloaded(response, latency));
    }

    fn dropped(&self, url: &Url, reason: &str) {
        record(self, &dropped(url, reason));
    }

    fn failed(&self, request: &Request, error: &Error) {
        record(self, &download_failed(request, error));
    }
}
