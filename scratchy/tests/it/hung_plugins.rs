//! Plug-ins that never return and plug-ins that panic, checked against how
//! `Crawler::run` comes back; and the engine's source, checked for a call into
//! a plug-in that nothing stops waiting for or catches the panic of.
//!
//! # Why this file exists
//!
//! The engine awaited plug-ins directly. Only the download, the spider's idle
//! hook and extensions were raced against a cancel or a limit, so one plug-in
//! that never returned from any other hook kept `run` from returning. After
//! the crawl's owner cancelled, a hang in an exporter's `open` or `close`, a
//! pipeline's `close` or `Spider::closed` had still not returned an hour later
//! on paused time, and one in `Spider::parse` or a pipeline's `process_item`
//! ten seconds later. `gns` did nothing on the first Ctrl-C, and the second
//! exited without a report, taking the exporters' buffers with it.
//!
//! Every call into a plug-in now goes through one routine, `supervised` in
//! `engine.rs`, which races it against whatever ends that phase's wait. The
//! first test hangs every hook in turn, with the owner cancelling and without,
//! and holds `run` to the bound documented for that hook. The third reads
//! `engine.rs` and fails on a call to a plug-in hook anywhere but inside a
//! call to `supervised`, so a new call cannot bring the hang back. A call is a
//! method call or a call through the trait's path
//! (`Extension::on_signal(extension, signal)`), which a scan for method calls
//! alone missed. The fourth reads every other file of every workspace member's
//! `src` and fails on a hook called anywhere but inside a plug-in, a chain or
//! a set, whose calls the engine already supervises, unless a row says why.
//!
//! The routine also catches the call's panic. It used to be protected only
//! where a call happened to run in a task of its own, and a panic in
//! `Spider::idle` or in a call to the scheduler unwound `run`: nothing was
//! closed, and a file feed lost every item it had counted as scraped. The
//! second test panics in every hook in turn and holds the crawl to what
//! `engine::run` documents that panic becomes: the report comes back with its
//! close reason, every exporter is closed after the items it took, the file
//! feed holds every item exported before the panic, and the panic is counted
//! once. The last test reads `engine.rs` for what would let a panic through:
//! the catch missing from the routine, a task's handle polled outside it, or
//! a caught panic resumed anywhere but before a page's first export.
//!
//! The hooks the scans look for are read from their definitions: every `fn`
//! of the plug-in traits, and of the chains and sets the engine calls them
//! through, `async` or not, since a call that cannot hang can still panic. A
//! method added to one of them is covered without touching this file.
//!
//! What a call is made on is read too. A list of names exempted everywhere
//! once held `len` and `is_empty`, for the engine's vectors, and so hid every
//! call to `Scheduler::len`, which a persistent scheduler answers from its
//! database. Now only a name no plug-in trait has may be exempted everywhere,
//! and a test fails on any other; a name a trait shares with collections is
//! a hook call on a plug-in and not on a vector; and a call on a plug-in that
//! need not be supervised is excused for one function and one receiver, never
//! for its name.
//!
//! # Why paused time works here
//!
//! The crawl downloads nothing over a network: `Canned` answers every request
//! at once. With only timers left to wait on, tokio's paused clock jumps to
//! the next one, so a limit of a minute is reached at once and measured
//! exactly, and "not returned an hour later" costs no real time. The panic
//! table waits for no limit and writes a real file, so it runs on real time.

use crate::source;
use crate::wait::within;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{anyhow, ensure};
use bytes::Bytes;
use scratchy::context::CrawlContext;
use scratchy::engine::{
    EXTENSION_CLOSE_LIMIT, PLUGIN_CALL_LIMIT, SIGNAL_DRAIN_LIMIT, WORKER_DRAIN_LIMIT,
};
use scratchy::export::{Durability, FeedExporter, JsonLinesFormat};
use scratchy::prelude::*;
use scratchy::scheduler::{Disposition, MemoryScheduler};
use scratchy::stats::StatValue;
use tokio::sync::Notify;
use tokio::time::Instant;

use source::{
    Holding, NotScanned, Source, Token, enclosing_function, end_of_item, find_source, is_at,
    render, sources, workspace_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Every hook the engine calls, as the place a plug-in hangs or panics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    /// `Extension::open`.
    ExtensionOpen,
    /// `Scheduler::open`.
    SchedulerOpen,
    /// `ItemPipeline::open`.
    PipelineOpen,
    /// `Exporter::open`.
    ExporterOpen,
    /// `Exporter::abandon`, which the engine calls because `Spider::opened`
    /// fails in this row. Not `async`: it can panic, not hang.
    ExporterAbandon,
    /// `Spider::opened`.
    SpiderOpened,
    /// `Spider::start_requests`. Not `async` either.
    SpiderStartRequests,
    /// `SpiderMiddleware::process_start_requests`, over the start requests.
    StartRequests,
    /// `Scheduler::enqueue`, for the second page.
    SchedulerEnqueue,
    /// `Scheduler::next`, handing out the second page.
    SchedulerNext,
    /// `Scheduler::ack`, for the first page.
    SchedulerAck,
    /// `Scheduler::unhandled`, for the second page, which the spider refuses.
    SchedulerUnhandled,
    /// `Exporter::flush`, after the first page's item.
    ExporterFlush,
    /// `DownloaderMiddleware::process_request`, downloading the second page.
    Download,
    /// `SpiderMiddleware::process_input`, for the second page.
    ProcessInput,
    /// `Spider::parse`, of the second page.
    Parse,
    /// `SpiderMiddleware::process_output`, for the second page.
    ProcessOutput,
    /// `ItemPipeline::process_item`, for the second page's item.
    PipelineItem,
    /// `Exporter::export`, of the second page's item.
    ExporterExport,
    /// `Spider::idle`, once both pages are done.
    Idle,
    /// `Exporter::close`.
    ExporterClose,
    /// `ItemPipeline::close`.
    PipelineClose,
    /// `Scheduler::close`.
    SchedulerClose,
    /// `Spider::closed`.
    SpiderClosed,
    /// `Extension::on_signal`, given `EngineStopped`.
    ExtensionSignal,
    /// `Extension::close`.
    ExtensionClose,
}

/// Every row of the table.
const EVERY: [Where; 26] = [
    Where::ExtensionOpen,
    Where::SchedulerOpen,
    Where::PipelineOpen,
    Where::ExporterOpen,
    Where::ExporterAbandon,
    Where::SpiderOpened,
    Where::SpiderStartRequests,
    Where::StartRequests,
    Where::SchedulerEnqueue,
    Where::SchedulerNext,
    Where::SchedulerAck,
    Where::SchedulerUnhandled,
    Where::ExporterFlush,
    Where::Download,
    Where::ProcessInput,
    Where::Parse,
    Where::ProcessOutput,
    Where::PipelineItem,
    Where::ExporterExport,
    Where::Idle,
    Where::ExporterClose,
    Where::PipelineClose,
    Where::SchedulerClose,
    Where::SpiderClosed,
    Where::ExtensionSignal,
    Where::ExtensionClose,
];

/// Every statistic a plug-in's panic is counted in.
const PANIC_COUNTERS: [&str; 4] = [
    "engine/hook_panics",
    "pipeline/panics",
    "exporter/panics",
    "extension/panics",
];

/// What the engine documents as ending the wait for a hook; see
/// `engine::run` and the limits it names.
#[derive(Clone, Copy, Debug)]
enum Ends {
    /// A cancel ends it at once, and nothing else does.
    AtCancel,
    /// A cancel ends it once `WORKER_DRAIN_LIMIT` has passed, and nothing
    /// else does.
    AfterDrain,
    /// This limit ends it, whether or not the crawl was cancelled.
    Within(Duration),
}

impl Where {
    /// Whether the hook is `async`, and so can hang at all.
    fn can_hang(self) -> bool {
        !matches!(self, Self::ExporterAbandon | Self::SpiderStartRequests)
    }

    /// What ends the wait for this hook.
    fn ends(self) -> Ends {
        match self {
            // The two that are not `async` return at their first poll; they
            // are listed with the phase they run in.
            Self::ExtensionOpen
            | Self::SchedulerOpen
            | Self::PipelineOpen
            | Self::ExporterOpen
            | Self::ExporterAbandon
            | Self::SpiderOpened
            | Self::SpiderStartRequests
            | Self::StartRequests
            | Self::Download
            | Self::Idle => Ends::AtCancel,
            Self::ProcessInput
            | Self::Parse
            | Self::ProcessOutput
            | Self::PipelineItem
            | Self::ExporterExport => Ends::AfterDrain,
            Self::SchedulerEnqueue
            | Self::SchedulerNext
            | Self::SchedulerAck
            | Self::SchedulerUnhandled
            | Self::ExporterFlush
            | Self::ExporterClose
            | Self::PipelineClose
            | Self::SchedulerClose
            | Self::SpiderClosed => Ends::Within(PLUGIN_CALL_LIMIT),
            Self::ExtensionSignal => Ends::Within(SIGNAL_DRAIN_LIMIT),
            Self::ExtensionClose => Ends::Within(EXTENSION_CLOSE_LIMIT),
        }
    }

    /// Whether this hook opens the crawl, before anything is fetched.
    fn opens(self) -> bool {
        matches!(
            self,
            Self::ExtensionOpen
                | Self::SchedulerOpen
                | Self::PipelineOpen
                | Self::ExporterOpen
                | Self::ExporterAbandon
                | Self::SpiderOpened
                | Self::SpiderStartRequests
                | Self::StartRequests
        )
    }

    /// Whether the second page, which the hook hangs on, goes back to the
    /// queue when the engine stops waiting.
    fn hands_back(self) -> bool {
        matches!(
            self,
            Self::Download
                | Self::ProcessInput
                | Self::Parse
                | Self::ProcessOutput
                | Self::PipelineItem
                | Self::ExporterExport
        )
    }

    /// How the report says the crawl ended, as the start of its reason.
    ///
    /// A hook only a cancel ends is always cancelled in the end, since the
    /// row without a cancel cancels once it has shown nothing else ends it.
    fn reason(self, cancelled: bool) -> &'static str {
        match (self.ends(), self) {
            (Ends::AtCancel | Ends::AfterDrain, _) => "cancelled",
            // The scheduler not answering is the scheduler failing; the spider
            // refusing a page fails the crawl however `unhandled` went; and a
            // close that did not finish is a close that failed.
            (
                _,
                Self::SchedulerEnqueue
                | Self::SchedulerNext
                | Self::SchedulerUnhandled
                | Self::ExporterClose
                | Self::PipelineClose
                | Self::SchedulerClose,
            ) => "error",
            // Both happen once the reason is final.
            (_, Self::SpiderClosed | Self::ExtensionSignal | Self::ExtensionClose) => "finished",
            // An ack or a flush not answered holds the page, and the crawl
            // goes on.
            _ if cancelled => "cancelled",
            _ => "finished",
        }
    }

    /// How the report says the crawl ended when this hook panics, as the
    /// start of its reason; see "When a plug-in panics" on `engine::run`.
    fn reason_after_panic(self) -> &'static str {
        match self {
            // The open fails; in the abandon row it failed already.
            Self::ExtensionOpen
            | Self::SchedulerOpen
            | Self::PipelineOpen
            | Self::ExporterOpen
            | Self::ExporterAbandon
            | Self::SpiderOpened
            | Self::SpiderStartRequests
            | Self::StartRequests
            // The scheduler failing ends the crawl, and the spider refusing a
            // page fails it however `unhandled` went.
            | Self::SchedulerEnqueue
            | Self::SchedulerNext
            | Self::SchedulerUnhandled
            // The worker fails before its page's first export, twice, and the
            // page is abandoned.
            | Self::Download
            | Self::ProcessInput
            | Self::Parse
            | Self::ProcessOutput
            // A bug in the spider, where an `Err` would only be logged.
            | Self::Idle
            // A close that panics is a close that failed.
            | Self::ExporterClose
            | Self::PipelineClose
            | Self::SchedulerClose => "error",
            // An ack or a flush that fails holds the page; a pipeline or an
            // exporter costs one item; the last three happen once the reason
            // is final.
            Self::SchedulerAck
            | Self::ExporterFlush
            | Self::PipelineItem
            | Self::ExporterExport
            | Self::SpiderClosed
            | Self::ExtensionSignal
            | Self::ExtensionClose => "finished",
        }
    }

    /// The page of every item the file feed holds once the crawl has closed,
    /// in order: every item exported before the hook panicked, and every one
    /// the crawl went on to export after it.
    fn pages_in_feed(self) -> &'static [&'static str] {
        match self {
            // Nothing was fetched.
            Self::ExtensionOpen
            | Self::SchedulerOpen
            | Self::PipelineOpen
            | Self::ExporterOpen
            | Self::ExporterAbandon
            | Self::SpiderOpened
            | Self::SpiderStartRequests
            | Self::StartRequests => &[],
            // The crawl ended, or the second page's item was lost, after the
            // first page's item was exported.
            Self::SchedulerEnqueue
            | Self::SchedulerNext
            | Self::SchedulerUnhandled
            | Self::Download
            | Self::ProcessInput
            | Self::Parse
            | Self::ProcessOutput
            | Self::PipelineItem => &["/"],
            Self::SchedulerAck
            | Self::ExporterFlush
            | Self::ExporterExport
            | Self::Idle
            | Self::ExporterClose
            | Self::PipelineClose
            | Self::SchedulerClose
            | Self::SpiderClosed
            | Self::ExtensionSignal
            | Self::ExtensionClose => &["/", HUNG_PAGE],
        }
    }

    /// The one statistic a panic in this hook is counted in.
    fn panic_counter(self) -> &'static str {
        match self {
            Self::PipelineItem => "pipeline/panics",
            // The exporter set contains an exporter's panic and reports it.
            Self::ExporterExport | Self::ExporterFlush => "exporter/panics",
            Self::ExtensionSignal | Self::ExtensionClose => "extension/panics",
            Self::ExtensionOpen
            | Self::SchedulerOpen
            | Self::PipelineOpen
            | Self::ExporterOpen
            | Self::ExporterAbandon
            | Self::SpiderOpened
            | Self::SpiderStartRequests
            | Self::StartRequests
            | Self::SchedulerEnqueue
            | Self::SchedulerNext
            | Self::SchedulerAck
            | Self::SchedulerUnhandled
            | Self::Download
            | Self::ProcessInput
            | Self::Parse
            | Self::ProcessOutput
            | Self::Idle
            | Self::ExporterClose
            | Self::PipelineClose
            | Self::SchedulerClose
            | Self::SpiderClosed => "engine/hook_panics",
        }
    }
}

/// Where the crawl starts.
const START: &str = "http://hung.test/";

/// The second page, which the hooks that concern a page hang or panic on.
const HUNG_PAGE: &str = "/hang";

/// The longest any wait in this file lasts, on paused time.
const AN_HOUR: Duration = Duration::from_hours(1);

/// How long the panic table waits for one crawl, on real time: far longer
/// than a crawl of two pages that waits for no limit takes.
const A_MINUTE: Duration = Duration::from_mins(1);

/// What the hook `Fault` names does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// Never returns.
    Hang,
    /// Panics.
    Panic,
}

/// Where a plug-in misbehaves, how, and how it says so.
struct Fault {
    /// The one hook that misbehaves.
    at: Where,
    /// What it does there.
    how: How,
    /// Told when the hook starts to hang. `notify_one` keeps a permit when
    /// nobody waits yet, so the test hears of it whenever it starts waiting.
    hanging: Notify,
}

impl Fault {
    /// Never returns, or panics, when `here` is the hook that misbehaves.
    async fn maybe(&self, here: Where) {
        if self.at == here {
            match self.how {
                How::Hang => {
                    self.hanging.notify_one();
                    std::future::pending::<()>().await;
                }
                How::Panic => panic!("a panic this test plants in {here:?}"),
            }
        }
    }

    /// Panics when `here`, a hook that is not `async`, is the one that
    /// panics.
    fn maybe_now(&self, here: Where) {
        assert!(
            self.at != here || self.how != How::Panic,
            "a panic this test plants in {here:?}"
        );
    }

    /// Misbehaves when `here` is the hook that does and `path` is the page it
    /// does so on.
    async fn maybe_on(&self, here: Where, path: &str) {
        if path == HUNG_PAGE {
            self.maybe(here).await;
        }
    }
}

/// Every plug-in of the crawl but the scheduler and the recording exporters,
/// misbehaving where `Fault` says.
///
/// The spider yields one item per page, and the first page links to the
/// second.
struct Plug(Arc<Fault>);

/// The page an item came from.
fn page_of(item: &Item) -> String {
    item.get("page")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[async_trait]
impl Spider for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        self.0.maybe_now(Where::SpiderStartRequests);
        Ok(vec![Request::get(START)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        let path = response.url.path().to_owned();
        self.0.maybe_on(Where::Parse, &path).await;
        if path == HUNG_PAGE && self.0.at == Where::SchedulerUnhandled {
            return Err(Error::Unhandled("no code for this page".to_owned()));
        }
        let mut outputs = vec![Output::item(&serde_json::json!({ "page": path }))?];
        if path == "/" {
            outputs.push(Output::Request(response.follow(HUNG_PAGE)?));
        }
        Ok(outputs)
    }

    async fn idle(&self) -> Result<Vec<Request>> {
        self.0.maybe(Where::Idle).await;
        Ok(Vec::new())
    }

    async fn opened(&self) -> Result<()> {
        self.0.maybe(Where::SpiderOpened).await;
        if self.0.at == Where::ExporterAbandon {
            // The open failing is what has the exporters told the crawl never
            // started.
            return Err(Error::other("the spider could not open"));
        }
        Ok(())
    }

    async fn closed(&self, _reason: &CloseReason) -> Result<()> {
        self.0.maybe(Where::SpiderClosed).await;
        Ok(())
    }
}

#[async_trait]
impl DownloaderMiddleware for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        let path = request.url.path().to_owned();
        self.0.maybe_on(Where::Download, &path).await;
        Ok(RequestFlow::Continue(request))
    }
}

#[async_trait]
impl SpiderMiddleware for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    async fn process_input(&self, response: Response, _spider: &dyn Spider) -> Result<Response> {
        self.0
            .maybe_on(Where::ProcessInput, response.url.path())
            .await;
        Ok(response)
    }

    async fn process_output(
        &self,
        response: &Response,
        outputs: Vec<Output>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        self.0
            .maybe_on(Where::ProcessOutput, response.url.path())
            .await;
        Ok(outputs)
    }

    async fn process_start_requests(
        &self,
        requests: Vec<Request>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Request>> {
        self.0.maybe(Where::StartRequests).await;
        Ok(requests)
    }
}

#[async_trait]
impl ItemPipeline for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        self.0.maybe(Where::PipelineOpen).await;
        Ok(())
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.0.maybe(Where::PipelineClose).await;
        Ok(())
    }

    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        self.0.maybe_on(Where::PipelineItem, &page_of(&item)).await;
        Ok(PipelineFlow::Continue(item))
    }
}

#[async_trait]
impl Exporter for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        self.0.maybe(Where::ExporterOpen).await;
        Ok(())
    }

    fn abandon(&self) {
        self.0.maybe_now(Where::ExporterAbandon);
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        self.0.maybe(Where::ExporterClose).await;
        Ok(())
    }

    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        self.0.maybe(Where::ExporterFlush).await;
        Ok(Durability::Durable)
    }

    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        self.0.maybe_on(Where::ExporterExport, &page_of(item)).await;
        Ok(ExportFlow::Written)
    }
}

#[async_trait]
impl Extension for Plug {
    fn name(&self) -> &str {
        "hangs"
    }

    async fn open(&self, _context: &CrawlContext) -> Result<()> {
        self.0.maybe(Where::ExtensionOpen).await;
        Ok(())
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        if matches!(signal, Signal::EngineStopped { .. }) {
            self.0.maybe(Where::ExtensionSignal).await;
        }
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        self.0.maybe(Where::ExtensionClose).await;
        Ok(())
    }
}

/// A queue that says it persists, over one that does not, misbehaving where
/// `Fault` says and recording every page offered to it.
///
/// Persisting is what makes the engine flush the exporters before it
/// acknowledges a page.
struct Queue {
    /// The queue itself.
    inner: MemoryScheduler,
    /// Where to misbehave.
    fault: Arc<Fault>,
    /// The path of every request offered to `enqueue`, in order.
    offered: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Scheduler for Queue {
    async fn open(&self) -> Result<()> {
        self.fault.maybe(Where::SchedulerOpen).await;
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        self.fault.maybe(Where::SchedulerClose).await;
        Ok(())
    }

    async fn enqueue(&self, request: Request) -> Result<bool> {
        let path = request.url.path().to_owned();
        self.offered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.clone());
        self.fault.maybe_on(Where::SchedulerEnqueue, &path).await;
        self.inner.enqueue(request).await
    }

    async fn next(&self) -> Result<Option<Request>> {
        let next = self.inner.next().await?;
        if let Some(request) = &next {
            self.fault
                .maybe_on(Where::SchedulerNext, request.url.path())
                .await;
        }
        Ok(next)
    }

    async fn ack(&self, request: &Request) -> Result<()> {
        if request.url.path() == "/" {
            self.fault.maybe(Where::SchedulerAck).await;
        }
        self.inner.ack(request).await
    }

    async fn unhandled(&self, request: &Request) -> Result<Disposition> {
        self.fault
            .maybe_on(Where::SchedulerUnhandled, request.url.path())
            .await;
        self.inner.unhandled(request).await
    }

    async fn len(&self) -> usize {
        self.inner.len().await
    }

    fn persistent(&self) -> bool {
        true
    }
}

/// Adds `event` to `record`.
fn record(record: &Mutex<Vec<String>>, event: String) {
    record
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(event);
}

/// An exporter that records what it was given and when it was closed.
struct Recorder(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Exporter for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }

    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        record(&self.0, format!("export {}", page_of(item)));
        Ok(ExportFlow::Written)
    }

    /// What it records is in the record as `export` answers, so nothing waits.
    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        Ok(Durability::Durable)
    }

    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        record(&self.0, "close".to_owned());
        Ok(())
    }
}

/// The file feed a crawl writing JSON lines uses, recording, as `Recorder`
/// does, what it was given and when it was closed.
struct Feed {
    /// The feed.
    inner: FeedExporter,
    /// What it was given and when it was closed, in order.
    record: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Exporter for Feed {
    fn name(&self) -> &str {
        "feed"
    }

    async fn open(&self, spider: &dyn Spider) -> Result<()> {
        self.inner.open(spider).await
    }

    fn abandon(&self) {
        self.inner.abandon();
    }

    async fn export(&self, item: &Item, spider: &dyn Spider) -> Result<ExportFlow> {
        let exported = self.inner.export(item, spider).await;
        record(&self.record, format!("export {}", page_of(item)));
        exported
    }

    async fn flush(&self, spider: &dyn Spider) -> Result<Durability> {
        self.inner.flush(spider).await
    }

    async fn close(&self, spider: &dyn Spider) -> Result<()> {
        let closed = self.inner.close(spider).await;
        record(&self.record, "close".to_owned());
        closed
    }
}

/// A downloader that answers every request at once, with no network.
struct Canned;

#[async_trait]
impl Downloader for Canned {
    async fn fetch(&self, request: &Request) -> Result<Response> {
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            http::StatusCode::OK,
            http::HeaderMap::new(),
            Bytes::from_static(b"<html><title>page</title></html>"),
        ))
    }
}

/// What one row's crawl left for the checks.
struct Row {
    /// The hook that misbehaves.
    at: Where,
    /// Whether the owner cancelled when the hook started hanging.
    cancelled: bool,
    /// What the recording exporter saw, in order.
    recorded: Arc<Mutex<Vec<String>>>,
    /// Every page offered to the queue, in order.
    offered: Arc<Mutex<Vec<String>>>,
}

impl Row {
    /// A row for the hook at `at`, nothing recorded yet.
    fn new(at: Where, cancelled: bool) -> Self {
        Self {
            at,
            cancelled,
            recorded: Arc::new(Mutex::new(Vec::new())),
            offered: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// How the row is named in a failure.
    fn name(&self) -> String {
        let who = if self.cancelled {
            "the owner cancels as it hangs"
        } else {
            "nobody cancels"
        };
        format!("{:?} ({who})", self.at)
    }
}

/// Builds the crawl for `row`, every plug-in misbehaving where `fault` says,
/// with `feed` among the exporters when it is given.
///
/// One page at a time, so the first page is done with, item exported, before
/// the second one is fetched; and without the default plug-ins, which would
/// add hooks this table does not control.
fn crawl_for(row: &Row, fault: &Arc<Fault>, feed: Option<Feed>) -> Result<Crawler> {
    let plug = || Plug(Arc::clone(fault));
    let mut builder = Crawler::builder(plug())
        .settings(Settings {
            concurrent_requests: 1,
            // A scheduler's silence budget of one call's limit, so the first
            // call given up on ends the crawl: a scheduler that never answers
            // ends it within `PLUGIN_CALL_LIMIT`, as the table says. The
            // default budget asks a hung `next` again for minutes; the tests
            // of `scheduler_silence_limit_secs` are in `crawl.rs`.
            scheduler_silence_limit_secs: PLUGIN_CALL_LIMIT.as_secs(),
            ..Settings::default()
        })
        .without_defaults()
        .downloader(Arc::new(Canned))
        .scheduler(Arc::new(Queue {
            inner: MemoryScheduler::new(),
            fault: Arc::clone(fault),
            offered: Arc::clone(&row.offered),
        }))
        .downloader_middleware(plug())
        .spider_middleware(plug())
        .pipeline(plug())
        // Registered first, so closed last: the misbehaving exporter's close
        // comes before it, and must not keep it from being closed.
        .exporter(Recorder(Arc::clone(&row.recorded)));
    if let Some(feed) = feed {
        builder = builder.exporter(feed);
    }
    builder.exporter(plug()).extension(plug()).build()
}

/// Runs the crawl for `row` until its plug-in hangs, cancels or not, and
/// waits for `run`: the report, and how long `run` took from the moment the
/// documented bound is counted from.
async fn run_row(row: &Row) -> std::result::Result<(CrawlReport, Duration), String> {
    let fault = Arc::new(Fault {
        at: row.at,
        how: How::Hang,
        hanging: Notify::new(),
    });
    let crawler = crawl_for(row, &fault, None).map_err(|err| format!("{}: {err}", row.name()))?;
    let cancel = crawler.cancellation_token();
    let mut run = tokio::spawn(crawler.run());
    if tokio::time::timeout(AN_HOUR, fault.hanging.notified())
        .await
        .is_err()
    {
        run.abort();
        return Err(format!("{}: the crawl never reached the hook", row.name()));
    }
    let hung_at = Instant::now();
    let limited = matches!(row.at.ends(), Ends::Within(_));
    if !row.cancelled && !limited {
        // Nothing but a cancel is documented to end this wait, so nothing else
        // may: a limit here would fail a crawl whose plug-in was working.
        if tokio::time::timeout(AN_HOUR, &mut run).await.is_ok() {
            return Err(format!(
                "{}: run() returned with nobody cancelling, but only a cancel is documented to \
                 end this wait; something gave up on a hook that may have been working",
                row.name()
            ));
        }
    }
    let cancelled_at = Instant::now();
    if row.cancelled || !limited {
        cancel.cancel();
    }
    let from = if limited { hung_at } else { cancelled_at };
    match tokio::time::timeout(AN_HOUR, &mut run).await {
        Ok(Ok(Ok(report))) => Ok((report, from.elapsed())),
        Ok(Ok(Err(err))) => Err(format!("{}: run() failed: {err}", row.name())),
        Ok(Err(err)) => Err(format!("{}: the crawl task failed: {err}", row.name())),
        Err(_) => {
            run.abort();
            Err(format!(
                "{}: run() had not returned an hour after {}",
                row.name(),
                if limited {
                    "the hook started to hang"
                } else {
                    "the owner cancelled"
                }
            ))
        }
    }
}

/// An integer statistic from a report, `0` when the crawl never wrote it.
fn int_stat(report: &CrawlReport, key: &str) -> i64 {
    match report.stats.get(key) {
        Some(StatValue::Int(value)) => *value,
        _ => 0,
    }
}

/// A copy of what `events` holds now.
fn events(events: &Mutex<Vec<String>>) -> Vec<String> {
    events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Everything wrong with how `run` came back for `row`.
fn check_row(row: &Row, report: &CrawlReport, took: Duration) -> Vec<String> {
    let name = row.name();
    let mut problems = Vec::new();
    // The one-second slack is what a paused clock needs and nothing more; the
    // extra second after the drain is the grace a worker gets to answer.
    let (floor, ceiling, counted_from) = match row.at.ends() {
        Ends::AtCancel => (Duration::ZERO, Duration::from_secs(1), "the cancel"),
        Ends::AfterDrain => (
            WORKER_DRAIN_LIMIT,
            WORKER_DRAIN_LIMIT + Duration::from_secs(2),
            "the cancel",
        ),
        // Whether the cancel lands before the engine starts this wait is a
        // race, and before it the whole limit applies; so no floor here.
        Ends::Within(limit) if row.at == Where::ExtensionSignal => (
            Duration::ZERO,
            limit + Duration::from_secs(1),
            "the hook started to hang",
        ),
        Ends::Within(limit) => (
            limit,
            limit + Duration::from_secs(1),
            "the hook started to hang",
        ),
    };
    if took >= ceiling {
        problems.push(format!(
            "{name}: run() returned {took:?} after {counted_from}; the documented bound is \
             {ceiling:?}"
        ));
    }
    if took < floor {
        problems.push(format!(
            "{name}: run() returned {took:?} after {counted_from}, before {floor:?}: the hook was \
             not given the time it is promised"
        ));
    }
    let reason = report.reason.to_string();
    let expected = row.at.reason(row.cancelled);
    if !reason.starts_with(expected) {
        problems.push(format!(
            "{name}: the crawl must be reported as {expected}, not as {reason}"
        ));
    }
    let given_up = int_stat(report, "engine/hooks_given_up");
    let counted = !matches!(row.at.ends(), Ends::AtCancel);
    if counted != (given_up > 0) {
        problems.push(format!(
            "{name}: engine/hooks_given_up is {given_up}; a hook given up on because a limit \
             passed must be counted, and one cut short by the owner's cancel must not"
        ));
    }
    // Stopping a worker is the backstop for one busy where no cancel reaches.
    // A hook the engine waits for properly answers when it is given up on, so
    // a worker stopped here was waiting on a call nothing supervised.
    let stopped = int_stat(report, "engine/workers_stopped");
    if stopped != 0 {
        problems.push(format!(
            "{name}: engine/workers_stopped is {stopped}; the hook did not answer when the engine \
             gave up on it, so the call is not supervised and only stopping the worker ended it"
        ));
    }
    let recorded = events(&row.recorded);
    if recorded.last().map(String::as_str) != Some("close") {
        problems.push(format!(
            "{name}: the exporter that did not hang must be closed after every item it took, \
             whatever another hook did: {recorded:?}"
        ));
    }
    if !row.at.opens() && !recorded.iter().any(|event| event == "export /") {
        problems.push(format!(
            "{name}: the first page's item was exported before the hook hung and must reach the \
             exporter: {recorded:?}"
        ));
    }
    let offered = row
        .offered
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|path| path.as_str() == HUNG_PAGE)
        .count();
    if row.at.hands_back() && offered < 2 {
        problems.push(format!(
            "{name}: the page the engine stopped waiting for must go back to the queue, offered \
             once when found and once when handed back; it was offered {offered} time(s)"
        ));
    }
    problems
}

/// Proves no plug-in that never returns keeps `run` from returning: for every
/// hook the engine calls, with the owner cancelling as the hook hangs and with
/// nobody cancelling, `run` comes back within the bound the engine documents
/// for that hook, and no sooner where a hook is promised time.
///
/// Also that the report says how the crawl ended, that a hook given up on
/// because a limit passed is counted, that the exporter which did not hang is
/// still closed after every item it took, and that a page whose hook was given
/// up on goes back to the queue.
///
/// Measured before: after the owner cancelled, a hang in an exporter's `open`
/// or `close`, a pipeline's `close` or `Spider::closed` had not returned an
/// hour later, and one in `Spider::parse` or a pipeline's `process_item` ten
/// seconds later.
#[tokio::test(start_paused = true)]
async fn a_plug_in_that_never_returns_does_not_keep_run_from_returning() {
    let mut problems = Vec::new();
    for at in EVERY.into_iter().filter(|at| at.can_hang()) {
        for cancelled in [true, false] {
            let row = Row::new(at, cancelled);
            match run_row(&row).await {
                Ok((report, took)) => problems.extend(check_row(&row, &report, took)),
                Err(problem) => problems.push(problem),
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What a crawl whose hook panicked left for the checks.
struct Aftermath {
    /// The report `run` returned.
    report: CrawlReport,
    /// What the recording exporter saw, in order.
    recorded: Vec<String>,
    /// What the file feed was given, and its close, in order.
    fed: Vec<String>,
    /// The page of every item in the feed's file, in the order written.
    pages: Vec<String>,
}

/// Runs the crawl with the hook at `at` panicking, to the end, and answers
/// what it left, or why it left nothing to check.
async fn run_panicking(at: Where) -> std::result::Result<Aftermath, String> {
    let dir = tempfile::tempdir().map_err(|err| format!("{at:?}: {err}"))?;
    let path = dir.path().join("items.jsonl");
    let row = Row::new(at, false);
    let fault = Arc::new(Fault {
        at,
        how: How::Panic,
        hanging: Notify::new(),
    });
    let feed_events = Arc::new(Mutex::new(Vec::new()));
    let feed = Feed {
        inner: FeedExporter::file(JsonLinesFormat::new(), &path),
        record: Arc::clone(&feed_events),
    };
    let crawler = crawl_for(&row, &fault, Some(feed)).map_err(|err| format!("{at:?}: {err}"))?;
    let report = match tokio::time::timeout(A_MINUTE, tokio::spawn(crawler.run())).await {
        Ok(Ok(Ok(report))) => report,
        Ok(Ok(Err(err))) => {
            return Err(format!(
                "{at:?} panics: run() failed instead of closing the crawl with a reason: {err}"
            ));
        }
        Ok(Err(err)) => {
            return Err(format!(
                "{at:?} panics: the panic unwound run() instead of failing that call ({err}), so \
                 nothing after it was closed and no report came back"
            ));
        }
        Err(_) => {
            return Err(format!(
                "{at:?} panics: run() had not returned {A_MINUTE:?} after the crawl started"
            ));
        }
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        // A feed that was never opened wrote no file, and holds nothing.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("{at:?} panics: reading the feed's file: {err}")),
    };
    let pages = text
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|value| value.get("page")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("a line that is not an item of this crawl: {line}"))
        })
        .collect();
    Ok(Aftermath {
        report,
        recorded: events(&row.recorded),
        fed: events(&feed_events),
        pages,
    })
}

/// Everything wrong with how the crawl closed after the hook at `at` panicked.
fn check_panic(at: Where, after: &Aftermath) -> Vec<String> {
    let name = format!("{at:?} panics");
    let mut problems = Vec::new();
    let reason = after.report.reason.to_string();
    let expected = at.reason_after_panic();
    if !reason.starts_with(expected) {
        problems.push(format!(
            "{name}: the crawl must be reported as {expected}, not as {reason}"
        ));
    }
    let counter = at.panic_counter();
    if int_stat(&after.report, counter) < 1 {
        problems.push(format!(
            "{name}: the panic must be counted in {counter}: {:?}",
            after.report.stats
        ));
    }
    for other in PANIC_COUNTERS {
        let elsewhere = int_stat(&after.report, other);
        if other != counter && elsewhere != 0 {
            problems.push(format!(
                "{name}: the panic must be counted once, in {counter}, and {other} is {elsewhere}"
            ));
        }
    }
    for (exporter, events) in [("recorder", &after.recorded), ("file feed", &after.fed)] {
        if events.last().map(String::as_str) != Some("close") {
            problems.push(format!(
                "{name}: the {exporter} must be closed after every item it took, whatever \
                 panicked: {events:?}"
            ));
        }
    }
    let pages = at.pages_in_feed();
    if after.pages != pages {
        problems.push(format!(
            "{name}: the file must hold the items of {pages:?}, every item exported before the \
             panic and none twice; it holds {:?}",
            after.pages
        ));
    }
    problems
}

/// Proves no plug-in that panics keeps the crawl from closing: for every hook
/// the engine calls, a panic there becomes what `engine::run` documents for
/// that hook. The report comes back with the close reason that says so, every
/// exporter is closed after the items it took, the file feed holds every item
/// exported before the panic and none twice, and the panic is counted once,
/// in the statistic for that hook.
///
/// Measured before: a panic in `Spider::idle` unwound `run` after both pages'
/// items were counted as scraped, and the file feed was empty; one in
/// `Scheduler::ack` unwound it with a page still in flight, and no extension
/// was closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plug_in_that_panics_does_not_keep_the_crawl_from_closing() {
    let mut problems = Vec::new();
    for at in EVERY {
        match run_panicking(at).await {
            Ok(after) => problems.extend(check_panic(at, &after)),
            Err(problem) => problems.push(problem),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The file the engine is in, relative to `crawl/src`.
const ENGINE: &str = "engine.rs";

/// The routine every call into a plug-in must be made inside.
const ROUTINE: &str = "supervised";

/// Every plug-in trait, and every chain or set the engine calls plug-ins
/// through: the file it is defined in, relative to `crawl/src`, and the two
/// words its definition starts with.
const PLUGINS: &[(&str, &str, &str)] = &[
    ("spider.rs", "trait", "Spider"),
    ("middleware/spider.rs", "trait", "SpiderMiddleware"),
    ("middleware/spider.rs", "impl", "SpiderMiddlewareChain"),
    ("middleware/downloader.rs", "trait", "DownloaderMiddleware"),
    (
        "middleware/downloader.rs",
        "impl",
        "DownloaderMiddlewareChain",
    ),
    ("downloader/mod.rs", "trait", "Downloader"),
    ("pipeline/mod.rs", "trait", "ItemPipeline"),
    ("pipeline/mod.rs", "impl", "PipelineChain"),
    ("export/mod.rs", "trait", "Exporter"),
    ("export/mod.rs", "impl", "ExporterSet"),
    ("extension.rs", "trait", "Extension"),
    ("scheduler/mod.rs", "trait", "Scheduler"),
];

/// `fn`s of a chain or set that are not looked for anywhere, whatever they are
/// called on, with why: each calls no plug-in code that could hang or panic.
///
/// Only a name no plug-in trait has may be here. A name is dropped from the
/// hooks by itself, not by what it is called on, so a row for a name a trait
/// shares hid every call to that trait's method: `len` here hid
/// `context.scheduler.len().await`, which a persistent scheduler answers from
/// its database. `no_method_of_a_plug_in_trait_is_exempt_by_its_name` fails
/// on such a row, and [`hooks`] does not drop the name meanwhile. A method of
/// a plug-in trait that is not a hook on some receivers is exempt through
/// [`ELSEWHERE`] on what is not a plug-in, and through a row of [`CALLERS`]
/// for its function and receiver on one that is.
const NOT_HOOKS: &[(&str, &str)] = &[
    (
        "open_each",
        "`PipelineChain::open_each` opens nothing itself: it calls the closure it is given per \
         member, and the `open` inside that closure is a hook this scan checks",
    ),
    (
        "close_each",
        "`ExporterSet::close_each` and `PipelineChain::close_each` close nothing themselves: \
         each calls the closure it is given per member, and the `close` inside that closure is \
         a hook this scan checks",
    ),
    (
        "names",
        "the chains' and sets' `names` collect each member's `name`, for the log line that \
         starts a crawl",
    ),
    (
        "push",
        "`ExporterSet::push` adds an exporter while a crawl is built; the engine's `push` calls \
         are on its own vectors",
    ),
    (
        "members",
        "`ExporterSet::members` lends the exporters to the engine and calls none of them",
    ),
    (
        "new",
        "the chains' and sets' constructors make an empty chain or set and call no plug-in; every \
         other `new` is some other type's",
    ),
    (
        "finish",
        "`DownloaderMiddlewareChain::finish` is a private step of the chain's own `download`, \
         callable only inside the chain; every other `.finish()` is a formatter's",
    ),
    (
        "recover",
        "`DownloaderMiddlewareChain::recover` is a private step of the chain's own `download` too",
    ),
];

/// The hook called at `index`, if a call to one is there: a name in `hooks`
/// after a `.` and before a `(`, or after `Kind::` or `<.. as Kind>::` for a
/// trait, chain or set `Kind` in [`PLUGINS`], called or passed as a value.
///
/// The second form is a call through the trait's path, such as
/// `Extension::on_signal(extension, signal)`, which a scan for `.on_signal(`
/// alone does not see.
fn hook_at<'a>(tokens: &'a [Token], index: usize, hooks: &BTreeSet<String>) -> Option<&'a str> {
    let name = tokens[index].word()?;
    if index == 0 || !hooks.contains(name) {
        return None;
    }
    let is_kind = |at: usize| {
        tokens
            .get(at)
            .is_some_and(|token| PLUGINS.iter().any(|(_, _, kind)| token.is(kind)))
    };
    let method = tokens[index - 1].is(".") && is_at(tokens, index + 1, "(");
    let path = index >= 3
        && tokens[index - 1].is(":")
        && tokens[index - 2].is(":")
        && (is_kind(index - 3) || (tokens[index - 3].is(">") && is_kind(index - 4)));
    (method || path).then_some(name)
}

/// Names of a plug-in trait's methods that types which are no plug-in have
/// too, with what has them: a call of one is a hook call when it is made on a
/// plug-in, a chain or a set, and is not looked at when it is made on
/// anything else.
///
/// Every other hook's name is held to supervision whatever it is called on,
/// and a call on what is no plug-in needs a row in [`CALLERS`], as
/// `str::parse` does. These are called on collections far too often for a row
/// each, and exempting them by name alone hid the scheduler's `len`.
const ELSEWHERE: &[(&str, &str)] = &[
    (
        "len",
        "`Scheduler::len` asks the queue, which `SqliteScheduler` does in its database; every \
         vector, `JoinSet` and channel receiver has a `len` too",
    ),
    (
        "is_empty",
        "`Scheduler::is_empty` asks the queue too; every vector and `JoinSet` has an `is_empty`",
    ),
    (
        "name",
        "every plug-in trait's `name`; a cookie, a header, a file and a `tracing` span's metadata \
         have a `name` too",
    ),
];

/// What a call of a hook's name is made on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum On<'a> {
    /// A plug-in, a chain or a set: the field, binding or type through which
    /// the receiver holds it.
    PlugIn(&'a str),
    /// Nothing the scan can tell holds one.
    Other,
}

impl std::fmt::Display for On<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PlugIn(holder) => write!(f, "on the plug-in `{holder}`"),
            Self::Other => f.write_str("on nothing known to hold a plug-in"),
        }
    }
}

/// A call the scans hold to supervision.
struct Call<'a> {
    /// Where the hook's name is.
    index: usize,
    /// The hook's name.
    name: &'a str,
    /// What it is called on.
    on: On<'a>,
}

/// How the scans follow a plug-in through the code: a value of a trait, chain
/// or set in [`PLUGINS`], as `sources` hold one, that a call of a hook in
/// `hooks` consumes, since it answers what the hook returns.
fn plug_in_holding<'a>(sources: &[Source], hooks: &'a BTreeSet<String>) -> Holding<'a> {
    Holding::new(
        PLUGINS.iter().map(|(_, _, name)| *name),
        sources,
        move |tokens, at| hook_at(tokens, at, hooks).is_some(),
    )
}

/// Every call in `tokens` the scans hold to supervision: a hook's name called
/// on a plug-in, a chain or a set, and one not in [`ELSEWHERE`] called on
/// anything.
///
/// What a call is made on is read from the tokens, with no types: its
/// receiver holds a plug-in when it is a path through a trait, chain or set
/// in [`PLUGINS`], or as far as `plug_ins`, from [`plug_in_holding`], follows
/// one through fields, parameters, `self`, bindings and functions answering
/// one; `Holding` in `source/mod.rs` says how.
fn hook_calls<'a>(
    tokens: &'a [Token],
    hooks: &BTreeSet<String>,
    plug_ins: &Holding<'_>,
) -> Vec<Call<'a>> {
    let holders = plug_ins.holders(tokens);
    let mut calls = Vec::new();
    for index in 1..tokens.len() {
        let Some(name) = hook_at(tokens, index, hooks) else {
            continue;
        };
        let on = if tokens[index - 1].is(".") {
            plug_ins
                .receiver(tokens, index - 1, &holders)
                .map_or(On::Other, On::PlugIn)
        } else {
            // `Kind::name` or `<.. as Kind>::name`, which `hook_at` checked.
            let kind = if tokens[index - 3].is(">") {
                index - 4
            } else {
                index - 3
            };
            tokens[kind].word().map_or(On::Other, On::PlugIn)
        };
        if on == On::Other && ELSEWHERE.iter().any(|(shared, _)| *shared == name) {
            continue;
        }
        calls.push(Call { index, name, on });
    }
    calls
}

/// Hooks the engine is known to call. A scan that finds one of them missing
/// is not reading the engine right, or the engine changed and this list must
/// follow.
const CALLED: &[&str] = &[
    "open",
    "close",
    "opened",
    "closed",
    "idle",
    "parse",
    "process_input",
    "process_output",
    "process_start_requests",
    "start_requests",
    "process",
    "export",
    "flush_counted",
    "abandon",
    "enqueue_many",
    "next",
    "ack_outcome",
    "unhandled",
    "on_signal",
    "download",
];

/// Every `fn` name in the definitions [`PLUGINS`] names, `async` or not, with
/// each definition that has it: its name, and `trait` or `impl`.
fn definitions(
    sources: &[Source],
) -> anyhow::Result<BTreeMap<String, Vec<(&'static str, &'static str)>>> {
    let mut defined: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for (file, kind, name) in PLUGINS {
        let source = find_source(sources, file).map_err(anyhow::Error::msg)?;
        let tokens = &source.tokens;
        // `trait Spider:` or `impl ExporterSet {`, and not `impl Spider for`.
        let start = (0..tokens.len())
            .find(|&at| {
                tokens[at].is(kind)
                    && is_at(tokens, at + 1, name)
                    && (is_at(tokens, at + 2, "{") || is_at(tokens, at + 2, ":"))
            })
            .ok_or_else(|| anyhow!("scratchy/src/{file} has no `{kind} {name}` any more"))?;
        let mut found = 0;
        for at in start..end_of_item(tokens, start) {
            if tokens[at].is("fn")
                && let Some(method) = tokens.get(at + 1).and_then(Token::word)
            {
                defined
                    .entry(method.to_owned())
                    .or_default()
                    .push((*name, *kind));
                found += 1;
            }
        }
        ensure!(
            found > 0,
            "`{kind} {name}` in crawl/src/{file} has no `fn`, so this test is not reading it \
             right"
        );
    }
    Ok(defined)
}

/// The name of every hook: every `fn` in the definitions [`PLUGINS`] names,
/// less the names in [`NOT_HOOKS`] that no plug-in trait has.
///
/// A name a trait has stays a hook whatever `NOT_HOOKS` says, so a row that
/// `no_method_of_a_plug_in_trait_is_exempt_by_its_name` fails on hides no call
/// from the scans meanwhile.
fn hooks(sources: &[Source]) -> anyhow::Result<BTreeSet<String>> {
    Ok(definitions(sources)?
        .into_iter()
        .filter(|(name, defined)| {
            defined.iter().any(|(_, kind)| *kind == "trait")
                || !NOT_HOOKS.iter().any(|(exempt, _)| exempt == name)
        })
        .map(|(name, _)| name)
        .collect())
}

/// Proves the scans read what a call is made on: a name in `ELSEWHERE` called
/// on a plug-in is a hook call, whether the plug-in is reached through a
/// field, a binding, a loop, a closure, a parameter's type or a trait's path,
/// and one called on a collection, or on what a hook answered, is not.
///
/// Measured before: `context.scheduler.len().await` added to the engine's
/// idle check passed both scans, since `NOT_HOOKS` dropped `len` whatever it
/// was called on.
#[test]
fn a_call_on_a_plug_in_is_a_hook_call_whatever_other_types_share_its_name() -> anyhow::Result<()> {
    const FIXTURE: &str = r"
        async fn probe(context: &CrawlContext, workers: &JoinSet<()>, held: &[Request]) {
            let _queued = context.scheduler.len().await;
            let _empty = context.exporters.is_empty();
            let queue = Arc::clone(&context.scheduler);
            let _also = queue.is_empty().await;
            for extension in &context.extensions {
                let _label = extension.name();
            }
            context.pipelines.close_each(|pipeline| pipeline.name());
            let _through = Scheduler::len(context.scheduler.as_ref()).await;
            let answer = context.scheduler.next().await;
            let _counted = workers.len() + held.len() + usize::from(answer.is_empty());
        }

        async fn typed(queue: &dyn Scheduler) -> bool {
            queue.is_empty().await
        }
    ";
    let hooks = hooks(&sources()?)?;
    let holding = plug_in_holding(&workspace_sources(NOT_SCANNED)?, &hooks);
    let tokens = source::tokens(FIXTURE)?;
    let found: Vec<_> = hook_calls(&tokens, &hooks, &holding)
        .into_iter()
        .map(|Call { index, name, on }| {
            let function = enclosing_function(&tokens, index).unwrap_or("<none>");
            (function, on, name)
        })
        .collect();
    let expected = [
        ("probe", On::PlugIn("scheduler"), "len"),
        ("probe", On::PlugIn("exporters"), "is_empty"),
        ("probe", On::PlugIn("queue"), "is_empty"),
        ("probe", On::PlugIn("extension"), "name"),
        ("probe", On::PlugIn("pipeline"), "name"),
        ("probe", On::PlugIn("Scheduler"), "len"),
        ("probe", On::PlugIn("scheduler"), "next"),
        ("typed", On::PlugIn("queue"), "is_empty"),
    ];
    ensure!(
        found == expected,
        "the calls found in the fixture are {found:?}, and must be {expected:?}"
    );
    Ok(())
}

/// Proves no name is dropped from the hooks everywhere while a plug-in trait
/// has a method by it, and that every name exempted by receiver is one.
///
/// `NOT_HOOKS` once listed `len` and `is_empty`, for the engine's `JoinSet`
/// and vectors, and so every call to `Scheduler::len` and
/// `Scheduler::is_empty`, which the durable queue answers from its database:
/// `context.scheduler.len().await` added to the engine's idle check passed
/// both scans. A row keyed by a name alone cannot say which type's method it
/// means, so it may name only what no plug-in trait defines.
#[test]
fn no_method_of_a_plug_in_trait_is_exempt_by_its_name() -> anyhow::Result<()> {
    let defined = definitions(&sources()?)?;
    let traits = |name: &str| -> Vec<&str> {
        defined
            .get(name)
            .into_iter()
            .flatten()
            .filter(|(_, kind)| *kind == "trait")
            .map(|(plug_in, _)| *plug_in)
            .collect()
    };
    let mut problems = Vec::new();
    for (name, _why) in NOT_HOOKS {
        if !defined.contains_key(*name) {
            problems.push(format!(
                "NOT_HOOKS exempts `{name}`, which no plug-in trait, chain or set in PLUGINS has \
                 any more; remove the row"
            ));
        }
        for plug_in in traits(name) {
            problems.push(format!(
                "NOT_HOOKS exempts `{name}` everywhere, but `{plug_in}::{name}` is a method of a \
                 plug-in trait, so the row would hide every call to it on every plug-in. Remove \
                 the row: add `{name}` to ELSEWHERE if types that are no plug-in have a method by \
                 that name, and give each call on a plug-in that need not be supervised a row \
                 in CALLERS"
            ));
        }
    }
    for (name, _why) in ELSEWHERE {
        if traits(name).is_empty() {
            problems.push(format!(
                "ELSEWHERE lists `{name}`, which no plug-in trait in PLUGINS has; remove the row, \
                 or move it to NOT_HOOKS if a chain or a set has it"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Whether the token at `index` is inside the parentheses of a call to
/// [`ROUTINE`], at any depth: in its arguments, or in a block or closure
/// among them.
fn inside_the_routine(tokens: &[Token], index: usize) -> bool {
    // Walking back, every closing bracket opens a nesting the token is not
    // in, until its opening bracket; an opening bracket met outside any such
    // nesting is one the token is inside.
    let mut depth = 0_usize;
    for at in (0..index).rev() {
        let token = &tokens[at];
        if token.is(")") || token.is("]") || token.is("}") {
            depth += 1;
        } else if token.is("(") || token.is("[") || token.is("{") {
            if depth > 0 {
                depth -= 1;
            } else if token.is("(") && at > 0 && tokens[at - 1].is(ROUTINE) {
                return true;
            }
        }
    }
    false
}

/// Proves every call the engine makes into a plug-in is made inside a call to
/// `supervised`, which is what stops the engine waiting for it and what
/// catches its panic.
///
/// The engine awaited plug-ins directly, and only three calls were raced
/// against anything; see this file's documentation for what that did. A call
/// is what `hook_calls` finds: a method named like a hook, after a `.` and
/// before a `(`, whether it is awaited, passed along or raced in a `select!`,
/// less a name in `ELSEWHERE` called on nothing that holds a plug-in. A call
/// that is not `async` cannot hang but can panic: `Spider::start_requests`
/// and `Exporter::abandon`, called directly, each unwound `run`. A call
/// outside `supervised` passes only with a row in `CALLERS` for its function,
/// what it is called on and its name.
#[test]
fn every_plug_in_call_in_the_engine_is_supervised() -> anyhow::Result<()> {
    let sources = sources()?;
    let hooks = hooks(&sources)?;
    let holding = plug_in_holding(&workspace_sources(NOT_SCANNED)?, &hooks);
    let path = format!("scratchy/src/{ENGINE}");
    for name in CALLED {
        ensure!(
            hooks.contains(*name),
            "CALLED lists `{name}`, which no plug-in definition has as a `fn`"
        );
    }
    let engine = find_source(&sources, ENGINE).map_err(anyhow::Error::msg)?;
    let tokens = &engine.tokens;
    ensure!(
        (0..tokens.len()).any(|at| tokens[at].is("fn") && is_at(tokens, at + 1, ROUTINE)),
        "scratchy/src/{ENGINE} has no `fn {ROUTINE}` any more"
    );
    let mut seen = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut problems = Vec::new();
    for Call { index, name, on } in hook_calls(tokens, &hooks, &holding) {
        seen.insert(name);
        if inside_the_routine(tokens, index) {
            continue;
        }
        let function = enclosing_function(tokens, index).unwrap_or("<none>");
        if let Some(row) = caller_row(&path, function, on, name) {
            used.insert(row);
            continue;
        }
        let start = index.saturating_sub(6);
        let end = (index + 4).min(tokens.len());
        problems.push(format!(
            "scratchy/src/{ENGINE}:{} in fn {function}: `{}` calls the plug-in hook `{name}` \
             {on} outside a call to `{ROUTINE}`. Nothing then stops waiting for it or catches \
             its panic: if the plug-in never returns, a cancel does nothing and the crawl never \
             ends, and if it panics, the panic unwinds the engine and nothing is closed. Pass \
             the call to `{ROUTINE}` with the `Watch` its phase uses; `engine::run` lists them. \
             Only a call that cannot hang and has no panic to catch may have a row in CALLERS \
             instead",
            tokens[index].line,
            render(&tokens[start..end])
        ));
    }
    problems.extend(unused_rows(|row_path| row_path == path, &used));
    for name in CALLED {
        if !seen.contains(name) {
            problems.push(format!(
                "CALLED lists `{name}`, which crawl/src/{ENGINE} no longer calls; remove it \
                 from the list, or this test is not reading the engine right"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Names, besides the traits, chains and sets in [`PLUGINS`], that a file
/// must use to hold a crawl's plug-ins: the crawl's context and its crawler.
const REACHES: &[&str] = &["CrawlContext", "Crawler"];

/// Why a plug-in's `name` is called where nothing supervises it.
const LABEL: &str = "`name` answers the plug-in's label, for the `Hook` of the supervised call \
                     after it, a log line or the report; every implementation answers a \
                     literal, and supervising it would need a label for the label";

/// Every call of a hook's name that `hook_calls` finds where nothing
/// supervises it, with why it needs no supervision of its own: the file, the
/// function it is in, what it is called on, the name, and why.
///
/// In `engine.rs` a row excuses a call outside `supervised`; in every other
/// file, a call outside a plug-in, a chain and a set. A row is for one
/// function and one receiver, never for a name everywhere, so a call to the
/// same name on another plug-in, or in another function, is still looked at.
///
/// An entry that matches nothing any more fails the test, so this list cannot
/// outlive the code it excuses.
/// Why a run's parent may call its queue's hooks for a worker
/// (`service/src/worker/parent.rs`): the worker's engine supervises them.
const WORKER_CALL: &str = "a run's queue called for its worker's engine, which makes the call \
     over its pipe under its own supervision (`PLUGIN_CALL_LIMIT`, its panic caught): the \
     parent serves it on a task of its own, a panic there leaving the call unanswered for the \
     worker's engine to give up on, and aborted once the worker ends";

const CALLERS: &[(&str, &str, On<'static>, &str, &str)] = &[
    (
        "scratchy/src/scheduler/sqlite/mod.rs",
        "shut_down",
        On::Other,
        "close",
        "`Db::close`, the database's connections closed and awaited when a program is done \
         with a directory's queue; no plug-in",
    ),
    (
        "scratchy/src/engine.rs",
        "run_for",
        On::PlugIn("spider"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "new",
        On::PlugIn("extensions"),
        "len",
        "`Entries::new` counts the extensions to track, the length of the context's vector of \
         them; no extension is called",
    ),
    (
        "scratchy/src/engine.rs",
        "new",
        On::PlugIn("pipelines"),
        "len",
        "`PipelineChain::len`, the length of the chain's own list; no pipeline is called",
    ),
    (
        "scratchy/src/engine.rs",
        "new",
        On::PlugIn("exporters"),
        "len",
        "`ExporterSet::len`, the length of the set's own list; no exporter is called",
    ),
    (
        "scratchy/src/engine.rs",
        "open",
        On::PlugIn("spider"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "open_extensions",
        On::PlugIn("extension"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "seed",
        On::PlugIn("spider"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "close",
        On::PlugIn("spider"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "close_exporters",
        On::PlugIn("exporter"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "close_pipelines",
        On::PlugIn("pipeline"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "settle",
        On::PlugIn("scheduler"),
        "persistent",
        "`Scheduler::persistent` answers what kind of queue it is, a constant of its type, which \
         the builder asked before the crawl opened",
    ),
    (
        "scratchy/src/engine.rs",
        "close_extension",
        On::PlugIn("extension"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "listen",
        On::PlugIn("extension"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/engine.rs",
        "spawn_dispatcher",
        On::PlugIn("extension"),
        "name",
        LABEL,
    ),
    (
        "scratchy/src/crawler.rs",
        "may_resume",
        On::PlugIn("scheduler"),
        "persistent",
        "the builder asks `Scheduler::persistent` how to open the feeds, before any crawl runs, \
         so there is no engine to wait for it; it answers a constant of the scheduler's type",
    ),
    (
        "scratchy/src/metrics.rs",
        "sample",
        On::Other,
        "parse",
        "`str::parse` of a statistic's text into a number, not `Spider::parse`",
    ),
    (
        "scratchy/src/middleware/builtin/metarefresh.rs",
        "target",
        On::Other,
        "parse",
        "`str::parse` of the refresh delay, not `Spider::parse`",
    ),
    (
        "scratchy/src/export/uri.rs",
        "from_path",
        On::Other,
        "next",
        "`Iterator::next` over the text of a feed URI, not `Scheduler::next`",
    ),
    (
        "scratchy/src/export/uri.rs",
        "refuse_credentials_in_authority",
        On::Other,
        "next",
        "`Iterator::next` over the text of a feed URI, not `Scheduler::next`",
    ),
    (
        "scratchy/src/export/uri.rs",
        "check_bucket",
        On::Other,
        "next",
        "`Iterator::next` over the text of a feed URI, not `Scheduler::next`",
    ),
    (
        "scratchy/src/engine.rs",
        "crawl_loop",
        On::Other,
        "next",
        "`StreamExt::next` over the pages settling, futures of `settled`, whose every \
         plug-in call `settle` supervises",
    ),
    (
        "scratchy/src/engine.rs",
        "finish_settling",
        On::Other,
        "next",
        "`StreamExt::next` over the pages settling, futures of `settled`, whose every \
         plug-in call `settle` supervises",
    ),
    (
        "scratchy/src/downloader/http.rs",
        "client_for",
        On::Other,
        "next",
        "`Iterator::next` over the downloader's own proxy clients, to evict one",
    ),
    (
        "scratchy/src/middleware/builtin/redirect.rs",
        "follow",
        On::PlugIn("spider"),
        "allowed_domains",
        "the redirect rule the redirect and meta-refresh middlewares call from their own hooks, \
         so it runs inside a call the engine supervises",
    ),
    (
        "scratchy/src/middleware/builtin/robotstxt.rs",
        "verdict",
        On::Other,
        "fetch",
        "the robots middleware's own `fetch` of `robots.txt`, not `Downloader::fetch`, called \
         from its `process_request`",
    ),
    (
        "scratchy/src/middleware/builtin/robotstxt.rs",
        "fetch_following_redirects",
        On::PlugIn("chain"),
        "download",
        "the robots middleware walks the middlewares after it for `robots.txt` from its own \
         `process_request`, which the engine supervises",
    ),
    (
        "scratchy/src/spiders/rule.rs",
        "follow_links",
        On::Other,
        "process",
        "`Rule::process`, a rule's filter over a link, not `PipelineChain::process`",
    ),
];

/// The row of [`CALLERS`] that excuses a call of `name` on `on` in `function`
/// of the file at `path`, as the key a scan records it used by.
fn caller_row(
    path: &str,
    function: &str,
    on: On<'_>,
    name: &str,
) -> Option<(&'static str, &'static str, On<'static>, &'static str)> {
    CALLERS
        .iter()
        .find(|(row_path, allowed, row_on, call, _)| {
            *row_path == path && *allowed == function && *row_on == on && *call == name
        })
        .map(|(row_path, allowed, row_on, call, _)| (*row_path, *allowed, *row_on, *call))
}

/// A failure for every row of [`CALLERS`] whose file `mine` says a scan read,
/// that the scan did not use.
fn unused_rows(
    mine: impl Fn(&str) -> bool,
    used: &BTreeSet<(&'static str, &'static str, On<'static>, &'static str)>,
) -> Vec<String> {
    CALLERS
        .iter()
        .filter(|(path, allowed, on, call, _)| {
            mine(path) && !used.contains(&(*path, *allowed, *on, *call))
        })
        .map(|(path, allowed, on, call, _)| {
            format!(
                "CALLERS excuses `{call}` {on} in fn {allowed} of {path}, which no longer calls \
                 it there; remove the entry"
            )
        })
        .collect()
}

/// Whether the item whose header is `header`, the tokens before its `{`, runs
/// what is inside it as part of a plug-in: an `impl` of a plug-in trait, an
/// inherent `impl` of a chain or a set, or a plug-in trait's definition, whose
/// default bodies are the plug-in's hooks.
///
/// The engine calls each of those inside `supervised`, so a hook called from
/// one runs inside a call the engine already waits for and catches.
fn part_of_a_plug_in(header: &[Token]) -> bool {
    let named = |at: usize, what: &str| {
        header.get(at).is_some_and(|token| {
            PLUGINS
                .iter()
                .any(|(_, kind, name)| *kind == what && token.is(name))
        })
    };
    // Past a list of generics opening at `at`: `<T: Trait<U>>`.
    let past_generics = |at: usize| {
        if !is_at(header, at, "<") {
            return at;
        }
        let mut depth = 0_usize;
        for (index, token) in header.iter().enumerate().skip(at) {
            if token.is("<") {
                depth += 1;
            } else if token.is(">") {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
        }
        header.len()
    };
    let mut at = 0;
    // `#[async_trait]`, and any other attribute before the item.
    while is_at(header, at, "#") && is_at(header, at + 1, "[") {
        at = source::closing(header, at + 1);
    }
    while is_at(header, at, "pub") || is_at(header, at, "unsafe") {
        at += 1;
        if is_at(header, at, "(") {
            at = source::closing(header, at);
        }
    }
    if is_at(header, at, "trait") {
        return named(at + 1, "trait");
    }
    if !is_at(header, at, "impl") {
        return false;
    }
    let after = past_generics(at + 1);
    // `impl Spider for X` or `impl crate::spider::Spider for X`: the trait is
    // the last word before `for`, or before the generics that end there.
    if let Some(for_at) = (after..header.len()).find(|&index| header[index].is("for")) {
        let mut last = for_at.saturating_sub(1);
        if header[last].is(">") {
            let mut depth = 0_usize;
            while last > after {
                if header[last].is(">") {
                    depth += 1;
                } else if header[last].is("<") {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                last -= 1;
            }
            last = last.saturating_sub(1);
        }
        return named(last, "trait");
    }
    named(after, "impl")
}

/// The header of every block enclosing `index`, innermost first: for each
/// `{` still open at `index`, the tokens after the `;`, `{` or `}` before it.
fn enclosing_headers(tokens: &[Token], index: usize) -> Vec<&[Token]> {
    let mut headers = Vec::new();
    let mut depth = 0_usize;
    for at in (0..index).rev() {
        if tokens[at].is("}") {
            depth += 1;
        } else if tokens[at].is("{") {
            if depth > 0 {
                depth -= 1;
                continue;
            }
            let start = (0..at)
                .rev()
                .find(|&before| {
                    tokens[before].is(";") || tokens[before].is("{") || tokens[before].is("}")
                })
                .map_or(0, |before| before + 1);
            headers.push(&tokens[start..at]);
        }
    }
    headers
}

/// Proves no code outside the engine calls a plug-in hook except from inside
/// a plug-in, a chain or a set, or where [`CALLERS`] says why it need not be
/// supervised.
///
/// # Why the engine's scan is not enough on its own
///
/// `every_plug_in_call_in_the_engine_is_supervised` reads `engine.rs`, and
/// the engine is what `Crawler::run` runs, but a call into a plug-in made
/// anywhere else while a crawl runs is just as able to hang it. A plug-in's
/// hook calling another plug-in (a middleware walking the middlewares after
/// it, a spider asking its callbacks) runs inside the call the engine made to
/// it, which is supervised, and so do a chain's and a set's methods. Anything
/// else is not, and fails here until it moves into the engine's supervision or
/// has a row.
///
/// # What it reads, and what it cannot see
///
/// Every file of a workspace member's `src` outside `#[cfg(test)]` that
/// names a plug-in trait, a chain, a set, `CrawlContext` or `Crawler`, since a
/// file naming none of them has no plug-in in hand except through a value
/// whose type it never writes. A call is what `hook_calls` finds: a hook's
/// name after `.` and before `(`, or after the path of a plug-in trait, chain
/// or set, so the rows here include names a hook shares with a method of
/// some other type, less a name in `ELSEWHERE` called on nothing known to
/// hold a plug-in. It cannot see a call through a function pointer or a
/// macro, nor a plug-in reached in a file that never names its type.
///
/// What a call is made on is read from tokens, without types, so a receiver
/// holds a plug-in only as far as they show: a field of a `struct` typed with
/// one, a parameter or `let` typed with one, `self` in an `impl` for one, a
/// call of a function whose return type names one, a `let`, `for` or closure
/// binding made from any of those without calling a hook on it, or a trait's
/// path. A plug-in reached any other way is not seen as one, and `len`,
/// `is_empty` or `name` called on it is not looked at: through a tuple
/// struct's field, a `match` arm's binding, a parameter whose type is a
/// generic bound by a plug-in trait (`queue: &S`), a closure's answer, or a
/// value passed through a method named like a hook, such as `Iterator::next`
/// over the extensions.
#[test]
fn no_plug_in_hook_is_called_outside_the_engine_but_from_a_plug_in() -> anyhow::Result<()> {
    let hooks = hooks(&sources()?)?;
    let workspace = workspace_sources(NOT_SCANNED)?;
    let holding = plug_in_holding(&workspace, &hooks);
    let engine = format!("scratchy/src/{ENGINE}");
    let mut read = 0;
    let mut used = BTreeSet::new();
    let mut problems = Vec::new();
    for file in &workspace {
        let tokens = &file.tokens;
        let reaches = tokens.iter().any(|token| {
            PLUGINS.iter().any(|(_, _, name)| token.is(name))
                || REACHES.iter().any(|name| token.is(name))
        });
        if file.path == engine || !reaches {
            continue;
        }
        read += 1;
        for Call { index, name, on } in hook_calls(tokens, &hooks, &holding) {
            if enclosing_headers(tokens, index)
                .into_iter()
                .any(part_of_a_plug_in)
            {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            if let Some(row) = caller_row(&file.path, function, on, name) {
                used.insert(row);
                continue;
            }
            problems.push(format!(
                "{}:{} in fn {function}: `{name}` is called {on} outside the engine and outside \
                 every plug-in, chain and set. Nothing waits for it or catches its panic unless \
                 a supervised call is running it: move the call into the engine, inside \
                 `{ROUTINE}`, or, when it is not a plug-in's hook or runs only inside one, add \
                 it to CALLERS with why",
                file.path, tokens[index].line
            ));
        }
    }
    ensure!(
        read > 1,
        "only {read} file names a plug-in, so this test is not reading the source right"
    );
    problems.extend(unused_rows(|path| path != engine, &used));
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// The engine's helpers that run a plug-in call in a task of its own, whose
/// handle resumes the task's panic where it is polled.
const SPAWNERS: &[&str] = &["task", "detached"];

/// Every place the engine may resume a panic: the function, what it calls to
/// do so, and why that is safe.
///
/// An entry that matches nothing any more fails the test, so this list cannot
/// outlive the code it excuses.
const RESUMES: &[(&str, &str, &str)] = &[
    (
        "poll",
        "resume_unwind",
        "`Spawned::poll` resumes a task's panic inside the `supervised` that polls it, which \
         catches it there",
    ),
    (
        "unwind_worker",
        "resume_unwind",
        "`Panicked::unwind_worker` is the one way to hand a caught panic to the worker's \
         recovery",
    ),
    (
        "download",
        "unwind_worker",
        "the downloader middlewares and the downloader run before the page's first export, so \
         `recover` fetching the page again writes nothing twice",
    ),
    (
        "scrape",
        "unwind_worker",
        "the spider middlewares over a response and `Spider::parse` run before the page's first \
         export too",
    ),
];

/// Proves nothing in the engine lets a plug-in's panic past `supervised`: the
/// routine catches it, every task that runs a plug-in call is polled only
/// inside the routine, and a caught panic is resumed only where [`RESUMES`]
/// says, before a page's first export.
///
/// The routine used to leave panics to whichever call site remembered to run
/// its call in a task, and `Spider::idle` and the calls to the scheduler did
/// not: their panics unwound `run`, and a file feed lost the items it had
/// accepted.
#[test]
fn no_panic_in_a_plug_in_call_gets_past_the_engine() -> anyhow::Result<()> {
    let sources = sources()?;
    let engine = find_source(&sources, ENGINE).map_err(anyhow::Error::msg)?;
    let tokens = &engine.tokens;
    let routine = (0..tokens.len())
        .find(|&at| tokens[at].is("fn") && is_at(tokens, at + 1, ROUTINE))
        .ok_or_else(|| anyhow!("scratchy/src/{ENGINE} has no `fn {ROUTINE}` any more"))?;
    let mut problems = Vec::new();
    if !(routine..end_of_item(tokens, routine)).any(|at| tokens[at].is("catch_unwind")) {
        problems.push(format!(
            "scratchy/src/{ENGINE}: `fn {ROUTINE}` no longer polls the call inside \
             `catch_unwind`. A plug-in call that panics then unwinds whatever awaits \
             `{ROUTINE}`, which on the coordinator is `run` itself, and nothing is closed"
        ));
    }
    let mut used = BTreeSet::new();
    for index in 1..tokens.len() {
        let Some(word) = tokens[index].word() else {
            continue;
        };
        if tokens[index - 1].is("fn") || !is_at(tokens, index + 1, "(") {
            continue;
        }
        let function = enclosing_function(tokens, index).unwrap_or("<none>");
        let line = tokens[index].line;
        if SPAWNERS.contains(&word) && !inside_the_routine(tokens, index) {
            problems.push(format!(
                "scratchy/src/{ENGINE}:{line} in fn {function}: `{word}(..)` outside a call to \
                 `{ROUTINE}`. Its handle resumes the task's panic where it is polled, and only \
                 `{ROUTINE}` catches it there"
            ));
        }
        if !matches!(word, "resume_unwind" | "unwind_worker") {
            continue;
        }
        if let Some((allowed, call, _why)) = RESUMES
            .iter()
            .find(|(allowed, call, _why)| *allowed == function && *call == word)
        {
            used.insert((*allowed, *call));
        } else {
            problems.push(format!(
                "scratchy/src/{ENGINE}:{line} in fn {function}: `{word}` resumes a panic that \
                 `{ROUTINE}` caught. After a page's first export that fetches the page again and \
                 writes its items twice, and on the coordinator it unwinds `run`. Make the panic \
                 that call's failure instead, or, for a call before a page's first export, add \
                 the function to RESUMES with the reason"
            ));
        }
    }
    for (allowed, call, _why) in RESUMES {
        if !used.contains(&(*allowed, *call)) {
            problems.push(format!(
                "RESUMES lets fn {allowed} call `{call}`, which it no longer does; remove the \
                 entry"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// A spider of one page, which yields one item.
struct OnePage;

#[async_trait]
impl Spider for OnePage {
    fn name(&self) -> &str {
        "one-page"
    }

    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(vec![Request::get(START)?])
    }

    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        Ok(vec![Output::item(
            &serde_json::json!({ "page": response.url.path() }),
        )?])
    }
}

/// An extension that blocks its thread on `EngineStopped`, as a `std`
/// mutex, `thread::sleep` or a synchronous write would, until the test
/// lets it go: no `.await` for a cancel to cut short.
struct Blocks {
    /// Told when it starts to block.
    blocking: Arc<Notify>,
    /// What it blocks on: a receive that ends when the test drops the
    /// sender.
    until: Mutex<std::sync::mpsc::Receiver<()>>,
}

#[async_trait]
impl Extension for Blocks {
    fn name(&self) -> &str {
        "blocks"
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        if matches!(signal, Signal::EngineStopped { .. }) {
            self.blocking.notify_one();
            let until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = until.recv();
        }
        Ok(())
    }
}

/// An extension that records whether it was given `EngineStopped`.
struct Hears(Arc<Mutex<bool>>);

#[async_trait]
impl Extension for Hears {
    fn name(&self) -> &str {
        "hears"
    }

    async fn on_signal(&self, signal: &Signal) -> Result<()> {
        if matches!(signal, Signal::EngineStopped { .. }) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        }
        Ok(())
    }
}

/// Proves an extension that blocks its thread in `on_signal` keeps neither
/// `run` from returning nor another extension from its signals: each
/// extension is delivered to on a task of its own, and the stop leaves a
/// blocked one behind after [`SIGNAL_DRAIN_LIMIT`].
///
/// Measured before: with every extension called inline on the one delivery
/// task, a `thread::sleep` or a `std` lock on `EngineStopped` held that
/// task, the stop waited on it, and `run` never returned; the race against
/// the limit ends only a call that yields.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_extension_that_blocks_its_thread_does_not_keep_run_from_returning() {
    let blocking = Arc::new(Notify::new());
    let (release, until) = std::sync::mpsc::channel::<()>();
    let heard = Arc::new(Mutex::new(false));
    let crawler = Crawler::builder(OnePage)
        .without_defaults()
        .downloader(Arc::new(Canned))
        .scheduler(Arc::new(MemoryScheduler::new()))
        .extension(Blocks {
            blocking: Arc::clone(&blocking),
            until: Mutex::new(until),
        })
        .extension(Hears(Arc::clone(&heard)))
        .build()
        .unwrap_or_else(|err| panic!("the crawl: {err}"));
    let report = within("`run` to return", crawler.run()).await;
    // The blocked thread is let go whatever the outcome.
    drop(release);
    let report = report
        .unwrap_or_else(|err| panic!("an extension blocking its thread held `run`: {err}"))
        .unwrap_or_else(|err| panic!("the crawl failed: {err}"));
    within(
        "the blocking extension to be given `EngineStopped`",
        blocking.notified(),
    )
    .await
    .unwrap_or_else(|err| panic!("{err}"));
    assert!(
        *heard.lock().unwrap_or_else(PoisonError::into_inner),
        "the other extension was given `EngineStopped` all the same"
    );
    assert_eq!(report.reason.to_string(), "finished", "{report:?}");
}
