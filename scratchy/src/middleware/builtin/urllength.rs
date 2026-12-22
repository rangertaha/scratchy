//! Drops follow-up requests whose URL is longer than the limit.
//!
//! # What lives here
//!
//! `UrlLengthMiddleware`, a spider middleware installed by default just
//! before `depth`. It runs in `process_output`, on the requests the spider
//! extracted from a page.
//!
//! # What it changes
//!
//! Requests whose full URL (as a string) is longer than the limit are
//! removed. Over-long URLs are almost always junk (tracking parameters that
//! grow on every hop, broken templating) and many servers reject them with
//! a 414 anyway, so filtering them saves a download. Items pass through.
//!
//! # Settings and stats
//!
//! * `urllength_limit` (setting): maximum URL length in bytes; `0` disables
//!   the check. Scrapy's default is 2083, the old Internet Explorer limit.
//! * `urllength/request_ignored_count` (stat): requests dropped.

use std::sync::Arc;

use async_trait::async_trait;
use tracing::debug;

use crate::error::Result;
use crate::middleware::spider::SpiderMiddleware;
use crate::request::RedactedUrl;
use crate::response::Response;
use crate::spider::{Output, Spider};
use crate::stats::Stats;

/// Drops follow-up requests whose URL is longer than the limit.
pub struct UrlLengthMiddleware {
    /// Maximum URL length in bytes; `0` disables the check. Mirrors the
    /// `urllength_limit` setting. `usize` because it is compared with
    /// `str::len`, which returns the byte length as a `usize`.
    limit: usize,
    /// Shared crawl statistics; `Arc` so it can be shared with the engine.
    stats: Arc<Stats>,
}

impl UrlLengthMiddleware {
    /// Creates the middleware; a `limit` of `0` disables it.
    #[must_use]
    pub fn new(limit: usize, stats: Arc<Stats>) -> Self {
        Self { limit, stats }
    }
}

// `#[async_trait]` is explained in `httperror.rs`.
#[async_trait]
impl SpiderMiddleware for UrlLengthMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "urllength"
    }

    /// Removes over-long requests, leaves everything else alone.
    async fn process_output(
        &self,
        _response: &Response,
        outputs: Vec<Output>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        // Disabled: hand the `Vec` straight back without iterating it.
        if self.limit == 0 {
            return Ok(outputs);
        }
        Ok(outputs
            .into_iter()
            .filter(|output| match output {
                // A match guard selects only the over-long requests; every
                // other output (short requests, items) hits the `_` arm and
                // is kept. `as_str().len()` is bytes, not characters, which
                // is what servers count too.
                Output::Request(request) if request.url.as_str().len() > self.limit => {
                    self.stats.inc("urllength/request_ignored_count");
                    debug!(url = %RedactedUrl(&request.url), limit = self.limit, "ignoring an over-long URL");
                    false
                }
                _ => true,
            })
            .collect())
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::{html_response, spider};
    use crate::request::Request;

    /// Proves that with a limit of 40 a short URL survives, a 60-character
    /// path is dropped, and the drop is counted exactly once.
    #[tokio::test]
    async fn urllength_drops_long_urls() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = UrlLengthMiddleware::new(40, Arc::clone(&stats));
        let spider = spider()?;
        let page = html_response("https://example.com/", "")?;
        let outputs = vec![
            Output::Request(Request::get("https://example.com/short")?),
            // `"x".repeat(60)` builds a path well past the 40-byte limit.
            Output::Request(Request::get(&format!(
                "https://example.com/{}",
                "x".repeat(60)
            ))?),
        ];
        let out = middleware.process_output(&page, outputs, &spider).await?;
        assert_eq!(out.len(), 1);
        assert_eq!(stats.get_int("urllength/request_ignored_count"), 1);
        Ok(())
    }
}
