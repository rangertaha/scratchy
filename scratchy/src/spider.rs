//! The [`Spider`] trait: user code that turns responses into items and
//! further requests.
//!
//! This is the one trait every user of the crate implements. The engine
//! (see `engine.rs`) calls `start_requests` once to seed the scheduler, then
//! calls `parse` for every response that survives the middlewares, and
//! finally calls the lifecycle hooks `opened`, `idle` and `closed` at the
//! matching points of the crawl. Everything else in the framework exists to
//! feed this trait and to consume what it produces.
//!
//! Alongside the trait live its two companion types: `Output`, the enum a
//! spider returns from `parse` (an item for the pipelines or a request for
//! the scheduler), and `CloseReason`, which tells `closed` and the final
//! `CrawlReport` why the crawl ended.
//!
//! For a complete implementation see `spiders/link.rs`; for how the trait
//! object is stored and shared see `CrawlContext` in `context.rs`.

use std::fmt;

use async_trait::async_trait;
use serde::Serialize;

use crate::error::Result;
use crate::item::Item;
use crate::request::Request;
use crate::response::Response;

/// Something a spider produces from a response.
///
/// `parse` returns a `Vec<Output>` mixing both kinds freely; the engine
/// sorts them: items go into the pipelines and requests into the scheduler.
/// `#[derive(Debug, Clone)]` is possible because both `Item` and `Request`
/// implement those traits.
#[derive(Debug, Clone)]
pub enum Output {
    /// A scraped item, sent to the item pipelines.
    Item(Item),
    /// A follow-up request, sent to the scheduler.
    Request(Request),
}

impl Output {
    /// Serialises `value` into an [`Output::Item`].
    ///
    /// `T: Serialize + ?Sized` accepts any serde-serialisable type, including
    /// unsized ones such as `str` or `[u8]`, which is why the argument is a
    /// reference. Fails only if serialisation fails.
    pub fn item<T: Serialize + ?Sized>(value: &T) -> Result<Self> {
        Ok(Self::Item(Item::new(value)?))
    }

    /// Wraps a request.
    ///
    /// Equivalent to `Output::Request(request)` or `request.into()`; provided
    /// for symmetry with `item`.
    #[must_use]
    pub fn request(request: Request) -> Self {
        Self::Request(request)
    }
}

/// Lets an `Item` be turned into an `Output` with `.into()`, so a spider can
/// write `outputs.push(item.into())`.
impl From<Item> for Output {
    fn from(item: Item) -> Self {
        Self::Item(item)
    }
}

/// Lets a `Request` be turned into an `Output` with `.into()`, which is what
/// `response.follow(url)?.into()` relies on in the quick-start example.
impl From<Request> for Output {
    fn from(request: Request) -> Self {
        Self::Request(request)
    }
}

/// Why a crawl stopped.
///
/// `#[non_exhaustive]` means code outside this crate cannot match on it
/// without a wildcard arm, so new reasons can be added later without
/// breaking downstream `match` statements. `PartialEq, Eq` allow tests to
/// `assert_eq!` on the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CloseReason {
    /// The scheduler ran empty and no requests were in flight.
    Finished,
    /// The crawl was cancelled through its cancellation token.
    Cancelled,
    /// The configured page limit was reached.
    PageLimit,
    /// The engine hit an unrecoverable error.
    ///
    /// Carries what the crate shows of the error rather than the `Error`
    /// itself, so the reason stays `Clone + Eq` and cheap to send in signals.
    /// A [`ShownText`](crate::error::ShownText) rather than a `String`, so it
    /// holds only that: never the input another crate's error quotes, which
    /// reached this reason, its statistic, the report and a Prometheus label
    /// when the text travelled as a `String`. It reads as a `str`.
    Error(crate::error::ShownText),
}

impl fmt::Display for CloseReason {
    /// Short lowercase labels, used in logs and stored in the
    /// `finish_reason` statistic.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Finished => f.write_str("finished"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::PageLimit => f.write_str("page_limit"),
            Self::Error(message) => write!(f, "error: {message}"),
        }
    }
}

/// A crawler definition: where to start and how to parse what comes back.
///
/// Implementations must be thread-safe because the engine parses responses
/// concurrently. Use [`Response::callback`] to dispatch to different parsing
/// logic when a spider follows several kinds of pages.
///
/// # About the bounds and the attribute
///
/// `Send + Sync + 'static` are supertraits: every `Spider` must be safe to
/// move to another thread (`Send`), safe to share by reference between
/// threads (`Sync`), and must not borrow anything with a shorter lifetime
/// (`'static`). Together they let the engine put the spider in an
/// `Arc<dyn Spider>` and call `parse` from many tokio worker tasks at once.
/// In practice a struct of owned `String`s, `Vec`s and `Arc`s satisfies all
/// three automatically.
///
/// `#[async_trait]` rewrites each `async fn` into a normal method returning
/// `Pin<Box<dyn Future + Send>>`. Plain Rust traits cannot yet expose
/// `async fn` through a `dyn Trait` object, and the engine needs exactly
/// that, so implementors must put `#[async_trait]` on their `impl` block too.
///
/// Only `name`, `start_requests` and `parse` are required; the rest have
/// sensible defaults.
#[async_trait]
pub trait Spider: Send + Sync + 'static {
    /// Unique name of the spider, used in logs and stats.
    ///
    /// Returns `&str` borrowed from `self`, so implementors usually return a
    /// string literal or a field.
    fn name(&self) -> &str;

    /// Domains the spider is allowed to crawl. When non-empty, the offsite
    /// middleware drops requests to other hosts. Subdomains are included.
    ///
    /// Returns an owned `Vec` (not a slice) so implementations can compute
    /// the list on the fly; the default allows every host.
    fn allowed_domains(&self) -> Vec<String> {
        Vec::new()
    }

    /// The initial requests.
    ///
    /// Synchronous because building requests should not need I/O; it is
    /// called once by the engine's `open` step. Returning `Err` aborts the
    /// crawl before anything is fetched.
    fn start_requests(&self) -> Result<Vec<Request>>;

    /// Parses a response into items and follow-up requests.
    ///
    /// Takes `&self`, not `&mut self`, because many workers call it at the
    /// same time; any per-crawl state must live behind a `Mutex` or an
    /// atomic. The `Response` is passed by value so the implementation may
    /// keep it, move its body, or hand it to a helper.
    ///
    /// # Errors
    ///
    /// An error fails this one page: it is logged, reported as a
    /// `SpiderError` signal, and the request is acknowledged, because a page
    /// the spider could not parse would fail the same way if fetched again.
    /// Return [`Error::Unhandled`](crate::error::Error::Unhandled) instead
    /// when it is the *request* the spider has nothing for, such as a
    /// callback name no code is registered under. The engine then keeps the
    /// request queued for a run whose code can handle it, and reports the
    /// crawl as failed.
    async fn parse(&self, response: Response) -> Result<Vec<Output>>;

    /// Called when the scheduler is empty and nothing is in flight. Return
    /// requests to keep crawling, for example to re-fetch news feeds; return
    /// nothing to let the crawl finish (or, with `run_forever`, to wait for
    /// requests from other instances).
    ///
    /// Requests returned here pass through the start-request middlewares
    /// and the duplicate filter; use `Request::without_filter` to re-fetch a
    /// URL that was already seen.
    async fn idle(&self) -> Result<Vec<Request>> {
        Ok(Vec::new())
    }

    /// Called once before the first request is scheduled.
    ///
    /// A place to open files or connections. An error here aborts the crawl.
    async fn opened(&self) -> Result<()> {
        Ok(())
    }

    /// Called once after the engine stops, if the engine began to call
    /// [`Spider::opened`]: a crawl whose opening stopped before it reached the
    /// spider does not call it. The signals that close the crawl are emitted
    /// either way.
    ///
    /// The leading underscore on `_reason` tells the compiler the default
    /// implementation deliberately ignores it. Errors are logged by the
    /// engine but cannot change the close reason.
    async fn closed(&self, _reason: &CloseReason) -> Result<()> {
        Ok(())
    }
}
