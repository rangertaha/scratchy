//! The middlewares that ship with the framework, one per file.
//!
//! Each file under this directory is one self-contained middleware: a
//! `pub struct` holding its configuration, a constructor, an
//! `impl DownloaderMiddleware` or `impl SpiderMiddleware` block that
//! overrides only the hooks it needs, and its unit tests at the bottom. If
//! you are reading the framework for the first time, `user_agent.rs` and
//! `default_headers.rs` are the smallest examples; `retry.rs` shows both a
//! response hook and an error hook; `redirect.rs` and `robotstxt.rs` are the
//! most involved.
//!
//! # Adding a middleware
//!
//! 1. Create `middleware/builtin/<name>.rs` with a `pub struct`, a
//!    constructor, and an `impl DownloaderMiddleware` or
//!    `impl SpiderMiddleware` for it. Implement only the hooks you need; the
//!    rest default to pass-through. Put its unit tests at the bottom of the
//!    same file; `testing.rs` has response and spider builders.
//! 2. Declare the module below and re-export the type from the list at the
//!    end of this file, so it is reachable as `scratchy::middleware::Name`.
//! 3. If it should run by default, add it to
//!    `CrawlerBuilder::default_downloader_middlewares` or
//!    `default_spider_middlewares` in `crawler.rs`, gated on a setting, in
//!    the position that matches Scrapy's order (request-side hooks run in
//!    registration order, response-side hooks in reverse).
//! 4. Add the setting to `Settings` with a doc comment and a default, a line
//!    in `crawl/config/settings.default.toml`, and a row in both tables of
//!    `docs/crawler/settings.rst`, which are written by hand.
//! 5. Record a counter in `Stats` for what it drops or changes, and extend
//!    the whole-crawl test in `crawl/tests/it/crawl.rs`, which asserts each
//!    default's counters.
//! 6. Add a row to the built-in table in `docs/crawler/downloader-middleware.rst`
//!    or `spider-middleware.rst`.
//!
//! # A minimal skeleton
//!
//! The smallest useful downloader middleware looks like this. It adds one
//! header and counts how often it did so. Copy it, rename it, and delete
//! what you do not need.
//!
//! ```rust,ignore
//! use std::sync::Arc;
//!
//! use async_trait::async_trait;
//! use http::HeaderName;
//!
//! use crate::error::Result;
//! use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
//! use crate::request::Request;
//! use crate::spider::Spider;
//! use crate::stats::Stats;
//!
//! /// Adds an `X-Example` header to every request.
//! pub struct ExampleMiddleware {
//!     /// Shared crawl counters; `Arc` so every task sees the same numbers.
//!     stats: Arc<Stats>,
//! }
//!
//! impl ExampleMiddleware {
//!     /// Creates the middleware.
//!     #[must_use]
//!     pub fn new(stats: Arc<Stats>) -> Self {
//!         Self { stats }
//!     }
//! }
//!
//! // `#[async_trait]` lets the hook be an `async fn` inside a trait that is
//! // used through `dyn`. Every hook you do not write keeps its default.
//! #[async_trait]
//! impl DownloaderMiddleware for ExampleMiddleware {
//!     fn name(&self) -> &str {
//!         "example"
//!     }
//!
//!     async fn process_request(
//!         &self,
//!         mut request: Request,
//!         _spider: &dyn Spider,
//!     ) -> Result<RequestFlow> {
//!         // `?` turns a header-value parse error into an early `Err`.
//!         // `fill_header` records the header as this attempt's, so a retry
//!         // or a queue drops it and the next attempt fills it in again; see
//!         // `request::FILLED_KEY`. A spider's own header would be kept.
//!         request.fill_header(HeaderName::from_static("x-example"), "1".parse()?);
//!         self.stats.inc("example/count");
//!         // Hand the request back so the next middleware can see it.
//!         Ok(RequestFlow::Continue(request))
//!     }
//! }
//! ```
//!
//! Points a newcomer usually trips over:
//!
//! * The hooks take the request or response *by value* and must give it back
//!   inside the returned flow enum. If you forget, the value is dropped and
//!   the crawl silently loses that request.
//! * A middleware is shared by every in-flight request, so `&self` is all you
//!   get. Mutable state needs an `Arc<Mutex<..>>`, an atomic, or the `Stats`
//!   counters.
//! * Return `Ok(Continue(..))` for "not my business". Returning `Err` from
//!   `process_request` offers the request to the `process_error` hooks, in
//!   reverse order, until one returns something other than
//!   `ErrorFlow::Continue`.
//!
//! # Testing it
//!
//! Unit tests live at the bottom of the same file. The helpers in
//! `testing.rs` (compiled for `cargo test` only) build a spider and
//! ready-made requests and responses, so a test stays a few lines long:
//!
//! ```rust,ignore
//! #[cfg(test)]
//! mod tests {
//!     use super::*;
//!     use crate::middleware::builtin::testing::run;
//!
//!     /// Proves the header is added when the request has none.
//!     // `#[tokio::test]` instead of `#[test]` because the hook is `async`
//!     // and needs a runtime to be awaited on.
//!     #[tokio::test]
//!     async fn adds_the_header() -> Result<()> {
//!         let middleware = ExampleMiddleware::new(Arc::new(Stats::new()));
//!         // `run` calls `process_request` and unwraps the `Continue` case.
//!         let request = run(&middleware, Request::get("https://example.com/")?).await?;
//!         assert!(request.headers.contains_key("x-example"));
//!         Ok(())
//!     }
//! }
//! ```
//!
//! # Default order
//!
//! <!-- checked-by: default_middleware_lists_match_the_builder -->
//! Downloader side, as registered (request hooks run this way, response and
//! error hooks the other way): `robotstxt`, `signin`, `download_timeout`,
//! `user_agent`, `random_user_agent`, `retry`, `metarefresh`, `redirect`,
//! `cookies`, `httpcache` (when enabled). Spider side: `httperror`,
//! `offsite`, `referer`, `urllength`, `depth`. `default_headers`,
//! `httpauth` and `httpproxy` are available but not installed by default.
//!
//! `signin` is not a default in the sense of the list above: it is installed
//! in a crawl built `without_defaults` too, right before the program's own
//! middlewares, because the engine takes credentials out of every request URL
//! in every crawl, a start URL's into the sign-in, and `signin` is what sends
//! that. See `signin.rs`.
//!
//! Reading that list as an onion: `robotstxt` is the outermost layer, so it
//! is the first to see a request and the last to see a response. `httpcache`
//! is the innermost default, with only the program's own middlewares between
//! it and the downloader, so a cache hit skips the network without any of the
//! outer layers noticing anything unusual. A 3xx
//! response therefore reaches `redirect` before `retry`, and a rescheduled
//! redirect target starts again at the outside, passing `robotstxt`.
//!
//! `robotstxt`'s own fetch of a site's `robots.txt` starts one layer in: it
//! goes through every middleware after `robotstxt`, the program's included,
//! and then the downloader, so the proxy, user agent and credentials a page
//! gets apply to it, and it never comes back out to `robotstxt` or on to the
//! spider. `CrawlerBuilder::build` wires that; see `robotstxt.rs`.

// One `pub mod` per shipped middleware; the file name is the module name.
// The `///` line on each becomes the one-line summary in the generated docs.
/// Cookie handling: one jar per crawl, filled from `Set-Cookie` headers.
pub mod cookies;
/// Adds fixed headers to requests that lack them.
pub mod default_headers;
/// Tracks link depth and enforces the depth limit.
pub mod depth;
/// Gives every request an explicit per-request download timeout.
pub mod download_timeout;
/// HTTP basic authentication for one domain.
pub mod httpauth;
/// On-disk HTTP cache keyed by request fingerprint.
pub mod httpcache;
/// Drops non-2xx responses before they reach the spider.
pub mod httperror;
/// Routes requests through a proxy named in request meta.
pub mod httpproxy;
/// Follows `<meta http-equiv="refresh">` tags like redirects.
pub mod metarefresh;
/// Drops requests to hosts outside the spider's allowed domains.
pub mod offsite;
/// Sends a `User-Agent` drawn from a list, per host, request or crawl.
pub mod random_user_agent;
/// Follows 3xx redirects as new requests; also home of the shared `follow`.
pub mod redirect;
/// Sets the `Referer` header on follow-up requests.
pub mod referer;
/// Retries failed downloads and error statuses by rescheduling the request.
pub mod retry;
/// Honours `robots.txt`, fetched and cached once per origin.
pub mod robotstxt;
/// Signs in to an origin with the credentials written in a request URL.
pub mod signin;
/// Drops follow-up requests whose URL is longer than the limit.
pub mod urllength;
/// Sets the `User-Agent` header on requests that lack one.
pub mod user_agent;

// `#[cfg(test)]` compiles this module only for `cargo test`, so the
// fixtures never ship in the library. `pub(crate)` makes it visible to every
// module inside this crate (the per-middleware test modules) but not to
// users of the crate.
#[cfg(test)]
pub(crate) mod testing;

// Re-export each middleware type one level up so `middleware/mod.rs` can
// re-export them again as `scratchy::middleware::Name`.
pub use cookies::CookiesMiddleware;
pub use default_headers::DefaultHeadersMiddleware;
pub use depth::DepthMiddleware;
pub use download_timeout::DownloadTimeoutMiddleware;
pub use httpauth::HttpAuthMiddleware;
pub use httpcache::{HttpCacheMiddleware, MISSING as HTTPCACHE_MISSING};
pub use httperror::HttpErrorMiddleware;
pub use httpproxy::HttpProxyMiddleware;
pub use metarefresh::MetaRefreshMiddleware;
pub use offsite::OffsiteMiddleware;
pub use random_user_agent::RandomUserAgentMiddleware;
pub use redirect::RedirectMiddleware;
pub use referer::RefererMiddleware;
pub use retry::RetryMiddleware;
pub use robotstxt::{CRAWL_DELAY_ASKED, RobotsTxtMiddleware};
pub use signin::{IGNORED_ORIGINS_NAMED, SignInMiddleware, SignIns, URL_CREDENTIALS_IGNORED};
pub use urllength::UrlLengthMiddleware;
pub use user_agent::UserAgentMiddleware;
