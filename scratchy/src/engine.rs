//! The engine: the loop that moves requests and responses between
//! components.
//!
//! Workers run in a [`JoinSet`] bounded by `concurrent_requests`; each one
//! carries a request through the downloader middlewares, the downloader, the
//! spider middlewares, the spider, the item pipelines and the exporters, then
//! hands any new requests back to the engine for scheduling.
//!
//! # How the pieces fit
//!
//! `run` is the only public function. It spawns the signal dispatcher, opens
//! every component, runs `crawl_loop`, and then closes the crawl in `close`:
//! the exporters, the pipelines in reverse, the scheduler and the spider's
//! closing hook, before the closing signals, and the extensions last, once
//! the dispatcher stops. A failed close of an exporter, a pipeline or the
//! scheduler turns a successful reason into an error. `crawl_loop` is a
//! single-threaded coordinator: it alone talks to the scheduler, so scheduler implementations never see concurrent calls
//! from workers. Workers (`process`) get a clone of the `Arc<CrawlContext>`
//! and a `Request`, do all the I/O, and return a `WorkerResult` that the
//! loop turns back into scheduler calls via `settle`.
//!
//! Inside a worker the request goes through `download`, which sends it
//! through the downloader middlewares and the downloader with
//! `DownloaderMiddlewareChain::download`, the one walk through them, and
//! yields a `Stage`; then, if a response came back, through `scrape` (spider
//! middlewares plus the spider) and `process_item` (the pipeline chain in
//! order, then every exporter at once).
//!
//! Signals are not delivered inline. `emit` pushes onto a broadcast channel
//! and a dedicated `Dispatcher` task hands each signal to every extension's
//! own queue, which a long-lived task of that extension's delivers, so a
//! slow extension delays neither a worker nor another extension. Once the
//! crawl has closed, `run` waits for the extensions' tasks and for their
//! `close` only as long as `SIGNAL_DRAIN_LIMIT` and `EXTENSION_CLOSE_LIMIT`
//! allow, and leaves behind a task that blocks its thread.
//!
//! # Waiting for plug-ins
//!
//! Every call the engine makes into a plug-in (the spider, a middleware, a
//! pipeline, an exporter, an extension, the scheduler) goes through
//! `supervised`, which races it against what ends that wait: the crawl being
//! cancelled, or a limit. Nothing else calls a plug-in, and
//! `tests/it/hung_plugins.rs` fails on a call that does. The rule for each phase
//! is on `Watch`; the limits are [`WORKER_DRAIN_LIMIT`],
//! [`PLUGIN_CALL_LIMIT`], [`SIGNAL_DRAIN_LIMIT`] and [`EXTENSION_CLOSE_LIMIT`].
//! Before this, only the download and the idle hook listened for a cancel,
//! and one plug-in that never returned kept `run` from ever returning.
//!
//! `supervised` also catches the call's panic and answers it as `Panicked`,
//! which each call site turns into what that call's failure already means;
//! `run` lists them. Before, only the calls that happened to run in a task of
//! their own were protected, and a panic in `Spider::idle` or in a call to the
//! scheduler unwound `run` itself: nothing was closed, and a file feed lost
//! every item it had accepted.
//!
//! # Rust idioms you will meet here
//!
//! `tokio::select!` waits on several futures at once and runs the arm of
//! whichever finishes first; `biased;` makes it check the arms top to bottom
//! instead of randomly, so cancellation always wins over new work. `JoinSet`
//! is a bag of spawned tasks whose results are collected in completion order.
//! `loop { ... break value }` is how Rust expresses "run until a decision is
//! made and yield that decision". Everything shared between tasks travels
//! inside an `Arc`, and every task is `'static` because tokio may run it
//! after the spawning function has returned.
//!
//! Read `crawler.rs` for how the `CrawlContext` is built and `spider.rs` for
//! the user-facing hooks this loop calls.

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::task::Poll;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use crate::context::CrawlContext;
use crate::downloader::Reservation;
use crate::error::{Error, Result};
use crate::export::{Durability, ExportOutcome, Landing};
use crate::extension::Extension;
use crate::middleware::{DownloadObserver, Downloaded};
use crate::pipeline::PipelineFlow;
use crate::request::{HANDED_OUT_KEY, OFFER_KEY, RedactedUrl, Request, WORKER_PANIC_KEY};
use crate::response::Response;
use crate::scheduler::{AckOutcome, Disposition};
use crate::shown::{Name, Payload, Shown, ShownText, shown, shown_text};
use crate::signals::Signal;
use crate::spider::{CloseReason, Output};
use crate::stats::Stats;
use crate::stats::StatsSnapshot;

/// Summary of a finished crawl.
///
/// Returned by `Crawler::run`. `#[derive(Debug, Clone)]` asks the compiler to
/// generate the `Debug` (for `{:?}` formatting) and `Clone` (deep copy)
/// implementations automatically, which is possible because every field
/// already implements them.
#[derive(Debug, Clone)]
pub struct CrawlReport {
    /// Why the crawl stopped.
    pub reason: CloseReason,
    /// Wall-clock duration.
    pub elapsed: Duration,
    /// Final statistics.
    ///
    /// A snapshot rather than the live `Stats`, so the report is a plain
    /// value that can be printed or serialised after the crawl is gone.
    pub stats: StatsSnapshot,
}

impl fmt::Display for CrawlReport {
    /// Renders the report as one summary line followed by one indented line
    /// per statistic. Implementing `Display` is what makes `println!("{report}")`
    /// work.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `{:.2?}` is Debug formatting with two decimals, which for a
        // `Duration` gives "1.23s" rather than a struct dump. The `?` after
        // `writeln!` returns early if the underlying writer fails.
        writeln!(f, "crawl {} in {:.2?}", self.reason, self.elapsed)?;
        // `&self.stats` iterates by reference so the snapshot is not consumed.
        for (key, value) in &self.stats {
            writeln!(f, "  {key}: {value}")?;
        }
        Ok(())
    }
}

/// What one worker hands back to the engine.
///
/// Workers never touch the scheduler themselves; they describe what should
/// happen and `settle` performs it on the coordinator. `#[derive(Default)]`
/// gives an all-empty value (`Vec::new()`, `0`, `None`) that the loop uses
/// when a worker task panicked and produced nothing.
#[derive(Default)]
struct WorkerResult {
    /// Follow-up requests to offer to the scheduler: links the spider
    /// produced, or a retry or cancelled request being handed back.
    requests: Vec<Request>,
    /// How many pages the spider scraped, counted against the page limit.
    /// Either `0` or `1` for a single worker.
    ///
    /// A response the spider refused with `Error::Unhandled` is not a
    /// scraped page and counts `0`. Counted, the rows a resumed crawl could
    /// not handle, which the queue hands out first because they are oldest,
    /// spent `close_spider_page_count` before the start page was reached: a
    /// crawl limited to one page fetched one unhandled row per run and never
    /// scraped anything again.
    responses: u64,
    /// The popped request, when the worker is done with it for good.
    ///
    /// `Some` in every branch of `process`; the scheduler is told to `ack`
    /// it so a persistent queue can delete the row.
    done: Option<Request>,
    /// Whether an item from this page met a destination that is gone: an
    /// exporter's `ExportFlow::Stop` or a pipeline's `PipelineFlow::Stop`.
    ///
    /// `settle` then leaves the popped row claimed instead of acknowledging
    /// it. Acknowledging deletes the row from a persistent queue, so after
    /// the disk is cleared a resumed crawl would never fetch this page again
    /// and its items would be missing from an output the crawl called
    /// complete. Left claimed, the row goes back to the queue once the crawl
    /// closes the scheduler, and the page is fetched again.
    ///
    /// Only a gone destination sets this. An item every exporter rejected
    /// with an ordinary error is not delivered either, but that rejection is
    /// about the item and would happen again on a refetch, so holding the row
    /// would only buy the same page fetched on every resume.
    destination_gone: bool,
    /// Whether the spider said it cannot handle this request at all, by
    /// returning `Error::Unhandled` from `parse`.
    ///
    /// `settle` then tells the scheduler through `Scheduler::unhandled`
    /// instead of acknowledging the row, which stays claimed, as it does for
    /// a gone destination, and for a reason of the same kind: nothing is
    /// wrong with the request or the page, only with the code running now,
    /// and code changes between runs. Acknowledged, the row would be deleted
    /// while its fingerprint stayed in the duplicate set, so a crawl resumed
    /// with the code fixed could never fetch the page again. The scheduler
    /// counts the attempt and may quarantine a row no run has handled.
    /// `close` reads the counters that go with this and reports the crawl as
    /// failed. The documentation of `Error::Unhandled` has the whole design
    /// and what it costs.
    unhandled: bool,
    /// Whether an item from this page was accepted by the exporters.
    ///
    /// On a persistent queue `settle` then asks the exporters to make what
    /// they accepted durable before it acknowledges the row, and holds the
    /// row until they have closed when they cannot; see `settle`. The row is
    /// the only record that the page still owes output, so it must outlive
    /// the items being only in a buffer, the rule `destination_gone` already
    /// applies to a destination that is gone.
    exported: bool,
}

impl WorkerResult {
    /// The result for a popped request that goes back to the queue as
    /// `request`: itself, when a download was cancelled or the engine gave up
    /// on the page, or a replacement a middleware asked for, such as a retry.
    ///
    /// The popped row is done with either way: `settle` stores the request
    /// going back before it acknowledges `original`, so the page is always
    /// owed by one row or the other.
    ///
    /// `request` is readied for the queue first (`ready_for_queue`), so the
    /// "same resource?" question below is asked of the URL the duplicate
    /// filter will see. Asked of the URL as a middleware built it, a hop
    /// from `/a` to `/a?sid=1` under `strip_query = ["sid"]` was judged
    /// another page, kept `dont_filter` off, was stripped back to `/a` on
    /// the way into the queue and dropped as a duplicate of the page it
    /// came from: the popped row was acknowledged and the page never
    /// fetched.
    fn handed_back(context: &CrawlContext, original: Request, mut request: Request) -> Self {
        ready_for_queue(context, &mut request);
        // If it comes back as the same resource (a retry, a cancelled
        // download, or a redirect or meta refresh whose target is the page
        // itself spelled another way) the duplicate filter, which already
        // holds its fingerprint, must not reject it, or the page is lost. A
        // different resource is filtered like any other. A hop back to the
        // page is still bounded: the redirect count it carries grows by one
        // each time, and `redirect::follow` stops at `max_redirects`. The
        // comparison is `Request::is_same_resource`, the one the meta refresh
        // check uses, and it is made against the request as popped, before
        // middlewares could rewrite it.
        if request.is_same_resource(&original) {
            request.dont_filter = true;
        }
        // Deliberately not `Request::reset_for_hop`: this is the same request
        // going back on the queue, not a new hop, so the retry count it
        // already carries has to survive or a failing URL would retry for
        // ever. What a middleware filled in for the attempt goes, in
        // `schedule`, as it does from every request the engine queues: the
        // HTTP cache's cache-hit marker among it, which kept, would have the
        // retry served from the cache and never reach the network.
        Self {
            requests: vec![request],
            done: Some(original),
            ..Self::default()
        }
    }
}

/// Outcome of the download stage.
///
/// `download` and its helpers return one of these instead of a `Result`
/// because "failed" is not one outcome but several, each needing different
/// follow-up in `process`.
enum Stage {
    /// A response passed every downloader middleware and should be scraped.
    Response(Response),
    /// The request (or a replacement for it) should go back to the
    /// scheduler, typically because a retry or redirect middleware said so.
    Reschedule(Request),
    /// The crawl was cancelled while the request was in flight; it goes
    /// back to the scheduler so a persistent queue does not lose it.
    Cancelled(Request),
    /// Nothing further to do: the request was dropped, or it failed and no
    /// middleware wanted to retry it.
    Done,
}

/// Runs the crawl described by `context` to completion.
///
/// Takes the `Arc<CrawlContext>` by value because the engine owns the crawl
/// from here on; callers that want to keep watching it should have cloned
/// the `Arc` (or the stats handle) before calling.
///
/// Every failure after the crawl has opened is turned into a
/// `CloseReason::Error` rather than returned as `Err`, so that `close` still
/// runs and the report still carries the statistics gathered so far.
///
/// # What the exporters are told
///
/// Every exporter is closed on every path, but a crawl that failed to open, or
/// was cancelled before it finished opening, first abandons each exporter whose
/// open began (`Exporter::abandon`). That crawl fetched nothing, and an
/// exporter that publishes at close cannot otherwise tell it from a crawl that
/// ran and found nothing: a bucket feed replaced the previous object with an
/// empty one. Every other ending, including a failure inside the loop and a
/// Ctrl-C after opening, is a crawl that ran. What it accepted came from pages
/// it fetched, so it is flushed and published as usual; an interrupted crawl
/// keeps what it gathered rather than throwing it away.
///
/// # What else is closed
///
/// Every other plug-in is closed exactly when its opening hook was entered:
/// an extension, the scheduler, each pipeline and the spider's `closed`. A
/// crawl whose opening failed or was cancelled closes the ones that began to
/// open, the one that failed included, and not the ones after it. See `Entry`
/// for why a close with no open is a defect, not a harmless no-op.
///
/// # What a plug-in that did not open is told
///
/// Nothing but its close. A plug-in whose open never began, failed, panicked
/// or was cut short by a cancel gets no other hook: no signal reaches such an
/// extension, and `Exporter::abandon` reaches only an exporter whose open
/// began. A signal emitted while the extensions open, by one of them say, is
/// delivered once they have all answered, to each one whose `open` succeeded.
/// See `Entries`.
///
/// # How long it waits for plug-ins
///
/// No plug-in can keep `run` from returning once the crawl is cancelled:
///
/// * a hook that opens the crawl is cut short by a cancel, and the crawl
///   closes as cancelled without fetching anything;
/// * the pages being worked on when the crawl loop ends get
///   [`WORKER_DRAIN_LIMIT`] to finish, and are then handed back to the queue;
/// * each call to the scheduler, each flush of the exporters and each close
///   gets [`PLUGIN_CALL_LIMIT`], cancelled or not;
/// * once the crawl has closed, the signals still queued get
///   [`SIGNAL_DRAIN_LIMIT`] to reach the extensions, and each extension's
///   `close` gets [`EXTENSION_CLOSE_LIMIT`].
///
/// Called through `Crawler::run`, a cancel on `Crawler::cancellation_token`
/// during the wait for the signals ends it at once. Called directly, the
/// owner's token is `context.cancel`, which the engine has already cancelled
/// by then, so only the limit applies.
///
/// A hook that opens the crawl, works on a page or waits in the spider's idle
/// hook has no time limit of its own: only a cancel ends it. The engine cannot
/// know how long a parse, a pipeline or an opening repair of a large queue
/// legitimately takes, and cutting one short on a guess would fail a crawl
/// that was working. A crawl whose owner never cancels waits for them.
///
/// # When a plug-in panics
///
/// No plug-in's panic unwinds `run`. The engine catches it where it catches a
/// call outlasting its wait, and it becomes what a failure of that call
/// already means; the crawl then closes as usual, every exporter, pipeline,
/// the scheduler and every extension closed, and the report is returned:
///
/// * a hook that opens the crawl, `Spider::start_requests` included, fails
///   the open, and every exporter whose open began is told the crawl never
///   started (`Exporter::abandon`, whose own panic is only logged);
/// * `Scheduler::next` or `Scheduler::enqueue` fails, and the crawl ends with
///   an error, as a scheduler error ends it;
/// * `Scheduler::ack` or `Scheduler::unhandled` fails, and the row stays
///   claimed, for a resumed crawl;
/// * `Spider::idle`, or a spider middleware over the requests it returned,
///   ends the crawl with an error. An idle hook's `Err` is only logged, but a
///   panic is a bug in the spider, not an answer about the work it looked for;
/// * a downloader middleware, the downloader, a spider middleware over a
///   response or `Spider::parse` fails the worker, which is before the page's
///   first export: its request is fetched once more, then abandoned, which
///   fails the crawl (`engine/worker_failures`, `engine/requests_abandoned`);
/// * `ItemPipeline::process_item` costs that item (`pipeline/panics`), and an
///   exporter's `export` or `flush` costs that exporter the item or the flush
///   (`exporter/panics`), as their errors do;
/// * a close fails the close, which fails the crawl, and `Spider::closed` is
///   logged;
/// * `Extension::on_signal` or `Extension::close` is logged
///   (`extension/panics`).
///
/// Every other panic is counted in `engine/hook_panics`, each once.
///
/// What a panicking plug-in itself was in the middle of is not undone: the
/// engine treats the call as failed and does not call that plug-in any
/// differently afterwards.
pub async fn run(context: Arc<CrawlContext>) -> Result<CrawlReport> {
    let owner = context.cancel.clone();
    run_for(context, owner).await
}

/// [`run`], told which token the crawl's owner cancels.
///
/// `context.cancel` is a child of `owner` when the crawl was built by
/// `CrawlerBuilder`, so the engine can cancel its own token at the end of
/// every crawl while `owner` stays as its holder left it; see
/// [`SIGNAL_DRAIN_LIMIT`] for what that makes possible.
pub(crate) async fn run_for(
    context: Arc<CrawlContext>,
    owner: CancellationToken,
) -> Result<CrawlReport> {
    let started = Instant::now();
    context.stats.set("start_time", humantime_now());
    // `?value` in a tracing field means "format with Debug"; `%value` (used
    // further down) means "format with Display".
    info!(
        spider = context.spider.name(),
        downloader_middlewares = ?context.downloader_middlewares.names(),
        spider_middlewares = ?context.spider_middlewares.names(),
        pipelines = ?context.pipelines.names(),
        exporters = ?context.exporters.names(),
        "starting crawl"
    );

    // Which opening hooks were entered, and so which plug-ins are closed, and
    // which extensions opened, and so which are given signals.
    let entries = Entries::new(&context);
    // The dispatcher subscribes before anything is emitted so the open
    // signals (`EngineStarted`, `SpiderOpened`) are not lost.
    let dispatcher = spawn_dispatcher(&context, &entries);
    // What the engine remembers about waiting for plug-ins; see `Waits`.
    let waits = Waits::new(&context);
    let opened = open(&context, &waits, &entries).await;
    // Nested `match` so that a failure in `open` and a failure inside the
    // loop both collapse to a `CloseReason` and both fall through to the
    // shutdown sequence below.
    // Requests whose acknowledgement waits, for the exporters to close or a
    // batch to land; see `settle`. Declared here so they reach `close`
    // however the loop ends.
    let mut owed = Owed::default();
    let reason = match opened {
        Ok(Opening::Opened) => match crawl_loop(&context, &waits, &mut owed).await {
            Ok(reason) => reason,
            Err(err) => {
                error!(error = %shown(&err), "engine failed");
                CloseReason::Error(shown(&err).to_text())
            }
        },
        // Cancelled before it could fetch anything: a crawl that never
        // started, exactly as far as the exporters are concerned, so they
        // are abandoned for the reason given below. The reason says what
        // happened, which is a cancel, not a failure.
        Ok(Opening::Cancelled) => {
            info!("the crawl was cancelled before it finished opening; nothing was fetched");
            abandon_exporters(&context, &entries.exporters).await;
            CloseReason::Cancelled
        }
        Err(err) => {
            error!(error = %shown(&err), "failed to open crawl");
            // Nothing was fetched, so no exporter holds the crawl's output,
            // only whatever opening it prepared. Told so, an exporter that
            // publishes at close leaves its destination as it was instead of
            // replacing it with an empty feed. This path and the cancelled one
            // above are the only ones that abandon: a crawl that failed or was
            // cancelled after opening ran, and what it accepted is flushed and
            // published below. See `Exporter::abandon`.
            abandon_exporters(&context, &entries.exporters).await;
            CloseReason::Error(shown(&err).to_text())
        }
    };
    // Cancelling is idempotent; doing it here as well as in `crawl_loop`
    // covers the path where `open` failed and the loop never ran.
    context.cancel.cancel();
    // A failure while closing is not cosmetic: every exporter flushes its
    // buffer here, so a failed close means scraped items never reached the
    // file. Report that as a failed crawl instead of letting a successful
    // reason stand and the process exit zero.
    // `close` settles the reason before anyone is told it, because flushing
    // the exporter can turn a successful-looking crawl into a failed one.
    // `close` writes the finishing numbers before it emits the closing
    // signals, so every way an extension can learn the crawl ended sees a
    // complete map: `EngineStopped` on the bus and `Extension::close` alike.
    let elapsed = started.elapsed();
    let reason = close(&context, &waits, &entries, reason, elapsed, owed).await;

    // Stopped after that so the dispatcher can still deliver the close
    // signals to extensions, and so those extensions see a complete map.
    // Bounded: see `SIGNAL_DRAIN_LIMIT` and `EXTENSION_CLOSE_LIMIT`.
    dispatcher.stop(&owner, &entries.extensions).await;
    info!(spider = context.spider.name(), reason = %reason, elapsed = ?elapsed, "crawl finished");
    Ok(CrawlReport {
        reason,
        elapsed,
        stats: context.stats.snapshot(),
    })
}

/// Tells every exporter whose `open` began that the crawl never started; see
/// `Exporter::abandon`. One never opened, because an earlier one did not open,
/// has nothing to withhold and is only closed; see [`Entries`].
///
/// Each call goes through `supervised`, as every call into a plug-in does, so
/// an exporter that panics here is logged and counted, the exporters after it
/// are still told, and every one of them is still closed. Called on the set
/// itself, one panic unwound `run`, and no exporter was closed. The call is not
/// `async`, so it has returned by the time `supervised` first polls it and no
/// limit is reached; the watch is the one a close uses.
async fn abandon_exporters(context: &CrawlContext, entries: &[Entry]) {
    for (exporter, entry) in context.exporters.members().iter().zip(entries) {
        if !entry.entered() {
            continue;
        }
        let told = supervised(
            &context.stats,
            Hook::new("Exporter::abandon", exporter.name()),
            Watch::Limit(PLUGIN_CALL_LIMIT, None),
            async { exporter.abandon() },
        )
        .await;
        if let Ok(Err(panicked)) = told {
            error!(
                error = %shown(&panicked),
                "an exporter panicked when told the crawl never started; it is closed all the same"
            );
        }
    }
}

/// The current Unix time in whole seconds, as a string for the stats table.
///
/// Named after Scrapy's human-readable timestamps although it stores the
/// epoch count; extensions can format it as they prefer.
fn humantime_now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // `map_or(default, f)` handles the `Result` in one step: on `Ok` it
        // applies the closure, on `Err` (clock before 1970) it yields `0`.
        .map_or(0, |elapsed| elapsed.as_secs())
        .to_string()
}

/// How opening the crawl ended, when nothing failed.
enum Opening {
    /// Every component opened and the start requests are scheduled.
    Opened,
    /// The crawl was cancelled while a component was still opening.
    Cancelled,
}

/// Whether the engine entered one plug-in's opening hook, which decides
/// whether it closes that plug-in.
///
/// # Why the engine keeps it
///
/// The engine used to close every plug-in however opening ended, so a plug-in
/// whose open never ran was closed all the same: the scheduler when an
/// extension failed to open, the extensions and pipelines registered after the
/// one that failed, the spider when the scheduler failed. A close with no open
/// is not harmless. A durable scheduler counts the crawls open on it and lets go
/// of the claims it holds when the count reaches zero, so with two crawls
/// sharing one `Arc` of it, the second crawl failing at an extension's open
/// closed the first crawl's count away. The next open released the page the
/// first crawl was downloading and handed it out again, and it was fetched
/// twice.
///
/// # How the task and the engine agree
///
/// The task running the hook enters as the first thing it does, before it
/// calls the hook, and the engine asks at close; each is one compare-and-swap
/// on the same state, so exactly one of them wins. A hook entered is closed,
/// even when the engine stopped waiting for it part way, since part of what it
/// opened may be open. A hook the engine gave up on before its task began is
/// barred: its task, should it still run, returns without calling it, and the
/// plug-in is not closed.
///
/// # Whether the open succeeded
///
/// An extension's entry also says whether its `open` answered `Ok` to the
/// engine, which the engine marks itself once it has that answer, and which
/// decides whether the extension is given signals; see [`Entries`]. A hook
/// the engine stopped waiting for, or that failed or panicked, is entered and
/// never marked.
#[derive(Clone, Default)]
struct Entry(Arc<AtomicU8>);

impl Entry {
    /// Neither the hook nor the engine has decided yet.
    const WAITING: u8 = 0;
    /// The hook's task began: the plug-in is closed.
    const ENTERED: u8 = 1;
    /// The engine closed first: the hook is never called.
    const BARRED: u8 = 2;
    /// The hook began and answered `Ok` to the engine: the plug-in is closed,
    /// and every other hook may reach it.
    const OPENED: u8 = 3;

    /// Runs `hook`, the plug-in's opening hook, unless the engine has already
    /// decided not to close the plug-in. The hook is called only after the
    /// entry is recorded, so the engine never skips the close of a hook that
    /// ran.
    async fn enter(self, hook: impl Future<Output = Result<()>>) -> Result<()> {
        let entered = self
            .0
            .compare_exchange(
                Self::WAITING,
                Self::ENTERED,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok();
        if !entered {
            return Err(Error::other(
                "the crawl had already closed when this opening hook was to begin",
            ));
        }
        hook.await
    }

    /// Whether the plug-in is to be closed: whether its opening hook was
    /// entered. A hook not entered by now is barred from beginning.
    fn entered(&self) -> bool {
        match self.0.compare_exchange(
            Self::WAITING,
            Self::BARRED,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => false,
            Err(state) => state == Self::ENTERED || state == Self::OPENED,
        }
    }

    /// Records that the opening hook answered `Ok` to the engine. Only the
    /// engine calls this, once it has the answer, so a hook it stopped
    /// waiting for is never marked, whatever the hook's task does afterwards.
    fn mark_opened(&self) {
        // Only an entered hook can have answered, so the swap cannot fail on
        // any path the engine takes; if it did, the plug-in would stay
        // unopened, which gives it fewer hooks, never more.
        let _ = self.0.compare_exchange(
            Self::ENTERED,
            Self::OPENED,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    /// Whether the opening hook answered `Ok` to the engine.
    fn opened(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::OPENED
    }
}

/// The [`Entry`] of every plug-in the engine opens, and when the extensions
/// that signals are delivered to are settled.
///
/// # The one rule
///
/// No hook but its close reaches a plug-in whose open did not succeed: one
/// whose opening hook never began, failed, panicked or was cut short by a
/// cancel. The closing hooks are `Extension::close`, `Scheduler::close`,
/// `ItemPipeline::close`, `Spider::closed`, and for an exporter
/// `Exporter::abandon` then `Exporter::close`.
///
/// For the scheduler, the pipelines, the exporters and the spider, the order
/// of the crawl keeps it: opening stops at the first open that does not
/// succeed, and nothing but the closes runs after that, since the crawl loop,
/// the seeds and `Spider::idle` run only once every open has succeeded.
/// `Exporter::abandon` is given only to an exporter whose open began, since
/// one never opened has nothing to withhold.
///
/// <!-- checked-by: the_stated_signal_order_is_the_order_a_crawl_emits -->
/// The extensions are the exception the engine has to enforce, because their
/// signals are delivered on a task of their own from before the first open.
/// That task delivers nothing until `answered` is cancelled, which `open` does
/// once every extension's `open` has answered or opening stopped before one
/// did, and from then on delivers only to the extensions whose entry is
/// marked opened. Without that, an extension whose `open` failed, and every
/// one registered after it, was given `SpiderClosed` and `EngineStopped`.
///
/// # What an extension emitting from its own `open` sees
///
/// A signal emitted while the extensions open, by an extension's `open` or
/// by anything it started, waits on the bus, and is delivered once every
/// extension has answered, to each one whose `open` succeeded, the extension
/// that emitted it included. An extension whose `open` did not succeed is
/// given none of them. What the bus holds meanwhile is bounded by
/// `signal_buffer`, as always: an `open` emitting more than that loses the
/// oldest, counted in `engine/signals_lagged`.
///
/// # Exporters are still closed however opening ended
///
/// That is by design: `Exporter::close` is documented to do nothing for one
/// that was never opened. Their entries decide only who is abandoned.
struct Entries {
    /// One per extension, in registration order.
    extensions: Vec<Entry>,
    /// Cancelled once which extensions opened is settled; see above.
    answered: CancellationToken,
    /// `Scheduler::open`.
    scheduler: Entry,
    /// One per pipeline, in the order they open.
    pipelines: Vec<Entry>,
    /// One per exporter, in the order they open.
    exporters: Vec<Entry>,
    /// `Spider::opened`.
    spider: Entry,
}

impl Entries {
    /// None entered yet, for the plug-ins of `context`.
    ///
    /// Each entry is made on its own: `vec![Entry::default(); n]` would clone
    /// one `Arc`, and entering one plug-in would enter them all.
    fn new(context: &CrawlContext) -> Self {
        let each = |count: usize| (0..count).map(|_| Entry::default()).collect();
        Self {
            extensions: each(context.extensions.len()),
            answered: CancellationToken::new(),
            scheduler: Entry::default(),
            pipelines: each(context.pipelines.len()),
            exporters: each(context.exporters.len()),
            spider: Entry::default(),
        }
    }
}

/// Opens every component in dependency order and schedules the start
/// requests.
///
/// Extensions open first so they observe every later signal; the scheduler
/// opens before the spider so a persistent queue is ready to accept the
/// seeds. Any error aborts the crawl before a single request is fetched.
///
/// Each hook runs in a task of its own, watched by `Watch::Cancel`: a cancel
/// ends the wait at once and the crawl closes as cancelled, and a hook that
/// panics fails the open instead of unwinding `run`. Scheduling the seeds is a
/// call to the scheduler like any other, watched by `Waits::scheduler_call`.
///
/// Each hook's task enters the plug-in's [`Entry`] in `entries` before it
/// calls the hook, which is what `close` reads to close that plug-in and no
/// plug-in whose open never began. Once the extensions have answered, however
/// that ended, `entries.answered` is cancelled, and the signals go to the
/// extensions whose `open` succeeded; see [`Entries`].
async fn open(context: &Arc<CrawlContext>, waits: &Waits, entries: &Entries) -> Result<Opening> {
    let stats = context.stats.as_ref();
    let cancel = Watch::Cancel(&context.cancel);
    let extensions = open_extensions(context, entries).await;
    // Before `?` or the `else` can leave: every way out settles who is told.
    entries.answered.cancel();
    // `let ... else`: the `else` block runs when the pattern does not match,
    // and must leave the function.
    let Some(()) = extensions? else {
        return Ok(Opening::Cancelled);
    };
    context.emit(Signal::EngineStarted);

    let hook = Hook::new("Scheduler::open", SCHEDULER);
    let scheduler = Arc::clone(&context.scheduler);
    let entry = entries.scheduler.clone();
    let step = when_opened(
        supervised(
            stats,
            hook,
            cancel,
            task(entry.enter(async move { scheduler.open().await })),
        )
        .await,
    )?;
    let Some(()) = step else {
        return Ok(Opening::Cancelled);
    };

    let hook = Hook::new("ItemPipeline::open", PIPELINES);
    let owned = Arc::clone(context);
    let pipelines = entries.pipelines.clone();
    let step = when_opened(
        supervised(
            stats,
            hook,
            cancel,
            task(async move {
                // `as_ref()` turns `&Arc<dyn Spider>` into `&dyn Spider`, which
                // is what the pipeline hook expects.
                let spider = owned.spider.as_ref();
                // In order, stopping at the first failure, as `open` does; each
                // pipeline enters its own entry just before its hook is called.
                owned
                    .pipelines
                    .open_each(|index, pipeline| {
                        let entry = pipelines.get(index).cloned().unwrap_or_default();
                        entry.enter(async move { pipeline.open(spider).await })
                    })
                    .await
            }),
        )
        .await,
    )?;
    let Some(()) = step else {
        return Ok(Opening::Cancelled);
    };

    // Exporters open after the pipelines because they run after them, and
    // before the first request because an output that cannot be opened
    // should not cost a site its bandwidth first.
    let hook = Hook::new("Exporter::open", EXPORTERS);
    let owned = Arc::clone(context);
    let exporters = entries.exporters.clone();
    let step = when_opened(
        supervised(
            stats,
            hook,
            cancel,
            task(async move {
                let spider = owned.spider.as_ref();
                // As the pipelines open: in order, stopping at the first
                // failure, each entering its entry just before its hook.
                owned
                    .exporters
                    .open_each(|index, exporter| {
                        let entry = exporters.get(index).cloned().unwrap_or_default();
                        entry.enter(async move { exporter.open(spider).await })
                    })
                    .await
            }),
        )
        .await,
    )?;
    let Some(()) = step else {
        return Ok(Opening::Cancelled);
    };

    let hook = Hook::new("Spider::opened", context.spider.name());
    let spider = Arc::clone(&context.spider);
    let entry = entries.spider.clone();
    let step = when_opened(
        supervised(
            stats,
            hook,
            cancel,
            task(entry.enter(async move { spider.opened().await })),
        )
        .await,
    )?;
    let Some(()) = step else {
        return Ok(Opening::Cancelled);
    };
    context.emit(Signal::SpiderOpened {
        // `name()` returns `&str` borrowed from the spider; `to_owned` copies
        // it into a `String` so the signal owns its data and can outlive
        // this borrow when it travels through the channel.
        name: context.spider.name().to_owned(),
    });

    seed(context, waits).await
}

/// Opens every extension in registration order, stopping at the first that
/// does not succeed, and marks the entry of each one whose `open` answered
/// `Ok`: the first step of `open`, which answers as `when_opened` does.
///
/// Extensions open first so they observe every later signal.
async fn open_extensions(context: &Arc<CrawlContext>, entries: &Entries) -> Result<Option<()>> {
    let cancel = Watch::Cancel(&context.cancel);
    // `&context.extensions` borrows the vector; iterating a `&Vec<T>` yields
    // `&T`, here `&Arc<dyn Extension>`. The task needs handles it owns, so the
    // extension and the context are cloned into it: `'static` is what
    // `tokio::spawn` asks of a future, and an `Arc` clone is a count bump.
    // `zip` pairs each extension with its entry; both have one per extension.
    for (extension, entry) in context.extensions.iter().zip(&entries.extensions) {
        let hook = Hook::new("Extension::open", extension.name());
        let (plugin, owned, entered) = (Arc::clone(extension), Arc::clone(context), entry.clone());
        let step = when_opened(
            supervised(
                &context.stats,
                hook,
                cancel,
                task(entered.enter(async move { plugin.open(&owned).await })),
            )
            .await,
        )?;
        let Some(()) = step else {
            return Ok(None);
        };
        entry.mark_opened();
    }
    Ok(Some(()))
}

/// Runs the spider's start requests through the spider middlewares and
/// schedules what they let through: the last step of `open`, watched the
/// same way, so a cancel ends the wait for the middlewares at once.
async fn seed(context: &Arc<CrawlContext>, waits: &Waits) -> Result<Opening> {
    // Not `async`, but the spider's own code all the same, and where a spider
    // is likely to `unwrap` a URL, so it is watched like the hooks around it: a
    // panic fails the open. Called directly, it unwound `run`.
    let hook = Hook::new("Spider::start_requests", context.spider.name());
    let spider = Arc::clone(&context.spider);
    let start_requests = when_opened(
        supervised(
            &context.stats,
            hook,
            Watch::Cancel(&context.cancel),
            task(async move { spider.start_requests() }),
        )
        .await,
    )?;
    let Some(start_requests) = start_requests else {
        return Ok(Opening::Cancelled);
    };
    let hook = Hook::new(
        "SpiderMiddleware::process_start_requests",
        SPIDER_MIDDLEWARES,
    );
    let owned = Arc::clone(context);
    // Shadowing: the second `let start_requests` replaces the first binding
    // with the middleware-filtered list. The old value is moved into the
    // task and cannot be used by accident afterwards.
    let start_requests = when_opened(
        supervised(
            &context.stats,
            hook,
            Watch::Cancel(&context.cancel),
            task(async move {
                owned
                    .spider_middlewares
                    .process_start_requests(start_requests, owned.spider.as_ref())
                    .await
            }),
        )
        .await,
    )?;
    let Some(start_requests) = start_requests else {
        return Ok(Opening::Cancelled);
    };
    for mut request in start_requests {
        // The one place a user name and password in a request URL become the
        // sign-in for its origin: what `Spider::start_requests` gave, through
        // the spider middlewares, and nothing else. This is a line of the
        // engine, not a mark on the request, so no page, callback, redirect or
        // queued row can claim it, and no spider has to remember it. `schedule`
        // and the hand-out from the scheduler take credentials out of every
        // other request and ignore them. Taken before `schedule`, so a start
        // URL the duplicate filter rejects still signs in. See
        // `middleware/builtin/signin.rs`.
        context.sign_ins.take_from(&mut request.url);
        request.mark_as_seed()?;
        schedule(context, waits, request).await?;
    }
    Ok(Opening::Opened)
}

/// What an opening hook came to: `Some` with its answer, `None` when the crawl
/// was cancelled first, or the hook's error, a panic included.
fn when_opened<T>(supervised: Supervised<Result<T>>) -> Result<Option<T>> {
    match supervised {
        Ok(ran) => ran.map_err(Error::from)?.map(Some),
        Err(gave_up) => {
            info!(%gave_up, "the crawl was cancelled while it opened");
            Ok(None)
        }
    }
}

/// Closes the crawl's resources and settles the reason it will be reported
/// under.
///
/// The resource closes happen first, before anyone is told how the crawl
/// went, because they can change the answer: every exporter flushes its
/// buffer here, so a failure means scraped items never reached storage. If
/// the spider hook and the signals were given the pre-flush reason, an
/// alerting extension would record success for a run that lost data while
/// the report and the exit status said the opposite.
///
/// `owed` are the requests whose acknowledgement waited for the exporters to
/// close, or for a batch to land (see `settle`). They are acknowledged here
/// once every exporter has closed successfully, before the scheduler closes,
/// and left claimed for a resumed crawl when any exporter did not, but for
/// those whose batch had landed.
///
/// # How long each close gets
///
/// Every close hook runs in a task of its own and gets [`PLUGIN_CALL_LIMIT`],
/// each exporter and each pipeline separately, whether or not the crawl was
/// cancelled: the crawl's token is always cancelled by now, and a close is
/// where a buffer reaches its destination, so a cancel must not cut it short.
/// A close that outlasts the limit, or panics, is a close that failed, handled
/// as a failed close always is; the next one is still closed.
///
/// # Which plug-ins are closed
///
/// Those whose opening hook was entered, as `entries` records, and every
/// exporter: a crawl that failed to open closes the scheduler only if it began
/// to open it, the pipelines up to the one that failed, and the spider's
/// `closed` only if its `opened` began. The closing signals are emitted
/// however far opening got.
async fn close(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    entries: &Entries,
    reason: CloseReason,
    elapsed: Duration,
    owed: Owed,
) -> CloseReason {
    let stats = context.stats.as_ref();
    let closing = Watch::Limit(PLUGIN_CALL_LIMIT, None);
    let mut first_error = close_resources(context, waits, entries, closing, owed).await;
    // A request the crawl took on and then abandoned is work it was asked to
    // do and did not. Reporting success over that would let a script reading
    // the exit code see a clean run over an output file missing pages, which
    // is the same failure as a close that could not flush.
    let abandoned = context.stats.get_int(ABANDONED);
    if abandoned > 0 {
        first_error.get_or_insert_with(|| {
            shown_text!(
                "{} request(s) abandoned after repeated worker failures",
                abandoned
            )
        });
    }
    // The same rule for a request the spider could not handle. Its row is
    // still queued, so nothing is lost yet, but the run did not do what it
    // was asked, and a script that saw a clean exit would have no reason to
    // read the counter, fix the code and resume.
    //
    // A request the scheduler quarantined in this run is counted among them,
    // and this run still fails: it is the run that gave the work up, as a run
    // that abandons a request does. A later run never meets the quarantined
    // row, so it has nothing unhandled and closes for its own reason; that is
    // the point of quarantining, since the row would otherwise fail every
    // resume for ever.
    let unhandled = context.stats.get_int(UNHANDLED);
    if unhandled > 0 {
        let quarantined = context.stats.get_int(QUARANTINED);
        first_error.get_or_insert_with(|| {
            if quarantined > 0 {
                shown_text!(
                    "{} request(s) the spider could not handle, {} of them quarantined by the \
                     scheduler and not offered again",
                    unhandled,
                    quarantined
                )
            } else {
                shown_text!(
                    "{} request(s) left queued because the spider could not handle them",
                    unhandled
                )
            }
        });
    }
    // A crawl that runs for ever and stopped itself did not do what it was
    // asked, however cleanly it closed; see `hold`.
    if waits.stopped_to_close.load(Ordering::SeqCst) {
        first_error.get_or_insert_with(|| {
            ShownText::fixed(
                "a run_forever crawl was stopped: its exporters could not make a page's items \
                 durable before they close, and a crawl that runs for ever never closes on its own",
            )
        });
    }
    // An already-failed crawl keeps its original cause; a successful one is
    // downgraded, because work was lost either way.
    let reason = match first_error {
        Some(err) if !matches!(reason, CloseReason::Error(_)) => CloseReason::Error(err),
        _ => reason,
    };

    // The finishing numbers go in before anybody is told the crawl ended.
    //
    // `Extension::close` is not the only place an extension reads them: the
    // canonical stats mailer reacts to `EngineStopped`, and the dispatcher
    // delivering that signal runs on another runtime thread, so it can be
    // reading the map while this task is still writing to it. Writing after
    // the signals left a window, small but real, in which an extension's
    // summary had no finish reason, no finish time and no elapsed seconds.
    // Measured at four runs in five hundred on a four-worker runtime.
    context.stats.set("finish_time", humantime_now());
    context.stats.set("finish_reason", reason.to_string());
    context
        .stats
        .set("elapsed_time_seconds", elapsed.as_secs_f64());

    // Only now, with the reason final and the numbers written, tell the
    // spider and the extensions. The spider's hook cannot change the reason,
    // so a hook that fails, panics or outlasts the limit is only logged. It
    // runs only for a spider whose `opened` began; see `Entry`.
    if entries.spider.entered() {
        let hook = Hook::new("Spider::closed", context.spider.name());
        let (spider, told) = (Arc::clone(&context.spider), reason.clone());
        let spider_closed = answer(
            supervised(
                stats,
                hook,
                closing,
                task(async move { spider.closed(&told).await }),
            )
            .await,
        );
        if let Err(err) = spider_closed {
            warn!(error = %shown(&err), "spider close hook failed");
        }
    }
    context.emit(Signal::SpiderClosed {
        name: context.spider.name().to_owned(),
        reason: reason.clone(),
    });
    context.emit(Signal::EngineStopped {
        reason: reason.clone(),
    });
    reason
}

/// Closes the exporters, acknowledges the requests owed to them if every
/// exporter closed cleanly (and those whose batch landed if not), in one
/// call, then closes the pipelines and the scheduler, each
/// hook watched by `closing`: the first step of `close`. Answers the first
/// failure, for `close` to report.
///
/// Only the pipelines and the scheduler whose open was entered are closed;
/// see `Entry`.
async fn close_resources(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    entries: &Entries,
    closing: Watch<'_>,
    owed: Owed,
) -> Option<ShownText> {
    let mut first_error = None;
    // Exporters close first, mirroring the order they opened in. This is
    // where a buffered file is flushed, so a failure here is not cosmetic: it
    // means items the spider produced never reached their destination, and
    // the crawl's reason is downgraded so the process exits non-zero rather
    // than reporting success over a truncated file.
    let exporters_closed = close_exporters(
        context,
        Watch::Limit(context.settings.exporter_close_limit(), None),
    )
    .await;
    if let Err(err) = &exporters_closed {
        error!(error = %shown(&err), "exporter close failed; scraped items may not have been written");
        first_error = Some(shown_text!("exporter close failed: {}", shown(&err)));
    }
    // A clean close is what makes the owed requests' items durable; a close
    // that failed may have lost them, and the rows are then the only record
    // that those pages still owe output, so they stay for a resumed crawl.
    // A batch that landed before is durable either way. Every exporter has
    // closed, so every landing it handed out has landed or failed.
    let Owed { held, landings } = owed;
    let mut acked = Vec::new();
    let mut kept = held;
    for (landed, requests) in landings.at_close() {
        if exporters_closed.is_ok() || landed == Some(true) {
            acked.extend(requests);
        } else {
            kept.extend(requests);
        }
    }
    if exporters_closed.is_ok() {
        acked.append(&mut kept);
    }
    acknowledge_many(context, waits, &acked).await;
    if !kept.is_empty() {
        warn!(
            requests = kept.len(),
            "leaving requests claimed: an exporter did not close cleanly, so the items they \
             produced may not have reached it; a resumed crawl fetches them again"
        );
    }
    if let Err(err) = close_pipelines(context, &entries.pipelines, closing).await {
        error!(error = %shown(&err), "pipeline close failed; scraped items may not have been written");
        first_error.get_or_insert_with(|| shown_text!("pipeline close failed: {}", shown(&err)));
    }
    // A scheduler shared by crawls counts each crawl's open against its
    // close, so a close for an open that never began is another crawl's
    // close; see `Entry`.
    if entries.scheduler.entered() {
        let hook = Hook::new("Scheduler::close", SCHEDULER);
        let scheduler = Arc::clone(&context.scheduler);
        let scheduler_closed = answer(
            supervised(
                &context.stats,
                hook,
                closing,
                task(async move { scheduler.close().await }),
            )
            .await,
        );
        if let Err(err) = scheduler_closed {
            error!(error = %shown(&err), "scheduler close failed");
            first_error
                .get_or_insert_with(|| shown_text!("scheduler close failed: {}", shown(&err)));
        }
    }
    first_error
}

/// Closes every exporter, each in a task of its own watched by `closing`:
/// `Settings::exporter_close_limit_secs`, [`PLUGIN_CALL_LIMIT`] unless the
/// crawl's builder knows its exporters wait longer on bounds of their own.
///
/// It was always the limit. The service's sink writes its last batches at
/// close, each one reading its articles' sentiment from a model worker
/// that may take `[models] request_secs`; at 2,000 pages on a machine at
/// load 46 that took over a minute, and the crawl failed with "exporter
/// close failed" over items that were still being written.
///
/// `close_each` keeps the set's order and error rule and asks the closure
/// how to close each one, so one exporter that hangs costs the limit and the
/// rest are still closed.
async fn close_exporters(context: &Arc<CrawlContext>, closing: Watch<'_>) -> Result<()> {
    let stats = context.stats.as_ref();
    context
        .exporters
        .close_each(|exporter| {
            let spider = Arc::clone(&context.spider);
            async move {
                let hook = Hook::new("Exporter::close", exporter.name());
                let plugin = Arc::clone(&exporter);
                answer(
                    supervised(
                        stats,
                        hook,
                        closing,
                        task(async move { plugin.close(spider.as_ref()).await }),
                    )
                    .await,
                )
            }
        })
        .await
}

/// Closes every pipeline whose open was entered, each in a task of its own
/// watched by `closing`; see `close_exporters`. `entries` has one [`Entry`]
/// per pipeline, in order.
async fn close_pipelines(
    context: &Arc<CrawlContext>,
    entries: &[Entry],
    closing: Watch<'_>,
) -> Result<()> {
    let stats = context.stats.as_ref();
    context
        .pipelines
        .close_each(|index, pipeline| {
            let spider = Arc::clone(&context.spider);
            let entered = entries.get(index).is_some_and(Entry::entered);
            async move {
                if !entered {
                    return Ok(());
                }
                let hook = Hook::new("ItemPipeline::close", pipeline.name());
                let plugin = Arc::clone(&pipeline);
                answer(
                    supervised(
                        stats,
                        hook,
                        closing,
                        task(async move { plugin.close(spider.as_ref()).await }),
                    )
                    .await,
                )
            }
        })
        .await
}

/// What a plug-in call answering a `Result` came to, as that call's error when
/// it did not answer: its own failure, its panic, or the engine giving up on
/// it. A close, a call to the scheduler and a flush all fail this way.
fn answer<T>(supervised: Supervised<Result<T>>) -> Result<T> {
    match supervised {
        Ok(Ok(answer)) => answer,
        Ok(Err(panicked)) => Err(panicked.into()),
        Err(gave_up) => Err(gave_up.into()),
    }
}

/// Adds a request to the scheduler and reports whether it was accepted.
///
/// Returns `Ok(false)` when the duplicate filter rejected it; that is not an
/// error, but callers use it to decide whether new work has appeared. A
/// scheduler silent for its whole budget is an error; see `schedule_all`.
async fn schedule(context: &CrawlContext, waits: &Waits, request: Request) -> Result<bool> {
    let answers = schedule_all(context, waits, vec![request]).await?;
    Ok(answers.first().copied().unwrap_or(false))
}

/// Readies `request` for the queue: what every request the crawl queues
/// loses on the way in.
fn ready_for_queue(context: &CrawlContext, request: &mut Request) {
    // A user name and password in the URL are taken out here, before the
    // scheduler can store them, and not used: a start request's were already
    // recorded by `seed`, and any other request's (a link, a callback's
    // request, a redirect, an idle round) sign nothing in. Every request the
    // crawl queues passes this line, so no queue row and no signal holds them.
    // See `middleware/builtin/signin.rs`.
    context.sign_ins.ignore_in(&mut request.url);
    // The `utm_*` keys and the ones `strip_query` names say where a visitor
    // came from, never which page it asked for: taken out here, every
    // request the crawl queues is fetched, stored and deduplicated without
    // them. See `url.rs`.
    crate::url::strip_query(&mut request.url, &context.settings.strip_query);
    // What a middleware filled in for the attempt that left this request (a
    // retry, a redirect, a page given up on, a link a spider built from a
    // response's request) is filled in again on its next download, by the
    // crawl that sends it. Dropped here, every scheduler holds the same
    // request, the in-memory one included; a persistent one would not write it
    // anyway. See `request::FILLED_KEY`.
    request.forget_filled();
}

/// A new offer id ([`OFFER_KEY`]): 128 random bits in hex, unique across
/// every engine sharing a queue.
fn offer_id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

/// Adds `requests` to the scheduler in one call
/// ([`Scheduler::enqueue_many`](crate::scheduler::Scheduler::enqueue_many)),
/// each request stamped with an offer id of its own ([`OFFER_KEY`]), and
/// answers whether each was accepted, in order. A persistent queue may
/// store a call in several transactions (`SqliteScheduler`'s chunks): a
/// failure part way leaves the chunks before it stored.
///
/// A `false` is a request the duplicate filter rejected; that is not an
/// error, but callers use it to decide whether new work has appeared. A
/// scheduler that answers for another number of requests than it was given is
/// an error.
///
/// # A call given up on is offered again
///
/// A call that does not answer within [`PLUGIN_CALL_LIMIT`] is given up on and
/// made again with the same requests, as `next` is asked again, until the
/// scheduler answers or has answered nothing for its silence budget
/// (`Silence`), which is an error. It once ended the crawl at the first call
/// given up on: under load on the machine, a store slow but still answering
/// failed its run on one page's links. Offering them again is safe. A call
/// given up on may still have stored some or all of them at the store, so
/// each request carries the same offer id in every call: the scheduler
/// stores nothing for an offer it stored before (`Scheduler::enqueue`, "An
/// offer is stored once"), `dont_filter` or not, which the duplicate filter
/// alone does not refuse. So nothing is queued twice and no link is lost,
/// but a retried call reports requests the first attempt stored as filtered
/// (in `Signal::RequestsScheduled`'s `filtered`, not `scheduled`). The requests are
/// cloned for each call, since a call takes them; a clone of a page's
/// requests is cheap next to the store's transaction.
async fn schedule_all(
    context: &CrawlContext,
    waits: &Waits,
    mut requests: Vec<Request>,
) -> Result<Vec<bool>> {
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    for request in &mut requests {
        ready_for_queue(context, request);
        // One id a request, kept for every call below: a call offered again
        // is the same offer.
        request.set_meta(OFFER_KEY, &offer_id())?;
    }
    // The URLs are cloned before the requests are moved into the call, for
    // the signals; `Url` clones are cheap next to a store's transaction.
    let urls: Vec<_> = requests.iter().map(|request| request.url.clone()).collect();
    // One call at a time: two calls storing at once into a persistent
    // queue write the same indexes and take numbers from one sequence, so
    // their transactions conflict and are retried whole. Measured on the
    // embedded store, sixteen calls of forty requests at once took twice as
    // long as the same calls one after another, and under load a bench
    // crawl's call outlasted `PLUGIN_CALL_LIMIT`. Taken before the call is
    // supervised: waiting for another page's call is no plug-in's hang.
    let _scheduling = waits.scheduling.lock().await;
    let hook = Hook::new("Scheduler::enqueue", SCHEDULER);
    let answers = loop {
        match asked_again(&context.stats, || {
            supervised(
                &context.stats,
                hook,
                waits.scheduler_call(),
                context.scheduler.enqueue_many(requests.clone()),
            )
        })
        .await
        {
            // Given up on before the scheduler's silence budget ran out:
            // offered again, as the doc says.
            Err(GaveUp {
                why: Why::Limit(_), ..
            }) => {}
            // A panic, or giving up for good, is this call's error like the
            // scheduler's own.
            supervised => break answer(supervised)?,
        }
    };
    if answers.len() != urls.len() {
        return Err(Error::Scheduler(format!(
            "the scheduler answered for {} requests of {} offered",
            answers.len(),
            urls.len()
        )));
    }
    // One signal for the page's offer, never one a link.
    let (mut scheduled, mut filtered) = (Vec::new(), Vec::new());
    for (url, accepted) in urls.into_iter().zip(&answers) {
        if *accepted {
            scheduled.push(url);
        } else {
            debug!(url = %RedactedUrl(&url), "filtered duplicate request");
            filtered.push(url);
        }
    }
    context.emit(Signal::RequestsScheduled {
        scheduled,
        filtered,
    });
    Ok(answers)
}

/// Asks the scheduler for the next request: its answer, or `None` when the
/// call was given up on before the scheduler had answered nothing for its
/// silence budget (`Silence`), to be asked again.
///
/// A scheduler that panics fails `next` like any other error, which ends the
/// crawl, and so does one silent for its whole budget.
async fn ask_next(context: &CrawlContext, waits: &Waits) -> Option<Result<Option<Request>>> {
    match supervised(
        &context.stats,
        Hook::new("Scheduler::next", SCHEDULER),
        waits.scheduler_call(),
        context.scheduler.next(),
    )
    .await
    {
        Err(GaveUp {
            why: Why::Limit(_), ..
        }) => None,
        supervised => Some(answer(supervised)),
    }
}

/// The main loop. Returns why it stopped.
///
/// One iteration does three things in order: top the worker pool up from
/// the scheduler, handle the idle state if there is nothing at all to do,
/// then wait for the first of cancellation, a heartbeat tick, or a worker
/// finishing. `pending` tracks whether the scheduler might still have
/// requests; it is set to `false` when `next()` returns `None` and back to
/// `true` whenever a request the engine handed out is settled (whatever it
/// queued: a scheduler may hold requests back until then; see
/// `Scheduler::next`), at each heartbeat, and when the idle hook schedules
/// something.
///
/// `owed` collects the requests whose acknowledgement waits for the
/// exporters to close or a batch to land; see `settle`. It is the caller's,
/// so the requests reach `close` whichever way the loop ends. A batch that
/// lands meanwhile has its pages acknowledged at once, together.
async fn crawl_loop(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    owed: &mut Owed,
) -> Result<CloseReason> {
    let settings = &context.settings;
    // A `JoinSet` owns the spawned worker tasks. Dropping it aborts them all,
    // which is why the loop below is careful never to return early.
    let mut workers: JoinSet<WorkerResult> = JoinSet::new();
    // What each running worker is holding, so a worker that panics does not
    // take its request with it. The worker task owns the only other copy, so
    // without this the engine has nothing to hand back: the request is
    // neither acknowledged nor re-enqueued, and the URL is gone for the rest
    // of the run with `engine/worker_failures` the only trace. A spider whose
    // `parse` panics on one page is all it takes.
    let mut in_flight: HashMap<tokio::task::Id, Request> = HashMap::new();
    let mut heartbeat = crate::interval::every(settings.log_stats_interval());
    // `Delay` means a missed tick (because the loop was busy) shifts the
    // schedule rather than firing several ticks in a burst afterwards.
    // The first tick of an interval completes immediately; consume it so the
    // first heartbeat signal is emitted one interval in, not at once.
    heartbeat.tick().await;
    let mut pending = true;
    let mut pages: u64 = 0;
    let limit = settings.close_spider_page_count;
    // A scheduler error must not unwind past the JoinSet: dropping it aborts
    // every worker and loses their requests. Errors become a close reason
    // and the drain below still runs.
    let mut failure: Option<Error> = None;
    // A conflict from `next` means the store is busy; see `Conflicts`.
    let mut conflicts = Conflicts::default();
    // Each request's number in the order the scheduler handed them out,
    // from 1: the downloader's per-host slot lets them go in this order
    // (`HANDED_OUT_KEY`). 0 is a request no scheduler handed out.
    let mut handed_out: u64 = 0;
    // How long each page's `settle` took.
    let mut settle_times = SettleTimes::default();
    // The pages settling, each its own future, polled here alongside the
    // workers: a page waiting on the store holds up no other page, and the
    // exporters' writes of pages settling at once are grouped (see
    // `settled`). Each counts against the concurrency, as its worker did, so
    // a slow store stops new downloads instead of piling up settles.
    let mut settling = FuturesUnordered::new();

    // `loop { ... break value }`: the loop is an expression and the value
    // given to `break` becomes the value of `reason`.
    let reason = loop {
        if context.cancel.is_cancelled() {
            break CloseReason::Cancelled;
        }
        // In-flight workers count against the page limit, so the crawl stops
        // at the limit instead of overshooting by the concurrency.
        while pending
            && conflicts.may_ask()
            && workers.len() + settling.len() < settings.concurrent_requests
            && (limit == 0 || pages + (workers.len() as u64) < limit)
            && !context.cancel.is_cancelled()
        {
            // Given up on before the scheduler's silence budget ran out:
            // asked again.
            let Some(asked) = ask_next(context, waits).await else {
                continue;
            };
            // `None` is a conflict: stop asking until the wait is over.
            let Some(answer) = conflicts.watch(asked, &context.stats) else {
                break;
            };
            match answer {
                Ok(Some(request)) => {
                    handed_out += 1;
                    let (id, popped) =
                        start_worker(context, waits, request, handed_out, &mut workers).await;
                    in_flight.insert(id, popped);
                }
                Ok(None) => pending = false,
                // A real failure, or the last conflict `Conflicts` allows.
                Err(err) => {
                    error!(error = %shown(&err), "scheduler failed");
                    failure = Some(err);
                    // This `break` leaves the inner `while`, not the outer
                    // `loop`; the check just below turns it into a reason.
                    break;
                }
            }
        }
        // `take()` moves the error out and leaves `None` behind, so the
        // `Option` can be checked without cloning the error.
        if let Some(err) = failure.take() {
            break CloseReason::Error(shown(&err).to_text());
        }
        if workers.is_empty() && settling.is_empty() && !pending {
            match idle(context, waits, &mut heartbeat).await {
                Ok(Idle::Continue) => {
                    // A batch that landed while the crawl was idle is
                    // settled here, for this arm goes round without
                    // reaching the `select!` below: a queue holding a
                    // request back until its page is acknowledged would
                    // otherwise never hand it out.
                    settle_ready(context, waits, owed).await;
                    pending = true;
                    // Skip the `select!` and go straight back to topping up
                    // the pool, because `idle` reported new requests.
                    continue;
                }
                Ok(Idle::Stop(reason)) => break reason,
                Err(err) => {
                    error!(error = %shown(&err), "idle handling failed");
                    break CloseReason::Error(shown(&err).to_text());
                }
            }
        }
        // `select!` polls every arm and runs the first that completes.
        // `biased;` checks arms in the written order rather than randomly,
        // so cancellation is always noticed before the next worker result.
        tokio::select! {
            biased;
            () = context.cancel.cancelled() => break CloseReason::Cancelled,
            _ = heartbeat.tick() => {
                context.emit(Signal::Heartbeat);
                settle_times.publish(&context.stats);
                // Ask the scheduler again even though nothing local has
                // settled. `pending` is a local guess: it is cleared when
                // `next` returns nothing and set again only when a request
                // of *this* engine is settled. With a shared queue that is
                // wrong, because another engine can add rows while this one
                // has a slow download in flight, and nothing would look at
                // the queue until that download finished. One extra `next`
                // per heartbeat costs almost nothing and is what lets two
                // engines share a database.
                pending = true;
            }
            // The wait after a scheduler conflict is over: ask again. The
            // precondition leaves the arm out when there is no wait; its
            // future is still built, from "now", and never polled.
            () = tokio::time::sleep_until(conflicts.deadline()), if !conflicts.may_ask() => {
                conflicts.ask_now();
            }
            // `join_next` yields `None` when the set is empty; the `Some`
            // pattern makes this arm ineligible in that case, so the loop
            // waits on cancellation or the heartbeat instead of spinning.
            Some(joined) = workers.join_next_with_id() => {
                // `joined` is `Result<(Id, WorkerResult), JoinError>`; the
                // error case means the task panicked or was aborted, and the
                // error still carries the task id, which is what lets the
                // request be recovered.
                let result = worker_result(context, &mut in_flight, joined);
                pages += result.responses;
                settling.push(settled(context, waits, result));
                if limit > 0 && pages >= limit {
                    break CloseReason::PageLimit;
                }
            }
            // `next` answers `None` on an empty set, which would end the
            // stream; the precondition leaves the arm out then.
            Some(page) = settling.next(), if !settling.is_empty() => {
                match page.taken(owed, &mut settle_times) {
                    // Asked again whether this page queued anything or not:
                    // a `None` from `next` while a request was in flight is
                    // "nothing to hand out now", not "drained". A queue may
                    // hold a request back until one it handed out is
                    // settled (a per-host budget whose own crawl holds the
                    // host's permits), and its `ack` has just come.
                    Ok(()) => pending = true,
                    Err(err) => break CloseReason::Error(shown(&err).to_text()),
                }
            }
            // A batch of items landed, or failed: its pages are acknowledged
            // together, or held for the close. The arm is left out while no
            // page waits for one.
            Some((landed, requests)) = owed.landings.landed(), if !owed.landings.is_empty() => {
                settle_landed(context, waits, landed, &requests, &mut owed.held).await;
                // A queue may hold a request back until one it handed out is
                // acknowledged, as after a page settles.
                pending = true;
            }
        }
    };

    let reason = finish_settling(settling, owed, settle_times, reason, &context.stats).await;
    context.cancel.cancel();
    drain(context, waits, workers, in_flight, owed).await;
    Ok(reason)
}

/// Finishes the pages still settling once the crawl loop has ended,
/// whatever ended it, writes their settle `times` into `stats`, and answers
/// why the crawl ended: `reason`, or an error if a page failed to settle.
///
/// Each page is part way through its enqueue, write and acknowledgement,
/// and a page left part way would be fetched again by a resumed crawl. One
/// that fails is the scheduler failing, as it is in the loop, and the crawl
/// ends in error, whatever else had ended it: a cancel does not make a
/// queue that lost a page's links look clean.
async fn finish_settling(
    mut settling: FuturesUnordered<impl Future<Output = Settled>>,
    owed: &mut Owed,
    mut times: SettleTimes,
    mut reason: CloseReason,
    stats: &Stats,
) -> CloseReason {
    while let Some(page) = settling.next().await {
        if let Err(err) = page.taken(owed, &mut times)
            && !matches!(reason, CloseReason::Error(_))
        {
            reason = CloseReason::Error(shown(&err).to_text());
        }
    }
    times.publish(stats);
    reason
}

/// One page settled: how it went, what it left owing the scheduler (see
/// `settle`), and how long it took.
struct Settled {
    outcome: Result<()>,
    owing: Owing,
    took: Duration,
}

impl Settled {
    /// Takes what the crawl loop keeps of a settled page: what it owes into
    /// `owed`, its time into `times`; and answers how it went, a failure
    /// logged as the scheduler failing.
    fn taken(self, owed: &mut Owed, times: &mut SettleTimes) -> Result<()> {
        owed.take(self.owing);
        times.record(self.took);
        self.outcome.inspect_err(|err| {
            error!(error = %shown(err), "scheduler failed");
        })
    }
}

/// Settles `result`'s page (`settle`), timed, as one future of the crawl
/// loop's set of pages settling.
///
/// # Pages settle concurrently, each in its own order
///
/// The loop once awaited each page's settle before it looked at the next
/// worker, so every finished page waited on the store's answers to the one
/// before it, and the exporters wrote one page's items at a time. Now each
/// page's settle is a future of its own: its order is unchanged (its
/// requests enqueued, then its items made durable, then the page
/// acknowledged, or its acknowledgement owed to the batch holding its
/// items), so a crash between any two steps still leaves its row claimed
/// with nothing lost, while different pages' steps interleave. An exporter
/// that writes in batches answers the flush at once, `Pending` of the batch
/// it gathers (`SinkExporter` in the service), and the pages of one batch
/// are acknowledged together when it lands (`Landings`). The calls
/// that offer pages' requests to the scheduler alone go one at a time
/// (`Waits::scheduling`).
async fn settled(context: &CrawlContext, waits: &Waits, result: WorkerResult) -> Settled {
    let started = Instant::now();
    let mut owing = Owing::default();
    let outcome = settle(context, waits, result, &mut owing).await;
    Settled {
        outcome,
        owing,
        took: started.elapsed(),
    }
}

/// [`settle`] of a page at shutdown, what it owes taken into `owed`.
async fn settle_into(
    context: &CrawlContext,
    waits: &Waits,
    result: WorkerResult,
    owed: &mut Owed,
) -> Result<()> {
    let mut owing = Owing::default();
    let outcome = settle(context, waits, result, &mut owing).await;
    owed.take(owing);
    outcome
}

/// Settles the workers still running once the crawl loop has ended, waiting
/// for them no longer than [`WORKER_DRAIN_LIMIT`] and a moment more.
///
/// Workers past their download still finish, and anything they and the
/// cancelled downloads hand back is offered to the scheduler, so a persistent
/// queue resumes with nothing lost. A worker that panicked while shutting down
/// loses its request just as surely as one that panicked mid-crawl, and a
/// shutdown is exactly when the queue is about to be persisted, so both go
/// through `worker_result`.
///
/// # When the workers do not finish
///
/// This wait had no limit, and a spider's `parse` or a pipeline that never
/// returned kept `run` from returning after a cancel. Measured before: both
/// were still running ten seconds after the owner cancelled, and `gns` did
/// nothing on the first Ctrl-C.
///
/// Once the limit has passed, `waits.pages` is cancelled. Every page hook a
/// worker is waiting for is then given up on, and the worker hands its request
/// back; see `WorkerResult::handed_back`. That takes a poll, so the workers
/// get [`STOPPED_WORKER_GRACE`] more. A worker still running after that is
/// busy in something no token reaches, such as a parse that never yields, and
/// is stopped: its task is aborted and left to end at its next `.await`, its
/// request is handed back from `in_flight`, and it is counted in
/// `engine/workers_stopped`. Whatever it does before it ends is not waited for,
/// and a page it was exporting may reach its exporters after being handed
/// back, which a resumed crawl then writes a second time.
async fn drain(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    mut workers: JoinSet<WorkerResult>,
    mut in_flight: HashMap<tokio::task::Id, Request>,
    owed: &mut Owed,
) {
    let mut deadline = tokio::time::Instant::now() + WORKER_DRAIN_LIMIT;
    let mut giving_up = false;
    while !workers.is_empty() {
        tokio::select! {
            biased;
            // The set is not empty, so this is never `None`; the pattern
            // would leave the arm out if it were.
            Some(joined) = workers.join_next_with_id() => {
                let result = worker_result(context, &mut in_flight, joined);
                if let Err(err) = settle_into(context, waits, result, owed).await {
                    warn!(error = %shown(&err), "could not return a request to the scheduler at shutdown");
                }
            }
            () = tokio::time::sleep_until(deadline) => {
                if giving_up {
                    break;
                }
                warn!(
                    workers = workers.len(),
                    limit = ?WORKER_DRAIN_LIMIT,
                    "pages were still being worked on this long after the crawl ended; no longer \
                     waiting for their plug-ins, and handing the pages back to the queue"
                );
                waits.pages.cancel();
                giving_up = true;
                deadline = tokio::time::Instant::now() + STOPPED_WORKER_GRACE;
            }
        }
    }
    if workers.is_empty() {
        return;
    }
    let stopped = workers.len();
    // Aborted, and not joined: a task busy without yielding would make the
    // join wait for it. Detached, it ends at its next `.await`.
    workers.abort_all();
    workers.detach_all();
    context
        .stats
        .add(WORKERS_STOPPED, i64::try_from(stopped).unwrap_or(i64::MAX));
    warn!(
        workers = stopped,
        "stopped workers that did not answer after the engine gave up on their plug-ins; \
         their requests go back to the queue"
    );
    // Only the stopped workers' requests are left: `worker_result` removed
    // every finished one.
    for (_, request) in in_flight.drain() {
        let result = WorkerResult::handed_back(context, request.clone(), request);
        if let Err(err) = settle_into(context, waits, result, owed).await {
            warn!(error = %shown(&err), "could not return a request to the scheduler at shutdown");
        }
    }
}

/// Counter for requests the crawl gave up on after repeated worker
/// failures. Named once so the writer and the reader cannot disagree.
const ABANDONED: &str = "engine/requests_abandoned";

/// Counter for requests the spider said it cannot handle, which are left
/// queued rather than acknowledged; see `WorkerResult::unhandled`. Named
/// once so the writer in `scrape` and the reader in `close` cannot disagree.
const UNHANDLED: &str = "engine/requests_unhandled";

/// Counter for unhandled requests the scheduler quarantined, answering
/// `Disposition::Quarantined` from `Scheduler::unhandled`. Named once so the
/// writer in `settle` and the reader in `close` cannot disagree.
const QUARANTINED: &str = "engine/requests_quarantined";

/// Counter for times the scheduler answered a call with
/// `Error::SchedulerConflict`: it lost a transaction conflict to another
/// writer for as long as it retries. Two crawls sharing a queue produce it,
/// and so does one crawl's own calls on a store busy under load. Each is
/// asked again (`asked_again`, and the crawl loop for `next`).
const SCHEDULER_CONFLICTS: &str = "engine/scheduler_conflicts";

/// Counts acknowledgements the scheduler answered [`AckOutcome::NotHeld`] to: the
/// request's row was no longer this process's, because another holder was
/// handed the same request, so the page was fetched more than once.
const ACKS_NOT_HELD: &str = "scheduler/acks_not_held";

/// The statistic counting the pages the crawl loop settled: each worker's
/// result handed to `settle`, whose time [`SETTLE_P50`], [`SETTLE_P95`] and
/// [`SETTLE_P99`] describe.
pub const SETTLES: &str = "engine/settles";

/// The median time, in seconds, one `settle` took: the scheduler call that
/// enqueues what a page found, the exporters' flush of its items, and its
/// acknowledgement, one after another, from the moment its worker finished.
/// Pages settle concurrently, so a page's time includes its wait for a
/// write another page's flush started.
pub const SETTLE_P50: &str = "engine/settle_seconds_p50";

/// The 95th percentile of the time one `settle` took, in seconds.
pub const SETTLE_P95: &str = "engine/settle_seconds_p95";

/// The 99th percentile of the time one `settle` took, in seconds.
pub const SETTLE_P99: &str = "engine/settle_seconds_p99";

/// The longest settle time [`SettleTimes`] tells apart, in microseconds: an
/// hour, past any scheduler call's limit. A longer one counts as this.
const SETTLE_MAX_MICROS: u64 = 3_600_000_000;

/// The time each page's `settle` took, in a histogram of fixed size at two
/// significant figures, however many pages: recorded by the crawl loop as
/// each settle ends, so it needs no lock, and written into the
/// statistics ([`SETTLES`], [`SETTLE_P50`], [`SETTLE_P95`],
/// [`SETTLE_P99`]) on each heartbeat and as the loop ends. Two clock reads
/// and an increment per page, always on.
#[derive(Debug)]
struct SettleTimes(hdrhistogram::Histogram<u64>);

impl Default for SettleTimes {
    fn default() -> Self {
        // Bounds this wide always build: 1 to an hour, at two figures.
        Self(
            hdrhistogram::Histogram::new_with_bounds(1, SETTLE_MAX_MICROS, 2)
                .unwrap_or_else(|_| unreachable!("fixed histogram bounds")),
        )
    }
}

impl SettleTimes {
    /// Records `took`, how long one page's settle took.
    fn record(&mut self, took: Duration) {
        let micros = u64::try_from(took.as_micros()).unwrap_or(SETTLE_MAX_MICROS);
        self.0.saturating_record(micros.clamp(1, SETTLE_MAX_MICROS));
    }

    /// Writes the count and the percentiles into `stats`; nothing before
    /// the first settle.
    // Microsecond counts are far below `f64`'s exact integer range.
    #[allow(clippy::cast_precision_loss)]
    fn publish(&self, stats: &Stats) {
        let count = self.0.len();
        if count == 0 {
            return;
        }
        let seconds = |quantile: f64| self.0.value_at_quantile(quantile) as f64 / 1_000_000.0;
        stats.set(SETTLES, i64::try_from(count).unwrap_or(i64::MAX));
        stats.set(SETTLE_P50, seconds(0.5));
        stats.set(SETTLE_P95, seconds(0.95));
        stats.set(SETTLE_P99, seconds(0.99));
    }
}

/// How long a call to the scheduler may answer nothing but conflicts, with
/// no other answer in between, before it fails: a minute, from the first
/// conflict in a row. `next` failing so ends the crawl; any other call
/// fails as its other errors do (`asked_again`).
///
/// A conflict says the store is busy, so the engine asks again. A store that
/// answers every request with one is not busy, it is stuck, and asking for
/// ever would hold the crawl open doing nothing. This was a count, ten in a
/// row, which with the waits below is under three seconds of asking: a store
/// busy for that long under load on the machine, conflicts for about fifteen
/// seconds counting the scheduler's own retries, failed its run. A duration
/// says how long a store may be busy, whatever its own retries take.
pub const SCHEDULER_CONFLICT_LIMIT: Duration = Duration::from_mins(1);

/// The wait before asking again after the first conflict in a row; the nth
/// waits n times this.
const SCHEDULER_CONFLICT_WAIT: Duration = Duration::from_millis(50);

/// The longest wait between conflicts.
const SCHEDULER_CONFLICT_WAIT_CAP: Duration = Duration::from_millis(500);

/// How the crawl loop answers transaction conflicts from `Scheduler::next`.
///
/// A conflict says the store is busy, not broken: another crawl sharing the
/// queue reached for the same request. Ending the crawl on it, as on every
/// scheduler error, let two crawls sharing a queue end each other on a lost
/// race. So the loop stops asking for a while and asks again, and gives up
/// only once conflicts alone have come for [`SCHEDULER_CONFLICT_LIMIT`].
/// `pending` is left alone meanwhile, so a busy queue is never taken for a
/// drained one.
#[derive(Default)]
struct Conflicts {
    /// Conflicts since `next` last answered anything else.
    in_a_row: u32,
    /// When the first of them came.
    since: Option<tokio::time::Instant>,
    /// When to ask again, while the loop is waiting after a conflict.
    ask_again_at: Option<tokio::time::Instant>,
}

impl Conflicts {
    /// Whether the loop may ask the scheduler now.
    fn may_ask(&self) -> bool {
        self.ask_again_at.is_none()
    }

    /// When the wait after the last conflict ends; "now" when there is none,
    /// for a `select!` arm that is left out in that case.
    fn deadline(&self) -> tokio::time::Instant {
        self.ask_again_at.unwrap_or_else(tokio::time::Instant::now)
    }

    /// The wait is over.
    fn ask_now(&mut self) {
        self.ask_again_at = None;
    }

    /// Passes the answer to `next` through, unless it is a conflict.
    ///
    /// A conflict is counted and becomes `None`, "stop asking for now", with
    /// the wait before asking again set to grow with each one in a row; one
    /// that comes [`SCHEDULER_CONFLICT_LIMIT`] or more after the first in a
    /// row becomes an error that ends the crawl instead. Any other answer
    /// ends the run of conflicts.
    fn watch(
        &mut self,
        answer: Result<Option<Request>>,
        stats: &Stats,
    ) -> Option<Result<Option<Request>>> {
        let reason = match answer {
            Err(Error::SchedulerConflict(reason)) => reason,
            answer => {
                self.in_a_row = 0;
                self.since = None;
                return Some(answer);
            }
        };
        match self.lost(&reason, stats) {
            Ok(wait) => {
                self.ask_again_at = Some(tokio::time::Instant::now() + wait);
                None
            }
            Err(err) => Some(Err(err)),
        }
    }

    /// Counts one more conflict in a row, whose reason is `reason`, and
    /// answers how long to wait before asking again: a wait that grows
    /// with each conflict in a row, or, once the first of them is
    /// [`SCHEDULER_CONFLICT_LIMIT`] old, the error that gives up.
    fn lost(&mut self, reason: &str, stats: &Stats) -> Result<Duration> {
        stats.inc(SCHEDULER_CONFLICTS);
        self.in_a_row = self.in_a_row.saturating_add(1);
        let busy = self
            .since
            .get_or_insert_with(tokio::time::Instant::now)
            .elapsed();
        if busy >= SCHEDULER_CONFLICT_LIMIT {
            return Err(Error::SchedulerConflict(format!(
                "{} conflicts in a row over {busy:?}; the last: {reason}",
                self.in_a_row
            )));
        }
        let wait = SCHEDULER_CONFLICT_WAIT
            .saturating_mul(self.in_a_row)
            .min(SCHEDULER_CONFLICT_WAIT_CAP);
        debug!(
            conflicts = self.in_a_row,
            ?wait,
            error = %reason,
            "the scheduler is busy; asking again shortly"
        );
        Ok(wait)
    }
}

/// A call to the scheduler, `call` (a `supervised` call of one of its
/// methods), asked again after each `Error::SchedulerConflict` it answers,
/// waiting as `Conflicts` waits between two, until it answers anything
/// else or conflicts alone have come for [`SCHEDULER_CONFLICT_LIMIT`]: the
/// answer, or that last conflict.
///
/// A conflict is a call that did nothing and may succeed when asked again
/// (`Scheduler`, "A conflict is asked again"). Only `next` was asked
/// again, by the crawl loop; every other call took its conflict for a
/// failure. A page whose links met one, which a store busy under load on
/// the machine answers past its own retries, failed its settle, and the
/// crawl ended with "scheduler conflict". Every call to the scheduler that
/// can answer one but `next` (which the loop asks again without blocking)
/// and `open` and `close` (which count, so are made once) goes through here.
async fn asked_again<T, F, Fut>(stats: &Stats, mut call: F) -> Supervised<Result<T>>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Supervised<Result<T>>>,
{
    let mut conflicts = Conflicts::default();
    loop {
        match call().await {
            Ok(Ok(Err(Error::SchedulerConflict(reason)))) => match conflicts.lost(&reason, stats) {
                Ok(wait) => tokio::time::sleep(wait).await,
                Err(err) => return Ok(Ok(Err(err))),
            },
            answered => return answered,
        }
    }
}

/// How many times one request may be handed back after its worker died.
///
/// One retry is generous: a panic is deterministic far more often than not,
/// so the second attempt is mostly a courtesy to the rare case where the
/// crash depended on something transient in the response.
const MAX_WORKER_PANICS: u32 = 1;

/// Takes what a finished worker handed back, recovering its request if it
/// panicked instead.
///
/// Both places that join a worker go through here, so a worker that fails
/// during the shutdown drain is treated exactly like one that fails
/// mid-crawl. A shutdown is when the queue is about to be persisted, which
/// is the worst moment to drop a request on the floor.
fn worker_result(
    context: &CrawlContext,
    in_flight: &mut std::collections::HashMap<tokio::task::Id, Request>,
    joined: std::result::Result<(tokio::task::Id, WorkerResult), tokio::task::JoinError>,
) -> WorkerResult {
    match joined {
        Ok((id, result)) => {
            in_flight.remove(&id);
            result
        }
        Err(err) => {
            let id = err.id();
            error!(error = %worker_failure(err), "worker task failed");
            context.stats.inc("engine/worker_failures");
            recover(&context.stats, in_flight, id)
        }
    }
}

/// What may be shown of a worker task that did not return.
///
/// A hook that panics before a page's first export fails its worker through
/// `Panicked::unwind_worker`, which unwinds with the `Panicked`, so the line
/// names the hook and the plug-in. Any other panic is shown by the rule for a
/// panic's payload in `shown.rs`, and a task the runtime cancelled says so.
/// The message the panicking code wrote is never shown.
fn worker_failure(err: tokio::task::JoinError) -> String {
    match err.try_into_panic() {
        Ok(payload) => match payload.downcast::<Panicked>() {
            Ok(panicked) => shown(&*panicked).to_string(),
            Err(payload) => shown(&Payload(payload.as_ref())).to_string(),
        },
        Err(cancelled) => shown(&cancelled).to_string(),
    }
}

/// Builds the result a panicked worker could not, from the request the
/// engine kept for it.
///
/// The request is offered back to the scheduler *and* the row it came from
/// is acknowledged, in that order, which is the same crash-safe ordering
/// `settle` uses for an ordinary result: the replacement is stored before
/// the original is forgotten, and if storing fails the original stays
/// claimed. The copy going back is marked `dont_filter`, because the URL is
/// already in the duplicate filter and would otherwise be rejected as
/// something the crawl has seen.
///
/// A worker whose id is not in the map has already been accounted for, which
/// is possible if the same task is joined twice; the empty result is then
/// exactly what it used to be.
///
/// # The invariant this relies on
///
/// Fetching the page again is only safe while the dead worker has done
/// nothing that cannot be done twice, and exporting an item cannot: the
/// refetched page yields the same items, so every item exported before the
/// panic is written a second time and counted as scraped twice. This path
/// therefore only ever handles panics that happen *before* a worker's first
/// export — a downloader middleware, the spider's `parse`, a spider
/// middleware.
///
/// **Anything that can run after a worker's first export must contain its
/// own panics where it runs**, and turn them into a failure of that one
/// item, never leave them to this function. `supervised` contains every
/// plug-in call's panic, and only the calls before the first export, in
/// `download` and `scrape`, hand theirs to this function, with
/// `Panicked::unwind_worker`; `tests/it/hung_plugins.rs` fails on a call to it
/// anywhere else. The pipeline chain for the page's later items
/// (`process_item`) and the exporters (`export_item`) turn theirs into a
/// failure of that item. A stage added after the exporters needs the same
/// treatment, or a panic in it silently duplicates output.
fn recover(
    stats: &Stats,
    in_flight: &mut std::collections::HashMap<tokio::task::Id, Request>,
    id: tokio::task::Id,
) -> WorkerResult {
    let Some(request) = in_flight.remove(&id) else {
        return WorkerResult::default();
    };
    // How many times this request has already come back this way. A panic is
    // a bug, not a transient failure, so the same one will almost always
    // happen again; handing the request back without counting turns one bad
    // page into an endless loop of panic, recover, refetch.
    let panics = request
        .meta_value::<u32>(WORKER_PANIC_KEY)
        .unwrap_or(0)
        .saturating_add(1);
    if panics > MAX_WORKER_PANICS {
        error!(
            url = %RedactedUrl(&request.url),
            panics,
            "giving up on a request whose worker keeps failing"
        );
        // Counted, and the count makes the crawl report a failure at the end.
        // A URL the crawl took on and then abandoned is work it was asked to
        // do and did not, so it must not be reported as a success: a script
        // reading the exit code would otherwise see a clean run over an empty
        // output file.
        stats.inc(ABANDONED);
        // Acknowledge without replacing it: the row is finished with, and the
        // URL is recorded as a loss rather than fetched for ever.
        return WorkerResult {
            requests: Vec::new(),
            responses: 0,
            done: Some(request),
            destination_gone: false,
            unhandled: false,
            // A panic before the first export exported nothing; see above.
            exported: false,
        };
    }
    warn!(url = %RedactedUrl(&request.url), panics, "a worker failed; returning its request to the queue");
    let mut replacement = request.clone();
    replacement.dont_filter = true;
    // `set_meta` only fails to serialise, which a `u32` cannot; on the
    // impossible path the request still goes back, just uncounted, and the
    // limit above catches it on the following attempt.
    if let Err(err) = replacement.set_meta(WORKER_PANIC_KEY, &panics) {
        warn!(error = %shown(&err), "could not record the worker failure count");
    }
    WorkerResult {
        requests: vec![replacement],
        responses: 0,
        done: Some(request),
        destination_gone: false,
        unhandled: false,
        exported: false,
    }
}

/// Acknowledges the request a worker finished with and offers its follow-up
/// requests to the scheduler. A request it does not acknowledge now (held
/// for `close`, or left claimed) is reported to the scheduler through
/// [`Scheduler::ack_deferred`] instead.
///
/// # When the acknowledgement waits
///
/// On a persistent queue a page whose items the exporters accepted is
/// acknowledged only once they have made those items durable
/// ([`ExporterSet::flush`](crate::export::ExporterSet::flush)). When they
/// cannot say so before closing, the request goes into `owing.held`
/// instead, and `close` acknowledges it after every exporter has closed
/// successfully. When they answer that the items are in a batch still to be
/// written ([`Durability::Pending`]), the page is settled now and the
/// request goes into `owing.pending`, acknowledged when the batch lands. The
/// flush runs here, on the coordinator, once per such page: next to the
/// scheduler transaction the acknowledgement itself is, it is cheap.
///
/// Every call here is watched by `Waits::scheduler_call` or
/// `Waits::flush_call`, so a call to a scheduler or an exporter that does not
/// answer costs the crawl at most [`PLUGIN_CALL_LIMIT`], and is then an error
/// handled like any other: a request not stored leaves the row claimed, an
/// acknowledgement not made leaves the row for a resumed crawl, and a flush not
/// answered holds the row until the exporters close. A call that panics fails
/// the same way.
async fn settle(
    context: &CrawlContext,
    waits: &Waits,
    result: WorkerResult,
    owing: &mut Owing,
) -> Result<()> {
    // `&result.done` borrows so that `result.requests` can still be consumed
    // by value below; `if let Some(done)` binds `&Request`.
    // Order matters: the replacements are enqueued first and only then is
    // the popped request acknowledged. Acknowledging first would leave a
    // window where a crash loses the work outright, because the popped row
    // is deleted while its replacements are not yet stored. This way a
    // crash leaves the row claimed for the next open to release.
    // The page's requests go in one call, a persistent queue's transaction
    // of each chunk of them: a failure part way leaves the chunks before it
    // stored, and the page claimed, and the next offer of them stores no
    // offer twice (`schedule_all`).
    let first_error = match schedule_all(context, waits, result.requests).await {
        Ok(_) => None,
        Err(err) => {
            warn!(error = %shown(&err), "could not schedule a page's requests");
            Some(err)
        }
    };
    if let Some(done) = &result.done {
        if first_error.is_some() {
            // The replacements did not all reach the scheduler, so this row
            // is the only remaining record that its links were ever found.
            // Deleting it now would lose them for good, which is the whole
            // reason the enqueue runs before the ack. Leaving it claimed
            // costs one re-fetch after the stale claim is released, and
            // costs nothing at all if the crawl carries on.
            warn!(
                url = %RedactedUrl(&done.url),
                "leaving this request claimed: storing what it produced failed"
            );
            defer(context, waits, done).await;
        } else if result.destination_gone {
            // The same rule for items as for links. A destination went away
            // before it had every item this page produced, so this row is
            // the only record that those items still have to be written.
            // Acknowledging it would let a resumed crawl, run once the disk
            // is cleared or the reader is back, finish without them and
            // report success over an output missing a page. Left claimed, it
            // goes back to the queue when the crawl closes the scheduler, and
            // the page is fetched again.
            warn!(
                url = %RedactedUrl(&done.url),
                "leaving this request claimed: a destination was gone before it had every item this page produced"
            );
            defer(context, waits, done).await;
        } else if result.unhandled {
            // The spider has no code for this request, and code changes
            // between runs, so the row is kept for a run that has; see
            // `WorkerResult::unhandled`. The scheduler counts the attempt,
            // and says whether it has given up on the row.
            let disposition = answer(
                asked_again(&context.stats, || {
                    supervised(
                        &context.stats,
                        Hook::new("Scheduler::unhandled", SCHEDULER),
                        waits.scheduler_call(),
                        context.scheduler.unhandled(done),
                    )
                })
                .await,
            );
            match disposition {
                Ok(Disposition::Quarantined) => {
                    // Logged here and nowhere else, and once per row: a
                    // quarantined row is never handed out again, so it never
                    // comes back through this branch. The URL only; headers
                    // can carry credentials.
                    warn!(
                        url = %RedactedUrl(&done.url),
                        "quarantined this request: no run of the spider could handle it; \
                         see docs/crawler/jobs.rst to list or clear quarantined requests"
                    );
                    context.stats.inc(QUARANTINED);
                }
                // `Kept`, and any disposition added later, leaves the row as
                // it was: held for a later run.
                Ok(_) => warn!(
                    url = %RedactedUrl(&done.url),
                    "leaving this request claimed: the spider could not handle it"
                ),
                // Not fatal, like a failed ack: the row is still claimed, and
                // at worst this attempt goes uncounted.
                Err(err) => warn!(
                    url = %RedactedUrl(&done.url),
                    error = %shown(&err),
                    "leaving this request claimed: the spider could not handle it, \
                     and the scheduler could not record the attempt"
                ),
            }
        } else if result.exported && context.scheduler.persistent() {
            // The same rule for items that are only in a buffer. The row is
            // the last record that this page still owes output, and a file
            // exporter holds what it accepted in memory until it flushes: a
            // process killed now would lose the items with the row already
            // deleted, and a resumed crawl would never fetch the page again.
            // So the exporters flush first, and the row goes only once every
            // one of them says the items have left the process.
            let flushed = match supervised(
                &context.stats,
                Hook::new("Exporter::flush", EXPORTERS),
                waits.flush_call(),
                context.exporters.flush_counted(&context.spider),
            )
            .await
            {
                // The set runs each exporter's flush in a task of its own and
                // reports a panic as that exporter's failed flush; it is
                // counted here, as a panic in `export` is in `export_item`.
                Ok(Ok((flushed, panicked))) => {
                    if panicked > 0 {
                        context.stats.add(EXPORTER_PANICS, i64::from(panicked));
                    }
                    flushed
                }
                Ok(Err(panicked)) => Err(panicked.into()),
                Err(gave_up) => Err(gave_up.into()),
            };
            match flushed {
                Ok(Durability::Durable) => acknowledge(context, waits, done).await,
                // The items are in a batch still to be written. The page is
                // settled now, so its slot and its host's permit go to the
                // next page, and its row is acknowledged when the batch
                // lands, with the other pages of that batch.
                Ok(Durability::Pending(landing)) => {
                    defer(context, waits, done).await;
                    owing.pending.push((landing, done.clone()));
                }
                // An exporter that publishes only at close cannot say so
                // before then. The row waits for a clean close; see `close`
                // and `hold`.
                Ok(Durability::AtClose) => {
                    hold(context, waits, &mut owing.held, done);
                    defer(context, waits, done).await;
                }
                Err(err) => {
                    // Not acknowledged now, and not given up on either: the
                    // exporter's close is still the verdict on what it holds,
                    // and a close that fails leaves the row for a resumed
                    // crawl.
                    warn!(
                        url = %RedactedUrl(&done.url),
                        error = %shown(&err),
                        "keeping this request until the exporters close: they could not make its \
                         items durable"
                    );
                    hold(context, waits, &mut owing.held, done);
                    defer(context, waits, done).await;
                }
            }
        } else {
            acknowledge(context, waits, done).await;
        }
    }
    // `map_or(Ok(()), Err)`: if an error was recorded, wrap it in `Err`.
    // `Err` is used as a function here, which works because enum variants
    // are constructors.
    first_error.map_or(Ok(()), Err)
}

/// Keeps `done` for `close` to acknowledge once every exporter has closed
/// cleanly, and stops a crawl that runs for ever, which never closes on its
/// own.
///
/// # Why a crawl that runs for ever is stopped
///
/// A `run_forever` crawl closes only when something stops it, and a page kept
/// here stayed in `held` until then: one request for every page whose items
/// the exporters could not make durable, for as long as the crawl ran, which
/// with an exporter that publishes only at close is every page with an item.
/// So the first page such a crawl keeps stops it, and `close` reports why. The
/// exporters' close then decides at once: the page is acknowledged if they
/// close cleanly, and left for a resumed crawl if not. After the stop, `held`
/// gains only the pages the workers still in flight settle, at most
/// `concurrent_requests`.
///
/// It is not refused before the crawl starts because nothing can say so then:
/// only `Exporter::flush` tells whether an exporter makes its items durable
/// before it closes, and only while the crawl runs. The one built-in exporter
/// that publishes at close, a `gs:` feed, is refused on a persistent queue
/// before the crawl is built, since an upload cannot be appended to.
fn hold(context: &CrawlContext, waits: &Waits, held: &mut Vec<Request>, done: &Request) {
    held.push(done.clone());
    // `swap` answers the old value, so only the first page kept stops the
    // crawl and is logged.
    if context.settings.run_forever && !waits.stopped_to_close.swap(true, Ordering::SeqCst) {
        error!(
            "stopping a crawl that runs for ever: its exporters could not make a page's items \
             durable before they close, and it would keep that page, and every page like it, for \
             a close it never reaches on its own"
        );
        context.cancel.cancel();
    }
}

/// What one page's settle left owing the scheduler: its request, held for
/// the exporters' close (see `hold`), or waiting for the batch holding its
/// items to land.
#[derive(Default)]
struct Owing {
    /// Acknowledged once every exporter has closed cleanly.
    held: Vec<Request>,
    /// Acknowledged when its landing lands.
    pending: Vec<(Landing, Request)>,
}

/// What the crawl still owes the scheduler for pages it settled without
/// acknowledging: the requests held for the exporters' close (see `hold`),
/// and those waiting for the batch holding their items to land.
#[derive(Default)]
struct Owed {
    /// Acknowledged once every exporter has closed cleanly.
    held: Vec<Request>,
    /// Acknowledged when their batch lands; see `Landings`.
    landings: Landings,
}

impl Owed {
    /// Takes what one page's settle left owing.
    fn take(&mut self, owing: Owing) {
        self.held.extend(owing.held);
        for (landing, request) in owing.pending {
            self.landings.push(landing, request);
        }
    }
}

/// The pages waiting for a batch of their items to land
/// ([`Durability::Pending`]), grouped by the batches they wait for, so a
/// batch's pages are acknowledged in one call
/// ([`Scheduler::ack_many`](crate::scheduler::Scheduler::ack_many)).
///
/// Each group is waited for by a task of its own, which only reads its
/// [`Landing`]: no plug-in is called there.
#[derive(Default)]
struct Landings {
    /// Each group's landing and pages, by the number of its waiting task.
    groups: HashMap<u64, (Landing, Vec<Request>)>,
    /// One task for each group, answering its number and whether it landed.
    waiting: JoinSet<(u64, bool)>,
    /// The next group's number.
    next: u64,
}

impl Landings {
    /// Adds `request` to the group waiting for `landing`, or starts one.
    fn push(&mut self, landing: Landing, request: Request) {
        if let Some((_, requests)) = self
            .groups
            .values_mut()
            .find(|(waiting, _)| waiting.same(&landing))
        {
            requests.push(request);
            return;
        }
        let group = self.next;
        self.next += 1;
        let waited = landing.clone();
        self.waiting
            .spawn(async move { (group, waited.landed().await) });
        self.groups.insert(group, (landing, vec![request]));
    }

    /// Whether no page waits.
    fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Waits for a group's batch to land or fail, and answers whether it
    /// landed with the group's pages; `None` once no group waits.
    async fn landed(&mut self) -> Option<(bool, Vec<Request>)> {
        while let Some(joined) = self.waiting.join_next().await {
            // A waiting task only reads a channel: it is never aborted
            // before `at_close` and cannot panic, so a `JoinError` is
            // passed over and its pages are settled at close.
            if let Ok((group, landed)) = joined
                && let Some((_, requests)) = self.groups.remove(&group)
            {
                return Some((landed, requests));
            }
        }
        None
    }

    /// A group whose batch has already landed or failed, with its pages,
    /// without waiting: `None` while every group's batch is still being
    /// written. What the idle loop settles, which never reaches the wait
    /// of [`landed`](Self::landed).
    fn ready(&mut self) -> Option<(bool, Vec<Request>)> {
        while let Some(joined) = self.waiting.try_join_next() {
            if let Ok((group, landed)) = joined
                && let Some((_, requests)) = self.groups.remove(&group)
            {
                return Some((landed, requests));
            }
        }
        None
    }

    /// Every group still waiting, with whether its batch has landed
    /// (`None`: still being written), once the exporters have closed.
    fn at_close(mut self) -> Vec<(Option<bool>, Vec<Request>)> {
        self.waiting.abort_all();
        self.groups
            .into_values()
            .map(|(landing, requests)| (landing.now(), requests))
            .collect()
    }
}

/// Settles every batch that has already landed or failed, without waiting
/// for one still being written.
async fn settle_ready(context: &Arc<CrawlContext>, waits: &Waits, owed: &mut Owed) {
    while let Some((landed, requests)) = owed.landings.ready() {
        settle_landed(context, waits, landed, &requests, &mut owed.held).await;
    }
}

/// Settles the pages of a batch that landed or failed: acknowledged
/// together when it landed, and held for the exporters' close when it
/// failed, as a page whose flush failed is.
async fn settle_landed(
    context: &CrawlContext,
    waits: &Waits,
    landed: bool,
    requests: &[Request],
    held: &mut Vec<Request>,
) {
    if landed {
        acknowledge_many(context, waits, requests).await;
        return;
    }
    warn!(
        requests = requests.len(),
        "keeping these requests until the exporters close: the batch holding their items \
         was not written"
    );
    for done in requests {
        hold(context, waits, held, done);
    }
}

/// [`acknowledge`] of many requests in one call
/// ([`Scheduler::ack_many`](crate::scheduler::Scheduler::ack_many)), counting
/// in [`ACKS_NOT_HELD`] each the scheduler no longer held.
async fn acknowledge_many(context: &CrawlContext, waits: &Waits, requests: &[Request]) {
    if requests.is_empty() {
        return;
    }
    let acked = answer(
        asked_again(&context.stats, || {
            supervised(
                &context.stats,
                Hook::new("Scheduler::ack_many", SCHEDULER),
                waits.scheduler_call(),
                context.scheduler.ack_many(requests),
            )
        })
        .await,
    );
    match acked {
        Ok(outcomes) => {
            let not_held = outcomes
                .iter()
                .filter(|outcome| **outcome == AckOutcome::NotHeld)
                .count();
            if not_held > 0 {
                context
                    .stats
                    .add(ACKS_NOT_HELD, i64::try_from(not_held).unwrap_or(i64::MAX));
            }
        }
        Err(err) => {
            warn!(
                requests = requests.len(),
                error = %shown(&err),
                "scheduler ack failed"
            );
        }
    }
}

/// Tells the scheduler the engine is done with a request it does not
/// acknowledge now ([`Scheduler::ack_deferred`]): its acknowledgement waits
/// for `close`, or its row is left claimed. Watched as an acknowledgement
/// is; a failure is logged, not fatal.
async fn defer(context: &CrawlContext, waits: &Waits, done: &Request) {
    let deferred = answer(
        asked_again(&context.stats, || {
            supervised(
                &context.stats,
                Hook::new("Scheduler::ack_deferred", SCHEDULER),
                waits.scheduler_call(),
                context.scheduler.ack_deferred(done),
            )
        })
        .await,
    );
    if let Err(err) = deferred {
        warn!(
            url = %RedactedUrl(&done.url),
            error = %shown(&err),
            "scheduler ack_deferred failed"
        );
    }
}

/// Tells the scheduler a request is done with, so a persistent queue deletes
/// its row, and counts in [`ACKS_NOT_HELD`] an acknowledgement for a request
/// the scheduler no longer held.
///
/// An ack failure is logged, not fatal: the request was processed and at
/// worst a persistent queue re-offers it after a restart. An ack the scheduler
/// does not answer within [`PLUGIN_CALL_LIMIT`], or panics in, is such a
/// failure.
async fn acknowledge(context: &CrawlContext, waits: &Waits, done: &Request) {
    let acked = answer(
        asked_again(&context.stats, || {
            supervised(
                &context.stats,
                Hook::new("Scheduler::ack", SCHEDULER),
                waits.scheduler_call(),
                context.scheduler.ack_outcome(done),
            )
        })
        .await,
    );
    match acked {
        Ok(AckOutcome::Forgotten) => {}
        // Counted, not logged: the scheduler is the one that knows which row
        // it lost, and `SqliteScheduler` logs it with the row.
        Ok(AckOutcome::NotHeld) => context.stats.inc(ACKS_NOT_HELD),
        Err(err) => {
            warn!(url = %RedactedUrl(&done.url), error = %shown(&err), "scheduler ack failed");
        }
    }
}

/// What `idle` decided the loop should do next.
enum Idle {
    /// New requests were scheduled (or the wait expired); go round again.
    Continue,
    /// The crawl is over for the given reason.
    Stop(CloseReason),
}

/// Handles the idle state: waits on a queue that still holds requests, or
/// asks the spider for more work, then either waits for the scheduler to
/// receive more requests or stops.
///
/// Reached only when the scheduler returned `None` and no worker is running.
/// A queue whose `len` is above 0 answered "nothing now"
/// (`Scheduler::next`): the loop sleeps for `idle_poll_interval`, beating
/// the heartbeat meanwhile, and asks it again, without `SpiderIdle` or the
/// spider's idle hook, for the crawl is not idle. Otherwise, with
/// `run_forever` off this is where a normal crawl ends. With it on, the
/// loop sleeps for `idle_poll_interval` between polls so a scheduler shared
/// with other instances (a message broker) is checked for new work without
/// spinning.
async fn idle(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    heartbeat: &mut tokio::time::Interval,
) -> Result<Idle> {
    // A stop is read before an empty answer is taken for a drained queue:
    // a scheduler whose wait the stop ended answers `None` with work still
    // queued, and the crawl must close cancelled, not finished, or its
    // owner records a clean run.
    if context.cancel.is_cancelled() {
        return Ok(Idle::Stop(CloseReason::Cancelled));
    }
    // A `None` while the queue says it holds requests is "nothing now"
    // (`Scheduler::next`): waited out, then asked again, not taken for a
    // drained queue.
    let queued = match supervised(
        &context.stats,
        Hook::new("Scheduler::len", SCHEDULER),
        waits.scheduler_call(),
        context.scheduler.len(),
    )
    .await
    {
        Ok(Ok(queued)) => queued,
        Ok(Err(panicked)) => return Err(panicked.into()),
        // Not answered within the limit, but the scheduler is not silent
        // past its budget (`Silence`): go round and ask `next` again.
        Err(GaveUp {
            why: Why::Limit(_), ..
        }) => return Ok(Idle::Continue),
        Err(gave_up) => return Err(gave_up.into()),
    };
    if queued > 0 {
        // The heartbeat goes on through the wait, as in the `run_forever`
        // wait below, so a crawl waiting on its queue still logs progress;
        // a beat does not cut the wait short.
        let wait = tokio::time::sleep(context.settings.idle_poll_interval());
        tokio::pin!(wait);
        loop {
            tokio::select! {
                biased;
                () = context.cancel.cancelled() => {
                    return Ok(Idle::Stop(CloseReason::Cancelled));
                }
                _ = heartbeat.tick() => context.emit(Signal::Heartbeat),
                () = &mut wait => return Ok(Idle::Continue),
            }
        }
    }
    context.emit(Signal::SpiderIdle);
    // The spider's idle hook may be slow (it might poll a feed), so it is
    // watched by the crawl's cancellation, with no limit: a crawl that runs
    // for ever may well spend its life here.
    let cancel = Watch::Cancel(&context.cancel);
    let hooked = supervised(
        &context.stats,
        Hook::new("Spider::idle", context.spider.name()),
        cancel,
        context.spider.idle(),
    )
    .await;
    let extra = match hooked {
        Err(_cancelled) => return Ok(Idle::Stop(CloseReason::Cancelled)),
        Ok(Ok(Ok(requests))) => requests,
        Ok(Ok(Err(err))) => {
            warn!(error = %shown(&err), "spider idle hook failed");
            Vec::new()
        }
        // An `Err` is the hook's answer about the work it looked for; a panic
        // is a bug in the spider, so the crawl ends with an error, and closes
        // as usual, which flushes what it gathered. The panic used to unwind
        // `run`, and a file feed lost every item it had accepted.
        Ok(Err(panicked)) => return Err(panicked.into()),
    };
    // Idle requests are start requests for the next round, so they get the
    // same middleware treatment as the initial ones.
    let filtered = supervised(
        &context.stats,
        Hook::new(
            "SpiderMiddleware::process_start_requests",
            SPIDER_MIDDLEWARES,
        ),
        cancel,
        context
            .spider_middlewares
            .process_start_requests(extra, context.spider.as_ref()),
    )
    .await;
    // The first `?` is a panic, the second the middlewares' own error; either
    // ends the crawl.
    let extra = match filtered {
        Err(_cancelled) => return Ok(Idle::Stop(CloseReason::Cancelled)),
        Ok(extra) => extra??,
    };
    let offered = extra.len();
    let mut scheduled = false;
    for mut request in extra {
        // A seed for the redirect and offsite rules, but no sign-in: the idle
        // hook runs after pages were parsed, so what it returns may be built
        // from them. `schedule` takes any credentials out of its URL and
        // ignores them; the start URL that signed its origin in still does.
        request.mark_as_seed()?;
        scheduled |= schedule(context, waits, request).await?;
    }
    if scheduled {
        return Ok(Idle::Continue);
    }
    // Everything was filtered: a common mistake when re-fetching the same
    // feed URLs, hence the hint.
    if offered > 0 {
        warn!(
            offered,
            "every request from the idle hook was rejected as a duplicate; use Request::without_filter to re-fetch"
        );
    }
    if !context.settings.run_forever {
        return Ok(Idle::Stop(CloseReason::Finished));
    }
    // The heartbeat arm keeps periodic logging alive while idle; the sleep
    // arm bounds how long the loop waits before asking the scheduler again.
    tokio::select! {
        biased;
        () = context.cancel.cancelled() => Ok(Idle::Stop(CloseReason::Cancelled)),
        _ = heartbeat.tick() => {
            context.emit(Signal::Heartbeat);
            Ok(Idle::Continue)
        }
        () = tokio::time::sleep(context.settings.idle_poll_interval()) => Ok(Idle::Continue),
    }
}

/// Starts the worker for `request`, the `number`th the scheduler handed
/// out, on `workers`, and answers its task's id and the copy of the request
/// the engine keeps, to hand back should the worker panic.
///
/// A row a release from before `SignIns` queued still holds the credentials
/// in its URL, and so may a scheduler that did not come through `schedule`.
/// They are taken out here, before the popped request is copied anywhere,
/// and not used: a queued row is not a start request, and the start URL
/// given again signs its origin in.
///
/// The request is numbered (`HANDED_OUT_KEY`, filled in for the attempt) and
/// its place among its host's downloads reserved (`Downloader::reserve_place`)
/// here, in the order the scheduler handed the requests out, before any
/// worker runs. The reservation is not `async`, so it has returned by the
/// time `supervised` first polls it; a downloader that panics in it reserves
/// nothing, and a number that does not serialise (none does) leaves the
/// request unnumbered, first in its slot.
///
/// `process(...)` returns a future; `spawn` moves it onto the runtime as an
/// independent task. The worker needs its own `Arc` handle because it may
/// outlive this call; `Arc::clone` is a reference-count bump. The clone is
/// the copy the engine keeps; the worker owns the original. A `Request` is a
/// URL, some headers and a body, so this costs little next to a download.
///
/// The worker runs with the crawl's statistics lent to it, so a page refused
/// as too costly to parse is counted by whichever reader in the worker
/// refused it; `markup.rs` says why they are lent and not passed. It also
/// gets the token that tells its hooks the engine has stopped waiting for
/// them; see `drain`.
async fn start_worker(
    context: &Arc<CrawlContext>,
    waits: &Waits,
    mut request: Request,
    number: u64,
    workers: &mut JoinSet<WorkerResult>,
) -> (tokio::task::Id, Request) {
    context.sign_ins.ignore_in(&mut request.url);
    if let Err(err) = request.fill_meta(HANDED_OUT_KEY, &number) {
        warn!(error = %shown(&err), "could not number a request");
    }
    let reservation = supervised(
        &context.stats,
        Hook::new("Downloader::reserve_place", DOWNLOADER),
        Watch::Limit(PLUGIN_CALL_LIMIT, None),
        async { context.downloader.reserve_place(&request) },
    )
    .await
    .ok()
    .and_then(Result::ok)
    .unwrap_or_else(Reservation::none);
    let worker = crate::markup::counting_refusals(
        Arc::clone(&context.stats),
        process(
            Arc::clone(context),
            request.clone(),
            waits.pages.clone(),
            reservation,
        ),
    );
    (workers.spawn(worker).id(), request)
}

/// One worker: download, parse, and pipeline a single request.
///
/// This is the future spawned into the `JoinSet`. It owns its `Arc` handle
/// and its `Request` outright (both are moved in), which satisfies tokio's
/// `'static` requirement: nothing borrowed from the loop's stack frame is
/// referenced inside.
///
/// `pages` is `Waits::pages`: cancelled when the engine stops waiting for the
/// hooks of the pages still being worked on; see `drain`. `reservation` is
/// the request's place among its host's downloads, reserved as the scheduler
/// handed it out (`Downloader::reserve_place`), given up once its download is over.
async fn process(
    context: Arc<CrawlContext>,
    request: Request,
    pages: CancellationToken,
    reservation: Reservation,
) -> WorkerResult {
    // A full clone is kept so `done` can always name the exact request that
    // was popped, even after middlewares transformed the working copy.
    let original = request.clone();
    // `&context` reborrows the `Arc` for the call; `request` is moved.
    let downloaded = download(&context, request, &original).await;
    drop(reservation);
    match downloaded {
        Stage::Response(response) => match scrape(&context, &pages, response).await {
            // Nothing this page produced can be vouched for, so the page goes
            // back to the queue, for a resumed crawl to fetch again. The links
            // found before the engine gave up are offered too: the duplicate
            // filter keeps them from costing anything twice.
            Scraping::GivenUp(requests) => {
                let mut result = WorkerResult::handed_back(&context, original.clone(), original);
                result.requests.extend(requests);
                result
            }
            Scraping::Done(scraped) => WorkerResult {
                // A refused request is not a scraped page; see
                // `WorkerResult::responses`.
                responses: u64::from(!scraped.unhandled),
                requests: scraped.requests,
                destination_gone: scraped.destination_gone,
                unhandled: scraped.unhandled,
                exported: scraped.exported,
                done: Some(original),
            },
        },
        // An or-pattern binds `request` from either variant. The popped
        // request was not fetched; see `WorkerResult::handed_back`.
        Stage::Reschedule(request) | Stage::Cancelled(request) => {
            WorkerResult::handed_back(&context, original, request)
        }
        Stage::Done => WorkerResult {
            done: Some(original),
            ..WorkerResult::default()
        },
    }
}

/// Sends a request through the downloader middlewares and the downloader,
/// raced against the cancellation token so that a slow server cannot delay
/// shutdown.
///
/// The walk itself is `DownloaderMiddlewareChain::download`, the one walk
/// through the downloader middlewares; see its documentation for why there is
/// no second one here. The engine decides what each outcome means for the
/// crawl, and [`Signalling`] turns what the walk reports into signals.
///
/// # What a cancelled download hands back
///
/// `popped`, the request as the queue handed it out, wherever the walk had
/// got to. The engine used to hand back the request as the middlewares had
/// left it when the cancel landed during the fetch, and that request carries
/// what they added for that one attempt: a proxy, a user agent, a changed URL,
/// and until every such middleware marked its headers sensitive, the session
/// cookie, basic credentials and proxy password that a persistent queue then
/// wrote to disk. The popped request carries none of that, meets the chain
/// afresh on its next attempt, and has the fingerprint the duplicate filter
/// recorded, so it is always recognised as itself. A cancel that lands while
/// the response hooks run hands it back too, and a persistent crawl fetches
/// that page again when it resumes.
///
/// The rule this held only here, that what the chain added for an attempt
/// never reaches the queue, now holds for every request that goes back after
/// the chain has run on it: a retry, a redirect within the origin, a page no
/// callback handled. A middleware records what it fills in
/// (`request::FILLED_KEY`), and `schedule` and every serialisation drop it.
async fn download(context: &CrawlContext, request: Request, popped: &Request) -> Stage {
    let signalling = Signalling(context);
    let walked = supervised(
        &context.stats,
        Hook::new(
            "DownloaderMiddlewareChain::download",
            "downloader middlewares",
        ),
        Watch::Cancel(&context.cancel),
        context.downloader_middlewares.download(
            request,
            context.downloader.as_ref(),
            context.spider.as_ref(),
            &signalling,
        ),
    )
    .await;
    match walked {
        Err(_cancelled) => Stage::Cancelled(popped.clone()),
        // Nothing of the page has been exported yet, so the worker fails with
        // the panic and `recover` fetches the page once more.
        Ok(Err(panicked)) => panicked.unwind_worker(),
        Ok(Ok(Ok(Downloaded::Response(response)))) => Stage::Response(response),
        Ok(Ok(Ok(Downloaded::Reschedule(request)))) => Stage::Reschedule(request),
        // A discard or a final failure has already been reported to
        // `Signalling` by the walk; there is nothing further to do.
        Ok(Ok(Ok(Downloaded::Dropped { .. }) | Err(_))) => Stage::Done,
    }
}

/// What the downloader middleware walk reports, turned into the engine's
/// signals, which `CrawlContext::emit` counts in the `downloader/*`
/// statistics and in `response_ignored_count`.
///
/// The signals are built by the functions in `context.rs` that the
/// statistics' own observer uses for a download that is not a page, so the
/// two cannot disagree about what a download counts in.
///
/// Not `async`: each method only logs and emits, and emitting on the
/// broadcast bus never blocks.
struct Signalling<'a>(&'a CrawlContext);

impl DownloadObserver for Signalling<'_> {
    fn fetched(&self, response: &Response, latency: std::time::Duration) {
        self.0.emit(crate::context::downloaded(response, latency));
    }

    fn dropped(&self, url: &url::Url, reason: &str) {
        self.0.emit(crate::context::dropped(url, reason));
    }

    fn ignored(&self, response: &Response, reason: &str) {
        self.0.emit(crate::context::ignored(response, reason));
    }

    fn failed(&self, request: &Request, error: &Error) {
        warn!(url = %RedactedUrl(&request.url), error = %shown(&error), "download failed");
        self.0.emit(crate::context::download_failed(request, error));
    }
}

/// What one page produced, as far as the coordinator needs to know.
///
/// `#[derive(Default)]` gives no requests and `false`, which is exactly what
/// a page that failed before reaching its items should report.
#[derive(Default)]
struct Scraped {
    /// Follow-up requests, for the coordinator to schedule.
    requests: Vec<Request>,
    /// Whether any item met a destination that is gone; see
    /// `WorkerResult::destination_gone` for what that changes.
    destination_gone: bool,
    /// Whether the spider said it cannot handle the request; see
    /// `WorkerResult::unhandled`.
    unhandled: bool,
    /// Whether an item from this page was accepted by the exporters; see
    /// `WorkerResult::exported`.
    exported: bool,
}

/// How scraping a page ended.
enum Scraping {
    /// Every hook returned, or one failed in a way that settles the page; see
    /// `Scraped`.
    Done(Scraped),
    /// The engine stopped waiting for one of the page's hooks, which happens
    /// only after the crawl loop has ended; see `drain`. The page goes back to
    /// the queue, with the requests it had produced so far.
    GivenUp(Vec<Request>),
}

/// Runs a response through the spider middlewares, the spider, the item
/// pipelines and the exporters. Returns the follow-up requests and whether a
/// destination was gone.
///
/// Failures at any step are reported as signals and yield an empty result;
/// one bad page never stops the crawl.
///
/// Takes the `Arc` rather than a plain reference because each item's
/// pipeline run is spawned as a task of its own, which must own a handle.
///
/// # How long the hooks get
///
/// Every hook here is watched by `Watch::Deadline` over `pages`, with no
/// limit of its own: the engine cannot know how long a page's parse or an
/// item's pipeline legitimately takes. Once the crawl loop has ended and
/// [`WORKER_DRAIN_LIMIT`] has passed, `pages` is cancelled, the hook in
/// progress is given up on and the page is reported as `Scraping::GivenUp`,
/// so its request goes back to the queue.
///
/// Spider middlewares and the spider run inline in the worker, so that giving
/// up on them drops their future. A panic in them, which `supervised` catches,
/// is resumed to fail the worker for `recover`, since nothing of the page has
/// been exported yet. They produce values, not side effects, so cutting one
/// short costs nothing but the work. Pipelines and exporters run in tasks, which
/// giving up leaves running; see `process_item`.
async fn scrape(
    context: &Arc<CrawlContext>,
    pages: &CancellationToken,
    response: Response,
) -> Scraping {
    let spider = context.spider.as_ref();
    let stats = context.stats.as_ref();
    let page = Watch::Deadline(pages, WORKER_DRAIN_LIMIT);
    // Cloned up front because `response` is moved into `process_input` and
    // the error branch still needs to say which URL was ignored.
    let url = response.url.clone();
    let code = response.status.as_u16();
    let filtered = supervised(
        stats,
        Hook::new("SpiderMiddleware::process_input", SPIDER_MIDDLEWARES),
        page,
        context.spider_middlewares.process_input(response, spider),
    )
    .await;
    let response = match filtered {
        Err(_given_up) => return Scraping::GivenUp(Vec::new()),
        // Before the page's first export; see `download`.
        Ok(Err(panicked)) => panicked.unwind_worker(),
        Ok(Ok(Ok(response))) => response,
        Ok(Ok(Err(err))) => {
            debug!(url = %RedactedUrl(&url), error = %shown(&err), "response ignored");
            context.emit(Signal::ResponseIgnored {
                url,
                status: code,
                reason: shown(&err).to_string(),
            });
            return Scraping::Done(Scraped::default());
        }
    };
    context.emit(Signal::ResponseReceived {
        url: response.url.clone(),
        status: response.status.as_u16(),
    });

    // `parse` takes the response by value (the user may keep it), but
    // `process_output` below needs it too, hence the clone. The body is
    // `Bytes`, so cloning shares the buffer rather than copying it.
    let parsed = supervised(
        stats,
        Hook::new("Spider::parse", spider.name()),
        page,
        spider.parse(response.clone()),
    )
    .await;
    let outputs = match parsed {
        Err(_given_up) => return Scraping::GivenUp(Vec::new()),
        Ok(Err(panicked)) => panicked.unwind_worker(),
        Ok(Ok(Ok(outputs))) => outputs,
        // Matched before the general error arm because it is about the
        // request, not the page: once the code changes a refetch succeeds, so
        // it is neither a spider exception nor a reason to let the row go.
        // The pattern `Error::Unhandled(reason)` matches only that variant and
        // moves its message out; every other error falls to the next arm.
        Ok(Ok(Err(Error::Unhandled(reason)))) => {
            warn!(
                url = %RedactedUrl(&response.url),
                %reason,
                "the spider cannot handle this request; leaving it queued"
            );
            context.stats.inc(UNHANDLED);
            // `..Scraped::default()` is struct update syntax: every field not
            // named here takes its value from the default.
            return Scraping::Done(Scraped {
                unhandled: true,
                ..Scraped::default()
            });
        }
        Ok(Ok(Err(err))) => {
            error!(url = %RedactedUrl(&response.url), error = %shown(&err), "spider callback failed");
            context.emit(Signal::SpiderError {
                url: response.url,
                error: shown(&err).to_text(),
            });
            return Scraping::Done(Scraped::default());
        }
    };
    let processed = supervised(
        stats,
        Hook::new("SpiderMiddleware::process_output", SPIDER_MIDDLEWARES),
        page,
        context
            .spider_middlewares
            .process_output(&response, outputs, spider),
    )
    .await;
    let outputs = match processed {
        Err(_given_up) => return Scraping::GivenUp(Vec::new()),
        Ok(Err(panicked)) => panicked.unwind_worker(),
        Ok(Ok(Ok(outputs))) => outputs,
        Ok(Ok(Err(err))) => {
            error!(url = %RedactedUrl(&response.url), error = %shown(&err), "spider middleware failed");
            context.emit(Signal::SpiderError {
                url: response.url,
                error: shown(&err).to_text(),
            });
            return Scraping::Done(Scraped::default());
        }
    };

    process_outputs(context, pages, outputs).await
}

/// Pipelines and exports a page's items, in the order the spider produced
/// them, and collects its requests for the coordinator to schedule: the last
/// step of `scrape`.
///
/// From the first item's export onwards this worker has done something that
/// cannot be undone, so nothing here may leave a panic to the task-level
/// recovery; see `recover` for why.
async fn process_outputs(
    context: &Arc<CrawlContext>,
    pages: &CancellationToken,
    outputs: Vec<Output>,
) -> Scraping {
    let mut scraped = Scraped::default();
    let mut given_up = false;
    // `into_iter` rather than a plain `for` over the vector, so that once the
    // engine gives up the loop can stop and still take the requests after it.
    let mut outputs = outputs.into_iter();
    // `by_ref` lends the iterator to the loop instead of moving it in, so it
    // is still there after a `break`.
    for output in outputs.by_ref() {
        match output {
            Output::Request(request) => scraped.requests.push(request),
            Output::Item(item) => {
                // Every item is still processed after a destination is gone:
                // the others may be alive, and the crawl is already stopping.
                match process_item(context, pages, item).await {
                    Delivery::DestinationGone => scraped.destination_gone = true,
                    Delivery::Exported => scraped.exported = true,
                    Delivery::Settled => {}
                    // The page goes back to the queue whole, so the items
                    // after this one are left for the fetch that follows.
                    Delivery::GivenUp => {
                        given_up = true;
                        break;
                    }
                }
            }
        }
    }
    if !given_up {
        return Scraping::Done(scraped);
    }
    scraped
        .requests
        .extend(outputs.filter_map(|output| match output {
            Output::Request(request) => Some(request),
            Output::Item(_) => None,
        }));
    Scraping::GivenUp(scraped.requests)
}

/// Counter for pipeline panics, each of which cost one item.
const PIPELINE_PANICS: &str = "pipeline/panics";

/// Counter for items the crawl produced that no destination has.
///
/// Named like Scrapy's `item_*_count` family because it answers the same
/// kind of question: of the items the spider yielded, how many ended where.
const UNDELIVERED: &str = "item_undelivered_count";

/// What processing one item means for the page it came from.
///
/// The item's own fate (scraped, dropped, failed) has already been reported
/// as a signal by the time this is returned; the one thing left to tell the
/// worker is whether its page must be kept for a resumed crawl.
/// `#[derive(PartialEq, Eq)]` is what lets the caller compare with `==`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delivery {
    /// The item is settled one way or another and no exporter holds it; the
    /// page may be acknowledged.
    Settled,
    /// The exporters accepted the item. The page may be acknowledged once
    /// they have made it durable; see `settle`.
    Exported,
    /// A destination is gone and does not have the item; the page must stay
    /// claimed so a resumed crawl fetches it again.
    DestinationGone,
    /// The engine stopped waiting for a pipeline or an exporter on this item,
    /// after the crawl ended; the page goes back to the queue.
    GivenUp,
}

/// Pushes one item through the pipeline chain, then out to every exporter,
/// and reports the outcome as a signal.
///
/// The two stages are deliberately different shapes. The pipelines run in
/// order and may transform or drop the item, so only one of them holds it at
/// a time. The exporters only write, so they all get it at once and none of
/// them can hide it from the others.
///
/// The item is wrapped in an `Arc` because the broadcast channel clones each
/// signal once per subscriber and every exporter task needs an owned handle;
/// sharing it avoids deep-copying a potentially large JSON value for each.
///
/// # Why the pipelines run in a task
///
/// A page's later items reach the pipelines after its earlier items were
/// already exported. Unprotected, a panic here unwound the whole worker, the
/// engine's recovery fetched the page again, and every item already exported
/// was exported a second time. Measured: a page yielding `{"n":1}` and
/// `{"n":2}`, with a pipeline panicking on the second, wrote `{"n":1}` twice
/// and reported three items scraped for two, under close reason `finished`.
/// `recover` states the rule this upholds.
///
/// `supervised` answers the chain's panic as `Panicked`, which costs the item
/// alone, as the chain's error does. The chain runs in a task of its own,
/// through `detached`, for what giving up must leave running; see below. A
/// spawned task may run on another thread after this function returns, so it
/// must own what it touches: it gets a clone of the `Arc` around the context.
///
/// # What giving up leaves running
///
/// The chain is watched like every page hook; see `scrape`. When the engine
/// gives up on it, the task is not aborted, only no longer waited for, and the
/// same holds for the exporters' tasks inside `ExporterSet::export`. A
/// pipeline or an exporter stopped in the middle of writing an item could
/// leave half a record, which a close would then complete into a document that
/// looks whole. Left alone it finishes that item, or its own close, which
/// waits for it, is what fails. The page goes back to the queue either way,
/// so a resumed crawl may write the item a second time; it never writes half.
async fn process_item(
    context: &Arc<CrawlContext>,
    pages: &CancellationToken,
    item: crate::item::Item,
) -> Delivery {
    let owned = Arc::clone(context);
    let flow = supervised(
        &context.stats,
        Hook::new("ItemPipeline::process_item", PIPELINES).counted_in(Panics::Pipeline),
        Watch::Deadline(pages, WORKER_DRAIN_LIMIT),
        // Not `task`: dropping this handle leaves the task running.
        detached(async move { owned.pipelines.process(item, owned.spider.as_ref()).await }),
    )
    .await;
    // The nested result reads outside in: whether the engine waited, whether
    // the task finished or panicked, and what the chain returned.
    let Ok(flow) = flow else {
        return Delivery::GivenUp;
    };
    match flow {
        Ok(Ok(PipelineFlow::Continue(item))) => {
            let item = Arc::new(item);
            // Awaited, not spawned: the item is not scraped until the
            // destinations have it, and a slow sink must slow the worker
            // rather than accumulate items behind the crawl's back.
            match export_item(context, pages, &item).await {
                Exported::GivenUp => Delivery::GivenUp,
                Exported::Delivered => {
                    context.emit(Signal::ItemScraped(item));
                    Delivery::Exported
                }
                Exported::Rejected(reason) => {
                    undelivered(context, item, reason.into_string());
                    Delivery::Settled
                }
                Exported::DestinationGone(reason) => {
                    undelivered(context, item, reason);
                    Delivery::DestinationGone
                }
            }
        }
        Ok(Ok(PipelineFlow::Drop { item, reason })) => {
            debug!(reason, "item dropped");
            context.emit(Signal::ItemDropped {
                item: Arc::new(item),
                reason,
            });
            Delivery::Settled
        }
        // A pipeline's destination being gone is the same event as an
        // exporter's, so it is recorded the same way and holds the page the
        // same way: this item never reached where that pipeline was taking it.
        Ok(Ok(PipelineFlow::Stop { item, reason })) => {
            stop_for_a_dead_destination(context, "pipeline/stopped", &reason);
            undelivered(context, Arc::new(item), reason);
            Delivery::DestinationGone
        }
        Ok(Err(err)) => {
            warn!(error = %shown(&err), "pipeline failed");
            context.emit(Signal::ItemError {
                error: shown(&err).to_text(),
            });
            Delivery::Settled
        }
        // The pipeline panicked, counted in `pipeline/panics` by
        // `supervised`. The item went down with its task, so it is reported
        // like a pipeline error, and the page's remaining items carry on
        // rather than the worker dying after its earlier exports.
        Err(panicked) => {
            error!(error = %shown(&panicked), "a pipeline panicked; this item is lost, the page's other items carry on");
            context.emit(Signal::ItemError {
                error: shown(&panicked).to_text(),
            });
            Delivery::Settled
        }
    }
}

/// Records an item the crawl produced that no destination has.
///
/// `ItemDropped` with a reason, not `ItemError`, because it carries the item:
/// an extension keeping a dead-letter file can still save it, which it could
/// not from an error string. It is also the signal a pipeline's `Stop` always
/// produced, and what the old stdout export pipeline produced on a closed
/// pipe, so `item_dropped_count` keeps its meaning for those runs.
/// `item_undelivered_count` says how many of the dropped items were dropped
/// for this reason rather than on purpose.
fn undelivered(context: &CrawlContext, item: Arc<crate::item::Item>, reason: String) {
    debug!(reason, "item not delivered");
    context.stats.inc(UNDELIVERED);
    context.emit(Signal::ItemDropped { item, reason });
}

/// What the exporter stage as a whole did with one item.
enum Exported {
    /// At least one exporter accepted it, or none is registered and the
    /// `ItemScraped` signal is the output. The item counts as scraped, and
    /// any other exporter's failure stays under its own error counter.
    Delivered,
    /// Every exporter failed or panicked on it, and every destination is
    /// still alive. Nothing has the item, so it is not scraped, but the
    /// failure is about the item and a refetch would fail the same way.
    Rejected(ShownText),
    /// At least one destination is gone, so that destination does not have
    /// the item whatever the others did.
    DestinationGone(String),
    /// The engine stopped waiting for the exporters, after the crawl ended.
    /// Those still running are left to finish; see `process_item`.
    GivenUp,
}

/// Hands one item to every exporter at once and sums up what they did.
///
/// The isolation lives in `ExporterSet::export`, which drives each exporter in
/// its own task; this is where the outcomes become log lines and counters,
/// next to the rest of the crawl's statistics.
///
/// Nothing here can lose the item for the other exporters: one that fails is
/// counted and the crawl continues, and one that panics is counted and the
/// stage survives, exactly as an extension's panic is contained in `listen`.
///
/// # Why the summary matters
///
/// The outcomes used to become counters only, and the item was counted as
/// scraped whatever they said. An exporter failing every item then gave a
/// crawl that finished with every item "scraped" and none written anywhere,
/// and a destination that was gone had its page acknowledged, so a resumed
/// crawl never wrote that page's items at all.
async fn export_item(
    context: &CrawlContext,
    pages: &CancellationToken,
    item: &Arc<crate::item::Item>,
) -> Exported {
    let exported = supervised(
        &context.stats,
        Hook::new("Exporter::export", EXPORTERS),
        Watch::Deadline(pages, WORKER_DRAIN_LIMIT),
        context.exporters.export(item, &context.spider),
    )
    .await;
    let reports = match exported {
        Err(_given_up) => return Exported::GivenUp,
        Ok(Ok(reports)) => reports,
        // The set runs each exporter in a task of its own and reports its
        // panic below, so this is the set's own code panicking. Which
        // exporters wrote the item is unknown and the page is not fetched
        // again, so the item counts as one no exporter wrote.
        Ok(Err(panicked)) => return Exported::Rejected(shown(&panicked).to_text()),
    };
    // No exporters means the signal bus is the output, and it always gets
    // the item, so an empty stage delivers.
    let mut written = reports.is_empty();
    let mut gone: Option<String> = None;
    let mut rejections = Vec::new();
    for report in reports {
        match report.outcome {
            ExportOutcome::Written => written = true,
            ExportOutcome::Failed(err) => {
                warn!(exporter = report.exporter, error = %err, "an exporter failed on this item");
                context.stats.inc("exporter/errors");
                rejections.push(shown_text!("{} failed: {}", Name(&report.exporter), err));
            }
            ExportOutcome::Panicked(err) => {
                error!(exporter = report.exporter, error = %err, "an exporter panicked; the others keep their items");
                context.stats.inc(EXPORTER_PANICS);
                rejections.push(shown_text!("{} panicked: {}", Name(&report.exporter), err));
            }
            ExportOutcome::Stop(reason) => {
                stop_for_a_dead_destination(context, "exporter/stopped", &reason);
                // `get_or_insert` keeps the first reason if several
                // destinations went at once.
                gone.get_or_insert(reason);
            }
        }
    }
    if let Some(reason) = gone {
        Exported::DestinationGone(reason)
    } else if written {
        Exported::Delivered
    } else {
        Exported::Rejected(shown_text!(
            "no exporter wrote this item: {}",
            ShownText::joined(&rejections, "; ")
        ))
    }
}

/// Ends the crawl because a destination is finished, not because an item was
/// bad.
///
/// One function for both stages so there is one mechanism, not two: a
/// pipeline's `PipelineFlow::Stop` and an exporter's `ExportFlow::Stop` mean
/// the same thing and must do the same thing. Cancelling rather than breaking
/// out lets in-flight work land and every component close in order, so what
/// was already gathered is still flushed; it also stops the crawl fetching
/// pages nobody can receive any more.
fn stop_for_a_dead_destination(context: &CrawlContext, counter: &str, reason: &str) {
    warn!(reason, "a destination asked for the crawl to stop");
    context.stats.inc(counter);
    context.cancel.cancel();
}

/// How long the pages still being worked on when the crawl loop ends get to
/// finish: five seconds.
///
/// The loop ends when the crawl is cancelled, when it reaches its page limit,
/// or when the scheduler fails. Downloads in flight then are cut short at
/// once, and their requests go back to the queue. A page already downloaded
/// is still scraped: its spider middlewares, `Spider::parse`, pipelines and
/// exporters get this long, counted from the end of the loop, so that what the
/// crawl had in hand when it was stopped reaches its output.
///
/// # Why there is a limit
///
/// This wait had none. A `parse` or a pipeline that never returned, a webhook
/// with no timeout say, kept `run` from returning after a cancel; `gns` did
/// nothing on the first Ctrl-C or SIGTERM, and the second exited without a
/// report or the exporters' buffers. Five seconds is half the ten Docker gives
/// a container between SIGTERM and SIGKILL, which leaves the rest for the
/// closes.
///
/// # What happens when it gives up
///
/// Every page hook still running is given up on: counted in
/// `engine/hooks_given_up` and logged as a warning naming it. A spider
/// middleware or a `parse` is cancelled at its next `.await`. A pipeline or an
/// exporter is left to finish in the background rather than cancelled, because
/// one cut short in the middle of an item could leave half a record that its
/// close would complete into a document that looks whole; its close, which
/// waits for it, is what fails if it never does.
///
/// The page goes back to the queue, as a cancelled download does, so a
/// persistent queue fetches it again when the crawl resumes. Items of that page
/// already exported, and one an exporter left running goes on to write, are
/// then written a second time; a page's items are never lost for good, and
/// never half-written by the engine. On an in-memory queue the page is lost
/// with the rest of the queue, as every page not yet fetched is.
///
/// A worker still running a moment later, busy in something no cancel
/// reaches, is stopped the same way and counted in `engine/workers_stopped`.
pub const WORKER_DRAIN_LIMIT: Duration = Duration::from_secs(5);

/// How long a worker gets, after the engine has given up on its page hooks, to
/// hand its request back before it is stopped: one second.
///
/// Giving up on a hook takes one poll, so a worker waiting only on hooks
/// answers at once. One that does not is busy where no cancel reaches, such as
/// a parse that never yields; see [`WORKER_DRAIN_LIMIT`].
const STOPPED_WORKER_GRACE: Duration = Duration::from_secs(1);

/// How long each call the engine must make whether or not the crawl was
/// cancelled may take: sixty seconds.
///
/// Those calls are every call to the scheduler (`open` excepted), each
/// `Exporter::flush` round, and each close: every exporter's and every
/// pipeline's `close`, the scheduler's, and `Spider::closed` (an exporter's
/// `close` gets `Settings::exporter_close_limit_secs`, this unless the crawl
/// says its exporters need longer). A cancel cannot
/// cut them short, because they are how a cancelled crawl keeps its work: the
/// scheduler takes back the requests in flight, and a close flushes what an
/// exporter holds. Extensions have their own, shorter limits,
/// [`SIGNAL_DRAIN_LIMIT`] and [`EXTENSION_CLOSE_LIMIT`], since an extension
/// holds nothing the crawl produced.
///
/// # Why sixty seconds
///
/// Longer than any wait a built-in plug-in makes on its own, so the limit only
/// ever catches a plug-in with no timeout of its own: the NATS exporter waits
/// up to `export::nats::FLUSH_TIMEOUT`, thirty seconds, for the server, and
/// five more for its connection to close.
/// A bucket feed's close uploads at most one part of 8 MiB and commits.
///
/// # What happens when it gives up
///
/// The call is counted in `engine/hooks_given_up`, logged as a warning, and
/// becomes an error of that call, handled as that call's errors always are:
///
/// * `Scheduler::next`, `Scheduler::enqueue` (with the same requests) and
///   `Scheduler::len` (asked when the crawl is idle) are asked again, until
///   the scheduler has answered no call for
///   `Settings::scheduler_silence_limit_secs`; then it fails, and that ends
///   the crawl with an error;
/// * `Scheduler::enqueue` failing for good leaves the page that found the
///   request claimed, for a resumed crawl to fetch again;
/// * `Scheduler::ack` failing leaves the row, which a resumed crawl fetches
///   again;
/// * `Scheduler::unhandled` failing leaves the row claimed, uncounted;
/// * `Exporter::flush` failing holds the page's row until the exporters have
///   closed;
/// * a close failing fails the crawl, and the rows held for the exporters stay
///   for a resumed crawl; the next close still runs;
/// * `Spider::closed` failing is logged, as it always was.
///
/// A close is aborted at its next `.await`. A call to the scheduler or a flush
/// runs inline on the engine's coordinator, which never makes two scheduler
/// calls at once, and is dropped, which cancels it the same way.
///
/// A call to the scheduler given up on does not stop the next from getting
/// the whole limit, since a store slow under load answers the next one; a
/// scheduler silent for its whole budget ends the crawl instead (`Silence`).
/// Once the crawl is stopping, though, a scheduler with a call given up on
/// since its last answer is not waited for again: each later call to it gets
/// only an answer it can give at once, and fails otherwise. The exporters'
/// flush, once it has outlasted the limit, is never waited for again. Otherwise
/// a hung scheduler would cost the limit for every request still to be handed
/// back, and a cancelled crawl would take hours to stop. Closes always get the
/// whole limit, since each happens once.
pub const PLUGIN_CALL_LIMIT: Duration = Duration::from_mins(1);

/// Counter for plug-in calls the engine stopped waiting for because a limit
/// passed; see [`PLUGIN_CALL_LIMIT`] and [`WORKER_DRAIN_LIMIT`]. A call cut
/// short by a cancel the crawl's owner asked for is not counted.
const HOOKS_GIVEN_UP: &str = "engine/hooks_given_up";

/// Counter for plug-in calls that panicked and have no counter of their own;
/// see `Panics`, and [`run`] for what each panic becomes.
const HOOK_PANICS: &str = "engine/hook_panics";

/// Counter for panics in an extension's `on_signal` or `close`.
const EXTENSION_PANICS: &str = "extension/panics";

/// Counter for panics in an exporter's `export` or `flush`, which the exporter
/// set contains, one exporter at a time, and reports to the engine.
const EXPORTER_PANICS: &str = "exporter/panics";

/// Counter for workers stopped after the engine gave up on their hooks and
/// they still did not answer; see [`WORKER_DRAIN_LIMIT`].
const WORKERS_STOPPED: &str = "engine/workers_stopped";

/// The name the scheduler goes by in logs; the trait has no `name`.
const SCHEDULER: &str = "scheduler";

/// The name the downloader goes by in logs; the trait has no `name`.
const DOWNLOADER: &str = "downloader";

/// The name the pipeline chain goes by in logs, for a call that runs all of it.
const PIPELINES: &str = "item pipelines";

/// The name the exporters go by in logs, for a call that runs all of them.
const EXPORTERS: &str = "exporters";

/// The name the spider middleware chain goes by in logs.
const SPIDER_MIDDLEWARES: &str = "spider middlewares";

/// What the engine remembers about waiting for plug-ins, across one crawl.
struct Waits {
    /// Cancelled once the crawl loop has ended and [`WORKER_DRAIN_LIMIT`] has
    /// passed, which gives up on every page hook still running; see `drain`.
    /// Each worker holds a clone.
    pages: CancellationToken,
    /// How long the scheduler has answered nothing; see `Silence`.
    scheduler: Silence,
    /// Set once the exporters' flush has.
    flush: AtomicBool,
    /// Set once a crawl that runs for ever was stopped because it would keep
    /// a page for the exporters' close; see `hold`.
    stopped_to_close: AtomicBool,
    /// Held by `schedule_all` around its call to the scheduler: the crawl's
    /// requests are offered one call at a time, whichever pages settle at
    /// once (see `settled`).
    scheduling: tokio::sync::Mutex<()>,
}

impl Waits {
    /// Nothing given up on yet, for the crawl `context` runs.
    fn new(context: &CrawlContext) -> Self {
        Self {
            pages: CancellationToken::new(),
            scheduler: Silence::new(
                context.settings.scheduler_silence_limit(),
                context.cancel.clone(),
            ),
            flush: AtomicBool::new(false),
            stopped_to_close: AtomicBool::new(false),
            scheduling: tokio::sync::Mutex::new(()),
        }
    }

    /// How a call to the scheduler is watched.
    fn scheduler_call(&self) -> Watch<'_> {
        Watch::Scheduler(&self.scheduler)
    }

    /// How the exporters' flush is watched.
    fn flush_call(&self) -> Watch<'_> {
        Watch::Limit(PLUGIN_CALL_LIMIT, Some(&self.flush))
    }
}

/// How long the scheduler has answered nothing, and so how long a call to
/// it is waited for; see [`PLUGIN_CALL_LIMIT`] and
/// `Settings::scheduler_silence_limit_secs`.
///
/// # Why one call given up on is not the end
///
/// A call given up on once set a flag for good: every later call got no
/// wait at all, so the next `Scheduler::next` failed and ended the crawl.
/// Under heavy load on the machine a store that was slow, but still
/// answering, had one call outlast the limit and failed its run. Now a call
/// given up on is only that call's failure, and every later call gets the
/// whole limit again; the crawl ends for the scheduler only once it has
/// answered no call for the silence budget, counted from the start of the
/// first call given up on since its last answer. Any answer, an error or a
/// panic included, ends the silence: the store is there.
///
/// # A stop still waits no longer than it did
///
/// Once the crawl is stopping (its token cancelled, which the engine also
/// does when the crawl loop ends), a scheduler with a call given up on since
/// its last answer is not waited for again, as before: otherwise each call
/// the stop still makes, an acknowledgement for every page settling, would
/// cost the whole limit until the budget ran out, and a stop the parent of
/// a worker gives three limits (`STOP_GRACE` in the service) would take
/// minutes more.
struct Silence {
    /// `Settings::scheduler_silence_limit_secs`.
    budget: Duration,
    /// When the first call given up on since the scheduler's last answer
    /// began; `None` while it answers.
    since: std::sync::Mutex<Option<tokio::time::Instant>>,
    /// The crawl's token: cancelled, the crawl is stopping.
    stopping: CancellationToken,
}

impl Silence {
    /// A scheduler that has not been silent yet, given `budget`, in a crawl
    /// that `stopping` stops.
    fn new(budget: Duration, stopping: CancellationToken) -> Self {
        Self {
            budget,
            since: std::sync::Mutex::new(None),
            stopping,
        }
    }

    /// When the silence began, if the scheduler is silent.
    fn since(&self) -> Option<tokio::time::Instant> {
        *self
            .since
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How long the next call is waited for: [`PLUGIN_CALL_LIMIT`], or no
    /// time at all in a crawl that is stopping, once a call has been given
    /// up on since the last answer.
    fn wait(&self) -> Duration {
        if self.stopping.is_cancelled() && self.since().is_some() {
            Duration::ZERO
        } else {
            PLUGIN_CALL_LIMIT
        }
    }

    /// The scheduler answered: it is not silent.
    fn answered(&self) {
        *self
            .since
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// A call that began at `started` was given up on after `waited`:
    /// why, by how long the scheduler has now been silent.
    fn gave_up(&self, started: tokio::time::Instant, waited: Duration) -> Why {
        if waited.is_zero() {
            return Why::Stalled(PLUGIN_CALL_LIMIT);
        }
        let since = *self
            .since
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(started);
        if since.elapsed() >= self.budget {
            Why::Silent(self.budget)
        } else {
            Why::Limit(waited)
        }
    }
}

/// Which plug-in call is being waited for, for the logs, the error and the
/// statistics.
#[derive(Clone, Copy)]
struct Hook<'a> {
    /// The method, as `Trait::method`.
    call: &'static str,
    /// Which plug-in: its name, or the stage for a call that runs a whole
    /// chain or set.
    plugin: &'a str,
    /// The counter a panic in the call is counted in.
    panics: Panics,
}

impl<'a> Hook<'a> {
    /// The call `call` into `plugin`, whose panic counts in
    /// `engine/hook_panics`.
    fn new(call: &'static str, plugin: &'a str) -> Self {
        Self {
            call,
            plugin,
            panics: Panics::Hook,
        }
    }

    /// The same call, its panic counted in `panics` instead.
    fn counted_in(self, panics: Panics) -> Self {
        Self { panics, ..self }
    }
}

/// The statistic a panic in a plug-in call is counted in, by `supervised`,
/// each panic once.
///
/// Pipelines and extensions had a counter of their own before the engine
/// caught every panic, and keep it; every other call's panic counts in
/// [`HOOK_PANICS`]. An exporter's panic in `export` or `flush` never reaches
/// `supervised`, since the exporter set runs each exporter in a task of its
/// own and reports it, and is counted in [`EXPORTER_PANICS`] where the report
/// is read.
#[derive(Clone, Copy)]
enum Panics {
    /// `engine/hook_panics`.
    Hook,
    /// `pipeline/panics`.
    Pipeline,
    /// `extension/panics`.
    Extension,
}

/// What ends the wait for a plug-in call, one per phase of the crawl.
#[derive(Clone, Copy)]
enum Watch<'a> {
    /// Until the token, the crawl's own, is cancelled, with no limit of
    /// its own. For the hooks that open the crawl, the download, and the
    /// spider's idle hook: a cancel ends them at once, and nothing else does,
    /// because only their owner knows how long they may take. Giving up is
    /// logged at debug level and not counted, since the owner asked for it.
    Cancel(&'a CancellationToken),
    /// Until the token is cancelled, which the engine does once `limit` has
    /// passed. For the hooks of a page ([`WORKER_DRAIN_LIMIT`]) and an
    /// extension's signals ([`SIGNAL_DRAIN_LIMIT`]). Counted and logged.
    Deadline(&'a CancellationToken, Duration),
    /// For no longer than the duration, cancelled or not. For the exporters'
    /// flush and every close ([`PLUGIN_CALL_LIMIT`]), and an extension's
    /// close ([`EXTENSION_CLOSE_LIMIT`]). Counted and logged. When the flag
    /// is given, giving up sets it, and while it is set the call gets no wait
    /// at all.
    Limit(Duration, Option<&'a AtomicBool>),
    /// For no longer than [`PLUGIN_CALL_LIMIT`], cancelled or not, or no
    /// time at all once `Silence` says so. For calls to the scheduler.
    /// Counted and logged; giving up is `Why::Silent` once the scheduler has
    /// answered nothing for the silence budget, and `Why::Limit` before.
    Scheduler(&'a Silence),
}

/// Why the engine stopped waiting for a plug-in call.
#[derive(Debug, Clone, Copy)]
enum Why {
    /// The crawl was cancelled.
    Cancelled,
    /// The limit passed.
    Limit(Duration),
    /// An earlier call to the same plug-in outlasted the limit, so this one
    /// was not waited for.
    Stalled(Duration),
    /// The limit passed, and the scheduler has answered no call for this
    /// long, its silence budget: the crawl ends for it.
    Silent(Duration),
}

/// The engine stopped waiting for a plug-in call; see `supervised`.
#[derive(Debug)]
struct GaveUp {
    /// The method.
    call: &'static str,
    /// The plug-in.
    plugin: String,
    /// Why.
    why: Why,
}

impl fmt::Display for GaveUp {
    /// One sentence naming the call, the plug-in and the reason.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { call, plugin, why } = self;
        match why {
            Why::Cancelled => write!(
                f,
                "{call} ({plugin}) was cut short: the crawl was cancelled"
            ),
            Why::Limit(limit) => write!(f, "{call} ({plugin}) did not return within {limit:?}"),
            Why::Stalled(limit) => write!(
                f,
                "{call} ({plugin}) was not waited for: an earlier call to it did not return within \
                 {limit:?}"
            ),
            Why::Silent(budget) => write!(
                f,
                "{call} ({plugin}) did not return within {PLUGIN_CALL_LIMIT:?}, and the scheduler \
                 has answered no call for {budget:?} (scheduler_silence_limit_secs)"
            ),
        }
    }
}

/// Giving up becomes the call's error, so the code that already handles that
/// call's failure handles it.
impl From<GaveUp> for Error {
    fn from(gave_up: GaveUp) -> Self {
        Self::other(gave_up.to_string())
    }
}

/// A plug-in call panicked; see `supervised`.
struct Panicked {
    /// The method.
    call: &'static str,
    /// The plug-in.
    plugin: String,
    /// What the panic carried.
    payload: Box<dyn Any + Send>,
}

impl Panicked {
    /// Fails the worker this runs in with this panic, for `recover`.
    ///
    /// Only for a hook that runs before a page's first export, where fetching
    /// the page again is safe; `recover` says why nothing later may, and
    /// `tests/it/hung_plugins.rs` fails on a call to this anywhere else.
    ///
    /// The worker unwinds with this value as its payload, so the line
    /// `worker_result` logs for the worker still names the hook and the
    /// plug-in.
    fn unwind_worker(self) -> ! {
        std::panic::resume_unwind(Box::new(self))
    }
}

/// One sentence naming the call, the plug-in and the panic, which is shown by
/// the rule for a panic's payload in `shown.rs`: std's words for it, never
/// the message the plug-in's code wrote.
///
/// That message is most often another crate's error, printed with `Debug` by
/// an `unwrap` or an `expect`, and it quotes that crate's input: a settings
/// line, a JSON value, a stored request's header. It was shown whole, and
/// reached the log, the crawl's finish reason and an exporter's rejection.
/// There is no `Display`, so the text cannot be taken any other way.
impl Shown for Panicked {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}) panicked: {}",
            self.call,
            self.plugin,
            shown(&Payload(self.payload.as_ref()))
        )
    }
}

/// A panic becomes the call's error, as giving up does, so the code that
/// already handles that call's failure handles it.
impl From<Panicked> for Error {
    fn from(panicked: Panicked) -> Self {
        Self::other(shown(&panicked).to_string())
    }
}

/// What `supervised` answers, read outside in: whether the engine waited for
/// the call, whether the call returned or panicked, and its answer.
type Supervised<T> = std::result::Result<std::result::Result<T, Panicked>, GaveUp>;

/// Waits for one plug-in call, `work`, until it returns or `watch` says to
/// stop, and answers which.
///
/// **Every call the engine makes into a plug-in goes through here**, which
/// `tests/it/hung_plugins.rs` holds it to. Before, only the download, the idle
/// hook and extensions were raced against anything, and one plug-in that
/// never returned from any other hook kept `run` from returning: after the
/// owner cancelled, a hang in an exporter's `open` or `close`, a pipeline's
/// `close` or `Spider::closed` had not returned an hour later, and one in
/// `parse` or a pipeline's `process_item` ten seconds later.
///
/// `work` is polled first, so a call that has returned is never given up on.
/// Giving up drops `work`, which cancels it at its next `.await`: to run the
/// call on a task of its own, pass `task(...)`, which aborts the task when
/// dropped, or `detached(...)`, which leaves it running. A task is what lets
/// the wait end even when the call blocks its thread.
///
/// # Panics are answered, not unwound
///
/// Every poll of `work` runs inside `catch_unwind`, so a panic in the call
/// ends with `Panicked` instead of unwinding through the engine, and is
/// counted in the statistic its `Hook` names. A call run through `task` or
/// `detached` resumes its task's panic where it is polled, here, so the two
/// kinds of call are caught in the one place. Every call site then decides
/// what the panic means, which the answer's type does not let it skip; `run`
/// lists the decisions.
///
/// The catch is here, and not only a task around each call, because a task is
/// something a call site has to remember. It did not: the open and close
/// hooks ran in tasks, and `Spider::idle` and the calls to the scheduler did
/// not, so a panic in them unwound `run`. Nor could every call be a task: a
/// page's hooks borrow the page, and the scheduler calls borrow the request.
///
/// `AssertUnwindSafe` tells the compiler that nothing the engine reads after a
/// panic is left half-changed by it. The engine never polls `work` again, and
/// what a plug-in shares between its own calls, it keeps consistent itself,
/// as it would across an `Err`; a `std::sync::Mutex` it held is poisoned.
///
/// What giving up means for each phase is on [`Watch`]; how each call site
/// handles giving up and a panic is next to the call.
async fn supervised<T>(
    stats: &Stats,
    hook: Hook<'_>,
    watch: Watch<'_>,
    work: impl Future<Output = T>,
) -> Supervised<T> {
    // `pin!` fixes `work` in place so it can be polled through a reference;
    // `poll_fn` builds a future from a closure that polls it inside the catch.
    let mut work = std::pin::pin!(work);
    let work = std::future::poll_fn(move |cx| {
        match std::panic::catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(done)) => Poll::Ready(Ok(done)),
            Err(payload) => Poll::Ready(Err(payload)),
        }
    });
    // Each arm of this `match` moves `work` into its own `select!`, which
    // pins it; only one arm runs, so the compiler accepts the move in each.
    let why = match watch {
        Watch::Cancel(token) => tokio::select! {
            biased;
            done = work => return Ok(answered(stats, hook, done)),
            () = token.cancelled() => Why::Cancelled,
        },
        Watch::Deadline(token, limit) => tokio::select! {
            biased;
            done = work => return Ok(answered(stats, hook, done)),
            () = token.cancelled() => Why::Limit(limit),
        },
        Watch::Limit(limit, stalled) => {
            let already = stalled.is_some_and(|flag| flag.load(Ordering::Relaxed));
            let wait = if already { Duration::ZERO } else { limit };
            tokio::select! {
                biased;
                done = work => return Ok(answered(stats, hook, done)),
                () = tokio::time::sleep(wait) => {
                    if let Some(flag) = stalled {
                        flag.store(true, Ordering::Relaxed);
                    }
                    if already { Why::Stalled(limit) } else { Why::Limit(limit) }
                }
            }
        }
        Watch::Scheduler(silence) => {
            let wait = silence.wait();
            let started = tokio::time::Instant::now();
            tokio::select! {
                biased;
                done = work => {
                    silence.answered();
                    return Ok(answered(stats, hook, done));
                }
                () = tokio::time::sleep(wait) => silence.gave_up(started, wait),
            }
        }
    };
    let gave_up = GaveUp {
        call: hook.call,
        plugin: hook.plugin.to_owned(),
        why,
    };
    match why {
        Why::Cancelled => debug!(%gave_up, "stopped waiting for a plug-in"),
        // Said once, when it first stalled; every later call would repeat it.
        Why::Stalled(_) => {
            stats.inc(HOOKS_GIVEN_UP);
            debug!(%gave_up, "stopped waiting for a plug-in");
        }
        Why::Limit(limit) => {
            stats.inc(HOOKS_GIVEN_UP);
            warn!(
                hook = hook.call,
                plugin = hook.plugin,
                ?limit,
                "stopped waiting for a plug-in that did not return in time"
            );
        }
        Why::Silent(budget) => {
            stats.inc(HOOKS_GIVEN_UP);
            warn!(
                hook = hook.call,
                plugin = hook.plugin,
                ?budget,
                "stopped waiting for a scheduler that has answered nothing for its silence budget"
            );
        }
    }
    Err(gave_up)
}

/// What a call `supervised` waited for came to: its answer, or its panic,
/// counted in the statistic `hook` names.
fn answered<T>(
    stats: &Stats,
    hook: Hook<'_>,
    done: std::result::Result<T, Box<dyn Any + Send>>,
) -> std::result::Result<T, Panicked> {
    done.map_err(|payload| {
        match hook.panics {
            Panics::Hook => stats.inc(HOOK_PANICS),
            Panics::Pipeline => stats.inc(PIPELINE_PANICS),
            Panics::Extension => stats.inc(EXTENSION_PANICS),
        }
        Panicked {
            call: hook.call,
            plugin: hook.plugin.to_owned(),
            payload,
        }
    })
}

/// Runs `work` as a task of its own, aborted if the returned future is
/// dropped before the task has finished.
///
/// For `supervised`: giving up drops the future, which then stops the call
/// rather than leaving it running. The answer is the task's value; a panic in
/// the task is resumed where the future is polled, inside `supervised`, which
/// catches it as it catches the panic of a call that runs inline.
fn task<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Spawned<T> {
    Spawned {
        handle: tokio::spawn(work),
        abort_on_drop: true,
    }
}

/// Runs `work` as a task of its own, left running if the returned future is
/// dropped: for a call that must not be stopped half-way, as a pipeline must
/// not; see `process_item`. A panic is resumed as `task` resumes it.
fn detached<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Spawned<T> {
    Spawned {
        handle: tokio::spawn(work),
        abort_on_drop: false,
    }
}

/// A task's handle that answers the task's value, resumes its panic, and
/// aborts the task when dropped if asked to; see `task` and `detached`.
struct Spawned<T> {
    /// The task.
    handle: JoinHandle<T>,
    /// Whether dropping the handle aborts the task.
    abort_on_drop: bool,
}

impl<T> Future for Spawned<T> {
    type Output = T;

    /// Polls the task's handle. `JoinHandle` is `Unpin`, so it can be pinned
    /// in place for the call, and so can this wrapper around it.
    fn poll(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<T> {
        match Pin::new(&mut self.handle).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(done)) => Poll::Ready(done),
            Poll::Ready(Err(err)) => match err.try_into_panic() {
                // Resumed inside the `catch_unwind` of the `supervised` that
                // polls this, which answers it as `Panicked`.
                Ok(payload) => std::panic::resume_unwind(payload),
                // Aborted by something other than this handle, which only the
                // runtime shutting down does. There is no answer to give, so
                // it ends the call as a panic would, carrying the `JoinError`,
                // which the rule for a panic's payload shows as cancelled.
                Err(cancelled) => std::panic::resume_unwind(Box::new(cancelled)),
            },
        }
    }
}

impl<T> Drop for Spawned<T> {
    /// Aborting a task that has finished does nothing, so this is safe
    /// whether the task finished or not.
    fn drop(&mut self) {
        if self.abort_on_drop {
            self.handle.abort();
        }
    }
}

/// Delivers signals to extensions, each on a long-lived task of its own.
///
/// Decoupling delivery from emission means `emit` is a non-blocking channel
/// send, so workers are never slowed down by an extension doing I/O. One
/// task reads the bus and hands each signal to every opened extension's
/// own queue, never waiting; each extension's task ([`listen`]) calls its
/// `on_signal` for each signal in turn. The cost is that signals are
/// delivered slightly later than they occur and, if the bus or an
/// extension's queue overflows, some are dropped (see [`SIGNALS_LAGGED`]).
///
/// # One task per extension, not one for them all
///
/// Every extension was once called inline on the one delivery task, raced
/// against [`SIGNAL_DRAIN_LIMIT`]. A race only ends a call that yields: an
/// extension that blocked its thread (a `std` mutex, `thread::sleep`, a
/// synchronous write) on `SpiderClosed` or `EngineStopped` held the
/// delivery task, the stop waited on it, and `run` never returned. Each
/// extension's task is what the stop gives up on now: a blocked one is
/// left behind, its thread with it, and `run` returns within the limit.
/// A task per extension, fed by a channel, and not a task per signal: a
/// spawn for each extension for each signal left the delivery behind the
/// bus under a page's hundreds of signals (`missed=896`).
struct Dispatcher {
    /// The task reading the bus. It answers each opened extension's
    /// listener once the bus is drained, its queue closed, and how many
    /// signals it dropped on full queues.
    handle: tokio::task::JoinHandle<Vec<Listener>>,
    /// Private token that tells the delivery task to drain and exit. It is
    /// separate from the crawl's own `cancel` token because delivery must
    /// continue after the crawl is cancelled, until `close` has emitted
    /// its final signals.
    stop: CancellationToken,
    /// Private token that tells every extension's task to stop delivering
    /// at once, cutting short the call it is waiting on; see
    /// [`SIGNAL_DRAIN_LIMIT`].
    give_up: CancellationToken,
    /// Shared context, needed in `stop` to reach the extensions.
    context: Arc<CrawlContext>,
}

/// One extension's long-lived delivery task ([`listen`]), and how many
/// signals are queued for it or being delivered.
struct Listener {
    /// Its task, ending once its queue is closed and empty, or at once
    /// when given up on.
    handle: JoinHandle<()>,
    /// Signals handed to it and not yet delivered, the one in progress
    /// among them: what it missed if it is left behind.
    pending: Arc<std::sync::atomic::AtomicU64>,
}

/// How long [`run`] waits, once the crawl has closed, for the extensions to be
/// given the signals still queued for them: five seconds.
///
/// # Why there is a limit
///
/// Signals are delivered on a task of their own so that a slow extension
/// never delays the crawl, and while the crawl runs it does not. Its end used
/// to be the exception: after closing, `run` waited for every queued signal,
/// up to `signal_buffer` of them, to reach every extension, with no limit.
/// Measured: an extension taking 20 ms per signal on a 151-page crawl, whose
/// report said 47 ms, held `run` for 13 seconds, and one that never returned
/// from `EngineStopped` kept `run` from ever returning, with nothing left for
/// a cancel to stop. `gns` then printed no report, and a second Ctrl-C ended
/// a crawl that had finished with exit status 130.
///
/// # What happens when it gives up
///
/// <!-- checked-by: the_stated_signal_order_is_the_order_a_crawl_emits -->
/// Each extension's call in progress is cancelled: its future is dropped at
/// its next `.await`, and it is given none of the signals still queued for
/// it. An extension that blocked its thread (a `std` mutex, `thread::sleep`,
/// a synchronous write) cannot be cancelled: its task is left behind, still
/// holding its thread, and `run` returns all the same. How many signals did
/// not reach an extension, summed over the extensions, is added to the
/// `engine/signals_undelivered` statistic and logged as a warning, and every
/// extension is still closed.
/// Nothing the crawl produced is lost: the exporters and the scheduler closed
/// before this wait began, and the statistics, the report and the close
/// reason are already final. What an extension loses is the tail of its own
/// view of the crawl, possibly including `SpiderClosed` and `EngineStopped`.
///
/// Cancelling the token from [`Crawler::cancellation_token`] while `run` waits
/// here gives up at once, the same way. A crawl already cancelled when it
/// closed, by Ctrl-C say, still waits up to this long, so that its extensions
/// can be told how it ended.
///
/// [`Crawler::cancellation_token`]: crate::crawler::Crawler::cancellation_token
pub const SIGNAL_DRAIN_LIMIT: Duration = Duration::from_secs(5);

/// How long [`run`] waits for each extension's `close`: five seconds.
///
/// `close` runs after the signals, and waiting for it without a limit would
/// let one hung extension keep `run` from returning, just as a hung
/// `on_signal` did before [`SIGNAL_DRAIN_LIMIT`].
///
/// # What happens when it gives up
///
/// That `close` is cancelled, dropped at its next `.await`, a warning names
/// the extension, and the next extension is closed. Whatever the extension
/// would have released or written in the rest of its `close` is not. A
/// cancel does not cut this wait short: `close` is the one place an extension
/// releases what it holds, a listening socket or a file, and the limit
/// already bounds it.
pub const EXTENSION_CLOSE_LIMIT: Duration = Duration::from_secs(5);

/// Counter for signals not given to every extension because `run` stopped
/// waiting for them; see [`SIGNAL_DRAIN_LIMIT`].
pub const SIGNALS_UNDELIVERED: &str = "engine/signals_undelivered";

/// The statistic counting the signals the extensions missed because the
/// delivery fell behind (`signal_buffer`): the bus overran its reader, or
/// an extension's own queue was full. It counts signals, not what they
/// carry: one `RequestsScheduled` carries every URL a page offered, so a
/// listener counting URLs from signals under-counted by at least this
/// much, and by as many URLs as the missed signals carried.
pub const SIGNALS_LAGGED: &str = "engine/signals_lagged";

impl Dispatcher {
    /// Signals the task to drain and exit, waits for it for no longer than
    /// [`SIGNAL_DRAIN_LIMIT`], then closes the extensions.
    ///
    /// `owner` is the token the crawl's owner holds. A cancel made on it
    /// before this wait began is what ended the crawl, and its extensions
    /// still need the signals that say so; one made during the wait asks for
    /// the wait to end.
    ///
    /// Takes `self` by value because a stopped dispatcher must not be used
    /// again; the compiler enforces that by consuming it here.
    ///
    /// `entries` has one [`Entry`] per extension, in order: an extension is
    /// closed only if its `open` was entered.
    async fn stop(self, owner: &CancellationToken, entries: &[Entry]) {
        let Self {
            handle,
            stop,
            give_up,
            context,
        } = self;
        stop.cancel();
        let armed = !owner.is_cancelled();
        // The reading task never waits on an extension: it hands out what
        // is queued and closes the queues at once.
        let listeners = match handle.await {
            Ok(listeners) => listeners,
            Err(err) => {
                error!(error = %shown(&err), "signal dispatcher failed");
                Vec::new()
            }
        };
        let pending: Vec<_> = listeners
            .iter()
            .map(|listener| Arc::clone(&listener.pending))
            .collect();
        let all = futures::future::join_all(listeners.into_iter().map(|listener| listener.handle));
        tokio::pin!(all);
        let drained = tokio::select! {
            biased;
            _ = &mut all => true,
            () = tokio::time::sleep(SIGNAL_DRAIN_LIMIT) => false,
            () = owner.cancelled(), if armed => false,
        };
        if !drained {
            give_up.cancel();
            // A task at an `.await` ends at once on `give_up`; one that
            // blocks its thread does not, and is left behind, not waited
            // for: dropping its handle detaches it.
            let _ = tokio::time::timeout(LEFT_BEHIND_GRACE, &mut all).await;
        }
        // What each task had not delivered when it ended or was left
        // behind.
        let undelivered: u64 = pending
            .iter()
            .map(|pending| pending.load(Ordering::Relaxed))
            .fold(0, u64::saturating_add);
        if undelivered > 0 {
            warn!(
                undelivered,
                limit = ?SIGNAL_DRAIN_LIMIT,
                cancelled = owner.is_cancelled() && armed,
                "stopped waiting for extensions after the crawl closed; this many signals \
                 were not given to every extension"
            );
            context.stats.add(
                SIGNALS_UNDELIVERED,
                i64::try_from(undelivered).unwrap_or(i64::MAX),
            );
        }
        for (extension, entry) in context.extensions.iter().zip(entries) {
            if entry.entered() {
                close_extension(&context, extension).await;
            }
        }
    }
}

/// How long the stop waits, once it has given up, for the extensions'
/// tasks to end: each one at an `.await` ends at once; one that blocks
/// its thread is left behind after this.
const LEFT_BEHIND_GRACE: Duration = Duration::from_millis(100);

/// Closes one extension, waiting no longer than [`EXTENSION_CLOSE_LIMIT`].
///
/// The close runs in a task of its own, as each delivery does, so that it
/// can be cut short and so that a panic in it costs that extension alone:
/// awaited inline, a panicking `close` unwound `run` itself.
async fn close_extension(context: &CrawlContext, extension: &Arc<dyn Extension>) {
    let name = extension.name();
    let owned = Arc::clone(extension);
    // `task` aborts the close when the limit passes and `supervised` stops
    // waiting for it.
    let closing = supervised(
        &context.stats,
        Hook::new("Extension::close", name).counted_in(Panics::Extension),
        Watch::Limit(EXTENSION_CLOSE_LIMIT, None),
        task(async move { owned.close().await }),
    )
    .await;
    match closing {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(err))) => {
            warn!(extension = name, error = %shown(&err), "extension close failed");
        }
        // Counted in `extension/panics` by `supervised`.
        Ok(Err(panicked)) => {
            error!(extension = name, error = %shown(&panicked), "extension panicked while closing");
        }
        // `supervised` has logged it, naming the extension; the crawl ends
        // without waiting for it.
        Err(_gave_up) => {}
    }
}

/// Spawns the signal delivery task and returns its handle.
///
/// Must be called before the first `emit`, because a broadcast receiver only
/// sees messages sent after it subscribed.
///
/// The task delivers nothing until `entries.answered` is cancelled, and then
/// only to the extensions whose entry is marked opened, each on a task of
/// its own ([`listen`]); see [`Entries`].
fn spawn_dispatcher(context: &Arc<CrawlContext>, entries: &Entries) -> Dispatcher {
    let stop = CancellationToken::new();
    let give_up = CancellationToken::new();
    let mut receiver = context.signals.subscribe();
    // The task needs its own owned handles: `tokio::spawn` requires a
    // `'static` future, so nothing borrowed from this function's arguments
    // may be captured. Every clone is cheap (a reference-count bump).
    let task_context = Arc::clone(context);
    let task_stop = stop.clone();
    let task_give_up = give_up.clone();
    let answered = entries.answered.clone();
    let extensions = entries.extensions.clone();
    let handle = tokio::spawn(async move {
        // `open` settles this before it returns, however opening ends, and
        // the engine stops the task only after `open` has returned, so the
        // stop arm is only a guard: with no answer, no extension opened.
        tokio::select! {
            biased;
            () = answered.cancelled() => {}
            () = task_stop.cancelled() => {}
        }
        // Read once: the engine marks an entry only before `answered`.
        // Each opened extension's queue holds as many signals as the bus.
        let capacity = task_context.settings.signal_buffer.max(1);
        let mut feeds: Vec<Feed> = Vec::new();
        let mut listeners: Vec<Listener> = Vec::new();
        let opened: Vec<bool> = extensions.iter().map(Entry::opened).collect();
        for (extension, _) in task_context
            .extensions
            .iter()
            .zip(&opened)
            .filter(|(_, opened)| **opened)
        {
            let (sender, queue) = tokio::sync::mpsc::channel(capacity);
            let pending = Arc::new(std::sync::atomic::AtomicU64::new(0));
            listeners.push(Listener {
                handle: tokio::spawn(listen(
                    Arc::clone(&task_context),
                    Arc::clone(extension),
                    queue,
                    Arc::clone(&pending),
                    task_give_up.clone(),
                )),
                pending: Arc::clone(&pending),
            });
            feeds.push(Feed {
                name: extension.name().to_owned(),
                sender,
                pending,
                overran: false,
            });
        }
        loop {
            // `biased;` with the receiver first: a pending signal is
            // handed out before the stop token is honoured, so stop only
            // wins once the channel is momentarily empty.
            let signal = tokio::select! {
                biased;
                next = receiver.recv() => next,
                () = task_stop.cancelled() => break,
            };
            match signal {
                Ok(signal) => hand_out(&task_context, &mut feeds, &signal),
                // The bus has a fixed buffer; if this task falls behind
                // the oldest signals are overwritten and `recv` reports how
                // many were skipped. The crawl continues; the loss is
                // counted so operators can raise `signal_buffer`.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                    warn!(
                        missed,
                        "signal dispatcher lagged; extensions missed signals"
                    );
                    task_context.stats.add(
                        SIGNALS_LAGGED,
                        // `missed` is `u64`; `try_from` fails only if it does
                        // not fit in an `i64`, in which case saturate.
                        i64::try_from(missed).unwrap_or(i64::MAX),
                    );
                }
                // Every sender was dropped, so no more signals can arrive.
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
        // After stop is requested, hand out whatever is already queued
        // without waiting, so the `SpiderClosed` and `EngineStopped`
        // signals emitted by `close` still reach the extensions. `try_recv`
        // returns `Err` as soon as the buffer is empty.
        while let Ok(signal) = receiver.try_recv() {
            hand_out(&task_context, &mut feeds, &signal);
        }
        // Dropping the senders closes each queue: each extension's task
        // ends once it has delivered what it holds.
        drop(feeds);
        listeners
    });
    Dispatcher {
        handle,
        stop,
        give_up,
        context: Arc::clone(context),
    }
}

/// The delivery task's end of one opened extension's queue.
struct Feed {
    /// The extension's name, for the warning when its queue overruns.
    name: String,
    /// Its queue.
    sender: tokio::sync::mpsc::Sender<Arc<Signal>>,
    /// Signals handed to it and not yet delivered ([`Listener::pending`]).
    pending: Arc<std::sync::atomic::AtomicU64>,
    /// Whether its queue has overrun, said once.
    overran: bool,
}

/// Hands `signal` to every opened extension's queue, never waiting: an
/// extension whose queue is full (it is behind by `signal_buffer` signals)
/// misses it, counted in [`SIGNALS_LAGGED`], and the others are not held up
/// by it.
fn hand_out(context: &CrawlContext, feeds: &mut [Feed], signal: &Arc<Signal>) {
    for feed in feeds {
        feed.pending.fetch_add(1, Ordering::Relaxed);
        if feed.sender.try_send(Arc::clone(signal)).is_err() {
            feed.pending.fetch_sub(1, Ordering::Relaxed);
            context.stats.add(SIGNALS_LAGGED, 1);
            if !feed.overran {
                feed.overran = true;
                warn!(
                    extension = feed.name,
                    "an extension fell behind its signals; it misses those its queue cannot hold"
                );
            }
        }
    }
}

/// One extension's long-lived delivery task: gives it each signal of its
/// queue in turn, until the queue is closed and empty, or until `give_up`
/// is cancelled, which cuts short the call in progress. `pending` counts
/// down as each signal is delivered; what it holds when the task ends is
/// what the extension missed.
///
/// An extension error is logged and the next signal still delivered; a
/// panic costs that call alone (`supervised`). Every extension has a task
/// of its own, so one that blocks its thread holds up no other, and the
/// stop leaves it behind ([`Dispatcher::stop`]).
async fn listen(
    context: Arc<CrawlContext>,
    extension: Arc<dyn Extension>,
    mut queue: tokio::sync::mpsc::Receiver<Arc<Signal>>,
    pending: Arc<std::sync::atomic::AtomicU64>,
    give_up: CancellationToken,
) {
    let name = extension.name().to_owned();
    loop {
        let signal = tokio::select! {
            biased;
            () = give_up.cancelled() => return,
            next = queue.recv() => match next {
                Some(signal) => signal,
                None => return,
            },
        };
        let delivered = supervised(
            &context.stats,
            Hook::new("Extension::on_signal", &name).counted_in(Panics::Extension),
            Watch::Deadline(&give_up, SIGNAL_DRAIN_LIMIT),
            extension.on_signal(&signal),
        )
        .await;
        let Ok(delivered) = delivered else {
            return;
        };
        pending.fetch_sub(1, Ordering::Relaxed);
        match delivered {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                warn!(extension = name, error = %shown(&err), "extension failed on signal");
            }
            // Counted in `extension/panics` by `supervised`.
            Err(panicked) => {
                error!(extension = name, error = %shown(&panicked), "extension panicked; others keep their signals");
            }
        }
    }
}
