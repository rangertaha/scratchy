//! HTTP downloader built on `reqwest`.
//!
//! `HttpDownloader` is the production `Downloader`: it sends the request
//! with a pooled `reqwest::Client`, reads the body chunk by chunk while
//! enforcing a size cap, and wraps the result in the crate's `Response`.
//! Everything Scrapy calls "downloader settings" is applied here:
//!
//! * per-host throttling, delegated to `SlotManager` in `slots.rs`;
//! * a per-request timeout, from settings or from request meta;
//! * an optional proxy, from request meta, with one client cached per
//!   proxy URL so connections to the same proxy are reused;
//! * a maximum body size, checked twice, first against the advertised
//!   `Content-Length` and again while streaming, because servers lie;
//! * no automatic redirects, so that every hop is a first-class request the
//!   middlewares and the `robots.txt` check get to see.
//!
//! # One recipe for every client
//!
//! The downloader makes more than one `reqwest::Client`: the shared one, and
//! one per proxy named in request meta, rebuilt whenever the proxy cache has
//! evicted it. Every one of them comes from `ClientRecipe::client`, the only
//! place in the workspace that calls `Client::builder()`. A program that wants
//! its own client options (a default header, a root certificate, a client
//! certificate, `https_only`) hands the downloader a function that adds them
//! to a builder ([`HttpDownloader::with_client_config`]), and the recipe
//! applies it to each client it builds.
//!
//! It used to take a finished `Client` instead. A proxied request then got a
//! client rebuilt from the settings alone, so everything the program had
//! configured reached direct requests and silently not proxied ones: a
//! default header, custom TLS roots, `https_only`, the redirect policy. A
//! finished `Client` cannot be copied with a proxy added, which is why the
//! downloader takes the configuration and not the client.
//! `tests/it/one_client.rs` holds every request path to the program's
//! configuration, and fails on a client built anywhere else.
//!
//! # Where this sits in a crawl
//!
//! `Crawler` builds one `HttpDownloader` from `Settings` and the engine
//! calls `fetch` from its worker tasks. Read `slots.rs` before this file;
//! `request.rs` explains the meta keys used here and `response.rs` the type
//! returned.
//!
//! # Rust notes for newcomers
//!
//! `reqwest::Client` is already an `Arc` internally: cloning it is cheap
//! and shares the connection pool, which is why this file clones clients
//! freely instead of borrowing them. The `?` operator, `map_err` and the
//! `let ... else` form are introduced inline where they first appear.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use url::Url;

use super::public::{self, PublicOnly};
use super::slots::SlotManager;
use super::{Downloader, Reservation};
use crate::error::{Error, Result};
use crate::request::{
    BODY_READ_LIMIT_KEY, CRAWL_DELAY_KEY, DOWNLOAD_TIMEOUT_KEY, HANDED_OUT_KEY, PROXY_KEY, Request,
};
use crate::response::Response;
use crate::settings::Settings;
use crate::stats::Stats;

/// Downloads over HTTP/1.1 and HTTP/2 with connection pooling, transparent
/// decompression, and per-domain throttling.
///
/// Redirects are **not** followed by the client: the engine's
/// [`RedirectMiddleware`](crate::middleware::RedirectMiddleware) turns each
/// 3xx response into a new request, so every hop passes the middleware chain
/// and the `robots.txt` check. [`HttpDownloader::with_redirects`] builds a
/// downloader whose clients follow them themselves, for use outside a crawl.
///
/// Every client the downloader uses, the shared one and each one for a proxy
/// named in request meta, is built by the same recipe, so a request is sent
/// with the same options whichever path it takes. See the module
/// documentation.
pub struct HttpDownloader {
    /// The shared client used for every request without a proxy. Holds the
    /// connection pool, the user agent and the default timeout.
    client: Client,
    /// Per-host concurrency limit and politeness delay.
    slots: SlotManager,
    /// Default per-request timeout, overridable via request meta.
    timeout: Duration,
    /// Maximum response body in bytes; `0` disables the cap.
    max_bytes: u64,
    /// How `client` was built, kept so that each proxied client built later
    /// is built the same way.
    recipe: ClientRecipe,
    /// Clients built for the proxies named in request meta, by proxy URL.
    ///
    /// A `std::sync::Mutex` suffices: the lock is held only for a map lookup
    /// or insert, never across an `.await`.
    proxied: Mutex<HashMap<String, Client>>,
    /// Where the time `Crawl-delay` cost is counted
    /// ([`CRAWL_DELAY_WAITED`]), when given ([`HttpDownloader::counting`]).
    stats: Option<Arc<Stats>>,
}

/// The statistic summing the milliseconds requests waited for their slot
/// past the downloader's own delay, kept by their origin's `Crawl-delay`.
pub const CRAWL_DELAY_WAITED: &str = "downloader/crawl_delay_ms";

/// How many per-proxy clients the downloader keeps at once.
///
/// Each one owns a connection pool and TLS state, so the map cannot be
/// allowed to grow with the size of a rotating proxy list. Sixteen is
/// generous for the common case of a handful of fixed proxies and small
/// enough that the worst case stays far from any file-descriptor limit. A
/// proxy used again after its client was evicted gets a new one, built by
/// the same recipe as the first.
pub const MAX_PROXY_CLIENTS: usize = 16;

/// What a program adds to every client the downloader builds.
///
/// An `Arc` rather than a `Box` so the recipe stays cheap to share; `Send +
/// Sync` because the downloader is shared by the engine's worker tasks.
type ClientConfig = Arc<dyn Fn(ClientBuilder) -> ClientBuilder + Send + Sync>;

/// The configuration of a program that adds nothing of its own.
fn unchanged(builder: ClientBuilder) -> ClientBuilder {
    builder
}

/// Everything that decides how a client of the downloader is built, except
/// the proxy, which each request names.
struct ClientRecipe {
    /// The `User-Agent` every request sends unless it sets its own.
    user_agent: String,
    /// The client's default timeout. `fetch` sets one on each request too.
    timeout: Duration,
    /// How many redirects the client follows itself; `0` follows none and
    /// hands each 3xx response back, for the redirect middleware.
    max_redirects: usize,
    /// Whether a request may reach a private address
    /// ([`Settings::allow_private`]); off, the client resolves through
    /// [`PublicOnly`] and each hop it follows itself is held to
    /// [`public::refuse`].
    allow_private: bool,
    /// The program's own options, applied after the ones above.
    configure: ClientConfig,
}

impl ClientRecipe {
    /// The recipe of `settings`, with the program's `configure` on top.
    fn new(settings: &Settings, max_redirects: usize, configure: ClientConfig) -> Self {
        Self {
            user_agent: settings.user_agent.clone(),
            timeout: settings.download_timeout(),
            max_redirects,
            allow_private: settings.allow_private,
            configure,
        }
    }

    /// Builds a client, through `proxy` when one is given.
    ///
    /// **The only routine that builds a client.** The shared client and every
    /// proxied one come from here, so none can be missing what another has.
    /// The settings go first and the program's configuration after them, so
    /// the program's choice wins where both set something; the proxy goes
    /// last, so that a `no_proxy()` in the configuration, which clears every
    /// proxy set before it, cannot silently send a proxied request direct.
    fn client(&self, proxy: Option<&str>) -> Result<Client> {
        // `none()` for 0, else `limited`; in a test build each hop the
        // client follows is refused an address off the machine, as `fetch`
        // refuses the first.
        let mut builder = Client::builder()
            .user_agent(&self.user_agent)
            .timeout(self.timeout)
            .redirect(redirects(self.max_redirects, self.allow_private));
        // A client kept off private networks takes no proxy from the
        // environment (`HTTPS_PROXY`, `ALL_PROXY`): a proxy resolves the
        // name itself, so `PublicOnly` would be asked about the proxy's
        // name alone and a public name pointing at a private address would
        // be fetched through it. First, so a proxy the program configures
        // or a request names (below) is still used: that one is a person's
        // choice, and theirs to keep off their network.
        if !self.allow_private {
            builder = builder.no_proxy();
        }
        // `(self.configure)(..)`: the parentheses call the function the field
        // holds, where `self.configure(..)` would look for a method.
        let mut builder = (self.configure)(builder);
        if let Some(proxy) = proxy {
            builder = builder.proxy(reqwest::Proxy::all(proxy)?);
        }
        // Last, so the program's configuration cannot replace it: in a test
        // build, a resolver that answers loopback names only.
        builder = crate::hermetic::guard(builder);
        // After it, and over it: a crawl kept off private networks resolves
        // every name through `PublicOnly`, which asks the resolver the guard
        // would have installed (`PublicOnly::of_this_build`), so a test
        // build stays on the machine. Not a proxied client's: the one name
        // it resolves is its proxy's, a person's choice (above), which most
        // often sits on a private network; the site's name is the proxy's
        // to resolve, and a site written as an address is refused in
        // `fetch` either way.
        if !self.allow_private && proxy.is_none() {
            builder = builder.dns_resolver(PublicOnly::of_this_build());
        }
        // `build()` returns `Result<Client, reqwest::Error>`. The `?`
        // operator unwraps the `Ok` or returns early with the `Err`,
        // converting it into the crate's `Error` through `From`.
        Ok(builder.build()?)
    }
}

impl HttpDownloader {
    /// Builds a downloader from the settings. Redirects are returned as 3xx
    /// responses for the middleware chain to handle.
    pub fn new(settings: &Settings) -> Result<Self> {
        Self::from_recipe(
            settings,
            ClientRecipe::new(settings, 0, Arc::new(unchanged)),
        )
    }

    /// Builds a downloader whose clients follow up to `max_redirects`
    /// redirects themselves, for one-off fetches that do not run through the
    /// middleware chain. A proxied request follows them too.
    pub fn with_redirects(settings: &Settings) -> Result<Self> {
        let recipe = ClientRecipe::new(settings, settings.max_redirects, Arc::new(unchanged));
        Self::from_recipe(settings, recipe)
    }

    /// Builds a downloader like [`HttpDownloader::new`], with the program's
    /// own options added to every client it builds.
    ///
    /// `configure` is given a builder already set up from the settings (user
    /// agent, timeout, no redirects followed) and returns it with whatever
    /// the program needs: default headers, root or client certificates,
    /// `https_only`, connection-pool limits. It is called once for the
    /// shared client, here, and again for each proxy named in request meta,
    /// the first time that proxy is used and again whenever the proxy cache
    /// ([`MAX_PROXY_CLIENTS`]) has evicted its client. So it is `Fn`, not
    /// `FnOnce`: clone into each builder what it adds, such as a
    /// `reqwest::Certificate`.
    ///
    /// Two things are better said elsewhere:
    ///
    /// * **The timeout.** `fetch` sets a timeout on every request, from the
    ///   `download_timeout_secs` setting or the `download_timeout` meta, so a
    ///   `timeout` set here is replaced. `connect_timeout` and
    ///   `read_timeout` do apply.
    /// * **A proxy.** Name it in request meta ([`PROXY_KEY`], which
    ///   `HttpProxyMiddleware` fills in). A proxy set here is tried before
    ///   the one a request names, and wins for every URL it matches.
    ///
    /// A redirect policy set here replaces the crawl's, and the redirect
    /// middleware and the `robots.txt` check then no longer see each hop.
    ///
    /// # Errors
    ///
    /// Fails when the shared client cannot be built, for example because
    /// `configure` added a certificate the TLS backend refuses. A proxied
    /// client that cannot be built fails the request that needed it.
    pub fn with_client_config(
        settings: &Settings,
        configure: impl Fn(ClientBuilder) -> ClientBuilder + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::from_recipe(
            settings,
            ClientRecipe::new(settings, 0, Arc::new(configure)),
        )
    }

    /// Builds the shared client from `recipe` and takes the throttling limits
    /// from the settings.
    fn from_recipe(settings: &Settings, recipe: ClientRecipe) -> Result<Self> {
        Ok(Self {
            client: recipe.client(None)?,
            slots: SlotManager::with_idle_lifetime(
                settings.concurrent_requests_per_domain,
                settings.download_delay(),
                settings.slot_lifetime(),
            ),
            timeout: settings.download_timeout(),
            max_bytes: settings.download_max_bytes,
            recipe,
            proxied: Mutex::new(HashMap::new()),
            stats: None,
        })
    }

    /// This downloader, counting in `stats` the time `Crawl-delay` cost
    /// ([`CRAWL_DELAY_WAITED`]). `CrawlerBuilder` gives the downloader it
    /// builds the crawl's.
    #[must_use]
    pub fn counting(mut self, stats: Arc<Stats>) -> Self {
        self.stats = Some(stats);
        self
    }

    /// The client for `request`: the shared one, or one built for the proxy
    /// named in its [`PROXY_KEY`] meta.
    fn client_for(&self, request: &Request) -> Result<Client> {
        // `let ... else`: bind the `Some` payload, or run the `else` block,
        // which must diverge (here: return). It reads as "if there is no
        // proxy, we are done", keeping the common path flat.
        let Some(proxy) = request.meta_value::<String>(PROXY_KEY) else {
            return Ok(self.client.clone());
        };
        // Lock the cache. `PoisonError::into_inner` recovers the map if a
        // thread panicked while holding the lock (see `slots.rs`).
        let mut proxied = self.proxied.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = proxied.get(&proxy) {
            return Ok(client.clone());
        }
        // First time this proxy is seen, or first time since its client was
        // evicted: build one by the shared client's recipe, plus the proxy,
        // and remember it. Building a client is comparatively expensive (TLS
        // setup), hence the cache.
        let client = self.recipe.client(Some(&proxy))?;
        // Keep the cache bounded. Each entry is a whole `Client`, which owns
        // an idle-connection pool, TLS session state and a pool timer, so an
        // unbounded map is not a slow leak but a file-descriptor exhaustion:
        // a spider rotating through thousands of proxies would climb to the
        // process limit and then fail every connect with no clue why.
        //
        // Evicting an arbitrary entry is deliberate. A rotating list has no
        // hot subset to preserve, so tracking recency would cost more than
        // it saves; the worst case is rebuilding a client that is used again
        // later, which is the same cost as the first time. Dropping the
        // `Client` here does not disturb requests already in flight: they
        // hold their own reference and finish normally.
        if proxied.len() >= MAX_PROXY_CLIENTS
            && let Some(evict) = proxied.keys().next().cloned()
        {
            proxied.remove(&evict);
        }
        // `proxy` (the `String`) is moved into the map as the key.
        proxied.insert(proxy, client.clone());
        Ok(client)
    }
}

#[async_trait]
impl Downloader for HttpDownloader {
    /// Keeps `request`'s place in its host's slot, by the number the engine
    /// gave it as the scheduler handed it out.
    fn reserve_place(&self, request: &Request) -> Reservation {
        self.slots
            .hold_place(
                request.domain().unwrap_or(""),
                request.meta_value::<u64>(HANDED_OUT_KEY).unwrap_or(0),
            )
            .map_or_else(Reservation::none, Reservation::held)
    }

    /// Waits for the host's slot, sends the request, streams the body under
    /// the size cap, and wraps everything in a `Response`.
    async fn fetch(&self, request: &Request) -> Result<Response> {
        // Take a throttling permit before doing anything else and hold it
        // in a named binding until the end of the function. The name starts
        // with an underscore to silence the unused-variable warning while
        // still keeping the value alive; a bare `let _ =` would drop the
        // permit immediately and remove the limit.
        if !self.recipe.allow_private
            && let Some(host) = request.url.host_str()
            && public::refuse(host).is_err()
        {
            return Err(Error::dropped(public::REFUSED));
        }
        refuse_off_machine(request)?;
        let permit = self
            .slots
            .acquire(
                request.domain().unwrap_or(""),
                crawl_delay(request),
                request.meta_value::<u64>(HANDED_OUT_KEY).unwrap_or(0),
            )
            .await?;
        if let Some(stats) = &self.stats
            && !permit.crawl_delayed().is_zero()
        {
            let waited = i64::try_from(permit.crawl_delayed().as_millis()).unwrap_or(i64::MAX);
            stats.add(CRAWL_DELAY_WAITED, waited);
        }
        // `reqwest` builds requests with a builder object that is moved
        // through each call, hence the `mut builder` reassignments below.
        // `clone()` on method, URL and headers because the builder wants
        // owned values and `request` is only borrowed.
        let mut builder = self
            .client_for(request)?
            .request(request.method.clone(), request.url.clone())
            .headers(request.headers.clone());
        // Per-request timeout from meta (in seconds), else the default.
        // `map_or(default, f)` applies `f` to the `Some` case and yields
        // `default` for `None`. A zero timeout would fail instantly, so the
        // meta value is clamped to at least one second.
        let timeout = request
            .meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY)
            .map_or(self.timeout, |secs| Duration::from_secs(secs.max(1)));
        builder = builder.timeout(timeout);
        // `&request.body` borrows the `Option<Bytes>` so the `if let` does
        // not move the body out of the request. `Bytes::clone` is cheap: it
        // is reference-counted, not a byte copy.
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }
        // `send` resolves once the headers have arrived; the body is
        // streamed afterwards. `map_err` rewrites the `reqwest::Error` into
        // the crate's error so that a timeout becomes `Error::Timeout`.
        let mut response = builder
            .send()
            .await
            .map_err(|err| Self::map_error(err, timeout))?;
        // Copy the metadata out now: reading the body below needs `&mut
        // response`, and the borrow checker would not allow us to keep
        // borrows of the URL and headers alive across that.
        let url = response.url().clone();
        let status = response.status();
        let headers = response.headers().clone();
        // The most of the body this request reads, when it says; see
        // `BODY_READ_LIMIT_KEY`. Within `max_bytes`, the cap never refuses:
        // the read stops first.
        let read_limit = request.meta_value::<u64>(BODY_READ_LIMIT_KEY);
        let past_the_cap = |len: u64| {
            self.max_bytes > 0
                && len > self.max_bytes
                && read_limit.is_none_or(|limit| limit > self.max_bytes)
        };
        // First size check, against the advertised `Content-Length`, so an
        // obviously oversized body is refused before any of it is read.
        // `is_some_and` returns `false` for `None` (unknown length).
        if response.content_length().is_some_and(past_the_cap) {
            return Err(Error::BodyTooLarge {
                limit: self.max_bytes,
            });
        }
        // Read the body chunk by chunk rather than with `bytes()` so the cap
        // can be enforced on the true size, whatever the header claimed,
        // and so a chunked response with no length header is still bounded.
        // `BytesMut` is a growable byte buffer that can be frozen into an
        // immutable `Bytes` at the end without copying.
        let mut body = bytes::BytesMut::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| Self::map_error(err, timeout))?
        {
            // The read limit: keep what fits under it and read no further.
            // Dropping the response closes the connection unread.
            if let Some(limit) = read_limit {
                let room =
                    usize::try_from(limit.saturating_sub(body.len() as u64)).unwrap_or(usize::MAX);
                if chunk.len() >= room {
                    body.extend_from_slice(&chunk[..room]);
                    break;
                }
            }
            // Second size check, before appending, so memory never exceeds
            // the cap even briefly. `as u64` widens the `usize` sum.
            if past_the_cap((body.len() + chunk.len()) as u64) {
                return Err(Error::BodyTooLarge {
                    limit: self.max_bytes,
                });
            }
            body.extend_from_slice(&chunk);
        }
        // The response carries a clone of the request so downstream code
        // (middlewares, the spider) can see what was asked for.
        Ok(Response::new(
            request.clone(),
            url,
            status,
            headers,
            body.freeze(),
        ))
        // `permit` is dropped here, releasing the host's slot.
    }
}

/// The client's redirect policy: up to `max` hops, each held to
/// [`crate::hermetic::redirects`]'s check, and, with `allow_private` off,
/// refused when it names a private address ([`public::refuse`]), which no
/// resolver is asked about.
fn redirects(max: usize, allow_private: bool) -> reqwest::redirect::Policy {
    if allow_private || max == 0 {
        return crate::hermetic::redirects(max);
    }
    reqwest::redirect::Policy::custom(move |attempt| {
        let hermetic = attempt
            .url()
            .host_str()
            .map(crate::hermetic::refuse_ip)
            .transpose();
        let private = attempt.url().host_str().map(public::refuse).transpose();
        if let Err(refused) = hermetic {
            attempt.error(refused)
        } else if let Err(refused) = private {
            attempt.error(refused)
        } else if attempt.previous().len() > max {
            // `previous` holds the first URL too, as `Policy::limited`
            // counts it.
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

/// The least delay `request` asks to be kept from the request to its host
/// before it: its [`CRAWL_DELAY_KEY`] meta value, the `Crawl-delay` the robots
/// middleware read for its origin, or none.
fn crawl_delay(request: &Request) -> Duration {
    request
        .meta_value::<u64>(CRAWL_DELAY_KEY)
        .map_or(Duration::ZERO, Duration::from_millis)
}

/// Refuses, in a test build, a request for an address off the machine or
/// through a proxy at one, before anything else: no resolver is asked about
/// an address, so the client's cannot refuse it (`crate::hermetic`).
fn refuse_off_machine(request: &Request) -> Result<()> {
    // A proxy written without a scheme is one `reqwest` reads as `http`.
    let proxy = request.meta_value::<String>(PROXY_KEY).and_then(|proxy| {
        Url::parse(&proxy)
            .or_else(|_| Url::parse(&format!("http://{proxy}")))
            .ok()
    });
    for url in std::iter::once(&request.url).chain(proxy.as_ref()) {
        if let Some(host) = url.host_str() {
            crate::hermetic::refuse_ip(host)?;
        }
    }
    Ok(())
}

impl HttpDownloader {
    /// Converts a `reqwest` failure into the crate's error, singling out
    /// timeouts so the retry middleware can treat them differently and so
    /// the message can say which limit was hit.
    fn map_error(err: reqwest::Error, timeout: Duration) -> Error {
        if public::refused_beneath(&err) {
            Error::dropped(public::REFUSED)
        } else if err.is_timeout() {
            Error::Timeout(timeout)
        } else {
            Error::Http(err)
        }
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;

    /// Proves the downloader reads a request's `Crawl-delay` from its meta,
    /// as the robots middleware fills it in, and none from a request
    /// without one.
    #[test]
    fn a_requests_crawl_delay_is_read_from_its_meta() -> Result<()> {
        let mut request = Request::get("https://example.com/")?;
        assert_eq!(crawl_delay(&request), Duration::ZERO);
        request.fill_meta(CRAWL_DELAY_KEY, &1500_u64)?;
        assert_eq!(crawl_delay(&request), Duration::from_millis(1500));
        Ok(())
    }

    /// Proves a downloader kept off private networks refuses a private
    /// address, however the URL writes it, as a dropped request before
    /// anything is sent, and that one allowed them does not refuse it.
    #[tokio::test]
    async fn a_private_address_is_refused_with_allow_private_off() -> Result<()> {
        let kept = HttpDownloader::new(&Settings {
            allow_private: false,
            ..Settings::default()
        })?;
        for url in [
            "http://127.0.0.1:9/",
            "http://[::1]:9/",
            "http://10.0.0.5/",
            "http://169.254.169.254/latest/meta-data/",
            "http://localhost:9/",
        ] {
            match kept.fetch(&Request::get(url)?).await {
                Err(Error::Dropped(reason)) => assert_eq!(reason, public::REFUSED, "{url}"),
                other => panic!("{url} must be dropped as private: {other:?}"),
            }
        }
        let allowed = HttpDownloader::new(&Settings::default())?;
        let answer = allowed.fetch(&Request::get("http://127.0.0.1:9/")?).await;
        assert!(
            !matches!(answer, Err(Error::Dropped(_))),
            "allowed, a loopback address is fetched: {answer:?}"
        );
        Ok(())
    }

    /// Proves a proxy a request names is reached whether it is written as
    /// a name or as an address, with `allow_private` off: the proxy is the
    /// person's choice, and the site's address, which the proxy resolves,
    /// is never this client's to look up.
    #[tokio::test]
    async fn a_named_proxy_is_used_as_its_address_is() -> Result<()> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut asked = [0u8; 2048];
                    let _ = socket.read(&mut asked).await;
                    let _ = socket
                        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 7\r\n\r\nproxied")
                        .await;
                });
            }
        });
        let kept = HttpDownloader::new(&Settings {
            allow_private: false,
            ..Settings::default()
        })?;
        for proxy in [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ] {
            let request = Request::get("http://news.test/a")?.with_meta(PROXY_KEY, &proxy)?;
            let answer = kept.fetch(&request).await;
            assert!(
                matches!(&answer, Ok(response) if response.status == 200),
                "through {proxy}: {answer:?}"
            );
        }
        Ok(())
    }

    /// Proves the per-proxy client cache stays bounded.
    ///
    /// Each entry owns a connection pool, TLS session state and a pool
    /// timer, so an unbounded map is not a slow leak but file-descriptor
    /// exhaustion: a spider rotating through a long proxy list would climb
    /// to the process limit and then fail every connect, reported only as a
    /// generic HTTP error on each request with nothing naming the cause.
    ///
    /// No network is touched; building a client only prepares the pool.
    #[test]
    fn the_proxy_client_cache_is_bounded() -> Result<()> {
        let downloader = HttpDownloader::new(&Settings::default())?;
        for index in 0..MAX_PROXY_CLIENTS * 3 {
            let request = Request::get("https://example.com/")?
                .with_meta(PROXY_KEY, &format!("http://proxy{index}.test:8080"))?;
            downloader.client_for(&request)?;
        }
        let held = downloader
            .proxied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        assert!(
            held <= MAX_PROXY_CLIENTS,
            "the cache must not grow with the proxy list: {held} clients"
        );
        Ok(())
    }

    /// Proves the cache is still a cache: asking twice for the same proxy
    /// builds one client, so the bound above did not turn it into a
    /// build-every-time path.
    #[test]
    fn the_same_proxy_is_only_built_once() -> Result<()> {
        let downloader = HttpDownloader::new(&Settings::default())?;
        let request = Request::get("https://example.com/")?
            .with_meta(PROXY_KEY, &"http://proxy.test:8080".to_owned())?;
        downloader.client_for(&request)?;
        downloader.client_for(&request)?;
        assert_eq!(
            downloader
                .proxied
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len(),
            1
        );
        Ok(())
    }
}
