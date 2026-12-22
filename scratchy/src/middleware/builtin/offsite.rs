//! Drops requests to hosts outside the spider's allowed domains.
//!
//! # What lives here
//!
//! `OffsiteMiddleware`, a spider middleware. The domain-matching rule it
//! applies, `is_onsite`, lives in `host.rs` and is shared with the redirect
//! middleware. It is installed by default on the spider side, right after
//! `httperror`, and works in `process_output`: the hook that receives
//! everything the spider produced for one response (new requests and scraped
//! items).
//!
//! # What it changes
//!
//! It removes `Output::Request` entries whose host is not one of the
//! spider's `allowed_domains()` or a subdomain of one, but a request marked
//! `allow_offsite` (`crate::request::ALLOW_OFFSITE_KEY`, Scrapy's meta key
//! of the name). Items are never touched. Without this, a link spider would happily follow every external
//! link it finds and wander across the whole web. When the spider reports no
//! allowed domains at all, the middleware does nothing, which is how the CLI
//! implements `--allow-offsite`.
//!
//! # Settings and stats
//!
//! * No settings of its own; the domain list comes from the spider.
//! * `offsite/filtered` (stat): number of requests dropped.

use std::sync::Arc;

use async_trait::async_trait;
use tracing::debug;

use crate::error::Result;
use crate::middleware::spider::SpiderMiddleware;
use crate::request::RedactedUrl;
use crate::response::Response;
use crate::spider::{Output, Spider};
use crate::stats::Stats;

/// Drops requests to hosts outside the spider's allowed domains.
pub struct OffsiteMiddleware {
    /// Shared crawl statistics, see `Stats`. It is behind an `Arc` so the
    /// engine and every middleware can count into the same table.
    stats: Arc<Stats>,
}

impl OffsiteMiddleware {
    /// Creates the middleware.
    #[must_use]
    pub fn new(stats: Arc<Stats>) -> Self {
        Self { stats }
    }
}

// See `httperror.rs` for what `#[async_trait]` does; it is needed on every
// implementation of the middleware traits.
#[async_trait]
impl SpiderMiddleware for OffsiteMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "offsite"
    }

    /// Removes requests whose host is not allowed, leaves items alone.
    async fn process_output(
        &self,
        _response: &Response,
        outputs: Vec<Output>,
        spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        let domains = spider.allowed_domains();
        // Iterator chain: `into_iter()` consumes the `Vec` and yields owned
        // `Output`s, `filter` keeps those for which the closure returns
        // `true`, and `collect()` builds a new `Vec` from what survived. The
        // closure gets `&Output` because `filter` only inspects, never moves.
        Ok(outputs
            .into_iter()
            .filter(|output| match output {
                Output::Request(request) => {
                    // The policy, including what an empty domain list means,
                    // lives in `crate::host` so this middleware and the
                    // redirect middleware cannot answer differently. A
                    // request marked `allow_offsite` may leave.
                    let allowed = request.meta_flag(crate::request::ALLOW_OFFSITE_KEY)
                        || crate::host::is_onsite(&request.url, &domains);
                    if !allowed {
                        self.stats.inc(crate::host::OFFSITE_FILTERED);
                        debug!(url = %RedactedUrl(&request.url), "filtered offsite request");
                    }
                    allowed
                }
                // Items are already scraped data, there is nothing to filter.
                Output::Item(_) => true,
            })
            .collect())
    }
}

// The rule it applies lives in `crate::host` and is tested there, once,
// alongside the redirect middleware's use of the same function;
// `crawl/tests/it/crawl.rs` covers the filtering end to end. What is this
// middleware's own is the `allow_offsite` exemption.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::{response, spider};
    use crate::request::{ALLOW_OFFSITE_KEY, Request};
    use http::StatusCode;

    /// Proves an offsite request is dropped and counted, and one marked
    /// `allow_offsite` is kept.
    #[tokio::test]
    async fn an_offsite_request_is_dropped_unless_allowed_to_leave() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let offsite = OffsiteMiddleware::new(Arc::clone(&stats));
        let page = response("https://example.com/", StatusCode::OK)?;
        let image =
            Request::get("https://cdn.other.test/a.jpg")?.with_meta(ALLOW_OFFSITE_KEY, &true)?;
        let outputs = vec![
            Output::Request(Request::get("https://other.test/")?),
            Output::Request(image),
        ];
        let kept = offsite.process_output(&page, outputs, &spider()?).await?;
        let urls: Vec<&str> = kept
            .iter()
            .filter_map(|output| match output {
                Output::Request(request) => Some(request.url.as_str()),
                Output::Item(_) => None,
            })
            .collect();
        assert_eq!(urls, ["https://cdn.other.test/a.jpg"]);
        assert_eq!(stats.get_int(crate::host::OFFSITE_FILTERED), 1);
        Ok(())
    }
}
