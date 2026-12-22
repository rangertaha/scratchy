//! Downloader middleware trait and chain.
//!
//! A downloader middleware is a small object that gets to look at every
//! request just before it is downloaded, every response just after, and
//! every download error. The `DownloaderMiddleware` trait declares the three
//! hooks; each has a default body that passes things through unchanged, so
//! an implementation only overrides the hooks it cares about.
//!
//! `DownloaderMiddlewareChain` is the ordered list the engine actually
//! calls. It runs `process_request` forward (first registered first) and
//! `process_response` and `process_error` backward, which makes the first
//! registered middleware the outermost layer around the downloader. Each
//! chain method stops at the first middleware that does not say "continue",
//! so a cache hit or a `robots.txt` refusal short-circuits everything after
//! it.
//!
//! The three `*Flow` enums are how a hook tells the chain what to do next.
//! They carry the request or response *by value* (the hook owns it) so a
//! middleware can freely edit, replace, or discard it without any copying.
//!
//! `DownloaderMiddlewareChain::download` walks one request through the chain
//! and a downloader and says what came of it, reporting each download,
//! discard and final failure to a [`DownloadObserver`] as it happens. It is
//! the one walk: the engine sends every page through it, and a middleware
//! that must fetch something of its own on the side, as `robots.txt` has to,
//! sends that through it too. Its documentation says what went wrong when
//! there were two.
//!
//! This file reads no settings and records no stats itself; the individual
//! middlewares under `builtin` do that, and the observer a caller passes
//! decides what a download counts in.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;
use tracing::{debug, warn};
use url::Url;

use crate::downloader::Downloader;
use crate::error::{Error, Result};
use crate::request::{RedactedUrl, Request};
use crate::response::Response;
use crate::shown::shown;
use crate::spider::Spider;

/// What [`DownloaderMiddlewareChain::download`] made of one request.
///
/// A final download error is not a variant: it is the `Err` of the call, as
/// it is from [`Downloader::fetch`].
///
/// `Debug` is written by hand below, so the URL of what was dropped is shown
/// without its user name and password.
pub enum Downloaded {
    /// A response every middleware let through.
    Response(Response),
    /// A middleware asked for this request to be sent instead: a retry, or
    /// the next hop of a redirect. The engine would put it on the queue; a
    /// caller of `download` sends it itself, or gives up.
    Reschedule(Request),
    /// A middleware discarded the request, or the response to it.
    Dropped {
        /// Whether a `process_request` hook discarded the request or a
        /// `process_response` hook the response. The engine reports the two
        /// as different signals, so a walk that forgot which it was could not
        /// be reported at all.
        side: Side,
        /// The URL of what was discarded.
        url: Url,
        /// Why it was discarded.
        reason: String,
    },
}

/// Prints every variant as a derived `Debug` would, with the dropped URL shown
/// through [`RedactedUrl`]; a response and a request print through their own
/// `Debug`, which redacts them the same way. It used to be derived, and
/// printed the password of a signed-in URL a middleware dropped.
impl std::fmt::Debug for Downloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Response(response) => f.debug_tuple("Response").field(response).finish(),
            Self::Reschedule(request) => f.debug_tuple("Reschedule").field(request).finish(),
            Self::Dropped { side, url, reason } => f
                .debug_struct("Dropped")
                .field("side", side)
                .field("url", &RedactedUrl(url))
                .field("reason", reason)
                .finish(),
        }
    }
}

/// Which half of the chain discarded something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// A `process_request` hook dropped the request before it was sent.
    Request,
    /// A `process_response` hook dropped the response.
    Response,
}

/// What a walk through [`DownloaderMiddlewareChain::download`] reports as it
/// happens, for a caller that counts or signals downloads.
///
/// Every method has an empty default body, so an observer implements only
/// the events it wants. They are plain functions, not `async`: they are
/// called in the middle of the walk and must not hold it up. The engine's
/// observer turns them into the `ResponseDownloaded`, `RequestDropped`,
/// `ResponseIgnored` and `DownloadError` signals, which are what the
/// `downloader/*` statistics count.
pub trait DownloadObserver: Send + Sync {
    /// The downloader returned `response`, before any `process_response` hook
    /// saw it. A response a middleware produced itself (a cache hit, a
    /// `process_error` hook answering) was not downloaded and is not reported.
    ///
    /// `latency` is how long the downloader took over it, from the request
    /// handed to it to the response with its body read: Scrapy's
    /// `download_latency`.
    fn fetched(&self, _response: &Response, _latency: Duration) {}

    /// A `process_request` hook discarded the request for `url`, for
    /// `reason`, before it was sent.
    fn dropped(&self, _url: &Url, _reason: &str) {}

    /// A `process_response` hook discarded `response`, for `reason`.
    fn ignored(&self, _response: &Response, _reason: &str) {}

    /// The walk gave up on `request`: `error`, from the downloader or a hook,
    /// reached the end of the `process_error` hooks unclaimed, or a
    /// `process_error` hook failed with it.
    fn failed(&self, _request: &Request, _error: &Error) {}
}

/// What a middleware decided about an outgoing request.
///
/// A `process_request` hook receives the `Request` by value, which in Rust
/// means it now *owns* it: the caller gave it away and can no longer use it.
/// The hook must therefore hand the request back inside one of these
/// variants (or replace it with a response), otherwise the request would
/// simply be dropped when the hook returns. This is why the enum carries
/// data instead of being a plain "continue / stop" flag.
#[derive(Debug)]
pub enum RequestFlow {
    /// Pass the (possibly modified) request to the next middleware.
    Continue(Request),
    /// Skip the download and treat this as the response.
    Respond(Response),
    /// Discard the request.
    Drop {
        /// The discarded request.
        request: Request,
        /// Why it was discarded.
        reason: String,
    },
}

/// What a middleware decided about an incoming response.
///
/// Like `RequestFlow`, this hands ownership of the response (or of a fresh
/// request) back to the chain.
#[derive(Debug)]
pub enum ResponseFlow {
    /// Pass the (possibly modified) response to the next middleware.
    Continue(Response),
    /// Discard the response and schedule this request instead. When it is
    /// the same request again (same method, URL and body) the engine marks
    /// it `dont_filter` so the duplicate filter accepts it; a different
    /// request, such as a redirect target, is filtered like any other.
    Reschedule(Request),
    /// Discard the response.
    Drop {
        /// The discarded response.
        response: Response,
        /// Why it was discarded.
        reason: String,
    },
}

/// What a middleware decided about a download error.
///
/// `process_error` only borrows the failed request (`&Request`), so there
/// is nothing to hand back on `Continue`. A middleware that wants to retry
/// clones the request and returns the clone in `Reschedule`.
#[derive(Debug)]
pub enum ErrorFlow {
    /// Let the next middleware handle the error.
    Continue,
    /// Schedule this request instead; the same request again is marked
    /// `dont_filter` by the engine, a different one is filtered normally.
    Reschedule(Request),
    /// Treat this as the response.
    Respond(Response),
}

/// Hooks around the downloader.
///
/// Implement this trait to intercept traffic. Every hook is `async`, so an
/// implementation may itself perform network calls (the `robots.txt`
/// middleware does). Rust does not yet let a plain trait method be `async`
/// when the trait is used through `dyn`, so the `#[async_trait]` attribute
/// rewrites each `async fn` into one returning a boxed future; users of the
/// trait never see that transformation, they just write `async fn`.
///
/// `Send + Sync` are the "supertraits" every implementor must satisfy:
/// `Send` means the value may be moved to another thread, `Sync` means it
/// may be shared between threads through `&`. The engine runs hooks on a
/// multi-threaded `tokio` runtime and shares one middleware instance across
/// all in-flight requests, so both are required. Any shared mutable state
/// inside a middleware therefore has to live behind a lock or an atomic.
///
/// # A value a middleware fills in for one attempt
///
/// A value a middleware builds from its own settings for the download at
/// hand, a user agent, a timeout, a proxy, a default header, a sign-in, is
/// filled in with `Request::fill_header` or `Request::fill_meta` rather than
/// set directly. They record it as the middleware's (`request::FILLED_KEY`),
/// so a hop and a queue drop it and the chain fills it in again, from the
/// settings of the crawl that sends the next attempt, while a value the spider
/// set is kept. Set directly, it is written to a queue as if the spider had
/// set it, and a crawl resumed with other settings sends the old value on
/// every request that went back to the queue after a download: a retry, a
/// redirect within the origin, a page no callback handled. What a middleware
/// writes about the request's history, such as the retry count, is set
/// directly and goes with the request. Nothing yet checks that every
/// built-in fills its values this way; a new middleware has to be reviewed
/// for it.
///
/// # A credential a middleware adds
///
/// A request can go back to the scheduler after the chain has run on it (a
/// retry, a redirect within one origin, a cancelled download), and a
/// persistent scheduler writes it to disk. So a middleware that adds a
/// credential marks the header value sensitive
/// (`HeaderValue::set_sensitive(true)`), which `Request` never serialises,
/// and adds it on every download instead of trusting a request that has been
/// through the chain before to still carry it. `HttpAuthMiddleware` and
/// `CookiesMiddleware` do both, and `HttpProxyMiddleware` does the same for
/// the credentials in its proxy URL. Without the rule the queue stored
/// session cookies, basic credentials and proxy passwords in plain text;
/// `crawl/tests/it/credentials.rs` sends a request through every built-in
/// that adds one and fails if any survives serialisation.
#[async_trait]
pub trait DownloaderMiddleware: Send + Sync {
    /// Name used in logs.
    fn name(&self) -> &str;

    /// Called for every request before it is downloaded.
    ///
    /// The default implementation passes the request through untouched. The
    /// `_spider` parameter's leading underscore tells the compiler the
    /// default body intentionally ignores it; an override may name it
    /// `spider` and use it.
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        Ok(RequestFlow::Continue(request))
    }

    /// Called for every response before it reaches the spider middlewares.
    ///
    /// The default passes the response through untouched.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        Ok(ResponseFlow::Continue(response))
    }

    /// Called when the downloader fails, or when any middleware's
    /// `process_request` or `process_response` returns an error.
    ///
    /// The default declines to handle the error so the next middleware (or
    /// finally the engine) gets a turn.
    async fn process_error(
        &self,
        _request: &Request,
        _error: &Error,
        _spider: &dyn Spider,
    ) -> Result<ErrorFlow> {
        Ok(ErrorFlow::Continue)
    }
}

/// An ordered set of downloader middlewares.
///
/// `#[derive(Default, Clone)]` asks the compiler to write two impls for us:
/// `Default` produces an empty chain (an empty `Vec`), and `Clone` copies
/// the list. Cloning is cheap because each entry is an `Arc`, so only the
/// reference counts are bumped, not the middlewares themselves.
#[derive(Default, Clone)]
pub struct DownloaderMiddlewareChain {
    /// The middlewares in registration order.
    ///
    /// `Arc<dyn DownloaderMiddleware>` is a thread-safe, reference-counted
    /// pointer to *some* type implementing the trait. `dyn` means the
    /// concrete type is decided at run time (dynamic dispatch), which is what
    /// lets one `Vec` hold a retry middleware next to a redirect middleware.
    /// `Arc` rather than `Box` because the engine clones the chain and shares
    /// it across tasks.
    items: Vec<Arc<dyn DownloaderMiddleware>>,
}

impl DownloaderMiddlewareChain {
    /// Creates an empty chain.
    ///
    /// `#[must_use]` makes the compiler warn if a caller discards the
    /// returned value, because creating a chain and ignoring it is almost
    /// certainly a mistake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a middleware.
    ///
    /// Takes `&mut self` because the method changes the chain; a plain
    /// `&self` would only allow reading it.
    pub fn push(&mut self, middleware: Arc<dyn DownloaderMiddleware>) {
        self.items.push(middleware);
    }

    /// Names of the middlewares in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        // An iterator chain: walk the entries, turn each into its name, and
        // collect the names into a new `Vec`. The closure `|item| item.name()`
        // is an anonymous function applied to each element.
        self.items.iter().map(|item| item.name()).collect()
    }

    /// Number of middlewares.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the chain is empty.
    ///
    /// Clippy requires this alongside `len` so callers can write
    /// `is_empty()` rather than `len() == 0`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Runs `process_request` in order, stopping at the first middleware
    /// that does not continue.
    ///
    /// `mut request` in the parameter list means this function owns the
    /// request and may reassign the variable; each hook takes it by value
    /// and hands back a possibly edited one in `RequestFlow::Continue`.
    pub async fn process_request(
        &self,
        mut request: Request,
        spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // `&self.items` borrows the vector so the loop yields `&Arc<..>`
        // references rather than moving the entries out.
        for middleware in &self.items {
            // `.await` suspends this task until the hook's future completes;
            // the `?` then unwraps `Ok` or returns the `Err` to our caller
            // immediately, which is how a failing hook aborts the chain.
            match middleware.process_request(request, spider).await? {
                // The hook gave the request back: thread it into the next.
                RequestFlow::Continue(next) => request = next,
                // Respond or Drop: stop here and report the decision.
                other => return Ok(other),
            }
        }
        Ok(RequestFlow::Continue(request))
    }

    /// Runs `process_response` in reverse order, stopping at the first
    /// middleware that does not continue.
    pub async fn process_response(
        &self,
        mut response: Response,
        spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        // `.rev()` walks the list backwards so the middleware registered
        // first sees the response last, making it the outermost layer.
        for middleware in self.items.iter().rev() {
            match middleware.process_response(response, spider).await? {
                ResponseFlow::Continue(next) => response = next,
                other => return Ok(other),
            }
        }
        Ok(ResponseFlow::Continue(response))
    }

    /// Runs `process_error` in reverse order, stopping at the first
    /// middleware that handles the error.
    pub async fn process_error(
        &self,
        request: &Request,
        error: &Error,
        spider: &dyn Spider,
    ) -> Result<ErrorFlow> {
        // Errors travel outward like responses, so the same reverse walk.
        for middleware in self.items.iter().rev() {
            match middleware.process_error(request, error, spider).await? {
                // Nothing to thread through here: the request is only
                // borrowed, so "continue" carries no data.
                ErrorFlow::Continue => {}
                other => return Ok(other),
            }
        }
        Ok(ErrorFlow::Continue)
    }

    /// Sends `request` through this chain and `downloader` and says what came
    /// of it, telling `observer` about each download, discard and final
    /// failure on the way.
    ///
    /// # The one walk
    ///
    /// **Every request sent through downloader middlewares goes through
    /// here**: the engine's pages, and anything a middleware fetches on the
    /// side. A new fetch routes through this method with an observer, and does
    /// not call `process_request`, `process_response` or `process_error` on a
    /// chain itself; `crawl/tests/it/one_walker.rs` reads the source and fails
    /// on such a call anywhere else.
    ///
    /// There were two walks, and they drifted. The engine had its own, which
    /// emitted the signals the `downloader/*` statistics count. A second was
    /// added here for the `robots.txt` fetch, which emitted none, and its
    /// result could not say which half of the chain had dropped a request, so
    /// the engine's two drop signals could not have been rebuilt from it. The
    /// middlewares count whatever passes them, whichever walk sent it, so a
    /// failing `robots.txt` crawl reported 22 retries and 11 requests given up
    /// on, while `downloader/response_count` said nothing had been downloaded
    /// but the 11 pages, none of which was retried. Rules about the walk, such
    /// as "a failing `process_request` is offered to `process_error`", had to
    /// be written, and kept true, twice.
    ///
    /// # The walk
    ///
    /// `process_request` inward, then the download, then `process_response`
    /// outward, with a failure at any step, the request side included,
    /// offered to `process_error`. What it leaves to the caller is everything
    /// that belongs to a crawl rather than to a download: nothing here
    /// reaches a spider middleware, the spider or a pipeline, nothing is
    /// counted as a page, and a rescheduled request is handed back rather
    /// than queued, for the caller to queue, send again, or abandon.
    ///
    /// A middleware fetching on the side gives this the chain of the
    /// middlewares *after* itself, which is what lets the fetch go out the
    /// way a page would, through the proxy, with the user agent, the default
    /// headers, the download timeout and the credentials those middlewares
    /// give a page on that host, while never passing back through the
    /// middleware that asked.
    ///
    /// # Errors
    ///
    /// The download error, or a middleware's, that no `process_error` hook
    /// turned into a response or a retry. `observer` has been told of it.
    pub async fn download(
        &self,
        request: Request,
        downloader: &dyn Downloader,
        spider: &dyn Spider,
        observer: &dyn DownloadObserver,
    ) -> Result<Downloaded> {
        // Kept for `process_error`, which is owed the request as it was
        // before a middleware that failed on it.
        let original = request.clone();
        let request = match self.process_request(request, spider).await {
            Ok(RequestFlow::Continue(request)) => request,
            // A middleware (for example the HTTP cache) answered without a
            // network round trip; the response still gets the response-side
            // hooks, and is not reported as downloaded.
            Ok(RequestFlow::Respond(response)) => {
                return self.finish(response, spider, observer).await;
            }
            Ok(RequestFlow::Drop { request, reason }) => {
                debug!(url = %RedactedUrl(&request.url), reason, "request dropped");
                observer.dropped(&request.url, &reason);
                return Ok(Downloaded::Dropped {
                    side: Side::Request,
                    url: request.url,
                    reason,
                });
            }
            Err(err) => {
                warn!(url = %RedactedUrl(&original.url), error = %shown(&err), "downloader middleware failed on request");
                return self.recover(&original, err, spider, observer).await;
            }
        };
        let sent = Instant::now();
        match downloader.fetch(&request).await {
            Ok(response) => {
                observer.fetched(&response, sent.elapsed());
                self.finish(response, spider, observer).await
            }
            Err(err) => self.recover(&request, err, spider, observer).await,
        }
    }

    /// The response half of [`DownloaderMiddlewareChain::download`], for a
    /// downloaded response and for one a middleware produced itself.
    async fn finish(
        &self,
        response: Response,
        spider: &dyn Spider,
        observer: &dyn DownloadObserver,
    ) -> Result<Downloaded> {
        // Cloned before the response is moved into the chain, in case a hook
        // fails and `process_error` needs to be told which request it was.
        let request = response.request.clone();
        match self.process_response(response, spider).await {
            Ok(ResponseFlow::Continue(response)) => Ok(Downloaded::Response(response)),
            Ok(ResponseFlow::Reschedule(request)) => Ok(Downloaded::Reschedule(request)),
            Ok(ResponseFlow::Drop { response, reason }) => {
                debug!(url = %RedactedUrl(&response.url), reason, "response dropped");
                observer.ignored(&response, &reason);
                Ok(Downloaded::Dropped {
                    side: Side::Response,
                    url: response.url,
                    reason,
                })
            }
            Err(err) => {
                warn!(url = %RedactedUrl(&request.url), error = %shown(&err), "downloader middleware failed on response");
                // `recover` can call `finish` again (when a hook answers an
                // error with a response), so the two are mutually recursive.
                // An `async fn` calling itself indirectly would have an
                // infinitely sized future; `Box::pin` puts this call on the
                // heap, breaking the cycle.
                Box::pin(self.recover(&request, err, spider, observer)).await
            }
        }
    }

    /// The error half of [`DownloaderMiddlewareChain::download`]: offers
    /// `err` to the `process_error` hooks and acts on the first verdict.
    ///
    /// This is how the retry middleware works: it sees the error, decides the
    /// request deserves another attempt, and returns `ErrorFlow::Reschedule`.
    async fn recover(
        &self,
        request: &Request,
        err: Error,
        spider: &dyn Spider,
        observer: &dyn DownloadObserver,
    ) -> Result<Downloaded> {
        match self.process_error(request, &err, spider).await {
            Ok(ErrorFlow::Reschedule(request)) => Ok(Downloaded::Reschedule(request)),
            Ok(ErrorFlow::Respond(response)) => self.finish(response, spider, observer).await,
            // Nobody claimed it, so it is final.
            Ok(ErrorFlow::Continue) => {
                observer.failed(request, &err);
                Err(err)
            }
            // The hook itself failed: the more recent cause is reported.
            Err(hook_err) => {
                observer.failed(request, &hook_err);
                Err(hook_err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::{response, spider};
    use http::StatusCode;

    /// A downloader that answers every request with one status, or fails.
    struct Fixed(Option<StatusCode>);

    #[async_trait]
    impl Downloader for Fixed {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            let Some(status) = self.0 else {
                return Err(Error::Timeout(std::time::Duration::from_secs(1)));
            };
            let mut answer = response(request.url.as_str(), status)?;
            answer.request = request.clone();
            Ok(answer)
        }
    }

    /// Tags every request on its way in, so a test can see the request the
    /// downloader was given went through the chain.
    struct Tag;

    #[async_trait]
    impl DownloaderMiddleware for Tag {
        fn name(&self) -> &str {
            "tag"
        }
        async fn process_request(
            &self,
            request: Request,
            _spider: &dyn Spider,
        ) -> Result<RequestFlow> {
            Ok(RequestFlow::Continue(request.with_header("x-tag", "1")?))
        }
    }

    /// Writes down every event it is told of, as one line each.
    #[derive(Default)]
    struct Record(std::sync::Mutex<Vec<String>>);

    impl Record {
        /// Takes the lines recorded so far.
        fn take(&self) -> Vec<String> {
            std::mem::take(
                &mut *self
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            )
        }

        fn push(&self, line: String) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(line);
        }
    }

    impl DownloadObserver for Record {
        fn fetched(&self, response: &Response, _latency: Duration) {
            self.push(format!("fetched {}", response.status.as_u16()));
        }
        fn dropped(&self, _url: &Url, reason: &str) {
            self.push(format!("dropped Request {reason}"));
        }
        fn ignored(&self, response: &Response, reason: &str) {
            self.push(format!(
                "dropped Response {} {reason}",
                response.status.as_u16()
            ));
        }
        fn failed(&self, request: &Request, _error: &Error) {
            self.push(format!("failed {}", request.url.path()));
        }
    }

    /// Drops a request or a response whose path is `/drop`, on the side it
    /// was built for.
    struct DropAt(Side);

    #[async_trait]
    impl DownloaderMiddleware for DropAt {
        fn name(&self) -> &str {
            "drop"
        }
        async fn process_request(
            &self,
            request: Request,
            _spider: &dyn Spider,
        ) -> Result<RequestFlow> {
            if self.0 == Side::Request && request.url.path() == "/drop" {
                return Ok(RequestFlow::Drop {
                    request,
                    reason: "on the way in".to_owned(),
                });
            }
            Ok(RequestFlow::Continue(request))
        }
        async fn process_response(
            &self,
            response: Response,
            _spider: &dyn Spider,
        ) -> Result<ResponseFlow> {
            if self.0 == Side::Response && response.url.path() == "/drop" {
                return Ok(ResponseFlow::Drop {
                    response,
                    reason: "on the way out".to_owned(),
                });
            }
            Ok(ResponseFlow::Continue(response))
        }
    }

    /// Proves `download` is the engine's walk: the request is changed on the
    /// way in, a retryable status comes back as the retry rather than the
    /// response, and a failure no hook claims is the error of the call; and
    /// that the observer hears of each download and of the final failure.
    #[tokio::test]
    async fn download_walks_the_chain_and_hands_back_what_it_would_queue() -> Result<()> {
        let stats = Arc::new(crate::stats::Stats::new());
        let mut chain = DownloaderMiddlewareChain::new();
        chain.push(Arc::new(crate::middleware::RetryMiddleware::new(
            1,
            &[503],
            0,
            Arc::clone(&stats),
        )));
        chain.push(Arc::new(Tag));
        let spider = spider()?;
        let record = Record::default();

        let fine = chain
            .download(
                Request::get("https://example.com/")?,
                &Fixed(Some(StatusCode::OK)),
                &spider,
                &record,
            )
            .await?;
        let Downloaded::Response(fine) = fine else {
            return Err(Error::other(format!("expected a response, got {fine:?}")));
        };
        assert!(
            fine.request.headers.contains_key("x-tag"),
            "the downloader must be given the request the chain produced"
        );
        assert_eq!(record.take(), ["fetched 200"]);

        let busy = chain
            .download(
                Request::get("https://example.com/")?,
                &Fixed(Some(StatusCode::SERVICE_UNAVAILABLE)),
                &spider,
                &record,
            )
            .await?;
        assert!(
            matches!(&busy, Downloaded::Reschedule(retry) if retry.retries() == 1),
            "a 503 must come back as the retry the engine would queue: {busy:?}"
        );
        assert_eq!(
            record.take(),
            ["fetched 503"],
            "a retried download was still downloaded, and did not fail"
        );

        let failed = chain
            .download(
                Request::get("https://example.com/gone")?
                    .with_meta(crate::request::RETRY_KEY, &1)?,
                &Fixed(None),
                &spider,
                &record,
            )
            .await;
        assert!(
            matches!(failed, Err(Error::Timeout(_))),
            "a failure past the retry limit must be the error of the call: {failed:?}"
        );
        assert_eq!(record.take(), ["failed /gone"]);
        Ok(())
    }

    /// Proves a discard says which half of the chain made it, to the caller
    /// and to the observer, which is what the engine's two drop signals need.
    #[tokio::test]
    async fn a_discard_says_which_side_of_the_chain_made_it() -> Result<()> {
        let spider = spider()?;
        for side in [Side::Request, Side::Response] {
            let mut chain = DownloaderMiddlewareChain::new();
            chain.push(Arc::new(DropAt(side)));
            let record = Record::default();
            let dropped = chain
                .download(
                    Request::get("https://example.com/drop")?,
                    &Fixed(Some(StatusCode::OK)),
                    &spider,
                    &record,
                )
                .await?;
            assert!(
                matches!(&dropped, Downloaded::Dropped { side: said, .. } if *said == side),
                "{side:?}: {dropped:?}"
            );
            let expected: &[&str] = match side {
                Side::Request => &["dropped Request on the way in"],
                Side::Response => &["fetched 200", "dropped Response 200 on the way out"],
            };
            assert_eq!(record.take(), expected);
        }
        Ok(())
    }
}
