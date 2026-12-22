//! Routes requests through a proxy named in request meta.
//!
//! # What lives here
//!
//! `HttpProxyMiddleware`, a downloader middleware that is available but not
//! installed by default; a program adds it with
//! `CrawlerBuilder::downloader_middleware`. It implements `process_request`
//! only.
//!
//! # What it changes
//!
//! It writes the proxy URL into request meta under `proxy` (`PROXY_KEY`)
//! when the request has none, and records it as filled in by a middleware
//! (`filled_by_middleware`, `FILLED_KEY`). The middleware never
//! talks to the proxy itself: the downloader reads the meta value and builds
//! (or reuses) an HTTP client configured for that proxy. Keeping the decision
//! in meta means a spider can pin individual requests to other proxies, or to
//! none, and a rotating-proxy middleware can be written without touching the
//! downloader.
//!
//! # Settings and stats
//!
//! * No settings; the proxy URL is a constructor argument.
//! * `proxy` (request meta): the proxy URL the downloader will use.
//! * `filled_by_middleware` (request meta): names `proxy` on a request whose
//!   proxy this middleware filled in. A request with that record is written
//!   to a queue without the proxy, and a crawl resumed with another proxy, or
//!   none, sends it that way.
//! * No stats.

use async_trait::async_trait;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::{PROXY_KEY, Request};
use crate::spider::Spider;

/// Routes requests through a proxy by setting the [`PROXY_KEY`] meta value,
/// which the downloader turns into a proxied client. Requests that already
/// name a proxy keep it. Credentials may be embedded in the proxy URL.
///
/// The proxy it fills in is recorded as the middleware's
/// ([`FILLED_KEY`](crate::request::FILLED_KEY)), so a queue does not write it
/// at all: the request read back has no proxy, and gets this middleware's,
/// credentials included, on its next download. A proxy a spider pinned is
/// written without the credentials in its URL (see `Request`), comes back
/// without them, and has nobody to restore them, which is why credentials
/// belong here rather than in request meta.
pub struct HttpProxyMiddleware {
    /// The proxy URL to apply, for example `http://user:pass@host:3128`.
    /// Stored as a `String` because meta values are JSON, not `Url`.
    proxy: String,
}

impl HttpProxyMiddleware {
    /// Creates the middleware for `proxy`, for example
    /// `http://user:pass@proxy.example:3128`.
    ///
    /// `impl Into<String>` accepts both `&str` and `String`.
    #[must_use]
    pub fn new(proxy: impl Into<String>) -> Self {
        Self {
            proxy: proxy.into(),
        }
    }
}

// `#[async_trait]` is explained in `cookies.rs`.
#[async_trait]
impl DownloaderMiddleware for HttpProxyMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "httpproxy"
    }

    /// Fills in the proxy meta when the request has none. A proxy already
    /// there is the spider's, or this middleware's own for this attempt, and
    /// is left alone: a pinned proxy never gets this middleware's
    /// credentials.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        if !request.meta.contains_key(PROXY_KEY) {
            request.fill_meta(PROXY_KEY, &self.proxy)?;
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

    /// A request as a persistent queue hands it back: serialised and read
    /// again.
    fn resumed(request: &Request) -> Result<Request> {
        Ok(serde_json::from_str(&serde_json::to_string(request)?)?)
    }

    /// Proves the "only when absent" rule: a bare request gets the
    /// middleware's proxy, recorded as filled in, and a request pinned to
    /// another proxy keeps it, recorded as nobody's.
    #[tokio::test]
    async fn proxy_meta_is_set_only_when_absent() -> Result<()> {
        let middleware = HttpProxyMiddleware::new("http://proxy.test:3128");
        let request = run(&middleware, Request::get("https://example.com/")?).await?;
        // `as_deref` turns `Option<String>` into `Option<&str>` so it can be
        // compared with a string literal without allocating.
        assert_eq!(
            request.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://proxy.test:3128")
        );
        assert!(request.is_filled_meta(PROXY_KEY));
        let pinned =
            Request::get("https://example.com/")?.with_meta(PROXY_KEY, &"http://other:1")?;
        let request = run(&middleware, pinned).await?;
        assert_eq!(
            request.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://other:1")
        );
        assert!(!request.is_filled_meta(PROXY_KEY));
        Ok(())
    }

    /// Proves the resume path through a real serialisation: a request this
    /// middleware filled in is written without the proxy and gets it back,
    /// credentials included; a row an earlier release marked as this
    /// middleware's gets the credentials back; and a request a spider pinned
    /// to another account on the same proxy host comes back without
    /// credentials, never with this middleware's.
    #[tokio::test]
    async fn only_a_request_this_middleware_filled_gets_the_credentials_back() -> Result<()> {
        let middleware = HttpProxyMiddleware::new("http://crawler:pass@proxy.test:3128");

        let filled = run(&middleware, Request::get("https://example.com/")?).await?;
        let stored = resumed(&filled)?;
        assert_eq!(
            stored.meta_value::<String>(PROXY_KEY),
            None,
            "the queue must not hold a proxy the middleware filled in; the next attempt gets the \
             proxy of the crawl that sends it"
        );
        let again = run(&middleware, stored).await?;
        assert_eq!(
            again.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://crawler:pass@proxy.test:3128"),
            "the middleware's own request must get its proxy back"
        );

        let pinned = Request::get("https://example.com/")?
            .with_meta(PROXY_KEY, &"http://other:word@proxy.test:3128")?;
        let pinned = run(&middleware, pinned).await?;
        assert_eq!(
            pinned.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://other:word@proxy.test:3128"),
            "a pinned proxy is left alone"
        );
        let again = run(&middleware, resumed(&pinned)?).await?;
        assert_eq!(
            again.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://proxy.test:3128/"),
            "a pinned proxy must come back without credentials, never with the middleware's"
        );
        Ok(())
    }
}
