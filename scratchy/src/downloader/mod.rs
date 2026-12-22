//! Fetching requests over the network.
//!
//! [`Downloader`] is the seam for the transport: the default
//! [`HttpDownloader`] uses `reqwest`; a headless-browser or recorded-fixture
//! downloader implements the same trait.
//!
//! # Where this sits in a crawl
//!
//! The engine pulls a `Request` from the scheduler and hands it to
//! `DownloaderMiddlewareChain::download` (`middleware/`), which runs the
//! request hooks and then calls `Downloader::fetch`. The `Response` that
//! comes back flows through the same middlewares in reverse and on to the
//! spider. The downloader knows nothing about spiders, items or the scheduler; its only job is "bytes in
//! response to this request", which is what makes it easy to swap for a
//! fake in tests.
//!
//! # Files in this directory, in reading order
//!
//! 1. `slots.rs`: `SlotManager`, the politeness layer. It limits how many
//!    requests are in flight per host and spaces them out with a delay.
//!    Read it first because `http.rs` leans on it.
//! 2. `http.rs`: `HttpDownloader`, the real implementation on `reqwest`.
//!    Timeouts, proxies, the body-size cap and the "do not follow
//!    redirects" rule all live there.
//! 3. `public.rs`: the guard `http.rs` installs with `allow_private` off,
//!    refusing a private address written in a URL or resolved from a name.
//!
//! # Rust notes for newcomers
//!
//! `#[async_trait]` and the `Send + Sync` supertraits are explained in
//! `scheduler/mod.rs`; the same reasoning applies here. The engine keeps
//! the downloader as an `Arc<dyn Downloader>` and `fetch` runs on many
//! worker tasks at the same time, so the trait takes `&self` and every
//! implementation must be safe to share.

/// `HttpDownloader`, the `reqwest`-based implementation of `Downloader`.
pub mod http;
/// `PublicOnly`, the guard that keeps a crawl off private networks when
/// `allow_private` is off.
pub mod public;
/// `SlotManager`, per-host concurrency limits and politeness delays.
pub mod slots;

use async_trait::async_trait;

// Re-exports so callers can write `downloader::HttpDownloader`.
pub use http::{CRAWL_DELAY_WAITED, HttpDownloader};
pub use slots::{SlotManager, SlotPermit};

use crate::error::Result;
use crate::request::Request;
use crate::response::Response;

/// Turns a request into a response.
///
/// The request is borrowed (`&Request`), not moved, because the caller
/// still needs it afterwards: on failure the middleware chain offers it to
/// the `process_error` hooks, which may retry it. An implementation attaches
/// its own clone to the response it returns.
#[async_trait]
pub trait Downloader: Send + Sync {
    /// Fetches `request`.
    ///
    /// Any transport failure, including a timeout, is returned as an `Err`;
    /// an HTTP error status such as 404 or 500 is a successful fetch and is
    /// returned as an `Ok` response for the middlewares to judge.
    async fn fetch(&self, request: &Request) -> Result<Response>;

    /// Reserves `request`'s place among the downloads to its host, as the
    /// engine takes it from the scheduler, so the host is fetched in the
    /// order the queue handed its requests out: the engine holds the
    /// [`Reservation`] until the request's download is over, whatever came
    /// of it. Every request is handed out on a task of its own and waits on
    /// its way (for its origin's `robots.txt`, say), and the runtime wakes
    /// those tasks in no fixed order; a place reserved before they go is
    /// what the order is kept by. `HttpDownloader` reserves it in the host's
    /// slot (`slots.rs`). The default reserves nothing, for a downloader
    /// with no per-host order to keep.
    fn reserve_place(&self, request: &Request) -> Reservation {
        let _ = request;
        Reservation::none()
    }
}

/// A request's place among the downloads to its host, kept while this is
/// alive and given up when it is dropped ([`Downloader::reserve_place`]).
#[must_use = "a reservation is given up when it is dropped"]
pub struct Reservation {
    /// Held only to be dropped with the reservation, never read.
    _guard: Option<Box<dyn Send + Sync>>,
}

impl Reservation {
    /// No place kept.
    pub fn none() -> Self {
        Self { _guard: None }
    }

    /// The place `guard` keeps until it is dropped.
    pub fn held(guard: impl Send + Sync + 'static) -> Self {
        Self {
            _guard: Some(Box::new(guard)),
        }
    }
}
