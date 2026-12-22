//! Drops non-2xx responses before they reach the spider.
//!
//! # What lives here
//!
//! `HttpErrorMiddleware`, a spider middleware. It runs first in the default
//! spider-side chain, in `process_input`, which is the hook called for every
//! response after the downloader middlewares are done with it and before the
//! spider's `parse` sees it.
//!
//! # What it changes
//!
//! Nothing on the response itself. It either lets the response through
//! unchanged or returns an error, which the engine treats as "drop this
//! response" (the spider never parses it, no items or links come out of it).
//! A 404 or 500 page is not useful to a link spider, so throwing it away
//! here keeps every spider from having to check the status code by hand.
//!
//! # Settings and stats
//!
//! * `httperror_allow_all` (setting): when `true`, every status passes.
//! * `handle_httpstatus_all` (request meta, see `HANDLE_ALL_STATUS_KEY`):
//!   opt-in per request, so a spider that wants to inspect error pages can
//!   ask for them.
//! * `httperror/response_ignored_count` (stat): total dropped responses.
//! * `httperror/response_ignored_status_count/<code>` (stat): dropped
//!   responses per status code, for example `.../404`.

use std::sync::Arc;

use async_trait::async_trait;

use crate::error::{Error, Result};
use crate::middleware::spider::SpiderMiddleware;
use crate::request::HANDLE_ALL_STATUS_KEY;
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;

/// Drops non-2xx responses before they reach the spider, unless the request
/// opted in with [`HANDLE_ALL_STATUS_KEY`].
pub struct HttpErrorMiddleware {
    /// When `true` no response is ever dropped; mirrors the
    /// `httperror_allow_all` setting.
    allow_all: bool,
    /// Shared crawl statistics. `Arc` (atomically reference counted pointer)
    /// lets the engine, every middleware and the final report all hold the
    /// same `Stats` without any one of them owning it outright; the value is
    /// freed when the last `Arc` is dropped.
    stats: Arc<Stats>,
}

impl HttpErrorMiddleware {
    /// Creates the middleware. With `allow_all`, every status passes.
    ///
    /// `#[must_use]` makes the compiler warn if a caller builds the
    /// middleware and then discards it, which is always a bug.
    #[must_use]
    pub fn new(allow_all: bool, stats: Arc<Stats>) -> Self {
        // `stats` is moved into the struct: ownership of this `Arc` handle
        // transfers from the caller to the middleware. The caller keeps its
        // own clone if it made one, both point at the same `Stats`.
        Self { allow_all, stats }
    }
}

// `#[async_trait]` rewrites the `async fn` methods below into ordinary
// methods that return a boxed future, because plain Rust traits cannot (yet)
// hold `async fn` that are usable through `dyn Trait`. The trait itself
// requires `Send + Sync`, so the middleware can be shared across the tokio
// worker threads.
#[async_trait]
impl SpiderMiddleware for HttpErrorMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "httperror"
    }

    /// Lets successful responses (and opted-in ones) through, drops the rest.
    ///
    /// The response is taken by value (moved in) and handed back inside
    /// `Ok`, so a middleware could also replace it. `_spider` is a
    /// `&dyn Spider`, a reference to some type implementing `Spider` chosen
    /// at run time; the leading underscore tells the compiler we deliberately
    /// do not use it.
    async fn process_input(&self, response: Response, _spider: &dyn Spider) -> Result<Response> {
        // Three independent reasons to keep the response. `is_success` is any
        // 2xx status. The meta flag is a per-request opt-in that a spider sets
        // when it wants to see error pages, for example to record dead links.
        if self.allow_all
            || response.is_success()
            || response.request.meta_flag(HANDLE_ALL_STATUS_KEY)
        {
            return Ok(response);
        }
        // Count once overall and once per status code, so the final report can
        // show both "how many were dropped" and "which codes".
        self.stats.inc("httperror/response_ignored_count");
        self.stats.inc(&format!(
            "httperror/response_ignored_status_count/{}",
            response.status.as_u16()
        ));
        // Returning `Err` from `process_input` is the signal to the engine to
        // stop processing this response; `Error::dropped` is the variant that
        // marks it as intentional rather than a failure.
        Err(Error::dropped(format!("HTTP status {}", response.status)))
    }
}

/// Unit tests. `#[cfg(test)]` compiles this module only for `cargo test`,
/// so the test helpers and their imports never end up in the library. The
/// convention of an inner `mod tests` next to the code it tests is how Rust
/// unit tests reach private items: `use super::*` imports everything from
/// the enclosing module, private or not.
#[cfg(test)]
mod tests {
    use super::*;
    // Shared fixtures (`response`, `spider`, `run`, `html_response`) live in
    // `builtin/testing.rs` so every middleware test builds inputs the same
    // way.
    use crate::middleware::builtin::testing::{response, spider};
    use http::StatusCode;

    /// Proves the three branches of `process_input`: a 404 is dropped, a 200
    /// passes, and a 404 whose request carries the opt-in flag passes too.
    ///
    /// `#[tokio::test]` builds a small async runtime for this one test so the
    /// `async fn` hooks can be awaited. Returning `Result<()>` lets the test
    /// use `?` on setup helpers instead of unwrapping.
    #[tokio::test]
    async fn httperror_drops_failures() -> Result<()> {
        // `allow_all` is `false` so the middleware actually filters.
        let middleware = HttpErrorMiddleware::new(false, Arc::new(Stats::new()));
        let spider = spider()?;
        // A plain 404 must be rejected.
        assert!(
            middleware
                .process_input(
                    response("https://example.com/", StatusCode::NOT_FOUND)?,
                    &spider
                )
                .await
                .is_err()
        );
        // A 200 must pass untouched.
        assert!(
            middleware
                .process_input(response("https://example.com/", StatusCode::OK)?, &spider)
                .await
                .is_ok()
        );
        // The same 404 passes once its request opts in via meta. `mut` is
        // needed because `set_meta` mutates the request in place.
        let mut opted_in = response("https://example.com/", StatusCode::NOT_FOUND)?;
        opted_in.request.set_meta(HANDLE_ALL_STATUS_KEY, &true)?;
        assert!(middleware.process_input(opted_in, &spider).await.is_ok());
        Ok(())
    }
}
