//! A downloader middleware of your own, running inside the default ones.
//!
//! `DownloaderMiddleware` has hooks around the download: `process_request`
//! sees every request before it is sent and `process_response` every response
//! that comes back. This one adds an `Accept-Language` header to each request
//! and counts the responses by HTTP status in the crawl's statistics, where
//! they appear in the final report next to the built-in counters.
//!
//! It is registered with `CrawlerBuilder::downloader_middleware`, which appends
//! it after the default middlewares, so it sees each request after they have
//! run. The example prints the whole chain before crawling. Because the `robots.txt` fetch goes through
//! the middlewares after the robots one, that fetch carries the header and is
//! counted too. The spider is the ready-made `LinkSpider`, which follows every
//! link on the start URL's host.
//!
//! Run it against a site you are allowed to crawl, such as a local one:
//!
//! ```text
//! cargo run -p crawl --example downloader_middleware -- http://127.0.0.1:8000/
//! ```
//!
//! It prints the middleware names, then the report, which includes lines such
//! as:
//!
//! <!-- checked-by: default_middleware_lists_match_the_builder -->
//! ```text
//! downloader middlewares: robotstxt, signin, download_timeout, user_agent, random_user_agent, retry, metarefresh, redirect, cookies, accept_language
//! crawl finished in 1.53s
//!   accept_language/status/200: 15
//!   accept_language/status/404: 1
//! ```
//!
//! With no argument it crawls `https://example.com/`. The crawl obeys
//! `robots.txt` and stops after 20 pages.

use std::sync::{Arc, OnceLock};

use scratchy::prelude::*;
use scratchy::spiders::LinkSpider;

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

/// Adds a header to every request and counts every response by status.
struct AcceptLanguage {
    /// The value sent in the `Accept-Language` header.
    language: &'static str,
    /// The crawl's statistics, once the crawl exists.
    ///
    /// The builder creates them in `build`, after this middleware was handed
    /// to it, and no hook passes them to a downloader middleware, so `main`
    /// fills this in between `build` and `run`. A `OnceLock` is set once and
    /// then read without locking, from every worker at the same time.
    stats: Arc<OnceLock<Arc<Stats>>>,
}

#[async_trait]
impl DownloaderMiddleware for AcceptLanguage {
    fn name(&self) -> &str {
        "accept_language"
    }

    /// Hands the request on with one more header. Returning
    /// `RequestFlow::Respond` or `RequestFlow::Drop` instead would answer or
    /// discard it without a download.
    async fn process_request(
        &self,
        request: Request,
        _spider: &dyn Spider,
    ) -> scratchy::Result<RequestFlow> {
        Ok(RequestFlow::Continue(
            request.with_header("accept-language", self.language)?,
        ))
    }

    /// Counts the response and hands it on unchanged.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> scratchy::Result<ResponseFlow> {
        if let Some(stats) = self.stats.get() {
            stats.inc(&format!(
                "{}/status/{}",
                self.name(),
                response.status.as_u16()
            ));
        }
        Ok(ResponseFlow::Continue(response))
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

    let stats = Arc::new(OnceLock::new());
    let crawler = Crawler::builder(LinkSpider::new(&[start.as_str()])?)
        .settings(settings)
        .downloader_middleware(AcceptLanguage {
            language: "en",
            stats: Arc::clone(&stats),
        })
        .build()?;
    // Set exactly once, here, so the `Err` meaning "already set" cannot occur.
    let _ = stats.set(crawler.stats());

    eprintln!(
        "downloader middlewares: {}",
        crawler.context().downloader_middlewares.names().join(", ")
    );

    let report = crawler.run().await?;
    eprint!("{report}");
    if let CloseReason::Error(message) = report.reason {
        return Err(Error::other(message));
    }
    Ok(())
}
