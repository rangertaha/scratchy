//! Tracks link depth and enforces the depth limit.
//!
//! # What lives here
//!
//! `DepthMiddleware`, a spider middleware installed by default as the last
//! one on the spider side. It runs in `process_output`, so it sees every new
//! request the spider extracted from a response.
//!
//! # What it changes
//!
//! Every follow-up request is stamped with a depth of "parent depth + 1"
//! (stored in request meta under `DEPTH_KEY`, read back with
//! `Request::depth`). Start requests have depth 0, links found on them have
//! depth 1, and so on. Requests deeper than the limit are removed, which is
//! what keeps a crawl finite on a site with endless pagination or calendars.
//! Items pass through untouched.
//!
//! The depth stamped here is that of the path the crawl happened to take,
//! which need not be the shortest: a slow parent, or one retried behind
//! deeper work, lets a longer path reach a page first. The duplicate filter
//! keeps the smallest depth a URL was offered at and accepts a later
//! sighting at a smaller one (`scheduler::Sighting`), so the page is crawled
//! again at the shorter depth and its links within the limit are followed.
//!
//! # Settings and stats
//!
//! * `depth_limit` (setting): the cut-off; `0` disables it.
//! * `depth/filtered` (stat): requests dropped for being too deep.
//! * `request_depth_max` (stat): the deepest depth of a request it kept.
//! * `request_depth_count/<n>` (stat): how many requests it kept at depth
//!   `n`; those deeper than `DEEPEST_COUNTED` share
//!   `request_depth_count/over_100`.
//!
//! # What the depth counters actually count
//!
//! Requests this middleware *saw* and kept, which is not what the crawl will
//! fetch. The URL-length and offsite filters run later on the same output
//! path and drop some of them, and the duplicate filter rejects more, so a
//! crawl with off-site links shows a depth count higher than
//! `scheduler/enqueued`. The two do not differ by any one stat, because
//! `scheduler/enqueued` also counts requests that never pass through here:
//! start requests, and the retries and redirect targets the downloader
//! middlewares reschedule.
//!
//! That is deliberate and matches Scrapy, because the two middlewares answer
//! different questions: this one records how deep the spider's links reached,
//! not how many of them were followed. Reading `request_depth_count` as
//! "pages fetched at this depth" is the mistake to avoid.

use std::sync::Arc;

/// The deepest depth that gets a counter of its own; deeper requests share
/// one bucket, so the key space stays finite when there is no depth limit.
const DEEPEST_COUNTED: u32 = 100;

use async_trait::async_trait;

use crate::error::Result;
use crate::middleware::spider::SpiderMiddleware;
use crate::response::Response;
use crate::spider::{Output, Spider};
use crate::stats::Stats;

/// Tracks link depth and enforces the depth limit.
pub struct DepthMiddleware {
    /// Maximum allowed depth; `0` means no limit. Mirrors `depth_limit`.
    limit: u32,
    /// Shared crawl statistics; `Arc` so it can be shared with the engine.
    stats: Arc<Stats>,
}

impl DepthMiddleware {
    /// Creates the middleware; a `limit` of `0` disables the cut-off.
    #[must_use]
    pub fn new(limit: u32, stats: Arc<Stats>) -> Self {
        Self { limit, stats }
    }
}

// `#[async_trait]` is explained in `httperror.rs`.
#[async_trait]
impl SpiderMiddleware for DepthMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "depth"
    }

    /// Stamps each new request with its depth and drops those past the limit.
    async fn process_output(
        &self,
        response: &Response,
        outputs: Vec<Output>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        // Children of this response are one level deeper than the request
        // that produced it. Computed once, outside the loop.
        let depth = response.request.depth().saturating_add(1);
        // `filter_map` combines `filter` and `map`: the closure returns
        // `Some(new_value)` to keep (and possibly transform) an element or
        // `None` to drop it. It is used here because a request is both
        // modified (depth set) and possibly removed in the same pass.
        Ok(outputs
            .into_iter()
            .filter_map(|output| match output {
                // `mut request` binds the moved-out request as mutable so
                // `set_depth` can write into it.
                Output::Request(mut request) => {
                    // Annotate first, even for requests that are then dropped,
                    // so the log line and the debug output show the depth.
                    request.set_depth(depth);
                    if self.limit > 0 && depth > self.limit {
                        self.stats.inc("depth/filtered");
                        return None;
                    }
                    // `max` keeps the larger of the stored and new values;
                    // `i64::from(u32)` is a lossless widening conversion.
                    self.stats.max("request_depth_max", i64::from(depth));
                    // Bucketed past a point, because the key space is
                    // otherwise unbounded: with no depth limit, a crawl that
                    // runs for days invents one counter per depth reached and
                    // the stats map grows for ever. Nobody reads the
                    // hundredth bucket individually anyway.
                    if depth <= DEEPEST_COUNTED {
                        self.stats.inc(&format!("request_depth_count/{depth}"));
                    } else {
                        self.stats
                            .inc(&format!("request_depth_count/over_{DEEPEST_COUNTED}"));
                    }
                    Some(Output::Request(request))
                }
                // `item @ pattern` binds the whole matched value to `item`
                // so it can be returned without re-wrapping it.
                item @ Output::Item(_) => Some(item),
            })
            .collect())
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::middleware::builtin::testing::{response, spider};
    use crate::request::Request;
    use http::StatusCode;

    /// Proves two things with a limit of 1: links found on a start page get
    /// depth 1 and are kept (items pass through as well), and links found on
    /// that depth-1 page would be depth 2, so they are dropped and counted.
    #[tokio::test]
    async fn depth_annotates_and_limits() -> Result<()> {
        // Keep a second `Arc` handle to the stats so the test can read the
        // counters after the middleware has written to them.
        let stats = Arc::new(Stats::new());
        let depth = DepthMiddleware::new(1, Arc::clone(&stats));
        let spider = spider()?;
        // The parent is a start page: its request has depth 0.
        let parent = response("https://example.com/", StatusCode::OK)?;
        let outputs = vec![
            Output::Request(Request::get("https://example.com/a")?),
            Output::Item(crate::item::Item::from_value(serde_json::json!({"k": 1}))),
        ];
        let first = depth.process_output(&parent, outputs, &spider).await?;
        assert_eq!(first.len(), 2);
        // `let ... else` destructures when the pattern matches and runs the
        // `else` block (which must diverge, here by returning) otherwise.
        let Output::Request(child) = &first[0] else {
            return Err(Error::other("expected request"));
        };
        assert_eq!(child.depth(), 1);

        // Build a response whose request is the depth-1 child, so anything it
        // links to lands at depth 2, past the limit.
        let mut child_response = response("https://example.com/a", StatusCode::OK)?;
        child_response.request = child.clone();
        let second = depth
            .process_output(
                &child_response,
                vec![Output::Request(Request::get("https://example.com/b")?)],
                &spider,
            )
            .await?;
        assert!(second.is_empty());
        assert_eq!(stats.get_int("depth/filtered"), 1);
        // The deepest request that was actually kept is the depth-1 child.
        assert_eq!(stats.get_int("request_depth_max"), 1);
        Ok(())
    }
}
