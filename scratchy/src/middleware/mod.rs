//! Middleware: hooks that see every request, response, and spider output.
//!
//! * [`DownloaderMiddleware`] sits between the engine and the downloader. It
//!   can rewrite or short-circuit requests, rewrite or reschedule responses,
//!   and recover from download errors.
//! * [`SpiderMiddleware`] sits between the engine and the spider. It can drop
//!   responses before they reach the spider and filter or annotate what the
//!   spider produces.
//!
//! Both kinds are composed into ordered chains. Request-side hooks run in
//! registration order; response-side hooks run in reverse, so the first
//! middleware registered is the outermost layer.
//!
//! The traits and chains live in [`downloader`] and [`spider`]; every
//! middleware that ships with the framework is one file under [`builtin`],
//! whose module documentation is the recipe for adding another.
//!
//! # How a request travels
//!
//! Think of the chain as layers of an onion. A request enters at the outer
//! layer and moves inward towards the downloader: each `process_request`
//! hook may edit it (add a header), answer it early (a cache hit), or drop it
//! (forbidden by `robots.txt`). The response then travels back out through
//! the same layers in reverse order via `process_response`, and a failed
//! download travels back out via `process_error`. Reversing the order on the
//! way out is what makes "first registered, outermost" true: the retry
//! middleware, registered early, sees an error only after the middlewares
//! registered after it had a chance to handle it.
//!
//! The spider chain works the same way around the spider itself:
//! `process_input` runs inward before the spider parses a response, and
//! `process_output` runs outward over whatever the spider produced.
//!
//! # What this module exports
//!
//! Everything a user needs is re-exported here so that `use
//! scratchy::middleware::RetryMiddleware` works without spelling out the
//! `builtin::retry` path. The `pub use` lines below are pure re-exports and
//! carry no behaviour of their own.

// Each `pub mod` line makes a file (or directory) under `middleware/` part of
// this module tree. `builtin/` is a directory, so Rust looks for
// `builtin/mod.rs` as its entry point.
/// Every middleware that ships with the framework, one file each, plus the
/// recipe for writing your own.
pub mod builtin;
/// The `DownloaderMiddleware` trait, its chain, and the three flow enums.
pub mod downloader;
/// The `SpiderMiddleware` trait and its chain.
pub mod spider;

// Re-export every shipped middleware under the shorter `scratchy::middleware`
// path. A `pub use` brings a name into scope *and* makes it public from here,
// so callers do not need to know which file each middleware lives in.
pub use builtin::{
    CRAWL_DELAY_ASKED, CookiesMiddleware, DefaultHeadersMiddleware, DepthMiddleware,
    DownloadTimeoutMiddleware, HTTPCACHE_MISSING, HttpAuthMiddleware, HttpCacheMiddleware,
    HttpErrorMiddleware, HttpProxyMiddleware, IGNORED_ORIGINS_NAMED, MetaRefreshMiddleware,
    OffsiteMiddleware, RandomUserAgentMiddleware, RedirectMiddleware, RefererMiddleware,
    RetryMiddleware, RobotsTxtMiddleware, SignInMiddleware, SignIns, URL_CREDENTIALS_IGNORED,
    UrlLengthMiddleware, UserAgentMiddleware,
};
// The trait, the chain type and the three "what happened next" enums that a
// downloader middleware returns from its hooks, and what a walk through the
// chain reports.
pub use downloader::{
    DownloadObserver, Downloaded, DownloaderMiddleware, DownloaderMiddlewareChain, ErrorFlow,
    RequestFlow, ResponseFlow, Side,
};
// The spider-side trait and its chain.
pub use spider::{SpiderMiddleware, SpiderMiddlewareChain};
