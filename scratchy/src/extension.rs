//! Extensions: observers that react to `Signal`s.
//!
//! Extensions have no fixed place in the data flow. They see every signal in
//! order on a dedicated task, so a slow extension delays other extensions
//! but never the crawl itself.
//!
//! Nor does it hold up `Crawler::run` for long once the crawl has ended.
//! `run` waits for the signals still queued to reach the extensions for no
//! longer than `engine::SIGNAL_DRAIN_LIMIT`, and for each extension's `close`
//! for no longer than `engine::EXTENSION_CLOSE_LIMIT`, both five seconds. A
//! call still running then is cancelled, the signals not delivered are
//! counted in `engine/signals_undelivered`, and a warning says so. Cancelling
//! the token from `Crawler::cancellation_token` while `run` waits for the
//! signals ends that wait at once.
//!
//! # Where this fits in the crawl
//!
//! Middlewares and pipelines sit on the path a request or item takes and
//! can change it. Extensions cannot: they only watch. The engine
//! subscribes to the `SignalBus` once, spawns a task that pulls signals off
//! the channel, and calls `Extension::on_signal` on each registered
//! extension whose `open` succeeded, for every signal. `open` runs before the
//! first signal with access to the `CrawlContext` (shared settings, stats,
//! scheduler), and `close` runs after the last one.
//!
//! # Built-in extensions
//!
//! `LogStats` prints a progress line on every heartbeat. The named counters
//! Scrapy users expect are not an extension: the engine records them where it
//! emits each signal (`CrawlContext::emit`), because a broadcast bus drops
//! messages under load and the crawl's own numbers must not be approximate
//! (`downloader/response_count`, `item_scraped_count`, and so on).
//! The crawler builder registers `LogStats` unless
//! `CrawlerBuilder::without_defaults` was called.
//!
//! # Writing your own
//!
//! Implement `Extension` for a struct, put any per-crawl state behind an
//! `OnceLock` or `Mutex` (methods take `&self`, not `&mut self`, because the
//! runner holds extensions in an `Arc`), and register it with the builder.
//!
//! # Read next
//!
//! `signals.rs` for the events, `stats.rs` for the counters, `context.rs`
//! for the `CrawlContext`, and `engine.rs` for the task that delivers the
//! signals to the extensions.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use tracing::info;

use crate::context::CrawlContext;
use crate::error::Result;
use crate::signals::Signal;
use crate::stats::Stats;

/// A component that observes the crawl.
///
/// `#[async_trait]` rewrites the `async fn` methods so they can appear in a
/// trait and be called through `dyn Extension`; without it, stable Rust
/// cannot put async methods behind a trait object. The `Send + Sync`
/// supertraits mean any implementor can be shared between threads, which
/// the tokio runtime requires because the signal task may run on any
/// worker thread. The default method bodies mean an extension only has to
/// override the hooks it cares about.
#[async_trait]
pub trait Extension: Send + Sync {
    /// Name used in logs.
    fn name(&self) -> &str;

    /// Called once before the crawl starts, with access to shared state.
    ///
    /// The underscore prefix on `_context` marks the parameter as unused in
    /// the default body without a compiler warning.
    async fn open(&self, _context: &CrawlContext) -> Result<()> {
        Ok(())
    }

    /// Called for every signal, in emission order, once this extension's
    /// `open` has succeeded.
    ///
    /// Signals are delivered once every extension's `open` has answered, and
    /// only to the extensions whose `open` succeeded. One whose `open` failed,
    /// panicked or was cut short by a cancel, and one registered after it and
    /// so never opened, is given no signal, not even `EngineStopped`: nothing
    /// but its `close`, and that only if its `open` began. A signal emitted
    /// while the extensions open, by this extension's own `open` included,
    /// is delivered then, to each extension that opened.
    ///
    /// Returning an error is logged by the runner but does not stop the
    /// crawl or other extensions.
    async fn on_signal(&self, _signal: &Signal) -> Result<()> {
        Ok(())
    }

    /// Called once after the crawl stops and the signals were delivered, or
    /// after `Crawler::run` stopped waiting for them
    /// (`engine::SIGNAL_DRAIN_LIMIT`).
    ///
    /// `run` waits for it no longer than `engine::EXTENSION_CLOSE_LIMIT`; a
    /// `close` still running then is cancelled at its next `.await`, so do
    /// what matters most first.
    ///
    /// Only an extension whose `open` the engine began to call is closed, the
    /// one whose `open` failed included: an extension registered after it is
    /// neither opened nor closed.
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}

/// Logs a progress line on every heartbeat.
///
/// Reads the counters the engine records, so the numbers it prints are the
/// same ones the final report shows.
#[derive(Default)]
pub struct LogStats {
    /// The crawl's shared collector, set in `open`.
    stats: OnceLock<Arc<Stats>>,
}

impl LogStats {
    /// Creates the extension.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl Extension for LogStats {
    /// The name shown in log lines about this extension.
    fn name(&self) -> &str {
        "log_stats"
    }

    /// Captures the crawl's `Stats` handle so the heartbeat has something to
    /// read.
    async fn open(&self, context: &CrawlContext) -> Result<()> {
        // A second `open` keeps the first
        // handle, so the `Result` from `set` can be ignored.
        let _ = self.stats.set(Arc::clone(&context.stats));
        Ok(())
    }

    /// Emits one progress line per `Heartbeat`; every other signal is ignored.
    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        // Matching a tuple lets one `if let` check both conditions: the
        // signal is a heartbeat and `open` has run.
        if let (Signal::Heartbeat, Some(stats)) = (signal, self.stats.get()) {
            // `tracing::info!` records structured fields (`responses = ..`)
            // followed by a message, so log processors can index the numbers
            // rather than parse them out of text.
            info!(
                responses = stats.get_int("downloader/response_count"),
                items = stats.get_int("item_scraped_count"),
                scheduled = stats.get_int("scheduler/enqueued"),
                errors = stats.get_int("downloader/exception_count"),
                "crawl progress"
            );
        }
        Ok(())
    }
}
