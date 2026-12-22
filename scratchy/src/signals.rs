//! Crawl events, fanned out over a tokio broadcast channel.
//!
//! The engine emits `Signal`s through the `SignalBus`, by way of
//! `CrawlContext::emit`; extensions subscribe to observe them. Signals carry
//! only cheap data (URLs, counts, `Arc`-wrapped items) so emitting never
//! blocks the crawl.
//!
//! # Where this fits in the crawl
//!
//! Signals are the framework's observation channel, separate from the data
//! flow. The engine emits a signal at the interesting moments (request
//! scheduled, response downloaded, item scraped, spider closed), including
//! what the scheduler, the downloader and the pipelines did, without knowing
//! who, if anyone, is listening. Its signal dispatcher (`spawn_dispatcher` in
//! `engine.rs`) subscribes once and forwards each signal to every registered
//! `Extension` whose `open` succeeded, in order.
//!
//! # Broadcast semantics
//!
//! A tokio `broadcast` channel delivers every message to every subscriber,
//! each with its own bounded buffer. Emitting never waits: if a subscriber
//! is slower than the crawl and its buffer fills, it loses the oldest
//! signals and is told how many it missed. That trade-off is deliberate: a
//! slow logger must not throttle downloads. Signals are wrapped in an `Arc`
//! so that one allocation serves every subscriber instead of one clone each.
//!
//! # Read next
//!
//! `extension.rs` for the consumers, `engine.rs` for the main producer, and
//! `settings.rs` for `signal_buffer`, which sets the channel capacity.

use std::fmt;
use std::sync::Arc;

use tokio::sync::broadcast;
use url::Url;

use crate::item::Item;
use crate::request::RedactedUrl;
use crate::spider::CloseReason;

/// An event emitted during a crawl.
///
/// `#[non_exhaustive]` lets future versions add variants without breaking
/// downstream `match` expressions, which must therefore include a `_` arm.
/// Variants use named fields (`{ url: Url }`) rather than tuples so that
/// call sites read clearly and fields can be added later.
///
/// A `url` keeps the user name and password it was requested with; `Debug`
/// leaves them out, as it does for a `Request`.
#[derive(Clone)]
#[non_exhaustive]
pub enum Signal {
    /// The engine started. Emitted once, before any request is scheduled.
    EngineStarted,
    /// The engine stopped. Emitted once, after the last signal of the crawl.
    EngineStopped {
        /// Why it stopped.
        reason: CloseReason,
    },
    /// The spider was opened.
    SpiderOpened {
        /// Spider name.
        name: String,
    },
    /// The spider was closed.
    SpiderClosed {
        /// Spider name.
        name: String,
        /// Why the crawl stopped.
        reason: CloseReason,
    },
    /// The scheduler is empty and nothing is in flight. Spiders may enqueue
    /// more work from their idle hook in response.
    SpiderIdle,
    /// The requests one page (or the start) offered the scheduler, once
    /// it answered: those it accepted and those its duplicate filter
    /// refused. One signal a page, never one a link: a page of 900 links
    /// sent 900 signals, which outran the bus (its readers lagged and
    /// missed signals) and spawned a delivery to each extension for each.
    RequestsScheduled {
        /// The URLs the scheduler accepted, in the order offered.
        scheduled: Vec<Url>,
        /// The URLs its duplicate filter refused, in the order offered.
        filtered: Vec<Url>,
    },
    /// A downloader middleware dropped a request before it was fetched.
    ///
    /// Only the downloader middlewares send this, as in Scrapy, and it is
    /// what `downloader/request_dropped` counts: a request `robots.txt`
    /// forbids, for example. A spider middleware dropping a request sends no
    /// signal, so an extension counting this one does not see every request
    /// the crawl left out. Those are in the statistics instead:
    /// `offsite/filtered` for the offsite middleware, `depth/filtered` for
    /// the depth limit and `urllength/request_ignored_count` for the URL
    /// length limit.
    RequestDropped {
        /// Request URL.
        url: Url,
        /// Why it was dropped.
        reason: String,
    },
    /// The downloader returned a response.
    ResponseDownloaded {
        /// Final URL.
        url: Url,
        /// HTTP status code. A plain `u16` rather than `StatusCode` so the
        /// signal does not depend on the `http` crate.
        status: u16,
        /// Body size in bytes.
        bytes: usize,
        /// How long the downloader took: from the request handed to it to
        /// the response with its body read (Scrapy's `download_latency`).
        latency: std::time::Duration,
    },
    /// The downloader failed and no middleware recovered.
    DownloadError {
        /// Request URL.
        url: Url,
        /// What the crate shows of the error, rather than the `Error` itself
        /// because `Error` is not `Clone`, and signals must be. Like every
        /// signal's error, a [`ShownText`](crate::error::ShownText), so it
        /// never holds the input another crate's error quotes.
        error: crate::error::ShownText,
        /// Whether it failed by running out of time
        /// ([`Error::Timeout`](crate::Error::Timeout)), so a listener can
        /// tell a slow site from one that refuses or cannot be reached
        /// without reading the text.
        timed_out: bool,
    },
    /// A response reached the spider.
    ResponseReceived {
        /// Final URL.
        url: Url,
        /// HTTP status code.
        status: u16,
    },
    /// A response was dropped before reaching the spider.
    ResponseIgnored {
        /// Final URL.
        url: Url,
        /// Its HTTP status code: an error status is the commonest reason
        /// one is dropped (`HttpErrorMiddleware`).
        status: u16,
        /// Why it was dropped.
        reason: String,
    },
    /// An item passed every pipeline and was taken for output: at least one
    /// exporter accepted it (or no exporter is registered), and no
    /// destination reported itself gone.
    ///
    /// Accepted is not yet delivered. Whether everything an exporter
    /// accepted reached its destination is decided when the exporter closes,
    /// and a close that cannot confirm it fails the crawl.
    ///
    /// The item is shared through an `Arc` so that the pipeline chain, the
    /// signal, and every subscriber can all hold it without copying the
    /// underlying JSON.
    ItemScraped(Arc<Item>),
    /// A pipeline dropped an item, or no destination has it: every exporter
    /// failed on it, or a destination was gone. `reason` says which.
    ItemDropped {
        /// The item.
        item: Arc<Item>,
        /// Why it was dropped.
        reason: String,
    },
    /// A pipeline failed or panicked on an item, which is lost.
    ItemError {
        /// Error description.
        error: crate::error::ShownText,
    },
    /// The spider callback failed, or a spider middleware failed on what the
    /// callback returned (`SpiderMiddleware::process_output`); the page's
    /// output is lost either way.
    SpiderError {
        /// Response URL.
        url: Url,
        /// Error description.
        error: crate::error::ShownText,
    },
    /// Periodic tick, at the configured stats interval.
    Heartbeat,
    /// A user-defined event, for spiders and extensions that need to talk to
    /// each other without a new variant.
    ///
    /// Nothing in this crate emits one; it exists so two of your own
    /// components can pass something the framework has no opinion about.
    /// Emit it from anywhere holding the context and match on the name:
    ///
    /// ```
    /// use scratchy::signals::{Signal, SignalBus};
    ///
    /// let bus = SignalBus::new(16);
    /// let mut received = bus.subscribe();
    /// bus.emit(Signal::Custom {
    ///     name: "quota-exhausted".to_owned(),
    ///     payload: serde_json::json!({ "host": "example.com" }),
    /// });
    ///
    /// # tokio::runtime::Builder::new_current_thread().build()?.block_on(async {
    /// // Subscribers receive an `Arc<Signal>`, so the bus clones a pointer
    /// // rather than the payload for each one.
    /// let signal = received.recv().await?;
    /// let Signal::Custom { name, payload } = signal.as_ref() else {
    ///     panic!("expected the custom signal");
    /// };
    /// assert_eq!(name, "quota-exhausted");
    /// assert_eq!(payload["host"], "example.com");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// # })?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    Custom {
        /// Event name.
        name: String,
        /// Event payload.
        payload: serde_json::Value,
    },
}

/// Prints every variant as a derived `Debug` would, with each URL shown
/// through [`RedactedUrl`], without its user name and password.
///
/// It used to be derived. A crawl whose start URL signs in to a site with a
/// password printed it in `RequestsScheduled`, `ResponseDownloaded` and
/// `ResponseReceived` for every page to an extension logging `{signal:?}`,
/// while `Debug` of the request and the response beside them left it out.
/// The `match` names every variant, so a new one is printed only once someone
/// has written how.
impl fmt::Debug for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EngineStarted => f.write_str("EngineStarted"),
            Self::EngineStopped { reason } => f
                .debug_struct("EngineStopped")
                .field("reason", reason)
                .finish(),
            Self::SpiderOpened { name } => {
                f.debug_struct("SpiderOpened").field("name", name).finish()
            }
            Self::SpiderClosed { name, reason } => f
                .debug_struct("SpiderClosed")
                .field("name", name)
                .field("reason", reason)
                .finish(),
            Self::SpiderIdle => f.write_str("SpiderIdle"),
            Self::RequestsScheduled {
                scheduled,
                filtered,
            } => f
                .debug_struct("RequestsScheduled")
                .field(
                    "scheduled",
                    &scheduled.iter().map(RedactedUrl).collect::<Vec<_>>(),
                )
                .field(
                    "filtered",
                    &filtered.iter().map(RedactedUrl).collect::<Vec<_>>(),
                )
                .finish(),
            Self::RequestDropped { url, reason } => f
                .debug_struct("RequestDropped")
                .field("url", &RedactedUrl(url))
                .field("reason", reason)
                .finish(),
            Self::ResponseDownloaded {
                url,
                status,
                bytes,
                latency,
            } => f
                .debug_struct("ResponseDownloaded")
                .field("url", &RedactedUrl(url))
                .field("status", status)
                .field("bytes", bytes)
                .field("latency", latency)
                .finish(),
            Self::DownloadError {
                url,
                error,
                timed_out,
            } => f
                .debug_struct("DownloadError")
                .field("url", &RedactedUrl(url))
                .field("error", error)
                .field("timed_out", timed_out)
                .finish(),
            Self::ResponseReceived { url, status } => f
                .debug_struct("ResponseReceived")
                .field("url", &RedactedUrl(url))
                .field("status", status)
                .finish(),
            Self::ResponseIgnored {
                url,
                status,
                reason,
            } => f
                .debug_struct("ResponseIgnored")
                .field("url", &RedactedUrl(url))
                .field("status", status)
                .field("reason", reason)
                .finish(),
            Self::ItemScraped(item) => f.debug_tuple("ItemScraped").field(item).finish(),
            Self::ItemDropped { item, reason } => f
                .debug_struct("ItemDropped")
                .field("item", item)
                .field("reason", reason)
                .finish(),
            Self::ItemError { error } => f.debug_struct("ItemError").field("error", error).finish(),
            Self::SpiderError { url, error } => f
                .debug_struct("SpiderError")
                .field("url", &RedactedUrl(url))
                .field("error", error)
                .finish(),
            Self::Heartbeat => f.write_str("Heartbeat"),
            Self::Custom { name, payload } => f
                .debug_struct("Custom")
                .field("name", name)
                .field("payload", payload)
                .finish(),
        }
    }
}

/// Broadcasts signals to any number of subscribers.
///
/// Cloning a `SignalBus` clones only the sender handle; all clones feed the
/// same channel, so the bus can be handed to every component by value.
#[derive(Debug, Clone)]
pub struct SignalBus {
    /// The sending half of the channel. Receivers are created from it on
    /// demand with `subscribe`.
    sender: broadcast::Sender<Arc<Signal>>,
}

impl SignalBus {
    /// Creates a bus that buffers up to `capacity` signals per subscriber.
    /// Slow subscribers that fall further behind miss signals rather than
    /// slowing the crawl.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        // `broadcast::channel` panics on a capacity of zero, so clamp it.
        // The returned receiver is dropped (`_`) because subscribers are
        // created later; the channel stays open as long as the sender lives.
        let (sender, _) = broadcast::channel(capacity.max(1));
        Self { sender }
    }

    /// Subscribes to signals emitted from now on.
    ///
    /// Signals emitted before the call are not replayed, so subscribe
    /// before starting the engine to see `EngineStarted`.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Signal>> {
        self.sender.subscribe()
    }

    /// Emits a signal. Nothing happens if there are no subscribers.
    pub fn emit(&self, signal: Signal) {
        // `send` fails only when there are zero receivers, which is a
        // normal state (no extensions registered), so the `Result` is
        // deliberately discarded with `let _ =`. The signal is wrapped in
        // an `Arc` once here so every receiver shares that allocation.
        let _ = self.sender.send(Arc::new(signal));
    }
}

/// A bus with a modest default capacity, for tests and ad-hoc use; the
/// crawler builds one sized by `Settings::signal_buffer` instead.
impl Default for SignalBus {
    fn default() -> Self {
        Self::new(1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves that a signal emitted after `subscribe` reaches the receiver.
    /// `#[tokio::test]` runs the async body on a tokio runtime, which
    /// `recv().await` needs.
    #[tokio::test]
    async fn delivers_to_subscribers() {
        let bus = SignalBus::new(8);
        let mut receiver = bus.subscribe();
        bus.emit(Signal::EngineStarted);
        // `recv` yields `Arc<Signal>`; `as_deref` on the `Option` borrows
        // through the `Arc` so the pattern can match the bare variant.
        let signal = receiver.recv().await.ok();
        assert!(matches!(signal.as_deref(), Some(Signal::EngineStarted)));
    }
}
