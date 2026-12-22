//! Gives every request an explicit per-request download timeout.
//!
//! # What lives here
//!
//! `DownloadTimeoutMiddleware`, a downloader middleware installed by default
//! right after `signin`. It only implements `process_request`, the hook
//! that runs on each request before it is downloaded.
//!
//! # What it changes
//!
//! It writes the global timeout into the request's meta under
//! `download_timeout_secs` (`DOWNLOAD_TIMEOUT_KEY`) when nothing has set it
//! yet. The downloader reads the meta value, not the setting, so a spider can
//! give one slow endpoint a longer timeout by setting the meta itself, and a
//! middleware running earlier in the chain can do the same. Putting the
//! default in meta rather than special-casing "absent" in the downloader
//! keeps that one place simple.
//!
//! The value it writes is recorded as the middleware's (`Request::fill_meta`,
//! `request::FILLED_KEY`), so a retry, a redirect and a queue drop it, and the
//! next attempt gets the timeout of the crawl that sends it. A timeout a
//! spider set is kept.
//!
//! # Settings and stats
//!
//! * `download_timeout_secs` (setting): the default written into meta.
//! * `download_timeout_secs` (request meta): the per-request value.
//! * No stats.

use async_trait::async_trait;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::{DOWNLOAD_TIMEOUT_KEY, Request};
use crate::spider::Spider;

/// Gives every request an explicit download timeout in its meta
/// ([`DOWNLOAD_TIMEOUT_KEY`], seconds) unless it already has one, so a
/// spider or an earlier middleware can override the global setting per
/// request. The downloader honours the meta value.
pub struct DownloadTimeoutMiddleware {
    /// The default timeout in seconds, from `download_timeout_secs`.
    timeout_secs: u64,
}

impl DownloadTimeoutMiddleware {
    /// Creates the middleware with the default timeout in seconds.
    #[must_use]
    pub fn new(timeout_secs: u64) -> Self {
        Self { timeout_secs }
    }
}

// `#[async_trait]` is explained in `cookies.rs`.
#[async_trait]
impl DownloaderMiddleware for DownloadTimeoutMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "download_timeout"
    }

    /// Fills in the timeout meta when the request has none.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // `meta_value::<u64>` is a turbofish: it tells the generic method
        // which type to deserialize the stored JSON value into. `is_none`
        // covers both "no such key" and "value of the wrong type".
        if request.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY).is_none() {
            // `fill_meta` serializes the value to JSON, which can fail in
            // theory; `?` propagates that as the crate error. It records the
            // value as this attempt's, where `set_meta` would make it the
            // spider's.
            request.fill_meta(DOWNLOAD_TIMEOUT_KEY, &self.timeout_secs)?;
        }
        Ok(RequestFlow::Continue(request))
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::run;

    /// Proves the "only when absent" rule: a bare request gets the default
    /// (30) and a request that already carries a timeout (5) keeps it. The
    /// `run` helper calls `process_request` and unwraps the `Continue` flow.
    #[tokio::test]
    async fn timeout_is_set_only_when_absent() -> Result<()> {
        let middleware = DownloadTimeoutMiddleware::new(30);
        let request = run(&middleware, Request::get("https://example.com/")?).await?;
        assert_eq!(request.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY), Some(30));
        // `&5_u64` pins the literal's type so it serializes as the same
        // integer type the middleware reads back.
        let custom =
            Request::get("https://example.com/")?.with_meta(DOWNLOAD_TIMEOUT_KEY, &5_u64)?;
        let request = run(&middleware, custom).await?;
        assert_eq!(request.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY), Some(5));
        Ok(())
    }
}
