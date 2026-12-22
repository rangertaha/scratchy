//! An extension that watches the crawl through its signals.
//!
//! Every step of a crawl emits a `Signal` on a broadcast bus: a response
//! reached the spider, an item was scraped, a request was dropped, the spider
//! closed. An `Extension` observes them. It cannot change the crawl, and a
//! slow one never holds it up. This one prints a line per page and per request
//! or response dropped before it reached the spider, and the totals when the
//! crawl closes.
//!
//! Not every request the crawl leaves out sends a signal. A downloader
//! middleware's drop does (`Signal::RequestDropped`, a request `robots.txt`
//! forbids), and so does a response discarded before the spider
//! (`Signal::ResponseIgnored`). A spider middleware's drop does not: a link to
//! another host, one past the depth limit or one with a URL too long is only
//! counted in the statistics. So the totals read those three from the
//! statistics rather than claim the signals saw every drop.
//!
//! The extension's three hooks run in order: `open` once, with the crawl's
//! shared context, before anything is fetched; `on_signal` for every signal;
//! `close` once, after the last signal. The spider is the ready-made
//! `LinkSpider`, which follows every link on the start URL's host.
//!
//! Run it against a site you are allowed to crawl, such as a local one:
//!
//! ```text
//! cargo run -p crawl --example extension_signals -- http://127.0.0.1:8000/
//! ```
//!
//! It prints lines like these, then the crawl's close reason and duration:
//!
//! ```text
//! [progress] spider "link" opened, stopping after 20 pages
//! [progress] page 1: 200 http://127.0.0.1:8000/
//! [progress] dropped http://127.0.0.1:8000/private/stock.html: forbidden by robots.txt
//! [progress] spider link closed: finished
//! [progress] totals: 14 pages, 14 items, 2 dropped before reaching the spider
//! [progress] left out by spider middlewares, with no signal: 3 offsite, 0 too deep, 0 with a URL too long
//! ```
//!
//! With no argument it crawls `https://example.com/`. The crawl obeys
//! `robots.txt` and stops after 20 pages.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use scratchy::context::CrawlContext;
use scratchy::prelude::*;
use scratchy::spiders::LinkSpider;
use scratchy::stats::Stats;

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

/// Prints the crawl's progress and its totals.
///
/// The hooks take `&self`, because the crawl shares the extension between
/// tasks, so the counters are atomics rather than plain integers, and the
/// statistics handle, taken in `open`, sits in a `OnceLock`.
#[derive(Default)]
struct Progress {
    /// Responses that reached the spider.
    pages: AtomicU64,
    /// Items that went through the pipelines.
    items: AtomicU64,
    /// Requests a downloader middleware dropped and responses discarded
    /// before the spider: the drops a signal reports. A spider middleware's
    /// drops send none; `close` reads those from `stats`.
    dropped: AtomicU64,
    /// The crawl's statistics, for the drops no signal reports.
    stats: OnceLock<Arc<Stats>>,
}

#[async_trait]
impl Extension for Progress {
    fn name(&self) -> &str {
        "progress"
    }

    /// Reads what it needs from the shared context before the crawl starts.
    async fn open(&self, context: &CrawlContext) -> scratchy::Result<()> {
        println!(
            "[progress] spider {:?} opened, stopping after {} pages",
            context.spider.name(),
            context.settings.close_spider_page_count
        );
        // A second `open` keeps the first handle, so the `Result` from `set`
        // can be ignored.
        let _ = self.stats.set(Arc::clone(&context.stats));
        Ok(())
    }

    async fn on_signal(&self, signal: &Signal) -> scratchy::Result<()> {
        match signal {
            Signal::ResponseReceived { url, status } => {
                let page = self.pages.fetch_add(1, Ordering::Relaxed) + 1;
                println!("[progress] page {page}: {status} {url}");
            }
            Signal::ItemScraped(_) => {
                self.items.fetch_add(1, Ordering::Relaxed);
            }
            // Only the downloader side sends these; see the module comment.
            Signal::RequestDropped { url, reason }
            | Signal::ResponseIgnored { url, reason, .. } => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                println!("[progress] dropped {url}: {reason}");
            }
            Signal::SpiderClosed { name, reason } => {
                println!("[progress] spider {name} closed: {reason}");
            }
            // `Signal` is `#[non_exhaustive]`: a later version may add signals,
            // so a match outside the crate needs this arm.
            _ => {}
        }
        Ok(())
    }

    async fn close(&self) -> scratchy::Result<()> {
        println!(
            "[progress] totals: {} pages, {} items, {} dropped before reaching the spider",
            self.pages.load(Ordering::Relaxed),
            self.items.load(Ordering::Relaxed),
            self.dropped.load(Ordering::Relaxed)
        );
        if let Some(stats) = self.stats.get() {
            println!(
                "[progress] left out by spider middlewares, with no signal: {} offsite, {} too \
                 deep, {} with a URL too long",
                stats.get_int("offsite/filtered"),
                stats.get_int("depth/filtered"),
                stats.get_int("urllength/request_ignored_count")
            );
        }
        Ok(())
    }
}

#[tokio::main]
async fn main() -> scratchy::Result<()> {
    let start = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_START.to_owned());

    let settings = Settings {
        robotstxt_obey: true,
        close_spider_page_count: 20,
        download_delay_ms: 100,
        ..Settings::default()
    };

    let report = Crawler::builder(LinkSpider::new(&[start.as_str()])?)
        .settings(settings)
        .extension(Progress::default())
        .build()?
        .run()
        .await?;
    eprintln!("crawl {} in {:.2?}", report.reason, report.elapsed);
    if let CloseReason::Error(message) = report.reason {
        return Err(Error::other(message));
    }
    Ok(())
}
