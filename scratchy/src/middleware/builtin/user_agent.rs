//! Sets the `User-Agent` header on requests that lack one.
//!
//! This is the simplest downloader middleware in the framework and a good
//! first one to read. It runs on the request side only (`process_request`)
//! and never touches responses or errors, so those two hooks keep their
//! pass-through defaults.
//!
//! It only fills in a *missing* header. A spider that sets its own
//! `User-Agent` on a request keeps it, which is what lets a single crawl
//! present different agents to different sites.
//!
//! The header it fills in is recorded as the middleware's
//! (`Request::fill_header`, `request::FILLED_KEY`), so a retry, a redirect
//! and a queue drop it, and the next attempt gets the user agent of the crawl
//! that sends it. The header used to be set like a spider's, and a crawl
//! resumed with a new `user_agent` sent the old one on every request that had
//! gone back to the queue after a download.
//!
//! Configured from `Settings::user_agent`; installed by default in the
//! downloader chain right after `download_timeout`. It records
//! no stats. Note that the `robots.txt` middleware matches rules by the
//! shorter product token from `Settings::robots_agent`, not by this header.

use async_trait::async_trait;
use http::{HeaderValue, header};

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::Request;
use crate::spider::Spider;

/// Sets the `User-Agent` header when the request has none.
pub struct UserAgentMiddleware {
    /// The value to insert, parsed once at construction so the per-request
    /// hook only has to clone it. `HeaderValue` guarantees the bytes are
    /// legal in an HTTP header.
    user_agent: HeaderValue,
}

impl UserAgentMiddleware {
    /// Creates the middleware for `user_agent`.
    ///
    /// Returns an error if the string contains characters that cannot appear
    /// in a header (for example a newline), so the problem surfaces at
    /// start-up rather than on the first request.
    pub fn new(user_agent: &str) -> Result<Self> {
        Ok(Self {
            // `try_from` validates and converts; `?` turns its error into
            // ours, using the `From` impl on the crate's `Error` type.
            user_agent: HeaderValue::try_from(user_agent)?,
        })
    }
}

#[async_trait]
impl DownloaderMiddleware for UserAgentMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "user_agent"
    }

    /// Fills in `User-Agent` when the request has none, then passes it on.
    ///
    /// `mut request` because the header map is edited in place before the
    /// request is handed back inside `RequestFlow::Continue`.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // Only when absent, so a spider's own header is left alone. The clone
        // happens only when actually filling in; a `HeaderValue` shares its
        // bytes, so it is cheap. `fill_header` rather than `headers.insert`,
        // so the header is recorded as this attempt's and not written to a
        // queue as if the spider had set it.
        if !request.headers.contains_key(header::USER_AGENT) {
            request.fill_header(header::USER_AGENT, self.user_agent.clone());
        }
        // Hand ownership of the request back so the next middleware sees it.
        Ok(RequestFlow::Continue(request))
    }
}
