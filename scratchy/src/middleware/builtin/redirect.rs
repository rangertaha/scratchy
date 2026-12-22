//! Follows HTTP redirects as new requests through the middleware chain, and
//! the shared `follow` helper the meta-refresh middleware reuses.
//!
//! A response-side middleware. When a response has one of the five redirect
//! status codes (301, 302, 303, 307, 308) and a usable `Location` header,
//! `process_response` does not return the response to the engine; it
//! returns `ResponseFlow::Reschedule` with a new request for the target.
//! That request then enters the chain from the outside like any other, so
//! the `robots.txt` check, throttling and duplicate filtering all apply to
//! every hop. This is deliberately unlike letting the HTTP client follow
//! redirects silently, which would bypass all of that.
//!
//! The rules for building the follow-up request live in the free function
//! `follow`, because the meta-refresh middleware needs exactly the same
//! ones: drop targets outside `allowed_domains` (except for start requests,
//! which are allowed to canonicalise), stop after `max_redirects` hops,
//! strip the `Cookie` header the jar built and the cached mark so the next hop
//! is fresh, strip every credential header (a name in
//! `request::CREDENTIAL_HEADERS` or a value marked sensitive, a `Cookie`
//! header the spider set among them) when the origin changes, and turn a
//! `POST` into a `GET`
//! for 301/302/303 (307/308 keep the method and body, per the HTTP spec).
//!
//! Settings: `max_redirects` (a value of `0` passes 3xx responses through
//! untouched). Stats keys, with `<kind>` being `redirect` here and
//! `metarefresh` for the other caller: `<kind>/count`,
//! `<kind>/reason_count/<status>`, `<kind>/max_reached`,
//! `offsite/filtered` for a dropped target, and `offsite/seed_allowed` for
//! one followed off-site because its chain began at a start request.
//!
//! Installed by default in the downloader chain, right after `metarefresh`.
//! Response hooks run in reverse, so this middleware sees a 3xx *before*
//! `metarefresh` and `retry` do, and the rescheduled target never reaches
//! them at all.

use std::sync::Arc;

use async_trait::async_trait;
use http::{Method, StatusCode, header};
use tracing::debug;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, ResponseFlow};
use crate::request::RedactedUrl;
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;

/// Follows HTTP redirects by rescheduling the target as a new request, so
/// every hop passes the downloader middlewares and the `robots.txt` check.
/// A target outside the spider's `allowed_domains` is dropped, as the
/// offsite spider middleware would drop a link to it.
///
/// 301, 302 and 303 turn a non-`GET`/`HEAD` request into a `GET` without a
/// body; 307 and 308 keep the method and body. The `Cookie` header the jar
/// built is dropped on every hop; every credential header, a `Cookie` header
/// the spider set included, is dropped when the redirect leaves the original
/// origin (see `Request::reset_for_hop`).
pub struct RedirectMiddleware {
    /// How far a hop is followed and what its target loses.
    policy: HopPolicy,
    /// Shared crawl counters.
    stats: Arc<Stats>,
}

/// What `follow` needs to know of the middleware it serves: the redirect
/// middleware's and the meta refresh middleware's, built alike.
pub(crate) struct HopPolicy {
    /// Maximum number of hops one request may take. `usize` because it is
    /// compared with a count; `0` disables following entirely.
    pub(crate) max_redirects: usize,
    /// Added to the priority of each hop's target
    /// (`Settings::redirect_priority_adjust`).
    pub(crate) priority_adjust: i32,
    /// The query keys the crawl strips from every request it queues
    /// (`Settings::strip_query`), stripped from each hop's target as it is
    /// built. The hop is then judged "the page itself or not" on the URL the
    /// engine queues: judged on the unstripped target, a hop from `/a` to
    /// `/a?sid=1` was taken for another page, followed without
    /// `dont_filter`, stripped back to `/a` by the engine and dropped as a
    /// duplicate of the page it came from, which was then never fetched.
    pub(crate) strip_query: Vec<String>,
}

impl HopPolicy {
    /// A policy of `max_redirects` hops, the default priority adjustment
    /// and only the `utm_*` keys stripped.
    pub(crate) fn new(max_redirects: usize) -> Self {
        Self {
            max_redirects,
            priority_adjust: REDIRECT_PRIORITY_ADJUST,
            strip_query: Vec::new(),
        }
    }
}

/// What a redirect's target is queued ahead of its request by, unless
/// `with_priority_adjust` says otherwise: 2, Scrapy's
/// `REDIRECT_PRIORITY_ADJUST` and `Settings::redirect_priority_adjust`'s
/// default.
pub const REDIRECT_PRIORITY_ADJUST: i32 = 2;

impl RedirectMiddleware {
    /// Creates the middleware; `max_redirects` of `0` passes 3xx responses
    /// through untouched.
    #[must_use]
    pub fn new(max_redirects: usize, stats: Arc<Stats>) -> Self {
        Self {
            policy: HopPolicy::new(max_redirects),
            stats,
        }
    }

    /// This middleware, queueing each hop's target `adjust` ahead of its
    /// request.
    #[must_use]
    pub fn with_priority_adjust(mut self, adjust: i32) -> Self {
        self.policy.priority_adjust = adjust;
        self
    }

    /// This middleware, stripping the query keys `keys` (and every
    /// `utm_*` key) from each hop's target, as the engine strips them from
    /// every request it queues (`Settings::strip_query`).
    #[must_use]
    pub fn with_strip_query(mut self, keys: Vec<String>) -> Self {
        self.policy.strip_query = keys;
        self
    }

    /// The absolute `http` or `https` URL a redirect response points at,
    /// or `None` if the `Location` header is missing, malformed, or names
    /// a scheme the downloader cannot fetch.
    ///
    /// `pub(crate)` makes this callable from other modules in this crate
    /// (the `robots.txt` middleware reuses it) without exposing it to users
    /// of the library. An associated function with no `self` because it
    /// needs no configuration.
    pub(crate) fn target(response: &Response) -> Option<url::Url> {
        // Each `?` here is on an `Option`: a missing header or a URL that
        // fails to parse yields `None` from the whole function, with no
        // nested `match` needed. The value is read as bytes, not through
        // `HeaderValue::to_str`, which refuses every byte that is not
        // visible ASCII: a site writes a path in its own language as raw
        // UTF-8, or in Latin-1 (each byte its own character), and `join`
        // percent-encodes either.
        let raw = response.headers.get(header::LOCATION)?.as_bytes();
        let location = match std::str::from_utf8(raw) {
            Ok(text) => std::borrow::Cow::Borrowed(text),
            Err(_) => raw.iter().copied().map(char::from).collect(),
        };
        // `join` resolves a relative `Location` (`../moved`, `/b`) against
        // the response URL, which is what browsers do.
        let url = crate::host::join(&response.url, &location).ok()?;
        // `bool::then_some(value)` yields `Some(value)` when the bool is
        // true and `None` otherwise, so non-HTTP targets are refused in one
        // expression.
        crate::host::is_fetchable(&url).then_some(url)
    }
}

/// Which caller [`follow`] is serving.
///
/// # Why this is a type and not a string
///
/// The two callers differ in kind, not only in the name they want on a
/// statistic. A redirect arrives on a 3xx whose body is a pointer nobody
/// reads; a meta refresh arrives on an ordinary 200 page full of content and
/// links. Every branch in `follow` that treats them differently has to know
/// which it has.
///
/// That question used to be answered three different ways inside one
/// function: a string comparison against `"metarefresh"`, a test of whether
/// the status was a redirection, and a test of whether it was a success.
/// Three encodings of one fact, one of which a caller passing
/// `"meta-refresh"` would have silently defeated, and the reason an off-site
/// meta refresh once threw away the page it arrived on. With a type, every
/// such branch is a `match` the compiler checks, and a third kind of hop
/// cannot be added without visiting each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hop {
    /// A 3xx `Location`.
    Redirect,
    /// A `<meta http-equiv="refresh">` on a page that loaded normally.
    MetaRefresh,
}

impl Hop {
    /// The name used in statistic keys and log lines.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Redirect => "redirect",
            Self::MetaRefresh => "metarefresh",
        }
    }

    /// Whether the response this hop came from is worth nothing once the hop
    /// is not followed.
    ///
    /// A 3xx carries only a pointer, so dropping it loses nothing. A meta
    /// refresh arrives on a content page, and dropping that loses the page,
    /// its item, and every link reachable only through it.
    pub(crate) fn discards_its_response(self) -> bool {
        match self {
            Self::Redirect => true,
            Self::MetaRefresh => false,
        }
    }

    /// Whether this hop turns a non-GET request into a GET.
    ///
    /// A meta refresh always does: it is a fresh navigation the page asked
    /// for, never a replay of a form submission. A redirect depends on the
    /// status, so the caller passes that in.
    pub(crate) fn rewrites_to_get(self, code: http::StatusCode) -> bool {
        match self {
            Self::MetaRefresh => true,
            Self::Redirect => matches!(
                code,
                http::StatusCode::MOVED_PERMANENTLY
                    | http::StatusCode::FOUND
                    | http::StatusCode::SEE_OTHER
            ),
        }
    }
}

/// Turns `response` into a request for `target`, the way the redirect and
/// meta-refresh middlewares both do: offsite targets are dropped, the hop
/// count is enforced, credentials do not cross origins, and 301/302/303 (or
/// a meta refresh) turn a non-GET into a GET.
///
/// A free function rather than a method so the meta-refresh middleware can
/// call it without holding a `RedirectMiddleware`. It takes the response by
/// value because it either returns it (`Continue`, `Drop`) or consumes it
/// to build the next request (`Reschedule`); `stats` and `spider` are only
/// borrowed. `hop` says which caller it is serving.
pub(crate) fn follow(
    response: Response,
    mut target: url::Url,
    policy: &HopPolicy,
    stats: &Stats,
    spider: &dyn Spider,
    hop: Hop,
) -> ResponseFlow {
    let kind = hop.label();
    let code = response.status;
    // The next hop, built first so the checks below can ask what it is.
    // Cloned out of the response: the response is still needed below, and
    // is returned whole when the hop is not followed.
    let mut request = response.request.clone();
    // The cookie middleware builds the jar's header again on the next hop, and
    // a cache hit must not mark the follow-up request as cached.
    // One call performs every hop-scoped reset: the jar's stale cookie header
    // (a cookie header the spider set stays, within the origin), the
    // cache-hit marker, the spent retry budget, the `Referer` on a downgrade
    // and every credential header on an origin change. The list lives beside the meta
    // keys in `Request::reset_for_hop`, so a new key cannot quietly default
    // to being carried forever.
    request.reset_for_hop(&target);
    // 301, 302 and 303 replay as GET, and so does a meta refresh. Asking the
    // hop rather than inspecting the status is the third place this function
    // used to work out which caller it had; see `Hop`.
    let to_get = hop.rewrites_to_get(code);
    // Only a request that carried a body has anything to strip.
    if to_get && !matches!(request.method, Method::GET | Method::HEAD) {
        request.method = Method::GET;
        request.body = None;
        // A GET with a stale `Content-Length` would confuse the server.
        request.headers.remove(header::CONTENT_TYPE);
        request.headers.remove(header::CONTENT_LENGTH);
    }
    // The target as the engine will queue it, before anything below asks
    // what it is; see `HopPolicy::strip_query`.
    crate::url::strip_query(&mut target, &policy.strip_query);
    request.url = target;
    // Ahead of what was queued meanwhile, as Scrapy's
    // `REDIRECT_PRIORITY_ADJUST` puts it: a hop is not a page, and its target
    // waiting behind every request queued since spent the crawl's time on
    // the wait.
    request.priority = request.priority.saturating_add(policy.priority_adjust);
    if hop == Hop::MetaRefresh && request.is_same_resource(&response.request) {
        // A page refreshing itself is not a redirect; let the spider see it.
        // "Itself" is asked by fingerprint, as the duplicate filter asks, so
        // a refresh to `#main` or to the page's query in another order is the
        // page too; compared as raw URLs, those were followed, and the engine
        // dropped the hop as a duplicate of the page it came from.
        return ResponseFlow::Continue(response);
    }
    // Whether this chain began at a start request is a fact the engine
    // recorded, not something to deduce here from `dont_filter`, `depth` and
    // the hop count. Deducing it produced four separate defects; see
    // `Request::mark_as_seed` for the list and the reasoning.
    let is_seed = response.request.meta_flag(crate::request::SEED_KEY);
    // A request marked to leave the allowed domains follows its redirects
    // off them too.
    let may_leave = response
        .request
        .meta_flag(crate::request::ALLOW_OFFSITE_KEY);
    // Same policy the offsite spider middleware applies to a link, from the
    // one place that defines it, so a redirect and a link are judged
    // identically. Only the seed exemption is this middleware's own.
    if !crate::host::is_onsite(&request.url, &spider.allowed_domains()) {
        if !is_seed && !may_leave {
            stats.inc(crate::host::OFFSITE_FILTERED);
            debug!(from = %RedactedUrl(&response.url), to = %RedactedUrl(&request.url), "{kind} leaves the allowed domains");
            // Refusing to follow the target is not a reason to throw away the
            // response already in hand, and which of the two applies depends
            // on what that response is. A 3xx is nothing but a pointer, so
            // dropping it loses nothing. A meta refresh arrives on an
            // ordinary 200 content page: dropping that loses the page, the
            // item it would have produced, and every link reachable only
            // through it. The other two "do not follow" guards in this
            // function already keep the response; this one did not.
            return if hop.discards_its_response() {
                ResponseFlow::Drop {
                    response,
                    reason: format!("{kind} to an offsite host"),
                }
            } else {
                ResponseFlow::Continue(response)
            };
        }
        // A seed's chain is followed wherever it goes, for up to
        // `max_redirects` hops. That is deliberate and matches Scrapy, whose
        // offsite check exempts `dont_filter` requests and whose redirects
        // inherit that flag: a start URL must be able to reach what it
        // resolves to, whether that is its own canonical host or a consent
        // page on somebody else's. The exemption is bounded by the redirect
        // limit and counted here, so a crawl that came back with pages from
        // an unexpected site says so in its report rather than leaving the
        // operator to notice from the item URLs.
        stats.inc(crate::host::OFFSITE_SEED_ALLOWED);
        debug!(
            from = %RedactedUrl(&response.url),
            to = %RedactedUrl(&request.url),
            "{kind} from a start request leaves the allowed domains"
        );
    }
    let redirects = response.request.redirects().saturating_add(1);
    // The counter is a `u32` in request meta, the limit a `usize`. A `u32`
    // always fits in a 64-bit `usize`, but Rust makes the conversion
    // explicit and fallible so the code stays correct on 16-bit targets;
    // on overflow we treat the count as infinite, which stops following.
    let max_redirects = policy.max_redirects;
    if usize::try_from(redirects).unwrap_or(usize::MAX) > max_redirects {
        stats.inc(&format!("{kind}/max_reached"));
        debug!(url = %RedactedUrl(&response.url), "giving up after {max_redirects} redirects");
        return ResponseFlow::Continue(response);
    }
    // Redirect-specific, so it stays here. The next hop is a different
    // resource and must face the duplicate filter on its own merits; carrying
    // the flag over would let a redirect reached from a retry refetch a page
    // the crawl already has. A hop to the page itself, however spelled, is
    // exempted by the engine when it goes back on the queue (`handed_back`,
    // through `Request::is_same_resource`), bounded by the limit above. A
    // seed's chain keeps it however long the chain is, because a seed exists
    // to be re-fetched and an idle re-seed has to reach the page it
    // canonicalises to, not just the first hop.
    request.dont_filter = is_seed;
    request.set_redirects(redirects);
    stats.inc(&format!("{kind}/count"));
    stats.inc(&format!("{kind}/reason_count/{}", code.as_u16()));
    debug!(from = %RedactedUrl(&response.url), to = %RedactedUrl(&request.url), redirects, "{kind}");
    // The engine schedules `request` and discards `response`, which is
    // dropped here at the end of the function.
    ResponseFlow::Reschedule(request)
}

#[async_trait]
impl DownloaderMiddleware for RedirectMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "redirect"
    }

    /// Turns a 301/302/303/307/308 response with a usable `Location` into a
    /// rescheduled request via `follow`; anything else passes through.
    async fn process_response(
        &self,
        response: Response,
        spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        // A request that asked not to be redirected gets its 3xx back as it
        // is; the `robots.txt` fetch is one, and follows hops itself.
        if response
            .request
            .meta_flag(crate::request::DONT_REDIRECT_KEY)
        {
            return Ok(ResponseFlow::Continue(response));
        }
        // 300 (Multiple Choices) and 304 (Not Modified) are 3xx too but are
        // not redirects, hence an explicit list instead of
        // `is_redirection()`.
        if !matches!(
            response.status,
            StatusCode::MOVED_PERMANENTLY
                | StatusCode::FOUND
                | StatusCode::SEE_OTHER
                | StatusCode::TEMPORARY_REDIRECT
                | StatusCode::PERMANENT_REDIRECT
        ) {
            return Ok(ResponseFlow::Continue(response));
        }
        // No usable `Location`: nothing to follow, let the spider see the
        // 3xx page.
        let Some(target) = Self::target(&response) else {
            return Ok(ResponseFlow::Continue(response));
        };
        // `&self.stats` lends the `Arc`'s contents as a plain `&Stats`; the
        // helper does not need to share ownership.
        Ok(follow(
            response,
            target,
            &self.policy,
            &self.stats,
            spider,
            Hop::Redirect,
        ))
    }
}

// `#[cfg(test)]` compiles this module only for `cargo test`, so the tests add
// nothing to the library. `use super::*` imports every name from the enclosing
// module, private ones included, because a child module may see its parent's
// private items; that is what lets the tests reach private helpers directly.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::middleware::builtin::testing::{redirect, spider};
    use crate::request::CACHED_KEY;
    use crate::request::Request;
    use http::StatusCode;

    /// Proves the happy path: a 302 with a *relative* `Location` is turned
    /// into a rescheduled request whose URL was resolved against the
    /// response URL (`../moved` from `/a` gives `/moved`), the hop counter
    /// reads `1`, and the counter stat was bumped.
    #[tokio::test]
    async fn redirect_reschedules_the_target() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(3, Arc::clone(&stats));
        let spider = spider()?;
        let flow = middleware
            .process_response(
                redirect("https://example.com/a", StatusCode::FOUND, "../moved?x=1")?,
                &spider,
            )
            .await?;
        let ResponseFlow::Reschedule(request) = flow else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(request.url.as_str(), "https://example.com/moved?x=1");
        assert_eq!(request.redirects(), 1);
        assert_eq!(stats.get_int("redirect/count"), 1);
        Ok(())
    }

    /// Proves a `Location` written in raw UTF-8, or in Latin-1 (bytes that
    /// are no UTF-8), is followed, its path percent-encoded: what a site
    /// in another language than English sends, and a browser follows.
    #[tokio::test]
    async fn a_location_that_is_not_ascii_is_followed() -> Result<()> {
        let utf8 = redirect("https://example.com/a", StatusCode::FOUND, "/caf\u{e9}")?;
        assert_eq!(
            RedirectMiddleware::target(&utf8)
                .map(String::from)
                .as_deref(),
            Some("https://example.com/caf%C3%A9")
        );
        let mut latin1 = redirect("https://example.com/a", StatusCode::FOUND, "/x")?;
        latin1.headers.insert(
            header::LOCATION,
            http::HeaderValue::from_bytes(b"/caf\xe9").map_err(|_| Error::other("a header"))?,
        );
        assert_eq!(
            RedirectMiddleware::target(&latin1)
                .map(String::from)
                .as_deref(),
            Some("https://example.com/caf%C3%A9")
        );
        Ok(())
    }

    /// Proves a redirect's target is queued ahead of the request it came
    /// from, by `redirect_priority_adjust` (2 by default, Scrapy's
    /// `REDIRECT_PRIORITY_ADJUST`), so a hop is followed next rather than
    /// behind every request queued meanwhile; an adjust of 0 keeps it.
    #[tokio::test]
    async fn a_redirect_target_is_queued_ahead_of_its_request() -> Result<()> {
        let spider = spider()?;
        let mut response = redirect("https://example.com/a", StatusCode::FOUND, "/b")?;
        response.request.priority = 5;
        let target = |flow: ResponseFlow| match flow {
            ResponseFlow::Reschedule(request) => Ok(request),
            _ => Err(Error::other("expected reschedule")),
        };
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let ahead = target(
            middleware
                .process_response(response.clone(), &spider)
                .await?,
        )?;
        assert_eq!(ahead.priority, 7);
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new())).with_priority_adjust(0);
        let kept = target(middleware.process_response(response, &spider).await?)?;
        assert_eq!(kept.priority, 5);
        Ok(())
    }

    /// Proves the method rules from the HTTP spec: 301 and 303 replay a
    /// `POST` as a body-less `GET`, 307 and 308 keep the `POST` and body.
    /// The same table-driven loop also proves `Authorization` is stripped
    /// on a cross-origin hop for every status. The spider is given no
    /// allowed domains so the cross-origin target is not dropped as
    /// offsite before the method logic runs.
    #[tokio::test]
    async fn redirect_changes_post_to_get_except_307_and_308() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?.with_allowed_domains(Vec::new());
        // Iterating an array of tuples is a compact way to run one body
        // against several cases; the `{status}` in each assertion message
        // says which case failed.
        for (status, expect_post) in [
            (StatusCode::SEE_OTHER, false),
            (StatusCode::MOVED_PERMANENTLY, false),
            (StatusCode::TEMPORARY_REDIRECT, true),
            (StatusCode::PERMANENT_REDIRECT, true),
        ] {
            let request = Request::post("https://example.com/form", "a=1")?
                .with_header("authorization", "Bearer x")?;
            // The helper builds a `GET`; swap in the `POST` so the response
            // looks like it came from a form submission.
            let mut response = redirect(
                "https://example.com/form",
                status,
                "https://other.test/done",
            )?;
            response.request = request;
            let ResponseFlow::Reschedule(next) =
                middleware.process_response(response, &spider).await?
            else {
                return Err(Error::other("expected reschedule"));
            };
            assert_eq!(next.method == Method::POST, expect_post, "{status}");
            assert_eq!(next.body.is_some(), expect_post, "{status}");
            assert!(
                next.headers.get("authorization").is_none(),
                "credentials must not cross origins"
            );
        }
        Ok(())
    }

    /// Proves a request marked `allow_offsite` follows a redirect off the
    /// allowed domains, and the hop keeps the mark.
    #[tokio::test]
    async fn a_request_allowed_offsite_follows_its_redirect_off_site() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(3, Arc::clone(&stats));
        let mut hop = redirect(
            "https://cdn.other.test/a.jpg",
            StatusCode::FOUND,
            "https://img.elsewhere.test/a.jpg",
        )?;
        hop.request
            .set_meta(crate::request::ALLOW_OFFSITE_KEY, &true)?;
        let flow = middleware.process_response(hop, &spider()?).await?;
        let ResponseFlow::Reschedule(next) = flow else {
            return Err(Error::other("the hop was not followed"));
        };
        assert_eq!(next.url.as_str(), "https://img.elsewhere.test/a.jpg");
        assert!(next.meta_flag(crate::request::ALLOW_OFFSITE_KEY));
        assert_eq!(stats.get_int("offsite/filtered"), 0);
        Ok(())
    }

    /// Proves the offsite rule and its boundary: a hop to an unrelated host
    /// is dropped and counted under `offsite/filtered`, while a hop to a
    /// subdomain of an allowed domain is still followed. Both go through
    /// the same middleware instance so the stat is known to be exactly one.
    #[tokio::test]
    async fn redirect_offsite_is_dropped() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(3, Arc::clone(&stats));
        let spider = spider()?; // allowed_domains = ["example.com"]
        let flow = middleware
            .process_response(
                redirect(
                    "https://example.com/out",
                    StatusCode::FOUND,
                    "https://tracker.test/x",
                )?,
                &spider,
            )
            .await?;
        // `Drop { .. }` matches the variant while ignoring all its fields.
        assert!(matches!(flow, ResponseFlow::Drop { .. }));
        assert_eq!(stats.get_int("offsite/filtered"), 1);
        let flow = middleware
            .process_response(
                redirect(
                    "https://example.com/out",
                    StatusCode::FOUND,
                    "https://www.example.com/x",
                )?,
                &spider,
            )
            .await?;
        assert!(
            matches!(flow, ResponseFlow::Reschedule(_)),
            "subdomains stay allowed"
        );
        Ok(())
    }

    /// Proves the hop limit. The request is pre-stamped with one redirect
    /// already taken and the limit is one, so the next hop would be the
    /// second and must be refused: the 3xx passes through as `Continue` and
    /// `redirect/max_reached` is counted.
    #[tokio::test]
    async fn redirect_stops_at_the_limit() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(1, Arc::clone(&stats));
        let spider = spider()?;
        let mut response = redirect("https://example.com/a", StatusCode::FOUND, "/b")?;
        response.request.set_redirects(1);
        assert!(matches!(
            middleware.process_response(response, &spider).await?,
            ResponseFlow::Continue(_)
        ));
        assert_eq!(stats.get_int("redirect/max_reached"), 1);
        Ok(())
    }

    /// Proves the start-request exception to the offsite rule. The spider
    /// only allows `example.com`, and `example.org` is a different site
    /// entirely, yet the hop is followed because the request is marked as a
    /// seed (`meta_flag(SEED_KEY)`). Without this a seed URL that
    /// redirects to its canonical host would never be crawled.
    #[tokio::test]
    async fn seed_redirects_may_leave_the_allowed_domains() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?; // allowed_domains = ["example.com"]
        let mut canonical = redirect(
            "https://www.example.org/",
            StatusCode::MOVED_PERMANENTLY,
            "https://example.org/",
        )?;
        // Built the way the engine builds a start request: unfiltered, and
        // marked so the whole redirect chain keeps the exemption.
        canonical.request.dont_filter = true;
        canonical.request.mark_as_seed()?;
        assert!(matches!(
            middleware.process_response(canonical, &spider).await?,
            ResponseFlow::Reschedule(_)
        ));
        Ok(())
    }

    /// Proves the follow-up request is "fresh": the `Cookie` header the jar
    /// built for the previous URL and the `CACHED_KEY` mark are both removed.
    /// The request is built with both present, the header recorded as the
    /// jar's the way the cookie middleware records it, so the assertions test
    /// removal rather than absence. A header the spider set is kept; see
    /// `Request::reset_for_hop`.
    #[tokio::test]
    async fn redirected_requests_drop_stale_cookie_and_cached_marks() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut hop = redirect("https://example.com/a", StatusCode::FOUND, "/b")?;
        let mut sent = Request::get("https://example.com/a")?.with_meta(CACHED_KEY, &true)?;
        let mut built = http::HeaderValue::from_static("old=1");
        built.set_sensitive(true);
        sent.set_jar_cookie(built, None);
        hop.request = sent;
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert!(next.headers.get(header::COOKIE).is_none());
        assert!(!next.meta_flag(CACHED_KEY));
        Ok(())
    }

    /// Proves what a request carries for its page survives a redirect, as a
    /// feed entry's values do when an article's link moved.
    #[tokio::test]
    async fn a_redirect_keeps_what_a_request_carries() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut hop = redirect("https://example.com/a", StatusCode::FOUND, "/b")?;
        hop.request = Request::get("https://example.com/a")?.with_meta("carried", &"it")?;
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(next.meta_value::<String>("carried").as_deref(), Some("it"));
        Ok(())
    }

    /// Proves that the seed exemption does not leak to retries. A retried
    /// request carries `dont_filter` just like a seed does, but it is not a
    /// seed unless it also carries the seed mark, so a deep page that is
    /// retried and then redirects to another host is still dropped as offsite.
    #[tokio::test]
    async fn a_retried_deep_request_may_not_redirect_offsite() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(3, Arc::clone(&stats));
        let spider = spider()?; // allowed_domains = ["example.com"]
        let mut hop = redirect(
            "https://example.com/deep",
            StatusCode::FOUND,
            "https://tracker.test/x",
        )?;
        // Shaped like a retry of a page found two links in: the retry
        // middleware sets `dont_filter`, and the depth middleware had
        // already stamped the depth.
        hop.request.dont_filter = true;
        hop.request.set_depth(2);
        assert!(matches!(
            middleware.process_response(hop, &spider).await?,
            ResponseFlow::Drop { .. }
        ));
        assert_eq!(stats.get_int("offsite/filtered"), 1);
        Ok(())
    }

    /// Proves a redirect from `https` to `http` drops the `Referer`.
    ///
    /// The referer middleware refuses to send an `https` page URL to a
    /// plaintext target, but it makes that decision once, on the hop the
    /// spider produced. A redirect clones those headers, so without this the
    /// full `https` URL, query string included, would go out in clear to the
    /// downgraded target.
    #[tokio::test]
    async fn a_downgrading_redirect_drops_the_referer() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?.with_allowed_domains(Vec::new());
        let mut hop = redirect(
            "https://example.com/out",
            StatusCode::FOUND,
            "http://example.com/out",
        )?;
        hop.request = Request::get("https://example.com/out")?
            .with_header("referer", "https://example.com/private?token=SECRET")?;
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert!(
            next.headers.get(header::REFERER).is_none(),
            "an https referer must not travel to a plaintext target"
        );

        // A hop that stays on https keeps it, so the header is not simply
        // thrown away on every redirect.
        let mut same = redirect(
            "https://example.com/a",
            StatusCode::FOUND,
            "https://example.com/b",
        )?;
        same.request = Request::get("https://example.com/a")?
            .with_header("referer", "https://example.com/from")?;
        let ResponseFlow::Reschedule(next) = middleware.process_response(same, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert!(next.headers.get(header::REFERER).is_some());
        Ok(())
    }

    /// Proves a redirect target is filtered like any other request even when
    /// the request that redirected was itself exempt.
    ///
    /// A retry carries `dont_filter`, and the next hop used to inherit it, so
    /// a redirect reached through a retry bypassed the duplicate filter and
    /// refetched a page the crawl already had. Only a request marked as a
    /// seed keeps the exemption across a hop.
    #[tokio::test]
    async fn a_redirect_target_does_not_inherit_dont_filter() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut hop = redirect("https://example.com/r", StatusCode::FOUND, "/target")?;
        // A retry copy carries `dont_filter`, but this one, a page found two
        // links in, has no seed mark, so it gets no exemption.
        hop.request.dont_filter = true;
        hop.request.set_depth(2);
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert!(
            !next.dont_filter,
            "the redirect target is a different URL and must face the filter"
        );
        Ok(())
    }

    /// Proves a seed's chain may leave the allowed domains entirely, and
    /// that the crawl records it when it does.
    ///
    /// The exemption exists so a start URL can reach what it resolves to,
    /// and that is not always the same site: a consent interstitial on a
    /// partner domain is the common case. Following it is deliberate and
    /// matches Scrapy. What must not happen is following it silently, with
    /// the report showing no sign the crawl left the site it was pointed at.
    #[tokio::test]
    async fn a_seed_chain_may_leave_the_domain_but_is_counted() -> Result<()> {
        let stats = Arc::new(Stats::new());
        let middleware = RedirectMiddleware::new(3, Arc::clone(&stats));
        let spider = spider()?; // allowed_domains = ["example.com"]

        // Hop two of a seed's chain, landing on an unrelated host.
        let mut hop = redirect(
            "https://consent.partner.test/ask",
            StatusCode::FOUND,
            "https://partner.test/landing",
        )?;
        hop.request.dont_filter = true;
        hop.request.mark_as_seed()?;
        hop.request.set_redirects(1);

        assert!(
            matches!(
                middleware.process_response(hop, &spider).await?,
                ResponseFlow::Reschedule(_)
            ),
            "a seed's chain is followed wherever it leads"
        );
        assert_eq!(
            stats.get_int(crate::host::OFFSITE_SEED_ALLOWED),
            1,
            "leaving the allowed domains must appear in the report"
        );
        assert_eq!(
            stats.get_int(crate::host::OFFSITE_FILTERED),
            0,
            "it was allowed, not filtered"
        );
        Ok(())
    }

    /// Proves a seed's exemption survives the SECOND hop as well as the
    /// first, for both filters that consult it.
    ///
    /// This is the regression that cost four attempts. Inferring "is a seed"
    /// from the request in front of the middleware made the exemption die at
    /// hop two: an `http` to `https` hop followed by a `www` to apex hop is
    /// an everyday pair, and it left the crawl fetching nothing and
    /// reporting success. Both assertions below fail against any version
    /// that derives the answer from `dont_filter`, `depth` or the hop count.
    #[tokio::test]
    async fn a_seed_keeps_its_exemption_past_the_first_hop() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?; // allowed_domains = ["example.com"]

        // Hop two of a seed's chain: one redirect already followed.
        let mut hop = redirect(
            "https://www.example.org/",
            StatusCode::MOVED_PERMANENTLY,
            "https://example.org/",
        )?;
        hop.request.dont_filter = true;
        hop.request.mark_as_seed()?;
        hop.request.set_redirects(1);

        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other(
                "a seed's second hop must not be dropped as offsite",
            ));
        };
        assert!(
            next.dont_filter,
            "a seed's second hop must stay re-fetchable, or an idle re-seed \
             never reaches the page the seed canonicalises to"
        );
        assert!(
            next.meta_flag(crate::request::SEED_KEY),
            "the mark must travel with the chain, or hop three loses it"
        );
        Ok(())
    }

    /// Proves a seed keeps its duplicate-filter exemption across a redirect.
    ///
    /// A spider may hand a seed back from `Spider::idle` so a long-running
    /// crawl can re-poll it. If the page it canonicalises to were filtered as a
    /// duplicate, the second round would fetch the seed, drop the redirect
    /// target, find no work and go idle again: the feed would never be
    /// polled again for the life of the process.
    #[tokio::test]
    async fn a_seed_keeps_its_exemption_across_a_redirect() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut hop = redirect(
            "https://example.com/feed",
            StatusCode::MOVED_PERMANENTLY,
            "/feed/",
        )?;
        // Built the way the engine builds a start request.
        hop.request.dont_filter = true;
        hop.request.mark_as_seed()?;
        assert_eq!(hop.request.depth(), 0, "a seed is at depth zero");
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert!(
            next.dont_filter,
            "the page a seed redirects to must stay re-fetchable"
        );
        Ok(())
    }

    /// Proves a redirect to a new URL starts with a fresh retry budget.
    ///
    /// The retry count describes the hop that just failed, not the URL being
    /// redirected to. Carrying it over spends the new URL's budget before it
    /// is tried, and the HTTP cache refuses to serve any request whose retry
    /// count is above zero, so the target would never be cached-served again.
    #[tokio::test]
    async fn a_redirect_target_starts_with_a_fresh_retry_budget() -> Result<()> {
        let middleware = RedirectMiddleware::new(3, Arc::new(Stats::new()));
        let spider = spider()?;
        let mut hop = redirect("https://example.com/r", StatusCode::FOUND, "/target")?;
        hop.request.set_retries(2);
        hop.request.set_depth(1);
        let ResponseFlow::Reschedule(next) = middleware.process_response(hop, &spider).await?
        else {
            return Err(Error::other("expected reschedule"));
        };
        assert_eq!(next.retries(), 0, "the new URL has not been retried");
        Ok(())
    }
}
