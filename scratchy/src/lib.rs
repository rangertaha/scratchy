//! `crawl` is a modular, asynchronous web crawling library modelled on
//! [Scrapy](https://scrapy.org)'s architecture. It is general-purpose and
//! stands alone: any program that crawls the web can use it.
//!
//! It needs no database. With the default features a crawl runs whole in one
//! process, on the in-memory [`MemoryScheduler`](scheduler::MemoryScheduler)
//! and its duplicate filter, the HTTP downloader and file or stream
//! exporters. Storage is something a program adds when it builds its crawl:
//! the durable `SqliteScheduler`, behind the `sqlite` feature, is one
//! scheduler it may choose.
//!
//! # Architecture
//!
//! The [`engine`] drives one loop between pluggable components:
//!
//! 1. The engine takes the start requests from the [`Spider`](spider::Spider)
//!    and hands them to the [`Scheduler`](scheduler::Scheduler).
//! 2. It pulls the next [`Request`](request::Request) from the scheduler and
//!    passes it through the [`DownloaderMiddleware`](middleware::DownloaderMiddleware)
//!    chain to the [`Downloader`](downloader::Downloader).
//! 3. The resulting [`Response`](response::Response) flows back through the
//!    downloader middlewares, then through the
//!    [`SpiderMiddleware`](middleware::SpiderMiddleware) chain into the spider.
//! 4. The spider yields [`Output`](spider::Output)s: items go through the
//!    [`ItemPipeline`](pipeline::ItemPipeline) chain in order, then, if the
//!    chain accepted them, out to every [`Exporter`](export::Exporter) at
//!    once; new requests go back to the scheduler.
//! 5. Every step emits a [`Signal`](signals::Signal) on a tokio broadcast bus that
//!    [`Extension`](extension::Extension)s observe.
//!
//! Each component is a trait object with a default that needs nothing else,
//! so any part can be replaced or added on the
//! [`CrawlerBuilder`](crawler::CrawlerBuilder): the spider, the scheduler
//! (`scheduler`), the downloader (`downloader`), downloader and spider
//! middleware, item pipelines, exporters and extensions (`downloader_middleware`,
//! `spider_middleware`, `pipeline`, `exporter`, `extension`). Swap the
//! in-memory scheduler for a durable one or one backed by a message broker,
//! wrap the downloader in a headless browser, or add a middleware that signs
//! requests; the engine never branches on which parts it was given.
//!
//! Concurrency is built on tokio: workers run in a
//! [`JoinSet`](tokio::task::JoinSet) bounded by the configured concurrency, the
//! downloader throttles per domain with semaphores, and signals fan out over a
//! [`broadcast`](tokio::sync::broadcast) channel.
//!
//! # Reading guide for newcomers
//!
//! This file is the crate root: it only declares the modules and re-exports a
//! handful of names. Nothing runs here. A good reading order is:
//!
//! 1. `spider.rs`, the trait you implement to describe a crawl.
//! 2. `crawler.rs`, the builder that assembles the components into the
//!    `CrawlContext` (defined in `context.rs`) that every part of the engine
//!    shares.
//! 3. `engine.rs`, the loop that actually pulls requests and runs workers.
//! 4. `spiders/link.rs`, a small complete spider to see the pieces together.
//!
//! The remaining modules (`request`, `response`, `middleware`, `pipeline`,
//! `export`, `scheduler`, `downloader`, `signals`, `stats`, `settings`) each
//! hold one kind of component and can be read on demand.
//!
//! # A note on the Rust idioms used throughout
//!
//! Almost every component is stored as `Arc<dyn Trait>`. `dyn Trait` means
//! "any type that implements this trait, decided at run time", which is what
//! lets a user swap in their own scheduler or downloader without the engine
//! being generic over them. `Arc` (atomically reference-counted pointer) lets
//! many tokio tasks share one value: cloning an `Arc` bumps a counter rather
//! than copying the data, and the value is freed when the last clone is
//! dropped. Traits with `async fn` methods use the `#[async_trait]` macro
//! because, at the time of writing, plain traits cannot have `async fn`
//! methods that are usable through `dyn Trait`.
//!
//! # Quick start
//!
//! ```no_run
//! use scratchy::prelude::*;
//!
//! #[derive(serde::Serialize)]
//! struct Quote {
//!     text: String,
//! }
//!
//! struct Quotes;
//!
//! #[async_trait]
//! impl Spider for Quotes {
//!     fn name(&self) -> &str {
//!         "quotes"
//!     }
//!
//!     fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
//!         Ok(vec![Request::get("https://quotes.toscrape.com/")?])
//!     }
//!
//!     async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
//!         let mut outputs = Vec::new();
//!         let doc = response.html();
//!         for quote in doc.select(&css("div.quote span.text")?) {
//!             outputs.push(Output::item(&Quote { text: quote.inner_text() })?);
//!         }
//!         let next = doc
//!             .select(&css("li.next a")?)
//!             .next()
//!             .and_then(|a| a.attr_string("href"));
//!         if let Some(next) = next {
//!             outputs.push(response.follow(&next)?.into());
//!         }
//!         Ok(outputs)
//!     }
//! }
//!
//! #[tokio::main]
//! async fn main() -> scratchy::Result<()> {
//!     let report = Crawler::builder(Quotes)
//!         .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
//!         .build()?
//!         .run()
//!         .await?;
//!     println!("{report}");
//!     Ok(())
//! }
//! ```

// Each `pub mod` line makes a file (or directory with a `mod.rs`) under
// `src/` part of the crate and visible to users of the library. Rust does not
// discover modules automatically; a file that is not named here is not
// compiled at all.

// Not `pub`: the canonical form is reached through `Request::canonical_url`
// and `LinkExtractor::canonicalize`, so the function behind them is not a
// name a user's program can come to depend on. `mod` without `pub` still
// compiles the file; its items are simply visible only inside this crate.
mod canonical;
pub mod context;
pub mod crawler;
pub mod discover;
pub mod downloader;
pub mod engine;
pub mod error;
pub mod export;
pub mod extension;
pub mod extract;
pub mod files;
// Public, but for tests alone: the `hermetic` feature that keeps a test from
// reaching off the machine, and the one `guard` every client passes through.
// Its reasons are in the file.
#[doc(hidden)]
pub mod hermetic;

/// Whether this build is hermetic: crawl's `hermetic` feature is compiled
/// in, and every client the workspace builds reaches loopback hosts only
/// (see `hermetic.rs`).
///
/// A test that proves a refusal checks this first, so a build without the
/// feature fails the check instead of reaching the host it names. A
/// program checks it at startup and warns: a binary built alongside the
/// tests (`cargo test`, `make test`) carries the feature, and fetches
/// nothing but `localhost`.
pub const HERMETIC: bool = cfg!(feature = "hermetic");
// For tests alone, with the `hermetic` feature: a wiremock server whose drop
// cannot hang the test dropping it. Its reasons are in the file.
pub mod host;
pub mod item;
// How every loop of the workspace keeps time: an interval that waits a
// whole period after a late tick. Its reasons are in the file.
pub mod interval;
pub mod linkextractor;
#[cfg(feature = "hermetic")]
#[doc(hidden)]
pub mod mock_site;
// Not `pub`: the one place the crate decides whether to parse a response as
// HTML and whether that is safe. Its callers are the spiders and middleware
// that read pages; its reasons are in the file.
mod markup;
pub mod metadata;
// Behind the `prometheus` feature because it starts an HTTP server; a build
// that only crawls should not open a listening socket. `#[cfg(feature = ..)]`
// removes the module entirely when the feature is off, which is why the
// dependencies it needs can be optional.
#[cfg(feature = "prometheus")]
pub mod metrics;
pub mod middleware;
// Not `pub`: the guarded parse behind `markup::parse` and
// `response::markup_depth`, which are the names callers use. How it counts
// the parser's work is an implementation detail.
mod nesting;
pub mod pipeline;
// Not `pub`: what a response's readers share of its body, decoded once and
// parsed once. Its reasons are in the file.
mod read_once;
pub mod request;
pub mod response;
pub mod scheduler;
pub mod selector;
pub mod settings;
// Not `pub`: the one place that decides what may be shown of another crate's
// error, which quotes its input. `Error`'s `Display` and every log line that
// formats an error go through it; its reasons are in the file. Its trait,
// `Shown`, and `shown` are public through `error`, so a crate above this one
// (`service`) shows errors by the same rule and implements it for its own.
mod shown;
pub mod signals;
pub mod spider;
pub mod spiders;
pub mod stats;
// The one reading of a fragment of markup as its words, which an
// extractor's `strip_html` and the service's feed entries share. Its reasons
// are in the file.
pub mod text;
// The directory lock every program over an embedded database shares: the
// SQLite queue's and a program's own database alike.
pub mod url;
// Not `pub`: the one routine that decides where the crate parses an untrusted
// response body, off the async worker and within a byte cap. Its callers are
// `markup.rs` and the `robots.txt` middleware; its reasons are in the file.
mod untrusted;
// Only under `cargo test`: how a unit test waits for something to happen
// rather than for time to pass. Its reasons are in the file.
#[cfg(test)]
mod wait;
// Only under `cargo test`: what a unit test's code logs, captured whole while
// other tests run beside it. The integration tests include the same file; its
// reasons are in it.
#[cfg(test)]
#[path = "../tests/it/logs/mod.rs"]
mod logs;

// `pub use` re-exports a name at this level so callers can write
// `scratchy::Result` instead of `scratchy::error::Result`. The original
// definition stays in `error.rs`; this only adds a second path to it.
pub use error::{Error, Result};
// The parse counter, re-exported from the private `markup` module: how many
// HTML documents this process parsed, which a crawl worker reports.
pub use markup::html_parses;
// The two ways into a parsed page that leave a `<template>`'s contents out,
// re-exported from the private `markup` module for the service's readers of
// a page; `tests/it/inert_templates.rs` holds every caller to one page.
pub use markup::{TreeNode, page_nodes, subtree_nodes};

// The crate README's Rust examples, compiled as doctests. Nothing compiled
// them before, and the builder example drifted from the API: it called
// `PrometheusMetrics::new()` long after the constructor took the address to
// listen on. `cfg(doctest)` keeps the item out of every other build, so it
// adds nothing to the library or its documentation. The builder example uses
// `PrometheusMetrics` and the durable one the opt-in `SqliteScheduler`, so
// they are compiled only with both features on, which `make test CI=1` and
// the "Prometheus feature" CI job do.
#[cfg(all(doctest, feature = "prometheus"))]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

/// Re-exports of the crates that appear in the public API.
///
/// Types from these crates show up in signatures (`bytes::Bytes` bodies,
/// `http::StatusCode`, `url::Url`, `tokio_util::sync::CancellationToken`),
/// so callers need the exact same crate versions. Re-exporting them here
/// saves users from adding and version-matching each dependency themselves.
pub mod reexports {
    pub use async_trait;
    pub use bytes;
    pub use http;
    pub use scraper;
    pub use serde_json;
    pub use tokio_util;
    pub use url;
}

/// The most commonly used types, for glob import.
///
/// `use scratchy::prelude::*;` brings every name below into scope at once.
/// This is a Rust convention for libraries with many small types; it trades a
/// little namespace noise for much shorter code in spider implementations.
pub mod prelude {
    // The `async_trait` attribute macro is included because every `Spider`,
    // middleware, pipeline and extension impl needs it on the `impl` block.
    pub use async_trait::async_trait;
    pub use url::Url;

    pub use crate::crawler::{CrawlReport, Crawler, CrawlerBuilder};
    pub use crate::downloader::{Downloader, HttpDownloader};
    pub use crate::error::{Error, Result};
    pub use crate::export::{
        CsvFormat, ExportFlow, Exporter, Feed, FeedExporter, FeedFormat, FileStorage, ItemFormat,
        JsonLinesFormat, StdoutStorage, Storage, XmlFormat,
    };
    pub use crate::extension::Extension;
    pub use crate::item::Item;
    pub use crate::linkextractor::{Link, LinkExtractor};
    pub use crate::middleware::{
        DownloaderMiddleware, ErrorFlow, RequestFlow, ResponseFlow, SpiderMiddleware,
    };
    pub use crate::pipeline::{ItemPipeline, PipelineFlow};
    pub use crate::request::{RedactedUrl, Request};
    pub use crate::response::Response;
    pub use crate::scheduler::{DupeFilter, Scheduler, Sighting};
    pub use crate::selector::{ElementExt, css};
    pub use crate::settings::Settings;
    pub use crate::signals::Signal;
    pub use crate::spider::{CloseReason, Output, Spider};
    pub use crate::stats::Stats;
}
