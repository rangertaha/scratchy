//! Retries failed downloads and error statuses by rescheduling the request.
//!
//! This middleware runs on the way *out* of the downloader, in two hooks.
//! `process_response` looks at the status code of a response that did
//! arrive and retries it when the code is in the configured list (by
//! default 500, 502, 503, 504, 522 and 524, and 408 and 429).
//! `process_error` looks at a download that never produced a response and
//! retries it when the error is one that may go away on its own (a timeout
//! or a connection failure), as decided by `Error::is_retryable`.
//!
//! A retry is a clone of the original request with its retry counter
//! bumped, its priority adjusted, and `dont_filter` set so the engine's
//! duplicate filter lets the same URL through again. Once the counter would
//! exceed the maximum the middleware gives up and lets the response or
//! error continue to the next middleware.
//!
//! Settings: `retry_enabled` (installs it), `retry_times` (`max_retries`),
//! `retry_http_codes` (`codes`) and `retry_priority_adjust`. Stats keys:
//! `retry/count`, `retry/reason_count/<reason>` where the reason is a
//! status code, `timeout` or `connection`, and `retry/max_reached`.
//!
//! Installed by default in the downloader chain right after `user_agent`
//! and before `metarefresh` and `redirect`. Because response hooks run in
//! reverse order, a 3xx is handled by `redirect` first and never reaches
//! this middleware, while a 503 passes through `redirect` untouched and
//! lands here.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use tracing::debug;

use crate::error::{Error, Result};
use crate::middleware::downloader::{DownloaderMiddleware, ErrorFlow, ResponseFlow};
use crate::request::{RedactedUrl, Request};
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;

/// Retries requests that fail or return one of the configured status codes.
pub struct RetryMiddleware {
    /// How many times one request may be retried before giving up. A value
    /// of `2` means up to three downloads in total.
    max_retries: u32,
    /// Status codes that trigger a retry. A `HashSet` gives an O(1)
    /// membership test on every response, and de-duplicates the configured
    /// list for free.
    codes: HashSet<u16>,
    /// Added to the request priority on each retry. Scrapy's default is
    /// `-1`, so retries queue behind fresh requests instead of starving
    /// them; a positive value would do the opposite.
    priority_adjust: i32,
    /// Shared crawl counters. `Arc` (atomic reference count) lets the same
    /// `Stats` be owned by every middleware and the engine at once; the
    /// counters inside are atomics, so no lock is needed to increment them.
    stats: Arc<Stats>,
}

impl RetryMiddleware {
    /// Creates the middleware.
    ///
    /// `codes` is borrowed as a slice and copied into a `HashSet`, so the
    /// caller keeps its `Vec` (typically `Settings::retry_http_codes`).
    #[must_use]
    pub fn new(max_retries: u32, codes: &[u16], priority_adjust: i32, stats: Arc<Stats>) -> Self {
        Self {
            max_retries,
            // `iter()` yields `&u16`; `copied()` turns those into `u16`
            // values (cheap, `u16` is `Copy`); `collect()` builds the set.
            codes: codes.iter().copied().collect(),
            priority_adjust,
            stats,
        }
    }

    /// Builds the retry of `request`, or `None` once the limit is reached.
    ///
    /// Shared by both hooks so the counting, logging and request surgery
    /// live in one place. Takes `&Request` because the response hook still
    /// owns the response (and the request inside it) and only wants a copy.
    fn retry(&self, request: &Request, reason: &str) -> Option<Request> {
        let retries = request.retries().saturating_add(1);
        if retries > self.max_retries {
            self.stats.inc("retry/max_reached");
            // `%request.url` tells `tracing` to format the field with
            // `Display`; bare `reason` is captured by name.
            debug!(url = %RedactedUrl(&request.url), reason, "giving up after {} retries", self.max_retries);
            return None;
        }
        self.stats.inc("retry/count");
        // `format!` builds an owned `String` at run time, here to make one
        // counter per reason. `&` then lends it to `inc`, which wants `&str`.
        self.stats.inc(&format!("retry/reason_count/{reason}"));
        debug!(url = %RedactedUrl(&request.url), reason, retries, "retrying");
        // Clone rather than mutate: the original stays inside the response
        // or error that the caller still owns.
        let mut retry = request.clone();
        // The same hop-scoped reset the redirect middleware uses, so the two
        // cannot drift over what a derived request keeps: it drops the cookie
        // header the jar built, so the cookies middleware builds a fresh one,
        // while keeping a cookie header the spider set, and it drops the
        // "served from cache" mark, so a retried cache hit does not look
        // cached again. The target is this request's own URL, so the origin
        // and scheme rules inside are no-ops here, and the retry count it
        // clears is set to its new value on the next line.
        let url = retry.url.clone();
        retry.reset_for_hop(&url);
        retry.set_retries(retries);
        // `saturating_add` clamps at `i32::MAX`/`i32::MIN` instead of
        // wrapping around, so an extreme adjust value cannot flip the sign.
        retry.priority = retry.priority.saturating_add(self.priority_adjust);
        // Same URL as one already seen: without this the duplicate filter
        // would silently discard the retry.
        retry.dont_filter = true;
        Some(retry)
    }
}

#[async_trait]
impl DownloaderMiddleware for RetryMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "retry"
    }

    /// Reschedules a response whose status is in `codes`, until the retry
    /// limit is reached; every other response passes through.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        // Not a retryable status: hand the response straight on.
        if !self.codes.contains(&response.status.as_u16()) {
            return Ok(ResponseFlow::Continue(response));
        }
        let reason = response.status.as_u16().to_string();
        // `retry` borrows the request out of the response, so `response` is
        // still whole and can be returned when the limit is reached.
        match self.retry(&response.request, &reason) {
            Some(retry) => Ok(ResponseFlow::Reschedule(retry)),
            None => Ok(ResponseFlow::Continue(response)),
        }
    }

    /// Reschedules a retryable download error (timeout, connection failure)
    /// until the limit is reached; any other error is left to the engine.
    async fn process_error(
        &self,
        request: &Request,
        error: &Error,
        _spider: &dyn Spider,
    ) -> Result<ErrorFlow> {
        // A parse error or a bad URL will fail the same way every time, so
        // only network-ish failures are worth another attempt.
        if !error.is_retryable() {
            return Ok(ErrorFlow::Continue);
        }
        // `match` on the enum variant to pick a stats label; `_` is the
        // catch-all arm for every other retryable variant.
        let reason = match error {
            Error::Timeout(_) => "timeout",
            _ => "connection",
        };
        match self.retry(request, reason) {
            Some(retry) => Ok(ErrorFlow::Reschedule(retry)),
            None => Ok(ErrorFlow::Continue),
        }
    }
}

// `#[cfg(test)]` compiles this module only for `cargo test`, so the tests add
// nothing to the library. `use super::*` imports every name from the enclosing
// module, private ones included, because a child module may see its parent's
// private items; that is what lets the tests reach private helpers directly.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::{response, spider};
    use http::StatusCode;

    /// Proves the whole retry life cycle in one go: a 503 is rescheduled
    /// with the counter, priority and `dont_filter` set, and the very next
    /// 503 for that rescheduled request is *not* retried because
    /// `max_retries` is `1`. Using a limit of one keeps the test to two
    /// calls while still exercising both the "retry" and "give up" paths.
    #[tokio::test]
    async fn retry_reschedules_until_limit() -> Result<()> {
        // Keep our own handle on the stats so we can read the counter after
        // the middleware (which holds the other `Arc`) has updated it.
        let stats = Arc::new(Stats::new());
        let retry = RetryMiddleware::new(1, &[503], -1, Arc::clone(&stats));
        let spider = spider()?;
        let first = retry
            .process_response(
                response("https://example.com/", StatusCode::SERVICE_UNAVAILABLE)?,
                &spider,
            )
            .await?;
        // `let ... else`: destructure the one variant we expect, and bail
        // out of the test with an error for any other variant.
        let ResponseFlow::Reschedule(request) = first else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(request.retries(), 1);
        assert_eq!(request.priority, -1);
        assert!(request.dont_filter);

        // Simulate the rescheduled request failing again: build a fresh 503
        // and swap in the retried request so its counter reads `1`.
        let mut exhausted = response("https://example.com/", StatusCode::SERVICE_UNAVAILABLE)?;
        exhausted.request = request;
        let second = retry.process_response(exhausted, &spider).await?;
        // `matches!` is a boolean pattern test, handy when we only care
        // which variant it is and not what is inside.
        assert!(matches!(second, ResponseFlow::Continue(_)));
        assert_eq!(stats.get_int("retry/max_reached"), 1);
        Ok(())
    }
}
