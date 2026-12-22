//! Prometheus exposition: the crawl's counters, scrapeable over HTTP.
//!
//! # Why this exists
//!
//! Every counter a crawl keeps lands in the final `CrawlReport`, and
//! `LogStats` prints four of them on each heartbeat. Both are fine for a
//! crawl that finishes while somebody is watching. A `run_forever` crawl
//! never produces a report, and nobody reads its log for weeks; the
//! information about whether it is still fetching anything, whether a site
//! started answering 429, whether the retry budget is being exhausted, sits
//! in a `Mutex<BTreeMap>` in a process nothing can ask. This module is the
//! way to ask: an HTTP endpoint a monitoring system polls on its own
//! schedule, in the format it already speaks.
//!
//! # Pull, not push
//!
//! The endpoint is served *by* the crawler and scraped; there is no push to
//! a gateway. A push gateway is the right answer for a job too short-lived
//! to be scraped, which is the opposite of the case this exists for. A
//! long-running crawl has an address and stays at it, so the scraper can
//! poll it, and pulling gives two things pushing does not: the value is read
//! at the instant of the scrape rather than at the instant of the last push,
//! and "the process is gone" is reported by the scrape failing rather than
//! having to be inferred from a gateway holding stale values for ever.
//!
//! # The mapping problem, which is the substance of this module
//!
//! [`Stats`] keys are free-form strings with slashes in them, and none of
//! them is a legal Prometheus metric name:
//!
//! ```text
//! downloader/response_status_count/200
//! retry/reason_count/timeout
//! request_depth_count/3
//! httpcache/hit
//! finish_reason
//! ```
//!
//! Rewriting each key into a name of its own — replacing `/` with `_` — is
//! the obvious move and it is wrong. `…/200` and `…/404` are not two
//! metrics; they are one metric observed at two values of one dimension, and
//! a monitoring system that is told otherwise cannot sum them, cannot ask
//! "what fraction of responses were 5xx", and grows a new time series every
//! time a site invents a status code. The same is true of
//! `retry/reason_count/<reason>` and of `request_depth_count/<n>`. The
//! Prometheus name for that shape is a **label**.
//!
//! So the mapping has to say, for each key, which part of it names a metric
//! and which part is the value of a dimension. That cannot be derived from
//! the string. `downloader/response_count` and `httpcache/hit` are
//! structurally identical — two segments, no numbers — yet the first is a
//! whole metric and the second is one of four values (`hit`, `miss`,
//! `store`, `error`) of an `event` dimension on a single
//! `scratchy_httpcache_events_total`. Only a human knows which; so a human wrote
//! it down, once, in [`MAPPING`], and everything else in this module is
//! driven by that table rather than by string surgery. A new counter is one
//! new row.
//!
//! Four shapes cover every key the workspace writes; see [`Shape`].
//!
//! # Values that are not numbers
//!
//! Prometheus samples are floating-point numbers, and three of the crawl's
//! statistics are not:
//!
//! * `finish_reason` is text (`finished`, `page_limit`, `cancelled`). It
//!   becomes `scratchy_crawl_finish_reason_info{reason="finished"} 1`, the
//!   conventional Prometheus "info" metric: a sample fixed at `1` whose
//!   whole content is its label. That keeps the text visible and makes it
//!   joinable onto other series, which dropping it would not.
//! * `start_time` and `finish_time` are text holding Unix seconds, because
//!   the report prints them. They are parsed back into numbers and exposed
//!   as plain gauges, which is what Prometheus wants a timestamp to be.
//! * `elapsed_time_seconds` is already a float and needs nothing.
//!
//! Anything left over — a key with no row in the table, or a row that says
//! "number" over a value that is not one — is **not dropped silently**. It
//! is counted in `scratchy_stats_unexported_keys` and named, up to
//! [`UNEXPORTED_SAMPLE_LIMIT`] of them, in `scratchy_stats_unexported_key_info`.
//! A dashboard alerting on that gauge being above zero is how the table
//! finds out it has fallen behind the crawl, instead of a counter quietly
//! never appearing.
//!
//! # Read next
//!
//! `stats.rs` for the collector this reads, `extension.rs` for the hook it
//! attaches to, and `docs/crawler/stats.rst` for the reference list of keys.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use http::header::CONTENT_TYPE;
use http::{HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use prometheus::TextEncoder;
use prometheus::proto::{Counter, Gauge, LabelPair, Metric, MetricFamily, MetricType};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::context::CrawlContext;
use crate::error::{Error, Result};
use crate::extension::Extension;
use crate::shown::shown;
use crate::stats::{StatValue, Stats, StatsSnapshot};

/// How a statistic key turns into a Prometheus time series.
///
/// This enum is the whole reason the mapping is a table and not a function
/// over strings: the four cases are indistinguishable from the key alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The key names one metric outright and carries no dimension.
    ///
    /// `item_scraped_count` is the whole of `scratchy_items_scraped_total`.
    Bare,
    /// The key is the *stem* of a family: everything after the final `/` is
    /// the value of the named label.
    ///
    /// `downloader/response_status_count/404` becomes
    /// `scratchy_downloader_response_status_total{status="404"}`. This is what
    /// stops one metric per status code.
    ///
    /// The [`Sum`] says what the family's members add up to, so that no
    /// family is declared without saying which events it breaks down.
    Suffix(&'static str, Sum),
    /// The key is exact, but it is one member of a labelled family that the
    /// other members join under the same metric name, with this constant
    /// label pair identifying it.
    ///
    /// `httpcache/hit` and `httpcache/miss` are two values of `event` on one
    /// `scratchy_httpcache_events_total`, not two metrics. Nothing in the key
    /// says so, which is exactly why this case has to be written down.
    Member(&'static str, &'static str),
    /// The statistic's *value* is text, and becomes this label's value on an
    /// "info" series whose sample is always `1`.
    ///
    /// `finish_reason = "page_limit"` becomes
    /// `scratchy_crawl_finish_reason_info{reason="page_limit"} 1`.
    Label(&'static str),
}

/// What the members of a [`Shape::Suffix`] family add up to.
///
/// A family's help says it counts something "by status code" or "by reason",
/// which is a promise that every such event lands in exactly one member. The
/// promise was once broken without anything noticing: the robots middleware
/// counted `robotstxt/response_status_count/<code>` only for the responses
/// that were not a success, so a 200 was never counted although the help
/// said "by HTTP status code". Nothing tied the increments to the meaning.
///
/// So each family names the bare counter that counts the same events as a
/// whole, and [`breakdown_mismatches`] checks a crawl's statistics against
/// it: the members must add up to the total, exactly. A family is declared
/// with its sum, so a new one cannot be added without saying what it breaks
/// down. The writer keeps the promise by writing the total and the member
/// together, in one place every such event passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sum {
    /// The members add up to this [`Shape::Bare`] counter: the same events,
    /// not broken down.
    Total(&'static str),
    /// No counter holds the members' sum; the text says why, so the absence
    /// is a decision rather than an oversight.
    Untotalled(&'static str),
}

/// Every [`Shape::Suffix`] family whose members do not add up to its
/// [`Sum::Total`] in `stats`, one line per family saying by how much.
///
/// Empty when every family adds up, which is what every crawl's statistics
/// must give; the tests call it on crawls built to reach each family.
#[must_use]
pub fn breakdown_mismatches(stats: &StatsSnapshot) -> Vec<String> {
    let int = |value: &StatValue| match value {
        StatValue::Int(count) => *count,
        _ => 0,
    };
    MAPPING
        .iter()
        .filter_map(|rule| match rule.shape {
            Shape::Suffix(_, Sum::Total(total)) => Some((rule.key, total)),
            _ => None,
        })
        .filter_map(|(family, total)| {
            let prefix = format!("{family}/");
            let members: i64 = stats
                .iter()
                .filter(|(key, _)| {
                    key.strip_prefix(&prefix)
                        .is_some_and(|tail| !tail.contains('/'))
                })
                .map(|(_, value)| int(value))
                .sum();
            let whole = stats.get(total).map_or(0, int);
            (members != whole)
                .then(|| format!("`{family}/*` adds up to {members}, but `{total}` is {whole}"))
        })
        .collect()
}

/// Whether a metric only ever goes up, or can go anywhere.
///
/// Prometheus treats the two differently: `rate()` on a counter understands
/// that a restart resets it to zero, while the same call on a gauge would
/// read the reset as a huge negative rate. Declaring the wrong one does not
/// fail anything, it just makes every graph of that metric quietly wrong,
/// which is why it is part of the table rather than guessed from the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Monotonically increasing; by convention its name ends in `_total`.
    Counter,
    /// A value that can rise and fall, or a timestamp.
    Gauge,
}

/// One row of the mapping: what a statistic key becomes.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// The statistic key, or its stem when [`Rule::shape`] is
    /// [`Shape::Suffix`].
    pub key: &'static str,
    /// The Prometheus metric name. Several rows may share one, which is how
    /// [`Shape::Member`] families are assembled.
    pub metric: &'static str,
    /// Counter or gauge.
    pub kind: Kind,
    /// Which part of the key, or of the value, is a dimension.
    pub shape: Shape,
    /// The `# HELP` text. Rows sharing a metric name must agree on it, which
    /// `the_table_is_internally_consistent` checks.
    pub help: &'static str,
}

/// The namespace every metric name starts with.
///
/// Prometheus convention is that a metric name begins with the thing that
/// exposes it, so that two crawlers and a database scraped into the same
/// server do not collide on `responses_total`.
///
/// Public because an alerting rule or a dashboard written against this
/// exporter needs to know it, and because `the_table_is_internally_consistent`
/// holds every row to it. Each row in [`MAPPING`] spells its metric name out
/// in full rather than being prefixed at run time, so that searching the
/// codebase for a name seen in a graph finds the row.
pub const NAMESPACE: &str = "scratchy_";

/// Every statistic key the workspace writes, and what it becomes.
///
/// **A new counter is a new row here.** Adding one to `context.rs` or a
/// middleware and not here leaves it out of the scrape, which
/// `scratchy_stats_unexported_keys` reports at run time and
/// `every_statistic_key_the_source_writes_has_a_prometheus_mapping` fails the
/// build over. That test reads the key out of the call that writes it, so it
/// catches a counter only a failing crawl produces, which a test that runs a
/// healthy crawl cannot.
///
/// Ordered by the subsystem that writes each key, matching the table in
/// `docs/crawler/stats.rst`, so the two can be read side by side.
pub const MAPPING: &[Rule] = &[
    // --- Crawl lifecycle, written by `engine.rs` ---------------------------
    Rule {
        key: "start_time",
        metric: "scratchy_crawl_start_time_seconds",
        kind: Kind::Gauge,
        // Stored as text because the report prints it; parsed back here.
        shape: Shape::Bare,
        help: "Unix time at which the crawl started.",
    },
    Rule {
        key: "finish_time",
        metric: "scratchy_crawl_finish_time_seconds",
        kind: Kind::Gauge,
        shape: Shape::Bare,
        help: "Unix time at which the crawl stopped; absent while it runs.",
    },
    Rule {
        key: "elapsed_time_seconds",
        metric: "scratchy_crawl_elapsed_seconds",
        kind: Kind::Gauge,
        shape: Shape::Bare,
        help: "Wall-clock seconds the crawl took; absent while it runs.",
    },
    Rule {
        key: "finish_reason",
        metric: "scratchy_crawl_finish_reason_info",
        kind: Kind::Gauge,
        shape: Shape::Label("reason"),
        help: "Always 1; why the crawl stopped is the `reason` label.",
    },
    // --- Engine ------------------------------------------------------------
    Rule {
        key: "engine/worker_failures",
        metric: "scratchy_engine_worker_failures_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Worker tasks that ended in a panic or an unexpected error.",
    },
    Rule {
        key: "engine/signals_lagged",
        metric: "scratchy_engine_signals_lagged_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Signals dropped because a subscriber fell behind the bus.",
    },
    Rule {
        key: "engine/signals_undelivered",
        metric: "scratchy_engine_signals_undelivered_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Signals not given to every extension because the crawl stopped waiting for them.",
    },
    Rule {
        key: "engine/hooks_given_up",
        metric: "scratchy_engine_hooks_given_up_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Plug-in calls the engine stopped waiting for because a limit passed.",
    },
    Rule {
        key: "engine/hook_panics",
        metric: "scratchy_engine_hook_panics_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Plug-in calls that panicked and have no counter of their own; the crawl carried on or closed.",
    },
    Rule {
        key: "engine/workers_stopped",
        metric: "scratchy_engine_workers_stopped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Workers stopped at shutdown because they did not answer once their plug-ins were given up on.",
    },
    Rule {
        key: "engine/requests_abandoned",
        metric: "scratchy_engine_requests_abandoned_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests given up on after repeatedly panicking a worker.",
    },
    Rule {
        key: "engine/requests_unhandled",
        metric: "scratchy_engine_requests_unhandled_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests left queued because the spider could not handle them.",
    },
    Rule {
        key: "engine/requests_quarantined",
        metric: "scratchy_engine_requests_quarantined_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Unhandled requests the scheduler set aside after repeated runs.",
    },
    Rule {
        key: "engine/scheduler_conflicts",
        metric: "scratchy_engine_scheduler_conflicts_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times the scheduler lost a transaction conflict for as long as it retries.",
    },
    // The settle times: one gauge with a `quantile` label, as a summary
    // shows its quantiles, written by the engine on each heartbeat.
    Rule {
        key: "engine/settles",
        metric: "scratchy_engine_settles_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Pages the crawl loop settled: what each found enqueued, then the page acknowledged.",
    },
    Rule {
        key: "engine/settle_seconds_p50",
        metric: "scratchy_engine_settle_seconds",
        kind: Kind::Gauge,
        shape: Shape::Member("quantile", "0.5"),
        help: "Seconds one page's settle took, by quantile.",
    },
    Rule {
        key: "engine/settle_seconds_p95",
        metric: "scratchy_engine_settle_seconds",
        kind: Kind::Gauge,
        shape: Shape::Member("quantile", "0.95"),
        help: "Seconds one page's settle took, by quantile.",
    },
    Rule {
        key: "engine/settle_seconds_p99",
        metric: "scratchy_engine_settle_seconds",
        kind: Kind::Gauge,
        shape: Shape::Member("quantile", "0.99"),
        help: "Seconds one page's settle took, by quantile.",
    },
    Rule {
        key: "pipeline/stopped",
        metric: "scratchy_pipeline_stopped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times a pipeline asked for the crawl to stop.",
    },
    Rule {
        key: "pipeline/panics",
        metric: "scratchy_pipeline_panics_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times a pipeline panicked on an item; each cost that one item.",
    },
    // The exporter stage. These three arrived with the exporter fan-out and
    // are the counters a monitoring system most wants: an exporter failing,
    // panicking, or asking for the crawl to stop is invisible otherwise,
    // because the crawl itself carries on.
    Rule {
        key: "exporter/errors",
        metric: "scratchy_exporter_errors_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Items an exporter failed to write.",
    },
    Rule {
        key: "exporter/panics",
        metric: "scratchy_exporter_panics_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times an exporter panicked while writing an item.",
    },
    Rule {
        key: "exporter/stopped",
        metric: "scratchy_exporter_stopped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times an exporter asked for the crawl to stop.",
    },
    // Written by the signal dispatcher when an extension's handler panics.
    // The crawl carries on, so like the exporter counters above this is only
    // visible here; and it went unmapped for as long as it did because no
    // healthy crawl writes it and the reference table did not list it either.
    Rule {
        key: "extension/panics",
        metric: "scratchy_extension_panics_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times an extension panicked while handling a signal.",
    },
    // --- Scheduler and duplicate filter ------------------------------------
    Rule {
        key: "scheduler/enqueued",
        metric: "scratchy_scheduler_enqueued_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests accepted into the queue.",
    },
    Rule {
        key: "scheduler/acks_not_held",
        metric: "scratchy_scheduler_acks_not_held_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Pages acknowledged after another holder was handed them, so fetched more than once.",
    },
    Rule {
        key: "dupefilter/filtered",
        metric: "scratchy_dupefilter_filtered_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped for having been seen before.",
    },
    // --- Downloader --------------------------------------------------------
    Rule {
        key: "downloader/request_dropped",
        metric: "scratchy_downloader_requests_dropped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests a downloader middleware dropped before they were sent.",
    },
    Rule {
        key: "downloader/response_count",
        metric: "scratchy_downloader_responses_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Responses downloaded, whatever their status.",
    },
    Rule {
        key: "downloader/response_status_count",
        metric: "scratchy_downloader_response_status_total",
        kind: Kind::Counter,
        shape: Shape::Suffix("status", Sum::Total("downloader/response_count")),
        help: "Responses downloaded, by HTTP status code.",
    },
    Rule {
        key: "downloader/response_bytes",
        metric: "scratchy_downloader_response_bytes_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Bytes of response body downloaded.",
    },
    Rule {
        key: "downloader/crawl_delay_ms",
        metric: "scratchy_downloader_crawl_delay_ms_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Milliseconds requests waited for their host's slot past the download delay, kept \
               by `Crawl-delay`.",
    },
    Rule {
        key: "downloader/exception_count",
        metric: "scratchy_downloader_exceptions_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Downloads that failed before producing a response.",
    },
    // --- Responses and items reaching the spider ---------------------------
    Rule {
        key: "response_received_count",
        metric: "scratchy_responses_received_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Responses that reached the spider's callback.",
    },
    Rule {
        key: "response_ignored_count",
        metric: "scratchy_responses_ignored_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Responses a spider middleware dropped before the callback.",
    },
    Rule {
        key: "item_scraped_count",
        metric: "scratchy_items_scraped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Items the pipelines accepted and at least one exporter wrote.",
    },
    Rule {
        key: "item_dropped_count",
        metric: "scratchy_items_dropped_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Items a pipeline dropped, or that reached no destination.",
    },
    Rule {
        key: "item_error_count",
        metric: "scratchy_item_errors_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Items whose pipeline processing failed.",
    },
    // A subset of the dropped items: the ones no destination has, because
    // every exporter failed on them or a destination was gone. Kept apart
    // because "dropped on purpose" and "lost" call for different alerts.
    Rule {
        key: "item_undelivered_count",
        metric: "scratchy_items_undelivered_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Items no destination has: every exporter failed, or one was gone.",
    },
    Rule {
        key: "spider_exceptions",
        metric: "scratchy_spider_exceptions_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Errors raised by a spider callback.",
    },
    Rule {
        key: "spider_idle_count",
        metric: "scratchy_spider_idle_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Times the queue drained and the spider's idle hook ran.",
    },
    // --- Reading markup, written by `markup.rs` ----------------------------
    Rule {
        key: "markup/refused_too_deep",
        metric: "scratchy_markup_refused_too_deep_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Markup responses not parsed because parsing them would cost minutes: \
               nested past the limit, or re-creating formatting elements past the budget.",
    },
    // --- Retry middleware --------------------------------------------------
    Rule {
        key: "retry/count",
        metric: "scratchy_retries_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests sent again after a failure or an error status.",
    },
    Rule {
        key: "retry/reason_count",
        metric: "scratchy_retry_reason_total",
        kind: Kind::Counter,
        shape: Shape::Suffix("reason", Sum::Total("retry/count")),
        help: "Retries by what prompted them: a status code or an error kind.",
    },
    Rule {
        key: "retry/max_reached",
        metric: "scratchy_retry_max_reached_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests given up on after exhausting `retry_times`.",
    },
    // --- Redirect middleware -----------------------------------------------
    Rule {
        key: "redirect/count",
        metric: "scratchy_redirects_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Redirects followed as new requests.",
    },
    Rule {
        key: "redirect/reason_count",
        metric: "scratchy_redirect_status_total",
        kind: Kind::Counter,
        // The middleware calls this segment a "reason", but a redirect's
        // reason is its 3xx status code, so the label says what it holds.
        shape: Shape::Suffix("status", Sum::Total("redirect/count")),
        help: "Redirects followed, by the status code that asked for them.",
    },
    Rule {
        key: "redirect/max_reached",
        metric: "scratchy_redirect_max_reached_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Redirects not followed for exceeding `max_redirects`; the 3xx goes on to the spider.",
    },
    // --- Meta-refresh middleware -------------------------------------------
    Rule {
        key: "metarefresh/count",
        metric: "scratchy_metarefresh_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`<meta http-equiv=refresh>` tags followed as redirects.",
    },
    Rule {
        key: "metarefresh/reason_count",
        metric: "scratchy_metarefresh_status_total",
        kind: Kind::Counter,
        shape: Shape::Suffix("status", Sum::Total("metarefresh/count")),
        help: "Meta refreshes followed, by the status of the page carrying the tag.",
    },
    Rule {
        key: "metarefresh/max_reached",
        metric: "scratchy_metarefresh_max_reached_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Meta refreshes not followed for exceeding `max_redirects`; the page goes on to the spider.",
    },
    // --- robots.txt middleware ---------------------------------------------
    Rule {
        key: "robotstxt/request_count",
        metric: "scratchy_robotstxt_requests_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` fetches begun, one per origin each time its verdict runs out; \
               each may be several downloads.",
    },
    Rule {
        key: "robotstxt/response_count",
        metric: "scratchy_robotstxt_responses_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` fetches that ended in a response, whatever its status, \
               its redirects followed.",
    },
    Rule {
        key: "robotstxt/response_status_count",
        metric: "scratchy_robotstxt_response_status_total",
        kind: Kind::Counter,
        shape: Shape::Suffix("status", Sum::Total("robotstxt/response_count")),
        help: "`robots.txt` fetches that ended in a response, by the HTTP status code of that response.",
    },
    Rule {
        key: "robotstxt/error_count",
        metric: "scratchy_robotstxt_errors_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` fetches that ended without a response: a download error the retries \
               did not overcome, or a downloader middleware dropping the fetch.",
    },
    Rule {
        key: "robotstxt/forbidden",
        metric: "scratchy_robotstxt_forbidden_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped because `robots.txt` disallows the URL.",
    },
    Rule {
        key: "robotstxt/crawl_delay_refused",
        metric: "scratchy_robotstxt_crawl_delay_refused_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped because their origin's `Crawl-delay` is longer than ten times \
               `most_crawl_delay_secs`, more than any crawl could keep.",
    },
    Rule {
        key: "robotstxt/forbidden_undecided",
        metric: "scratchy_robotstxt_forbidden_undecided_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped because no `robots.txt` verdict could be reached: the file could \
               not be read (a 5xx or a 429, a middleware dropping the fetch, a parser panic) with \
               no rules held, no URL can be made for it, or the check failed.",
    },
    Rule {
        key: "robotstxt/redirect_loop",
        metric: "scratchy_robotstxt_redirect_loops_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` fetches abandoned for redirecting more than five times.",
    },
    Rule {
        key: "robotstxt/crawl_delay_ms",
        metric: "scratchy_robotstxt_crawl_delay_ms",
        kind: Kind::Gauge,
        // A high-water mark: the longest asked.
        shape: Shape::Bare,
        help: "Longest `robots.txt` `Crawl-delay`, in milliseconds, the crawl's requests were \
               held to.",
    },
    Rule {
        key: "robotstxt/stale_rules_kept",
        metric: "scratchy_robotstxt_stale_rules_kept_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` refetches that failed while the origin had rules, which are obeyed still.",
    },
    Rule {
        key: "robotstxt/unreachable_allowed",
        metric: "scratchy_robotstxt_unreachable_allowed_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "`robots.txt` fetches that got no answer (a network failure) while the origin had no \
               rules, which allowed the origin without rules until a refetch gets an answer.",
    },
    // --- Sign-in middleware ------------------------------------------------
    Rule {
        key: "signin/url_credentials_ignored",
        metric: "scratchy_signin_url_credentials_ignored_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Request URLs other than start URLs whose user name and password were taken out and not used.",
    },
    // --- HTTP error middleware ---------------------------------------------
    Rule {
        key: "httperror/response_ignored_count",
        metric: "scratchy_httperror_responses_ignored_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Non-2xx responses dropped before the spider saw them.",
    },
    Rule {
        key: "httperror/response_ignored_status_count",
        metric: "scratchy_httperror_responses_ignored_status_total",
        kind: Kind::Counter,
        shape: Shape::Suffix("status", Sum::Total("httperror/response_ignored_count")),
        help: "Non-2xx responses dropped, by HTTP status code.",
    },
    // --- Offsite middleware ------------------------------------------------
    Rule {
        key: "offsite/filtered",
        metric: "scratchy_offsite_filtered_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped for leaving the spider's allowed domains.",
    },
    Rule {
        key: "offsite/seed_allowed",
        metric: "scratchy_offsite_seed_allowed_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Off-site redirects allowed because their chain began at a seed.",
    },
    // --- Depth middleware --------------------------------------------------
    Rule {
        key: "depth/filtered",
        metric: "scratchy_depth_filtered_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped for exceeding `depth_limit`.",
    },
    Rule {
        key: "request_depth_max",
        metric: "scratchy_request_depth_max",
        kind: Kind::Gauge,
        // A high-water mark, not a count: it rises and then stays.
        shape: Shape::Bare,
        help: "Deepest link depth the spider reached.",
    },
    Rule {
        key: "request_depth_count",
        metric: "scratchy_request_depth_total",
        kind: Kind::Counter,
        shape: Shape::Suffix(
            "depth",
            Sum::Untotalled(
                "no counter counts the requests the depth middleware keeps: \
                 `scheduler/enqueued` also counts start requests, retries and redirects",
            ),
        ),
        help: "Requests the depth middleware kept, by link depth; those deeper than 100 share `over_100`.",
    },
    // --- URL length middleware ---------------------------------------------
    Rule {
        key: "urllength/request_ignored_count",
        metric: "scratchy_urllength_requests_ignored_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Requests dropped for exceeding `urllength_limit`.",
    },
    // --- Cookies middleware ------------------------------------------------
    Rule {
        key: "cookies/evicted",
        metric: "scratchy_cookies_evicted_total",
        kind: Kind::Counter,
        shape: Shape::Bare,
        help: "Unexpired cookies evicted to keep the cookie jar within its limits.",
    },
    // --- HTTP cache middleware ---------------------------------------------
    //
    // The five keys below are why this table exists. Structurally they look
    // like `downloader/response_count`, but they are one metric with an
    // `event` dimension, and only a reader of the middleware knows that.
    Rule {
        key: "httpcache/hit",
        metric: "scratchy_httpcache_events_total",
        kind: Kind::Counter,
        shape: Shape::Member("event", "hit"),
        help: "HTTP cache lookups, by outcome.",
    },
    Rule {
        key: "httpcache/miss",
        metric: "scratchy_httpcache_events_total",
        kind: Kind::Counter,
        shape: Shape::Member("event", "miss"),
        help: "HTTP cache lookups, by outcome.",
    },
    Rule {
        key: "httpcache/store",
        metric: "scratchy_httpcache_events_total",
        kind: Kind::Counter,
        shape: Shape::Member("event", "store"),
        help: "HTTP cache lookups, by outcome.",
    },
    Rule {
        key: "httpcache/error",
        metric: "scratchy_httpcache_events_total",
        kind: Kind::Counter,
        shape: Shape::Member("event", "error"),
        help: "HTTP cache lookups, by outcome.",
    },
    Rule {
        key: "httpcache/full",
        metric: "scratchy_httpcache_events_total",
        kind: Kind::Counter,
        shape: Shape::Member("event", "full"),
        help: "HTTP cache lookups, by outcome.",
    },
];

/// The metric naming every key that [`MAPPING`] does not cover.
pub const UNEXPORTED_GAUGE: &str = "scratchy_stats_unexported_keys";

/// The metric that names the unexported keys one by one.
pub const UNEXPORTED_INFO: &str = "scratchy_stats_unexported_key_info";

/// How many unexported keys are named individually before the list is cut.
///
/// The count in [`UNEXPORTED_GAUGE`] is always complete; only the named
/// series are capped. Without a cap, a program that built stat keys out of
/// URLs would turn a missing table row into unbounded label cardinality in
/// the monitoring system, which is a much worse failure than the one being
/// reported.
pub const UNEXPORTED_SAMPLE_LIMIT: usize = 20;

/// The rule for a statistic key, and the label the key itself contributes.
///
/// Returns `None` when the key has no row, which is what
/// [`UNEXPORTED_GAUGE`] counts.
#[must_use]
fn rule_for(key: &str) -> Option<(&'static Rule, Option<(&'static str, String)>)> {
    // An exact match first. `Shape::Suffix` rows are excluded here because
    // their `key` is a stem, not a key: were a bare statistic ever to be
    // named exactly like one, matching it would put a label-less series into
    // a family whose other series all carry a label, and Prometheus rejects
    // a metric whose label sets disagree.
    if let Some(rule) = MAPPING
        .iter()
        .find(|rule| rule.key == key && !matches!(rule.shape, Shape::Suffix(..)))
    {
        let label = match rule.shape {
            Shape::Member(name, value) => Some((name, value.to_owned())),
            _ => None,
        };
        return Some((rule, label));
    }
    // Otherwise the key may be a family member: split off the last segment
    // and look the stem up. `rsplit_once` splits at the *last* `/`, which is
    // what makes `retry/reason_count/timeout` split into the stem
    // `retry/reason_count` and the value `timeout` rather than at the first
    // slash.
    let (stem, tail) = key.rsplit_once('/')?;
    let rule = MAPPING
        .iter()
        .find(|rule| rule.key == stem && matches!(rule.shape, Shape::Suffix(..)))?;
    // `let ... else` narrows the shape back to the variant just matched; the
    // `else` arm is unreachable but the compiler cannot know that.
    let Shape::Suffix(name, _) = rule.shape else {
        return None;
    };
    Some((rule, Some((name, tail.to_owned()))))
}

/// The numeric sample for a statistic value, or `None` if there is not one.
///
/// Text is parsed rather than rejected outright because `start_time` and
/// `finish_time` hold Unix seconds as text; anything that does not parse
/// (`finish_reason`) is a genuine non-number and the caller reports it.
fn sample(value: &StatValue) -> Option<f64> {
    match value {
        // Prometheus samples are `f64`, so this widening is the exposition
        // format's rule rather than a choice made here. It loses the last
        // digits above 2^53; the fastest-growing counter,
        // `downloader/response_bytes`, would have to pass nine petabytes in
        // one crawl to get there.
        #[allow(clippy::cast_precision_loss)]
        StatValue::Int(value) => Some(*value as f64),
        StatValue::Float(value) => Some(*value),
        StatValue::Text(text) => text.parse().ok(),
    }
}

/// A metric family under construction, before it is handed to the encoder.
struct Family {
    /// Counter or gauge, taken from the first rule that named this metric.
    kind: Kind,
    /// The `# HELP` text.
    help: &'static str,
    /// One series per statistic key that mapped here.
    series: Vec<Metric>,
}

/// Builds one Prometheus series.
///
/// `labels` is a slice rather than an `Option` so that the three callers
/// (no label, one from the key, one from the value) all go through it.
fn series(kind: Kind, value: f64, labels: &[(&str, &str)]) -> Metric {
    let mut metric = Metric::default();
    metric.set_label(
        labels
            .iter()
            .map(|(name, value)| {
                let mut pair = LabelPair::default();
                pair.set_name((*name).to_owned());
                pair.set_value((*value).to_owned());
                pair
            })
            .collect(),
    );
    match kind {
        Kind::Counter => {
            let mut counter = Counter::default();
            counter.set_value(value);
            metric.set_counter(counter);
        }
        Kind::Gauge => {
            let mut gauge = Gauge::default();
            gauge.set_value(value);
            metric.set_gauge(gauge);
        }
    }
    metric
}

/// The series one statistic contributes, or `None` when its value is not the
/// kind its row promised.
///
/// `None` is what [`families`] turns into an entry in
/// [`UNEXPORTED_INFO`], so a value the table cannot represent is reported
/// rather than skipped.
fn metric_for(
    rule: &Rule,
    key_label: Option<&(&'static str, String)>,
    value: &StatValue,
) -> Option<Metric> {
    // A text statistic: the value becomes the label and the sample is 1.
    if let Shape::Label(name) = rule.shape {
        return Some(series(rule.kind, 1.0, &[(name, &value.to_string())]));
    }
    // `?` returns `None` here, which is the "the table said number and the
    // crawl wrote a word" case.
    let sample = sample(value)?;
    Some(match key_label {
        Some((name, label)) => series(rule.kind, sample, &[(*name, label)]),
        None => series(rule.kind, sample, &[]),
    })
}

/// Turns a statistics snapshot into the metric families to be encoded.
///
/// Split out from [`exposition`] so the mapping can be tested without an
/// encoder or a socket in the way.
// The one cast is `unexported.len()` into a sample. Prometheus samples are
// `f64`; a count of unmapped keys that reached 2^53 would have lost the
// battle long before it lost a digit.
#[allow(clippy::cast_precision_loss)]
fn families(snapshot: &StatsSnapshot) -> Vec<MetricFamily> {
    // A `BTreeMap` keyed by metric name both groups the series that share a
    // name — which is what makes `Shape::Member` work — and gives the output
    // a stable order, so two scrapes of the same numbers are byte-identical.
    let mut built: BTreeMap<&'static str, Family> = BTreeMap::new();
    let mut unexported: Vec<&str> = Vec::new();

    for (key, value) in snapshot {
        let Some((rule, key_label)) = rule_for(key) else {
            unexported.push(key);
            continue;
        };
        let Some(metric) = metric_for(rule, key_label.as_ref(), value) else {
            // Reporting this is the point: silently skipping would make the
            // metric vanish with nothing to say it ever existed.
            unexported.push(key);
            continue;
        };
        built
            .entry(rule.metric)
            .or_insert_with(|| Family {
                kind: rule.kind,
                help: rule.help,
                series: Vec::new(),
            })
            .series
            .push(metric);
    }

    let mut families: Vec<MetricFamily> = built
        .into_iter()
        .map(|(name, family)| encode(name, family.kind, family.help, family.series))
        .collect();

    // Always emitted, even at zero, so a dashboard can alert on it rising
    // rather than having to notice a series that is simply not there.
    families.push(encode(
        UNEXPORTED_GAUGE,
        Kind::Gauge,
        "Statistic keys this build could not express as a metric; a non-zero \
         value means MAPPING in scratchy/src/metrics.rs is behind the crawl.",
        vec![series(Kind::Gauge, unexported.len() as f64, &[])],
    ));
    if !unexported.is_empty() {
        families.push(encode(
            UNEXPORTED_INFO,
            Kind::Gauge,
            "Always 1; names one statistic key that has no row in MAPPING.",
            unexported
                .iter()
                .take(UNEXPORTED_SAMPLE_LIMIT)
                .map(|key| series(Kind::Gauge, 1.0, &[("key", key)]))
                .collect(),
        ));
    }
    families
}

/// Assembles one `MetricFamily` for the encoder.
fn encode(name: &str, kind: Kind, help: &str, series: Vec<Metric>) -> MetricFamily {
    let mut family = MetricFamily::default();
    family.set_name(name.to_owned());
    family.set_help(help.to_owned());
    family.set_field_type(match kind {
        Kind::Counter => MetricType::COUNTER,
        Kind::Gauge => MetricType::GAUGE,
    });
    family.set_metric(series);
    family
}

/// Renders a statistics snapshot in the Prometheus text exposition format.
///
/// This is the body of a `/metrics` response, and the whole of the mapping
/// described in the module header. It is public because it is also the
/// answer for anyone who wants the same text somewhere else — written to a
/// file by a cron job, pushed to a gateway by a short-lived crawl — without
/// this crate having to grow a second transport for it.
///
/// The snapshot is taken once, so every metric in one scrape is from the
/// same instant.
pub fn exposition(stats: &Stats) -> Result<String> {
    TextEncoder::new()
        .encode_to_string(&families(&stats.snapshot()))
        // The prometheus crate's error type is kept out of the public `Error`
        // enum, the way `toml`'s is; see `error.rs`.
        .map_err(|err| Error::other(format!("rendering Prometheus metrics failed: {}", shown(&err))))
}

/// How long a metrics client has to send a request's headers once it has
/// connected, or between requests on a kept-alive connection.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the accept loop waits after an error before trying again.
///
/// An accept can fail for a reason that persists — the process is out of
/// file descriptors, say — and a loop that retried immediately would spin a
/// core for as long as that lasted, competing with the crawl it is supposed
/// to be reporting on. Short enough that a transient failure costs a scrape
/// at most.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(100);

/// State shared between the extension handle and the server task.
///
/// `PrometheusMetrics` is a handle around this so that it can be cloned: the
/// builder takes an extension by value, and a caller who wants to ask which
/// port was bound needs to have kept a copy.
struct Inner {
    /// The address `open` binds. Port `0` asks the operating system to pick.
    address: SocketAddr,
    /// The address actually bound, known only after `open`.
    bound: OnceLock<SocketAddr>,
    /// Cancelled to stop the server, by `close` and by nothing else.
    ///
    /// Deliberately *not* derived from the crawl's own token. The crawl's
    /// token is cancelled when shutdown *begins* — Ctrl-C, a destination
    /// asking to stop, the queue running dry — and everything most worth
    /// scraping happens after that: the drain, the exporters flushing, the
    /// counter saying which destination stopped the crawl, and the finish
    /// reason. See `close` for exactly how far that window reaches.
    shutdown: OnceLock<CancellationToken>,
    /// The accept loop, kept so `close` can wait for it to finish rather
    /// than leaving a task holding a port after the crawl is over.
    server: Mutex<Option<JoinHandle<()>>>,
}

/// Serves the crawl's statistics at `/metrics` for a Prometheus scraper.
///
/// # Why an extension
///
/// The endpoint needs the crawl's `Arc<Stats>` and needs to stop once the
/// crawl is completely over, not when it starts to wind down.
/// `Extension::open` is handed the `CrawlContext`, which carries the
/// statistics, and `Extension::close` runs after the last statistic is
/// written and the last signal delivered; that is the whole lifecycle, with
/// nothing for a caller to wire up or remember to shut down.
///
/// Unlike most extensions it ignores every signal: a scrape reads the
/// counters at the moment it arrives, so there is nothing for it to do in
/// between.
///
/// # Why the address is a constructor argument and not a setting
///
/// Every field of [`Settings`](crate::settings::Settings) changes what a
/// default crawl does. A `metrics_address` key would not: it would do
/// nothing at all unless the binary was also compiled with the `prometheus`
/// feature *and* this extension was also registered, so a user who set it
/// and got no endpoint would have no way to tell which of the three steps
/// they had missed. Taking it here makes the address unsettable without the
/// server that uses it.
///
/// # Example
///
/// ```no_run
/// use std::net::SocketAddr;
///
/// use scratchy::metrics::PrometheusMetrics;
/// use scratchy::prelude::*;
/// # use scratchy::spiders::LinkSpider;
/// # async fn run(spider: LinkSpider) -> Result<()> {
/// // `into()` builds a `SocketAddr` from an address and a port without
/// // going through a string that could fail to parse.
/// let address: SocketAddr = ([127, 0, 0, 1], 9184).into();
/// let report = Crawler::builder(spider)
///     .extension(PrometheusMetrics::new(address))
///     .build()?
///     .run()
///     .await?;
/// # let _ = report;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct PrometheusMetrics {
    /// Shared so that a clone kept by the caller sees what `open` bound.
    inner: Arc<Inner>,
}

impl std::fmt::Debug for PrometheusMetrics {
    /// Written by hand because `JoinHandle` is not `Debug`, and because the
    /// bound address is the only part worth printing.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrometheusMetrics")
            .field("address", &self.inner.address)
            .field("bound", &self.inner.bound.get())
            .finish()
    }
}

impl PrometheusMetrics {
    /// Serves `/metrics` on `address` from the moment the crawl opens until
    /// it closes its extensions, which is after it has finished shutting
    /// down; the documentation of `close` on this type gives the exact
    /// window.
    ///
    /// Pass port `0` to let the operating system choose a free port and read
    /// it back with [`PrometheusMetrics::bound_address`]; a test that hard-codes a port
    /// fails whenever two of them run at once.
    #[must_use]
    pub fn new(address: SocketAddr) -> Self {
        Self {
            inner: Arc::new(Inner {
                address,
                bound: OnceLock::new(),
                shutdown: OnceLock::new(),
                server: Mutex::new(None),
            }),
        }
    }

    /// The address the endpoint is listening on, or `None` before the crawl
    /// has opened it.
    ///
    /// Differs from the address passed to [`PrometheusMetrics::new`] whenever
    /// that one had port `0`.
    #[must_use]
    pub fn bound_address(&self) -> Option<SocketAddr> {
        self.inner.bound.get().copied()
    }
}

#[async_trait]
impl Extension for PrometheusMetrics {
    /// The name shown in log lines about this extension.
    fn name(&self) -> &str {
        "prometheus_metrics"
    }

    /// Binds the port and starts the server.
    ///
    /// Binding here, rather than inside the spawned task, is what lets a
    /// failure be reported: `open` returning an error aborts the crawl
    /// before a single request is fetched. That is deliberate. A crawler
    /// started under a monitoring system, whose port is already taken,
    /// should say so and stop rather than run for a fortnight with nobody
    /// able to see it — which is precisely the situation this extension
    /// exists to prevent.
    async fn open(&self, context: &CrawlContext) -> Result<()> {
        let listener = TcpListener::bind(self.inner.address).await?;
        let bound = listener.local_addr()?;
        // A second `open` would keep the first value; there is no second.
        let _ = self.inner.bound.set(bound);
        // A fresh token, not `context.cancel.child_token()`. A child token is
        // cancelled whenever its parent is, and the crawl's token is
        // cancelled the moment shutdown *starts*; the endpoint then went dark
        // for the whole of the drain and the close, which is exactly when
        // `scratchy_exporter_stopped_total` and `finish_reason` appear. Only
        // `close` cancels this one. The engine calls `close` on every path
        // out of `run`, a failed `open` of a later component included, so
        // nothing relied on the parent to stop the server.
        let shutdown = CancellationToken::new();
        let _ = self.inner.shutdown.set(shutdown.clone());
        let stats = Arc::clone(&context.stats);
        let handle = tokio::spawn(serve(listener, stats, shutdown));
        *self
            .inner
            .server
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(handle);
        info!(address = %bound, "serving Prometheus metrics at /metrics");
        Ok(())
    }

    /// Stops the server and waits for it, so the port is free when the crawl
    /// returns.
    ///
    /// # What a scraper can still see, and until when
    ///
    /// This is the only thing that stops the endpoint, and the engine calls
    /// it last. Shutdown in `engine.rs` runs in this order:
    ///
    /// 1. the crawl's token is cancelled (Ctrl-C, a pipeline or exporter
    ///    returning `Stop`, a page limit, or the queue running dry), and the
    ///    workers already past their download are drained;
    /// 2. exporters, then pipelines, then the scheduler are closed — this is
    ///    where a buffered file is flushed, and it can take a while;
    /// 3. `finish_time`, `finish_reason` and `elapsed_time_seconds` are
    ///    written;
    /// 4. the spider's `closed` hook runs and the closing signals are sent,
    ///    and the dispatcher delivers what is still queued;
    /// 5. extensions are closed, in the order they were registered.
    ///
    /// The endpoint answers through all of 1 to 4, reading the live map on
    /// each scrape, so every counter written during the drain and the close
    /// is visible and so is the finish reason. It stops at 5, when this
    /// method runs; an extension registered before this one that is slow to
    /// close keeps the endpoint up a little longer, one registered after it
    /// does not. Between 3 and 5 is usually a few milliseconds, so a
    /// scraper polling every fifteen seconds will mostly see a batch crawl's
    /// finish reason only if the crawl took that long to close.
    ///
    /// Waiting for the task matters more than it looks: without it a program
    /// that runs two crawls in a row, or a test suite that runs several,
    /// would race the previous listener for the address.
    async fn close(&self) -> Result<()> {
        if let Some(shutdown) = self.inner.shutdown.get() {
            shutdown.cancel();
        }
        // The handle is taken out of the mutex before awaiting: a `std`
        // mutex guard must not be held across an `.await`.
        let handle = self
            .inner
            .server
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            // A panic inside the server task is reported, not propagated:
            // the crawl's own result should not turn on the monitoring
            // endpoint's.
            if let Err(err) = handle.await {
                warn!(error = %shown(&err), "the metrics server task did not shut down cleanly");
            }
        }
        Ok(())
    }
}

/// Accepts connections until `shutdown` is cancelled.
///
/// Every connection is served on its own task so that a scraper holding a
/// keep-alive connection open cannot stop the next one being accepted.
async fn serve(listener: TcpListener, stats: Arc<Stats>, shutdown: CancellationToken) {
    loop {
        // `tokio::select!` races the two futures and drops the loser. The
        // `biased` ordering is not needed: either branch ending the loop is
        // correct, and cancellation is checked again on the next turn.
        let accepted = tokio::select! {
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _peer)) => stream,
            Err(err) => {
                warn!(error = %shown(&err), "accepting a metrics connection failed");
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(ACCEPT_RETRY_DELAY) => continue,
                }
            }
        };
        let stats = Arc::clone(&stats);
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            // `TokioIo` adapts a tokio `TcpStream` to the traits hyper 1
            // expects; hyper is runtime-agnostic and no longer speaks tokio's
            // `AsyncRead`/`AsyncWrite` directly.
            let io = TokioIo::new(stream);
            // `service_fn` turns a closure into a hyper `Service`. It is
            // called once per request on this connection, so the `Arc` is
            // cloned inside rather than moved.
            let service = service_fn(move |request: Request<Incoming>| {
                let stats = Arc::clone(&stats);
                // `Infallible` as the error type says this service never
                // fails: every problem is answered with a status code.
                async move { Ok::<_, Infallible>(respond(&request, &stats)) }
            });
            // hyper keeps no time without a timer: its header-read timeout,
            // on by default, never fired, so a client that connected and sent
            // nothing held its connection, and a file descriptor the crawl's
            // own requests need, until the crawl ended.
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .serve_connection(io, service);
            // `pin!` fixes the future in place so `as_mut` can be called on
            // it twice: once to poll it, once to ask it to shut down.
            tokio::pin!(connection);
            tokio::select! {
                result = connection.as_mut() => {
                    if let Err(err) = result {
                        // A scraper that hangs up mid-response is ordinary,
                        // so this is a debug line and not a warning.
                        debug!(error = %shown(&err), "a metrics connection ended with an error");
                    }
                }
                () = shutdown.cancelled() => {
                    // Finishes the request in flight, then stops rather than
                    // waiting for the scraper's keep-alive to time out.
                    connection.as_mut().graceful_shutdown();
                    let _ = connection.await;
                }
            }
        });
    }
    debug!("the metrics endpoint stopped");
}

/// Answers one request.
///
/// Only `/metrics` exists. Anything else gets a 404 naming the one path
/// there is, because the alternative — an empty 404 — leaves somebody who
/// opened the port in a browser with nothing to go on.
fn respond(request: &Request<Incoming>, stats: &Stats) -> Response<Full<Bytes>> {
    if request.uri().path() != "/metrics" {
        return text(
            StatusCode::NOT_FOUND,
            HeaderValue::from_static("text/plain; charset=utf-8"),
            "not found; the crawl's metrics are at /metrics\n".to_owned(),
        );
    }
    // HEAD is answered like GET with the body discarded by hyper itself, so
    // both are allowed and nothing else is.
    if *request.method() != Method::GET && *request.method() != Method::HEAD {
        return text(
            StatusCode::METHOD_NOT_ALLOWED,
            HeaderValue::from_static("text/plain; charset=utf-8"),
            "/metrics is read with GET\n".to_owned(),
        );
    }
    match exposition(stats) {
        Ok(body) => text(
            StatusCode::OK,
            // `prometheus::TEXT_FORMAT` is the content type a scraper looks
            // for; taking it from the crate keeps the two in step.
            HeaderValue::from_static(prometheus::TEXT_FORMAT),
            body,
        ),
        Err(err) => {
            warn!(error = %shown(&err), "rendering the metrics response failed");
            text(
                StatusCode::INTERNAL_SERVER_ERROR,
                HeaderValue::from_static("text/plain; charset=utf-8"),
                format!("{}\n", shown(&err)),
            )
        }
    }
}

/// Builds a response without going through `Response::builder`, which
/// returns a `Result` that would have to be unwrapped; the crate's lints
/// forbid that, and these three headers cannot fail anyway.
fn text(status: StatusCode, content_type: HeaderValue, body: String) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, content_type);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a `Stats` from key/value pairs, so each test reads as the
    /// mapping it is about rather than as six lines of setup.
    fn stats_with(entries: &[(&str, StatValue)]) -> Stats {
        let stats = Stats::new();
        for (key, value) in entries {
            stats.set(key, value.clone());
        }
        stats
    }

    /// Proves the table itself is consistent: rows that share a metric name
    /// agree on kind, help and label name, and every name is legal.
    ///
    /// This is the check that makes the table safe to extend. Prometheus
    /// rejects a scrape whose series under one name carry different label
    /// sets, and it does so for the whole response, so one careless row
    /// would take every other metric down with it — at the monitoring
    /// system, hours later, with an error naming nothing in this file.
    #[test]
    fn the_table_is_internally_consistent() {
        let legal_name = |name: &str| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
                && !name.starts_with(|c: char| c.is_ascii_digit())
        };
        // Metric name -> the first row that claimed it, for comparison.
        let mut claimed: BTreeMap<&str, &Rule> = BTreeMap::new();
        let mut keys: Vec<&str> = Vec::new();
        for rule in MAPPING {
            assert!(
                rule.metric.starts_with(NAMESPACE),
                "{}: every metric name starts with `{NAMESPACE}`",
                rule.metric
            );
            assert!(
                legal_name(rule.metric),
                "{}: illegal metric name",
                rule.metric
            );
            assert!(!rule.help.is_empty(), "{}: needs help text", rule.metric);
            if let Some(label) = label_of(rule.shape) {
                assert!(legal_name(label), "{}: illegal label name", rule.metric);
            }
            if let Shape::Label(_) = rule.shape {
                assert_eq!(
                    rule.kind,
                    Kind::Gauge,
                    "{}: an info metric is a gauge fixed at 1, never a counter",
                    rule.metric
                );
            }
            if matches!(rule.kind, Kind::Counter) {
                assert!(
                    rule.metric.ends_with("_total"),
                    "{}: a counter's name ends in `_total`",
                    rule.metric
                );
            }
            keys.push(rule.key);
            if let Some(first) = claimed.get(rule.metric) {
                assert_eq!(
                    first.kind, rule.kind,
                    "{}: two rows disagree on counter vs gauge",
                    rule.metric
                );
                assert_eq!(
                    first.help, rule.help,
                    "{}: two rows disagree on the help text",
                    rule.metric
                );
                assert_eq!(
                    label_of(first.shape),
                    label_of(rule.shape),
                    "{}: two rows put different labels on one metric, which \
                     makes the whole scrape invalid",
                    rule.metric
                );
            } else {
                claimed.insert(rule.metric, rule);
            }
        }
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "a statistic key is mapped twice");
    }

    /// Proves every family's declared total is a bare counter in the table,
    /// and that a family whose members fall short of it is reported.
    ///
    /// A total naming a key with no row, or a labelled one, could never be
    /// compared with anything, and every crawl would pass the check over it.
    #[test]
    fn every_declared_total_is_a_bare_counter_and_is_checked() {
        for rule in MAPPING {
            if let Shape::Suffix(_, Sum::Total(total)) = rule.shape {
                assert!(
                    MAPPING.iter().any(|row| row.key == total
                        && row.shape == Shape::Bare
                        && row.kind == Kind::Counter),
                    "{}: its total `{total}` must be a bare counter in MAPPING",
                    rule.key
                );
            }
        }
        // The shape of the robots defect: a 404 counted by status, the 200
        // beside it not.
        let stats = stats_with(&[
            ("robotstxt/response_count", StatValue::Int(2)),
            ("robotstxt/response_status_count/404", StatValue::Int(1)),
        ]);
        assert_eq!(
            breakdown_mismatches(&stats.snapshot()),
            [
                "`robotstxt/response_status_count/*` adds up to 1, but `robotstxt/response_count` is 2"
            ]
        );
        stats.inc("robotstxt/response_status_count/200");
        let mismatches = breakdown_mismatches(&stats.snapshot());
        assert!(mismatches.is_empty(), "{mismatches:?}");
    }

    /// The label name a shape contributes, for the consistency check.
    fn label_of(shape: Shape) -> Option<&'static str> {
        match shape {
            Shape::Bare => None,
            Shape::Suffix(name, _) | Shape::Member(name, _) | Shape::Label(name) => Some(name),
        }
    }

    /// Proves the point of the whole module: a slashed key family becomes
    /// **one** metric with a label, not one metric per value.
    ///
    /// Rendered the obvious way, `downloader/response_status_count/200` and
    /// `/404` would be `scratchy_downloader_response_status_count_200` and
    /// `..._404`: two metrics that cannot be summed, cannot answer "what
    /// fraction was 5xx", and multiply without bound as sites invent codes.
    #[test]
    fn a_slashed_key_family_becomes_one_metric_with_a_label() -> Result<()> {
        let stats = stats_with(&[
            ("downloader/response_status_count/200", StatValue::Int(7)),
            ("downloader/response_status_count/404", StatValue::Int(2)),
            ("retry/reason_count/timeout", StatValue::Int(3)),
            ("request_depth_count/3", StatValue::Int(5)),
        ]);
        let body = exposition(&stats)?;

        assert!(
            body.contains("scratchy_downloader_response_status_total{status=\"200\"} 7"),
            "the status must be a label, not part of the name:\n{body}"
        );
        assert!(
            body.contains("scratchy_downloader_response_status_total{status=\"404\"} 2"),
            "both statuses belong to the same metric:\n{body}"
        );
        // One `# TYPE` line, which is what proves they are one family.
        assert_eq!(
            body.matches("# TYPE scratchy_downloader_response_status_total")
                .count(),
            1,
            "the two statuses must share one declaration:\n{body}"
        );
        assert!(
            body.contains("scratchy_retry_reason_total{reason=\"timeout\"} 3"),
            "a retry reason is a label too:\n{body}"
        );
        assert!(
            body.contains("scratchy_request_depth_total{depth=\"3\"} 5"),
            "so is a depth:\n{body}"
        );
        assert!(
            !body.contains("response_status_count_200"),
            "no per-value metric name may be produced:\n{body}"
        );
        Ok(())
    }

    /// Proves the case the key's own shape cannot tell you about: four keys
    /// that look like whole metric names are one metric with an `event`
    /// label, because the table says so.
    #[test]
    fn keys_that_look_like_metrics_can_still_be_one_labelled_family() -> Result<()> {
        let stats = stats_with(&[
            ("httpcache/hit", StatValue::Int(11)),
            ("httpcache/miss", StatValue::Int(4)),
            ("downloader/response_count", StatValue::Int(15)),
        ]);
        let body = exposition(&stats)?;
        assert!(
            body.contains("scratchy_httpcache_events_total{event=\"hit\"} 11")
                && body.contains("scratchy_httpcache_events_total{event=\"miss\"} 4"),
            "the cache outcomes share one metric:\n{body}"
        );
        assert_eq!(
            body.matches("# TYPE scratchy_httpcache_events_total")
                .count(),
            1,
            "and one declaration:\n{body}"
        );
        // The structurally identical key that really is a whole metric.
        assert!(
            body.contains("scratchy_downloader_responses_total 15"),
            "a two-segment key is not automatically a labelled family:\n{body}"
        );
        Ok(())
    }

    /// Proves text statistics are exposed rather than dropped.
    ///
    /// `finish_reason` is the one thing an operator most wants at the end of
    /// a run, and it is a word. A numbers-only exporter drops it and nobody
    /// notices until they go looking for why a crawl stopped; here it is an
    /// info series. `start_time` is text holding a number and is parsed.
    #[test]
    fn text_statistics_become_labels_instead_of_vanishing() -> Result<()> {
        let stats = stats_with(&[
            ("finish_reason", StatValue::Text("page_limit".to_owned())),
            ("start_time", StatValue::Text("1700000000".to_owned())),
            ("elapsed_time_seconds", StatValue::Float(12.5)),
        ]);
        let body = exposition(&stats)?;
        assert!(
            body.contains("scratchy_crawl_finish_reason_info{reason=\"page_limit\"} 1"),
            "a text statistic becomes an info series:\n{body}"
        );
        assert!(
            body.contains("scratchy_crawl_start_time_seconds 1700000000"),
            "a timestamp stored as text is parsed back into a number:\n{body}"
        );
        assert!(
            body.contains("scratchy_crawl_elapsed_seconds 12.5"),
            "a float is exposed as it is:\n{body}"
        );
        assert!(
            body.contains(&format!("{UNEXPORTED_GAUGE} 0")),
            "none of these counts as unexported:\n{body}"
        );
        Ok(())
    }

    /// Proves a key with no row, and a row whose value is not the number it
    /// promised, are both reported by name instead of disappearing.
    ///
    /// Silently skipping is the tempting implementation and the dangerous
    /// one: the metric simply never appears, and a dashboard cannot tell
    /// "this never happened" from "nobody mapped it".
    #[test]
    fn unmapped_and_unusable_keys_are_counted_and_named() -> Result<()> {
        let stats = stats_with(&[
            ("something/nobody/mapped", StatValue::Int(1)),
            // Mapped as a number, but holding a word.
            ("item_scraped_count", StatValue::Text("lots".to_owned())),
        ]);
        let body = exposition(&stats)?;
        assert!(
            body.contains(&format!("{UNEXPORTED_GAUGE} 2")),
            "both keys must be counted:\n{body}"
        );
        assert!(
            body.contains(&format!(
                "{UNEXPORTED_INFO}{{key=\"something/nobody/mapped\"}} 1"
            )),
            "an unmapped key must be named:\n{body}"
        );
        assert!(
            body.contains(&format!(
                "{UNEXPORTED_INFO}{{key=\"item_scraped_count\"}} 1"
            )),
            "so must a key whose value is not the number the table promised:\n{body}"
        );
        assert!(
            !body.contains("scratchy_items_scraped_total"),
            "and no bogus sample may be invented for it:\n{body}"
        );
        Ok(())
    }

    /// Proves the named-key list is capped while the count stays complete.
    ///
    /// A program that built statistic keys out of URLs would otherwise turn
    /// one missing table row into a new time series per URL in the
    /// monitoring system: a worse outage than the one being reported.
    #[test]
    fn the_list_of_unexported_keys_is_capped_but_the_count_is_not() -> Result<()> {
        let entries: Vec<(String, StatValue)> = (0..UNEXPORTED_SAMPLE_LIMIT + 5)
            .map(|n| (format!("unknown/key/{n}"), StatValue::Int(1)))
            .collect();
        let stats = Stats::new();
        for (key, value) in &entries {
            stats.set(key, value.clone());
        }
        let body = exposition(&stats)?;
        assert!(
            body.contains(&format!("{UNEXPORTED_GAUGE} {}", entries.len())),
            "the count must include every unexported key:\n{body}"
        );
        assert_eq!(
            body.matches(&format!("{UNEXPORTED_INFO}{{key=")).count(),
            UNEXPORTED_SAMPLE_LIMIT,
            "but only the first {UNEXPORTED_SAMPLE_LIMIT} may be named:\n{body}"
        );
        Ok(())
    }

    /// Proves an empty crawl still renders, and that the output carries the
    /// `# HELP` and `# TYPE` lines a scraper needs.
    #[test]
    fn an_empty_snapshot_still_renders_a_valid_response() -> Result<()> {
        let body = exposition(&Stats::new())?;
        assert!(
            body.contains(&format!("# TYPE {UNEXPORTED_GAUGE} gauge")),
            "the escape-hatch gauge is always present:\n{body}"
        );
        assert!(
            body.contains(&format!("# HELP {UNEXPORTED_GAUGE} ")),
            "with its help text:\n{body}"
        );
        Ok(())
    }

    /// Proves the endpoint answers on a port the operating system chose, and
    /// that it stops when its token is cancelled.
    ///
    /// Port `0` rather than a fixed number: the suite is run twice at once
    /// often enough (`cargo test` plus an editor) that a hard-coded port
    /// turns into a failure that looks like a bug in this module.
    #[tokio::test]
    async fn the_endpoint_serves_metrics_on_an_operating_system_chosen_port() -> Result<()> {
        let stats = Arc::new(Stats::new());
        stats.inc("item_scraped_count");
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let bound = listener.local_addr()?;
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(listener, Arc::clone(&stats), shutdown.clone()));

        let body = get(bound, "/metrics").await?;
        assert!(
            body.contains("200 OK") && body.contains("text/plain; version=0.0.4"),
            "the scrape must be a 200 in the exposition content type:\n{body}"
        );
        assert!(
            body.contains("scratchy_items_scraped_total 1"),
            "and must carry the live counter:\n{body}"
        );

        let missing = get(bound, "/").await?;
        assert!(
            missing.contains("404 Not Found") && missing.contains("/metrics"),
            "another path must say where the metrics are:\n{missing}"
        );

        shutdown.cancel();
        // Bounded rather than a bare `await`: an accept loop that ignored
        // its token would hang the whole suite here with nothing said about
        // why, and would hold the port for as long as the process lived.
        crate::wait::within("the accept loop to stop on its cancelled token", server)
            .await?
            .map_err(|err| Error::other(format!("the server task failed: {err}")))?;
        Ok(())
    }

    /// One HTTP/1.1 GET, written out by hand.
    ///
    /// Using the crate's own downloader would drag robots.txt and the
    /// middleware chain into a test about a socket; a raw request keeps the
    /// test to exactly what a scraper does.
    async fn get(address: SocketAddr, path: &str) -> Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = tokio::net::TcpStream::connect(address).await?;
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await?;
        let mut response = Vec::new();
        // `Connection: close` makes the server hang up after the response,
        // so reading to end is the whole message and cannot block for ever.
        stream.read_to_end(&mut response).await?;
        Ok(String::from_utf8_lossy(&response).into_owned())
    }
}
