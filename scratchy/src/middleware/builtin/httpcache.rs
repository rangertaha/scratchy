//! On-disk HTTP cache: responses are stored by request fingerprint and
//! served from disk on the next request for it, until they expire.
//!
//! # What lives here
//!
//! `HttpCacheMiddleware`, a downloader middleware, and `Entry`, the JSON
//! record it writes next to each cached body. It is installed as the last
//! default on the downloader side when `httpcache_enabled` is on, so that in
//! `process_request` (which runs in registration order) only the program's
//! own middlewares stand between it and the network, and in
//! `process_response` (reverse order) it is the first default to see a fresh
//! response and can store it before any other default rewrites it.
//!
//! # What it changes
//!
//! On a cache hit `process_request` returns `RequestFlow::Respond` with the
//! stored response, which skips the download entirely; the response's
//! request is flagged `cached` so later middlewares and the spider can tell.
//! On a miss, with `httpcache_ignore_missing` on, the request is dropped
//! (`RequestFlow::Drop`, reason [`MISSING`]); otherwise it continues to the
//! network and, once the response is back, `process_response` writes two
//! files into the cache directory:
//! `<fingerprint>.body` (raw bytes) and then
//! `<fingerprint>.json` (status, URL, headers, timestamp, and the body's
//! BLAKE3 digest). This is Scrapy's "dummy" policy:
//! `Cache-Control` headers are ignored and every response is cached except
//! a 5xx, 408 or 429, one whose request sets `dont_cache`, and one that was
//! itself served from the cache, which is what you want while developing a
//! spider against the same pages.
//!
//! # An entry is whole or a miss
//!
//! Each file is written whole, through `crate::files` (a part beside it,
//! flushed, renamed over it), so neither is ever seen cut short: not after a
//! crash, and not by a second crawl reading the directory while this one
//! writes it. The body is written first and the metadata last, and the
//! metadata is what makes an entry present: a body with no metadata beside
//! it is a miss. The metadata names its body by digest, so the moment
//! between the two renames, when a new body sits beside the previous
//! response's metadata, is a miss too, not one response's headers over
//! another's bytes; so is anything else that leaves the pair disagreeing.
//! Before, both were written in place, and a crash between or during the
//! two writes left a truncated body or metadata, or a pair that disagreed,
//! which a check of the body's length alone let through when the lengths
//! happened to match.
//!
//! # Keys across an upgrade
//!
//! The file name is the request fingerprint, so a release that changes how
//! fingerprints are computed changes the name some requests look for. Each
//! of those misses once, is fetched, and is stored again under its new
//! name. The entry under the old name is never
//! read again and stays on disk, since nothing here deletes entries, until
//! the directory is removed. A miss is the right way to fail: guessing which
//! old entry a request meant is how one resource's body gets served for
//! another.
//!
//! # Settings and stats
//!
//! * `httpcache_enabled`, `httpcache_dir`, `httpcache_expiration_secs`
//!   (settings): whether to cache, where, and for how long (`0` = forever).
//! * `httpcache_ignore_missing` (setting, Scrapy's
//!   `HTTPCACHE_IGNORE_MISSING`): a request the cache cannot answer is
//!   dropped, with [`MISSING`] as its reason, instead of fetched, so a crawl
//!   replays what an earlier one stored and reaches no network.
//! * `httpcache_max_entries` (setting): the most responses one crawl
//!   stores, `0` for no bound; past it a response is not stored
//!   (`httpcache/full`) and what the cache holds is still served, so a
//!   crawl keeps its first pages and no more.
//! * `dont_cache` (request meta, `DONT_CACHE_KEY`): bypass the cache for one
//!   request; `cached` (`CACHED_KEY`) marks a response that came from it.
//! * `httpcache/hit`, `httpcache/miss`, `httpcache/store`,
//!   `httpcache/error`, `httpcache/full` (stats): lookups served, lookups
//!   that went to the network, entries written, entries that failed to
//!   write, and responses not stored past `httpcache_max_entries`.
//!
//! # What a cached response never carries
//!
//! No credential header: a name in `request::CREDENTIAL_HEADERS` or a value
//! marked sensitive, `request::is_credential_header`, the rule every other
//! sink reads. It is dropped on the way in and ignored on the way out. The
//! filter used to be this file's own and named `Set-Cookie` alone; reading
//! the table, the cache also leaves out `Set-Cookie2`, `WWW-Authenticate` and
//! `Proxy-Authenticate`, so a cached 401 or 407 comes back without its
//! challenge, and any header a middleware marked sensitive on a response.
//! Nothing in the crawl answers a challenge; a spider that does reads a fresh
//! response (`dont_cache`).
//!
//! `Set-Cookie` is the case that shows why, because the header looks harmless
//! in a list of headers, and a cache entry must never put a cookie into the
//! jar.
//!
//! A response replayed from disk runs through the whole middleware chain
//! exactly like a fresh one, and the cookie middleware's job is to feed
//! every `Set-Cookie` it sees into the shared jar. Storing the header would
//! therefore let yesterday's session cookie overwrite the one the crawl just
//! logged in with, because a jar entry is replaced by domain, path and name,
//! and a stored `Max-Age` is re-anchored to the moment it is parsed. Every
//! later request would carry a dead session and be bounced to a login page,
//! with no error raised anywhere. Writing other people's session cookies to
//! disk in the first place is its own problem.
//!
//! Both halves matter: dropping it on store keeps it off the disk, and
//! ignoring it on load protects a crawl whose cache directory was written by
//! an older build. **A new field added to `Entry` gets the same question
//! asked of it: is this safe to replay an hour later?**
//!
//! [`MISSING`]: crate::middleware::builtin::httpcache::MISSING

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
// The `Engine` trait must be in scope for `.encode()`/`.decode()` to resolve;
// `as _` imports it anonymously because only its methods are used, never
// its name. `STANDARD` is the usual base64 alphabet with `=` padding.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};
use url::Url;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow, ResponseFlow};
use crate::request::{
    CACHED_KEY, DONT_CACHE_KEY, Purpose, RedactedUrl, Request, is_credential_header,
    redacted_headers,
};
use crate::response::Response;
use crate::shown::shown;
use crate::spider::Spider;
use crate::stats::Stats;

/// Why a request the cache could not answer was dropped, with
/// `httpcache_ignore_missing` on: the reason of its `RequestDropped`
/// signal, which a crawl replaying its cache reads to tell a page it never
/// stored from one refused for another reason.
pub const MISSING: &str = "not in the HTTP cache (httpcache_ignore_missing is on)";

/// The stored part of a response other than its body.
///
/// `#[derive(Serialize, Deserialize)]` asks `serde` to generate the code that
/// turns this struct into JSON (`Serialize`) and back (`Deserialize`). The
/// body is kept in a separate file so it can be written and read as raw
/// bytes without base64 inflating it by a third.
#[derive(Serialize, Deserialize)]
struct Entry {
    /// The URL of the response, as a string because `Url` is rebuilt from it
    /// on load. The client follows no redirects, so it is the request's URL;
    /// a redirect is its own cached response.
    url: String,
    /// HTTP status code as a plain number, so it round-trips through JSON.
    status: u16,
    /// Header names and base64 header values, in order.
    ///
    /// Base64 because header values are bytes, not necessarily UTF-8, and
    /// JSON strings must be UTF-8.
    headers: Vec<(String, String)>,
    /// Unix seconds when the entry was written.
    stored_at: u64,
    /// The BLAKE3 digest, in hex, of the body file this metadata describes.
    ///
    /// The body and the metadata are two files, written one after the
    /// other, so for a moment a new body sits beside the previous
    /// response's metadata, and a store that fails between the two leaves
    /// them so. `load` treats a body whose digest is not this one as a
    /// miss, rather than serving one response's bytes under another's
    /// status and headers. A length would not do: two versions of a page
    /// are often the same size.
    body_blake3: String,
}

/// Caches responses on disk, keyed by request fingerprint, and answers
/// later requests for the same fingerprint from the cache.
///
/// This is Scrapy's "dummy" policy: every response is cached regardless of
/// cache headers, except server errors and rate limits (5xx, 408, 429), and
/// an entry is valid until `expiration` has passed (`None` means never). A
/// request with the [`DONT_CACHE_KEY`] meta flag is neither served from nor
/// stored in the cache. A response served from the cache carries the
/// [`CACHED_KEY`] meta flag on its request.
pub struct HttpCacheMiddleware {
    /// Cache directory. `PathBuf` is the owned, growable form of a path (like
    /// `String` is to `&str`); `Path` is the borrowed view handed out by
    /// `dir()`.
    dir: PathBuf,
    /// How long an entry stays valid; `None` means forever. Derived from the
    /// `httpcache_expiration_secs` setting.
    expiration: Option<Duration>,
    /// Shared crawl statistics; `Arc` so it can be shared with the engine.
    stats: Arc<Stats>,
    /// Whether a request the cache cannot answer is dropped rather than
    /// fetched: the `httpcache_ignore_missing` setting.
    ignore_missing: bool,
    /// The most entries this middleware stores, `0` for no bound: the
    /// `httpcache_max_entries` setting.
    max_entries: u64,
    /// How many responses it was asked to store: counted before a write,
    /// so concurrent responses past the bound are not stored.
    stored: AtomicU64,
}

impl HttpCacheMiddleware {
    /// Creates the middleware over `dir`, created on first use.
    ///
    /// `impl Into<PathBuf>` accepts anything convertible to a `PathBuf`
    /// (`&str`, `String`, `&Path`, `PathBuf`), so callers do not have to
    /// convert first.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, expiration: Option<Duration>, stats: Arc<Stats>) -> Self {
        Self {
            dir: dir.into(),
            expiration,
            stats,
            ignore_missing: false,
            max_entries: 0,
            stored: AtomicU64::new(0),
        }
    }

    /// Stores at most `most` responses, `0` for no bound: the
    /// `httpcache_max_entries` setting.
    #[must_use]
    pub fn max_entries(mut self, most: u64) -> Self {
        self.max_entries = most;
        self
    }

    /// Whether one more entry may be stored, counting it when it may.
    fn room(&self) -> bool {
        if self.max_entries == 0 {
            return true;
        }
        // Counted whether or not it then stores: a count past the bound
        // only says more were asked than fit.
        self.stored.fetch_add(1, Ordering::Relaxed) < self.max_entries
    }

    /// Drops, with [`MISSING`] as the reason, every request the cache
    /// cannot answer, rather than letting it reach the network, when
    /// `ignore` is true: the `httpcache_ignore_missing` setting.
    #[must_use]
    pub fn ignore_missing(mut self, ignore: bool) -> Self {
        self.ignore_missing = ignore;
        self
    }

    /// The metadata and body file paths for `request`, in that order.
    ///
    /// The fingerprint hashes method, URL and body, so two requests for the
    /// same page share an entry while `GET` and `POST` to one URL do not.
    fn paths(&self, request: &Request) -> (PathBuf, PathBuf) {
        let key = request.fingerprint().to_hex().to_string();
        (
            self.dir.join(format!("{key}.json")),
            self.dir.join(format!("{key}.body")),
        )
    }

    /// Current time as Unix seconds.
    fn now() -> u64 {
        // `duration_since` fails only if the clock is before 1970;
        // `map_or(0, ...)` treats that as time zero rather than panicking.
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    /// Reads the cached response for `request`, or `None` when there is no
    /// entry, it has expired, or any part of it is unreadable.
    ///
    /// Every step uses `?` on an `Option`: the first `None` returns early,
    /// which is exactly the "treat any problem as a miss" behaviour wanted.
    async fn load(&self, request: &Request) -> Option<Response> {
        let (meta_path, body_path) = self.paths(request);
        // `tokio::fs` is the async twin of `std::fs`: the read is awaited so
        // the worker thread can run other tasks while the disk is busy.
        // `.ok()?` turns an `Err` (typically "file not found") into a miss.
        let meta = tokio::fs::read(&meta_path).await.ok()?;
        let entry: Entry = serde_json::from_slice(&meta).ok()?;
        if let Some(expiration) = self.expiration {
            // `saturating_sub` clamps at zero instead of underflowing when the
            // clock went backwards since the entry was written.
            if Self::now().saturating_sub(entry.stored_at) > expiration.as_secs() {
                return None;
            }
        }
        let body = tokio::fs::read(&body_path).await.ok()?;
        // The two files must describe the same response. A mismatch means
        // the body is not the one this metadata was written for (a store in
        // flight, or one that failed between the two files), so the entry is
        // unusable.
        if blake3::hash(&body).to_hex().as_str() != entry.body_blake3 {
            return None;
        }
        let mut headers = HeaderMap::new();
        // Rebuild the header map, skipping (not failing on) any entry that no
        // longer parses, so one odd header cannot invalidate a whole entry.
        for (name, value) in &entry.headers {
            let Ok(name) = HeaderName::try_from(name.as_str()) else {
                continue;
            };
            // Decode base64 back to bytes, then check they are a legal header
            // value; `and_then` chains the two fallible steps.
            let Some(value) = BASE64
                .decode(value)
                .ok()
                .and_then(|bytes| HeaderValue::from_bytes(&bytes).ok())
            else {
                continue;
            };
            // `store` writes none, and a cached credential, a cookie above
            // all, is never replayed whatever wrote the entry. A value read
            // from disk carries no sensitive mark, so this is the table's
            // names.
            if is_credential_header(&name, &value) {
                continue;
            }
            // `append` keeps repeated headers such as `Set-Cookie`.
            headers.append(name, value);
        }
        let url = Url::parse(&entry.url).ok()?;
        let status = StatusCode::from_u16(entry.status).ok()?;
        // Clone the request so the copy attached to the response can be
        // flagged as cached without mutating the caller's borrowed request.
        let mut request = request.clone();
        // Recorded as this attempt's: a request sent again after a cache hit
        // is not served from the cache for being marked so.
        request.fill_meta(CACHED_KEY, &true).ok()?;
        Some(Response::new(
            request,
            url,
            status,
            headers,
            Bytes::from(body),
        ))
    }

    /// Writes `response` to the cache as a body file plus a JSON entry,
    /// each whole (`crate::files`), the body first and the entry last: the
    /// entry is what makes the response present, so a reader never finds
    /// one without the body it names. See "An entry is whole or a miss" in
    /// the module documentation.
    ///
    /// Returns `std::io::Result` rather than the crate `Result` because every
    /// failure here is a file-system one and the caller only logs it.
    async fn store(&self, response: &Response) -> std::io::Result<()> {
        let (meta_path, body_path) = self.paths(&response.request);
        // Lazily create the directory so an enabled-but-unused cache leaves
        // nothing on disk. `?` on an `io::Result` returns the error as is.
        tokio::fs::create_dir_all(&self.dir).await?;
        let entry = Entry {
            url: response.url.to_string(),
            status: response.status.as_u16(),
            // Iterate `(name, value)` pairs and base64 the value bytes;
            // `collect` infers `Vec<(String, String)>` from the field type.
            // No credential header is stored, `Set-Cookie` above all; see the
            // module documentation. Everything else is kept verbatim.
            headers: redacted_headers(&response.headers, Purpose::Cache)
                .iter()
                .map(|(name, value)| (name.to_string(), BASE64.encode(value.as_bytes())))
                .collect(),
            stored_at: Self::now(),
            body_blake3: blake3::hash(&response.body).to_hex().to_string(),
        };
        // A `serde_json::Error` is not an `io::Error`; `io::Error::other`
        // wraps it so `?` can convert it to the function's error type.
        let meta = serde_json::to_vec(&entry)
            .map_err(|err| std::io::Error::other(shown(&err).to_string()))?;
        // Body first, metadata last: the metadata is what makes the entry
        // present, so a crash between the two leaves at most a body no
        // metadata names, which is a miss.
        crate::files::write_async(body_path, response.body.to_vec()).await?;
        crate::files::write_async(meta_path, meta).await
    }
}

// `#[async_trait]` is explained in `cookies.rs`.
#[async_trait]
impl DownloaderMiddleware for HttpCacheMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "httpcache"
    }

    /// Serves `request` from the cache when possible.
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        // A retry must reach the network, not the response it is retrying;
        // in a replay (`ignore_missing`) nothing reaches the network, so a
        // retry is served what the page was, and a request the cache may
        // not answer is a miss.
        let uncached = request.meta_flag(DONT_CACHE_KEY);
        if (uncached || request.retries() > 0) && !self.ignore_missing {
            return Ok(RequestFlow::Continue(request));
        }
        if !uncached && let Some(response) = self.load(&request).await {
            self.stats.inc("httpcache/hit");
            debug!(url = %RedactedUrl(&request.url), "served from cache");
            // `Respond` tells the engine to skip the download and treat this
            // as the downloaded response.
            return Ok(RequestFlow::Respond(response));
        }
        self.stats.inc("httpcache/miss");
        if self.ignore_missing {
            return Ok(RequestFlow::Drop {
                request,
                reason: MISSING.to_owned(),
            });
        }
        Ok(RequestFlow::Continue(request))
    }

    /// Stores a fresh response unless it is transient or already cached.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        // Server errors and rate limits are transient by definition and would
        // otherwise be replayed to every retry.
        // `matches!` is a boolean pattern test, shorter than a `match` with
        // `true`/`false` arms.
        let transient =
            response.status.is_server_error() || matches!(response.status.as_u16(), 408 | 429);
        // The `CACHED_KEY` check stops a response that was just loaded from
        // disk from being written straight back with a fresh timestamp.
        if response.request.meta_flag(DONT_CACHE_KEY)
            || response.request.meta_flag(CACHED_KEY)
            || transient
        {
            return Ok(ResponseFlow::Continue(response));
        }
        if !self.room() {
            self.stats.inc("httpcache/full");
            return Ok(ResponseFlow::Continue(response));
        }
        // A cache write failure is logged and counted but never fails the
        // crawl: the response is still perfectly good for the spider.
        match self.store(&response).await {
            Ok(()) => self.stats.inc("httpcache/store"),
            Err(err) => {
                self.stats.inc("httpcache/error");
                warn!(url = %RedactedUrl(&response.url), error = %shown(&err), "could not write the cache entry");
            }
        }
        Ok(ResponseFlow::Continue(response))
    }
}

/// Unit tests for the cache, each against its own temporary directory so
/// they can run in parallel without sharing entries. `#[cfg(test)]` keeps
/// the module out of normal builds.
#[cfg(test)]
mod tests {
    use http::header;

    use super::*;
    use crate::spiders::LinkSpider;

    /// Proves the round trip: the first request is a miss, the response is
    /// stored, and the second request for the same URL is answered from disk
    /// with the same status, headers and body, flagged as cached.
    #[tokio::test]
    async fn stores_then_serves_a_response() -> Result<()> {
        // `tempdir` is deleted when `dir` is dropped at the end of the test,
        // so nothing leaks onto disk between runs.
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        // A subdirectory that does not exist yet, to prove `store` creates it.
        let cache = HttpCacheMiddleware::new(dir.path().join("cache"), None, Arc::clone(&stats));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/page")?;

        let miss = cache.process_request(request.clone(), &spider).await?;
        assert!(matches!(miss, RequestFlow::Continue(_)));

        let mut headers = HeaderMap::new();
        headers.insert("content-type", "text/html".parse()?);
        let response = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::from_static(b"<title>Cached</title>"),
        );
        cache.process_response(response, &spider).await?;

        // This time the request must be answered with `Respond`.
        let RequestFlow::Respond(hit) = cache.process_request(request, &spider).await? else {
            return Err(crate::Error::other("expected a cache hit"));
        };
        assert_eq!(hit.status, StatusCode::OK);
        assert_eq!(hit.content_type(), Some("text/html"));
        assert_eq!(&hit.body[..], b"<title>Cached</title>");
        assert!(hit.request.meta_flag(CACHED_KEY));
        assert_eq!(stats.get_int("httpcache/hit"), 1);
        assert_eq!(stats.get_int("httpcache/store"), 1);
        Ok(())
    }

    /// Proves `max_entries`: past the bound a response is not stored
    /// (`httpcache/full`), and what was stored is still served.
    #[tokio::test]
    async fn past_max_entries_nothing_more_is_stored() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::clone(&stats)).max_entries(2);
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let mut requests = Vec::new();
        for page in ["a", "b", "c"] {
            let request = Request::get(&format!("https://example.com/{page}"))?;
            let response = Response::new(
                request.clone(),
                request.url.clone(),
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(page),
            );
            cache.process_response(response, &spider).await?;
            requests.push(request);
        }
        assert_eq!(stats.get_int("httpcache/store"), 2);
        assert_eq!(stats.get_int("httpcache/full"), 1);
        let mut served = Vec::new();
        for request in requests {
            served.push(matches!(
                cache.process_request(request, &spider).await?,
                RequestFlow::Respond(_)
            ));
        }
        assert_eq!(served, [true, true, false]);
        Ok(())
    }

    /// Proves that with `ignore_missing` a request the cache cannot answer is
    /// dropped with [`MISSING`] rather than fetched, and one it can is still
    /// served.
    #[tokio::test]
    async fn ignore_missing_drops_what_the_cache_cannot_answer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache =
            HttpCacheMiddleware::new(dir.path(), None, Arc::new(Stats::new())).ignore_missing(true);
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let stored = Request::get("https://example.com/stored")?;
        let response = Response::new(
            stored.clone(),
            stored.url.clone(),
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(b"<title>Stored</title>"),
        );
        cache.process_response(response, &spider).await?;
        let RequestFlow::Drop { reason, .. } = cache
            .process_request(Request::get("https://example.com/never")?, &spider)
            .await?
        else {
            return Err(crate::Error::other("expected the miss dropped"));
        };
        assert_eq!(reason, MISSING);
        assert!(matches!(
            cache.process_request(stored, &spider).await?,
            RequestFlow::Respond(_)
        ));
        Ok(())
    }

    /// Proves a replaying cache (`ignore_missing`) reaches no network for
    /// a retry or a `dont_cache` request either: a retry of a stored page
    /// is served from it, as the page was, and a request the cache may not
    /// answer is dropped.
    #[tokio::test]
    async fn a_replay_sends_no_retry_to_the_network() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache =
            HttpCacheMiddleware::new(dir.path(), None, Arc::new(Stats::new())).ignore_missing(true);
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let stored = Request::get("https://example.com/forbidden")?;
        let response = Response::new(
            stored.clone(),
            stored.url.clone(),
            StatusCode::FORBIDDEN,
            HeaderMap::new(),
            Bytes::from_static(b"no"),
        );
        cache.process_response(response, &spider).await?;
        let mut retry = stored.clone();
        retry.set_retries(1);
        assert!(
            matches!(
                cache.process_request(retry, &spider).await?,
                RequestFlow::Respond(_)
            ),
            "a retry in a replay is served from the cache"
        );
        let uncached =
            Request::get("https://example.com/forbidden")?.with_meta(DONT_CACHE_KEY, &true)?;
        let RequestFlow::Drop { reason, .. } = cache.process_request(uncached, &spider).await?
        else {
            return Err(crate::Error::other(
                "a dont_cache request reached the network",
            ));
        };
        assert_eq!(reason, MISSING);
        Ok(())
    }

    /// Proves a cached response can never put a cookie into the jar, from
    /// both directions: the header is not written to disk, and an entry that
    /// already holds one (written by an older build) does not replay it.
    ///
    /// Without this, a hit on yesterday's entry hands the cookie middleware
    /// yesterday's `Set-Cookie`, which replaces the session the crawl just
    /// logged in with. Nothing errors; every later request is simply bounced
    /// to a login page.
    #[tokio::test]
    async fn a_cached_response_never_carries_a_cookie() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::new(Stats::new()));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/dashboard")?;

        let mut headers = HeaderMap::new();
        headers.insert("content-type", "text/html".parse()?);
        headers.insert(header::SET_COOKIE, "session=abc; Max-Age=3600".parse()?);
        cache
            .process_response(
                Response::new(
                    request.clone(),
                    request.url.clone(),
                    StatusCode::OK,
                    headers,
                    Bytes::from_static(b"hi"),
                ),
                &spider,
            )
            .await?;

        let RequestFlow::Respond(hit) = cache.process_request(request.clone(), &spider).await?
        else {
            return Err(crate::Error::other("expected a cache hit"));
        };
        assert!(
            hit.headers.get(header::SET_COOKIE).is_none(),
            "a cache hit must not carry Set-Cookie"
        );
        assert_eq!(
            hit.content_type(),
            Some("text/html"),
            "only the cookie header is dropped, not the rest"
        );

        // Now the other half: an entry on disk that already holds the header,
        // as one written before this rule existed would.
        let (meta_path, _) = cache.paths(&request);
        let raw = tokio::fs::read(&meta_path).await?;
        let mut entry: Entry = serde_json::from_slice(&raw)?;
        entry.headers.push((
            header::SET_COOKIE.to_string(),
            BASE64.encode(b"session=stale; Max-Age=3600"),
        ));
        tokio::fs::write(&meta_path, serde_json::to_vec(&entry)?).await?;

        let RequestFlow::Respond(old) = cache.process_request(request, &spider).await? else {
            return Err(crate::Error::other("expected a cache hit"));
        };
        assert!(
            old.headers.get(header::SET_COOKIE).is_none(),
            "an entry written by an older build must not replay its cookie"
        );
        Ok(())
    }

    /// Proves expiry: with a 60 second lifetime, an entry whose timestamp is
    /// rewritten to an hour ago is treated as a miss.
    #[tokio::test]
    async fn expired_entries_are_ignored() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = HttpCacheMiddleware::new(
            dir.path(),
            Some(Duration::from_mins(1)),
            Arc::new(Stats::new()),
        );
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/old")?;
        let response = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::new(),
        );
        cache.process_response(response, &spider).await?;
        // Age the entry by rewriting its timestamp.
        // Editing the JSON on disk is simpler and more honest than faking the
        // clock: it exercises the real `load` path. Synchronous `std::fs` is
        // fine in a test.
        let (meta_path, _) = cache.paths(&request);
        let mut entry: Entry = serde_json::from_slice(&std::fs::read(&meta_path)?)?;
        entry.stored_at -= 3600;
        std::fs::write(&meta_path, serde_json::to_vec(&entry)?)?;
        assert!(matches!(
            cache.process_request(request, &spider).await?,
            RequestFlow::Continue(_)
        ));
        Ok(())
    }

    /// Proves the two retry-related rules: a 503 is never written, and a
    /// request that is a retry (`retries() > 0`) bypasses an existing good
    /// entry, while the same request with no retries is served from it.
    #[tokio::test]
    async fn server_errors_are_not_cached_and_retries_skip_the_cache() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::clone(&stats));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/flaky")?;
        let failure = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::SERVICE_UNAVAILABLE,
            HeaderMap::new(),
            Bytes::new(),
        );
        cache.process_response(failure, &spider).await?;
        assert_eq!(stats.get_int("httpcache/store"), 0, "a 503 is never stored");

        // Now a good response is stored, so the cache has an entry to offer.
        let ok = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(b"fine"),
        );
        cache.process_response(ok, &spider).await?;
        let mut retry = request.clone();
        retry.set_retries(1);
        assert!(
            matches!(
                cache.process_request(retry, &spider).await?,
                RequestFlow::Continue(_)
            ),
            "a retry goes to the network"
        );
        assert!(matches!(
            cache.process_request(request, &spider).await?,
            RequestFlow::Respond(_)
        ));
        Ok(())
    }

    /// Proves a body that does not match its metadata is treated as a miss.
    ///
    /// The entry is two files, so a body can be left beside metadata written
    /// for another (a truncated one, here). Serving that pair would hand the
    /// spider a fragment of one page as a complete, successful response for
    /// another.
    #[tokio::test]
    async fn a_body_that_does_not_match_its_metadata_is_a_miss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::clone(&stats));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/page")?;
        let response = Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(b"the whole document"),
        );
        cache.process_response(response, &spider).await?;
        assert!(matches!(
            cache.process_request(request.clone(), &spider).await?,
            RequestFlow::Respond(_)
        ));

        // Simulate the interrupted overwrite: the body file is left short
        // while the metadata beside it still describes the old, longer one.
        let (_, body_path) = cache.paths(&request);
        std::fs::write(&body_path, b"the whole")?;
        assert!(
            matches!(
                cache.process_request(request, &spider).await?,
                RequestFlow::Continue(_)
            ),
            "a truncated body must not be served as a complete response"
        );
        Ok(())
    }

    /// A response of `body` for `request`, with a `content-type` of `kind`.
    fn page(request: &Request, kind: &'static str, body: &'static [u8]) -> Result<Response> {
        let mut headers = HeaderMap::new();
        headers.insert("content-type", kind.parse()?);
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            StatusCode::OK,
            headers,
            Bytes::from_static(body),
        ))
    }

    /// Something in the way of the part `crate::files` writes `path`
    /// through, so the next write of `path` fails before it replaces it, as
    /// a crash or a full disk would.
    fn block_the_write_of(path: &std::path::Path) -> Result<()> {
        std::fs::create_dir(crate::files::part(path))?;
        Ok(())
    }

    /// Proves a store that fails part-way leaves the previous entry whole
    /// and served.
    ///
    /// The body was written in place, truncated first, so a store cut short
    /// left the previous entry's metadata over a body neither whole nor the
    /// previous one.
    #[tokio::test]
    async fn a_store_cut_short_leaves_the_previous_entry_whole() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::clone(&stats));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/page")?;
        cache
            .process_response(page(&request, "text/html", b"the first version")?, &spider)
            .await?;
        let (_, body_path) = cache.paths(&request);
        block_the_write_of(&body_path)?;
        cache
            .process_response(
                page(&request, "text/html", b"the second, cut short")?,
                &spider,
            )
            .await?;
        assert_eq!(
            stats.get_int("httpcache/error"),
            1,
            "the second store failed"
        );
        let RequestFlow::Respond(hit) = cache.process_request(request, &spider).await? else {
            return Err(crate::Error::other("the first entry must still be served"));
        };
        assert_eq!(
            &hit.body[..],
            b"the first version",
            "a store cut short must leave the previous body whole"
        );
        Ok(())
    }

    /// Proves a store cut short between its two files, a new body beside
    /// the previous response's metadata, is a miss, even when the two bodies
    /// are the same length.
    ///
    /// The metadata recorded only the body's length, so the new body was
    /// served under the previous response's status and headers: here a
    /// JSON body as HTML.
    #[tokio::test]
    async fn a_store_cut_short_between_its_files_is_a_miss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stats = Arc::new(Stats::new());
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::clone(&stats));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/page")?;
        cache
            .process_response(page(&request, "text/html", b"<p>html</p>")?, &spider)
            .await?;
        let (meta_path, _) = cache.paths(&request);
        block_the_write_of(&meta_path)?;
        // Eleven bytes, as the first body is: a length cannot tell them apart.
        cache
            .process_response(
                page(&request, "application/json", b"{\"a\":\"bcd\"}")?,
                &spider,
            )
            .await?;
        assert_eq!(
            stats.get_int("httpcache/error"),
            1,
            "the metadata was not written"
        );
        assert!(
            matches!(
                cache.process_request(request, &spider).await?,
                RequestFlow::Continue(_)
            ),
            "a body beside metadata written for another must be a miss"
        );
        Ok(())
    }

    /// Proves the metadata is what makes an entry present: a body with no
    /// metadata beside it, or with metadata cut short, is a miss.
    #[tokio::test]
    async fn a_body_without_whole_metadata_is_a_miss() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::new(Stats::new()));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let request = Request::get("https://example.com/page")?;
        cache
            .process_response(page(&request, "text/html", b"<p>html</p>")?, &spider)
            .await?;
        let (meta_path, body_path) = cache.paths(&request);
        let meta = std::fs::read(&meta_path)?;
        std::fs::write(&meta_path, &meta[..meta.len() / 2])?;
        assert!(
            matches!(
                cache.process_request(request.clone(), &spider).await?,
                RequestFlow::Continue(_)
            ),
            "metadata cut short must be a miss"
        );
        std::fs::remove_file(&meta_path)?;
        assert!(body_path.is_file(), "the body is still there");
        assert!(
            matches!(
                cache.process_request(request, &spider).await?,
                RequestFlow::Continue(_)
            ),
            "a body with no metadata must be a miss"
        );
        Ok(())
    }
}
