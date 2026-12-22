//! Every collection that lives as long as a crawl or a process, with what
//! bounds it or when it is released.
//!
//! # Why this file exists
//!
//! A crawl that runs for ever (`run_forever`) outlives every collection that
//! is emptied only when the crawl closes, and such a collection grows for as
//! long as the crawl runs. The class came back one instance at a time, each
//! bounded when it was found by a setting of its own: the duplicate filter's
//! fingerprints (`dupefilter_max_fingerprints`), the robots cache
//! (`robotstxt_cache_secs`), the per-host throttling slots (`slot_idle_secs`).
//! Then the engine's `held` list, one request per page an exporter could not
//! make durable before it closed, grew for the life of a `--forever` crawl.
//!
//! So every such collection has a row in [`ROWS`] saying what bounds it or
//! when it is released, and the scan fails on one without a row. The question
//! is then asked when the collection is written, not when a long crawl runs
//! out of memory.
//!
//! # What the scan reads
//!
//! The source of `crawl/src` outside `#[cfg(test)]`, and in it:
//!
//! * every `static`, one in a `thread_local!` included, whatever its type;
//! * every field of a struct and every payload of an enum variant whose type
//!   names a collection ([`COLLECTIONS`]), directly or through a `type` alias,
//!   on a type that lives for a crawl or longer: the crawl's context and its
//!   crawler, every type implementing a plug-in trait ([`PLUG_IN_TRAITS`]),
//!   every struct and enum of `engine.rs`, the types of the statics, and every
//!   type of this crate one of those holds, followed to the end;
//! * every `let` naming a collection in the engine's functions that run for
//!   the whole crawl ([`LOOPS`]).
//!
//! # What it cannot see
//!
//! A collection inside a type from another crate that does not name itself as
//! one (a `serde_json::Map`, a `HeaderMap`, a connection pool inside a
//! client); a type reached only through a generic parameter; a local that
//! lives for the crawl in a function [`LOOPS`] does not list; and a task
//! spawned with a collection of its own. A row's bound is prose: the scan
//! checks that one is written, not that it is true.

use crate::source;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::ensure;

use source::{Token, closing, is_at, sources};

/// Type names that are collections, or queues that hold what is sent until it
/// is received.
const COLLECTIONS: &[&str] = &[
    "Vec",
    "VecDeque",
    "HashMap",
    "HashSet",
    "BTreeMap",
    "BTreeSet",
    "BinaryHeap",
    "LinkedList",
    "JoinSet",
    "BytesMut",
    "Sender",
    "Receiver",
    "UnboundedSender",
    "UnboundedReceiver",
];

/// Every trait whose implementations a crawl holds for as long as it runs:
/// the plug-ins, and what they are built from.
const PLUG_IN_TRAITS: &[&str] = &[
    "Spider",
    "SpiderMiddleware",
    "DownloaderMiddleware",
    "Downloader",
    "DownloadObserver",
    "ItemPipeline",
    "Exporter",
    "ItemFormat",
    "Storage",
    "ByteSink",
    "Extension",
    "Scheduler",
    "DupeFilter",
    "Callback",
];

/// Types that live for a crawl without implementing a plug-in trait.
const CRAWL_TYPES: &[&str] = &["CrawlContext", "Crawler"];

/// The file the engine is in, relative to `crawl/src`.
const ENGINE: &str = "engine.rs";

/// The engine's functions that run for the whole crawl, whose locals live as
/// long as it does.
const LOOPS: &[&str] = &["run_for", "crawl_loop", "drain", "spawn_dispatcher"];

/// How long a collection lives, and so what its row must say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lives {
    /// As long as the process: a `static`, or what one holds.
    Process,
    /// As long as a crawl, or as the plug-in holding it, which a program may
    /// share between crawls.
    Crawl,
    /// Filled when it is built, and never grown after.
    Fixed,
    /// One page, item or call: listed because the type holding it is reached
    /// from one that lives longer.
    Short,
    /// For a crawl, with nothing bounding it: a known defect, with what it
    /// grows by. A row of this kind is a finding to fix, not an answer.
    #[expect(
        dead_code,
        reason = "no collection is known to be unbounded now; the next finding's row uses this, \
                  and this attribute then fails the build until it is removed"
    )]
    Unbounded,
}

/// What a fixed list of a plug-in or a setting holds.
const BUILT: &str = "what it was built or configured with; never grown";

/// Every long-lived collection the scan finds: the file relative to
/// `crawl/src`, the type or function holding it (`static` for a static),
/// the field, variant, static or local, how long it lives, and its bound or
/// release point.
const ROWS: &[(&str, &str, &str, Lives, &str)] = &[
    (
        "context.rs",
        "CrawlContext",
        "extensions",
        Lives::Fixed,
        BUILT,
    ),
    (
        "downloader/http.rs",
        "HttpDownloader",
        "proxied",
        Lives::Crawl,
        "one client per proxy URL, at most `MAX_PROXY_CLIENTS` (16); one is evicted to make room",
    ),
    (
        "downloader/slots.rs",
        "Gate",
        "waiting",
        Lives::Crawl,
        "one entry per request handed out to the host and not yet downloading: a waiter leaves \
         it as it goes or is cancelled, a reservation as its download ends; at most the requests \
         in flight, `concurrent_requests`",
    ),
    (
        "downloader/slots.rs",
        "SlotManager",
        "slots",
        Lives::Crawl,
        "one per host requested; a slot unused for `slot_idle_secs` (300 by default) is swept. \
         `slot_idle_secs = 0` keeps every slot for the crawl, as the setting documents",
    ),
    (
        "engine.rs",
        "CrawlReport",
        "stats",
        Lives::Short,
        "the statistics `run` returns once, at the end",
    ),
    (
        "engine.rs",
        "Entries",
        "exporters",
        Lives::Fixed,
        "one entry per exporter, made as the crawl starts",
    ),
    (
        "engine.rs",
        "Entries",
        "extensions",
        Lives::Fixed,
        "one entry per extension, made as the crawl starts",
    ),
    (
        "engine.rs",
        "Entries",
        "pipelines",
        Lives::Fixed,
        "one entry per pipeline, made as the crawl starts",
    ),
    (
        "engine.rs",
        "Scraped",
        "requests",
        Lives::Short,
        "the requests one page produced, until the coordinator schedules them",
    ),
    (
        "engine.rs",
        "Scraping",
        "GivenUp",
        Lives::Short,
        "the requests one page produced before the engine gave up on it",
    ),
    (
        "engine.rs",
        "Owing",
        "held",
        Lives::Short,
        "at most the one request a page's settle kept for `close`, until the crawl loop moves \
         it into the crawl's `Owed::held`",
    ),
    (
        "engine.rs",
        "Owing",
        "pending",
        Lives::Short,
        "at most the one request a page's settle left waiting for its batch, until the crawl \
         loop moves it into the crawl's `Landings`",
    ),
    (
        "engine.rs",
        "WorkerResult",
        "requests",
        Lives::Short,
        "the requests one page produced, until `settle` schedules them",
    ),
    (
        "engine.rs",
        "crawl_loop",
        "in_flight",
        Lives::Crawl,
        "one request per running worker, at most `concurrent_requests`, each removed when its \
         worker is joined",
    ),
    (
        "engine.rs",
        "crawl_loop",
        "workers",
        Lives::Crawl,
        "the running workers, at most `concurrent_requests`",
    ),
    (
        "engine.rs",
        "Owed",
        "held",
        Lives::Crawl,
        "one request per page whose items the exporters could not make durable before they close, \
         released by `close`. A `run_forever` crawl stops at the first (`hold`), so it holds at \
         most the pages in flight then; a crawl that ends holds at most the pages it fetched",
    ),
    (
        "engine.rs",
        "spawn_dispatcher",
        "opened",
        Lives::Fixed,
        "one flag per extension, read once the extensions have answered",
    ),
    (
        "engine.rs",
        "spawn_dispatcher",
        "feeds",
        Lives::Fixed,
        "one queue's sender per opened extension, made once the extensions have answered and \
         dropped when the delivery task drains the bus at the stop",
    ),
    (
        "engine.rs",
        "spawn_dispatcher",
        "listeners",
        Lives::Fixed,
        "one task's handle per opened extension, made once the extensions have answered and \
         handed to the stop",
    ),
    (
        "engine.rs",
        "Dispatcher",
        "handle",
        Lives::Fixed,
        "the delivery task, which answers one listener per opened extension once, at the stop",
    ),
    (
        "export/feed.rs",
        "State",
        "opening",
        Lives::Short,
        "the bytes a document starts with, from `open` until the first item is written",
    ),
    (
        "export/format.rs",
        "CsvFormat",
        "columns",
        Lives::Fixed,
        "the header, given or taken from the first item; never grown after",
    ),
    (
        "export/format.rs",
        "CsvFormat",
        "warned",
        Lives::Crawl,
        "one per field name an item carries that is not a column, each logged once, at most \
         `UNKNOWN_FIELDS_NAMED` (64); past it no name is added, and the values dropped are counted \
         and logged at close",
    ),
    (
        "export/gcs.rs",
        "ObjectSink",
        "buffer",
        Lives::Crawl,
        "the bytes not yet sent, less than one part (8 MiB by default): a full part is uploaded",
    ),
    (
        "engine.rs",
        "Landings",
        "groups",
        Lives::Crawl,
        "one group per batch of items still to be written, each of the pages that batch covers: \
         a group is removed when its batch lands or fails (`Landings::landed`), and an exporter \
         writes a batch at its size or its interval, so it holds the pages of the batches being \
         gathered; what is left is taken at `close`",
    ),
    (
        "engine.rs",
        "Landings",
        "waiting",
        Lives::Crawl,
        "one task per group of `groups`, ending when its batch lands or fails, and aborted at \
         `close`",
    ),
    (
        "export/mod.rs",
        "Landing",
        "batches",
        Lives::Crawl,
        "one receiver per batch the landing waits for: an exporter's batches still to be \
         written when the page was flushed, which it writes at their size or interval",
    ),
    (
        "export/mod.rs",
        "ExporterSet",
        "exporters",
        Lives::Fixed,
        BUILT,
    ),
    (
        "export/nats.rs",
        "ClientRuntime",
        "_stop",
        Lives::Crawl,
        "a one-shot channel never sent on: dropping it stops the client's runtime",
    ),
    (
        "markup.rs",
        "static",
        "HTML_PARSES",
        Lives::Fixed,
        "one `AtomicU64`, the parses counted: it holds no collection and never grows",
    ),
    (
        "export/storage.rs",
        "static",
        "STDOUT_CLOSED",
        Lives::Fixed,
        "one `AtomicBool`, set once standard output's reader goes away; it holds no \
         collection and never grows",
    ),
    ("extract/mod.rs", "Sources", "meta", Lives::Fixed, BUILT),
    (
        "extract/compile.rs",
        "CompiledProp",
        "fields",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledProp",
        "selectors",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledStage",
        "then",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledStage",
        "transforms",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "Groups",
        "Named",
        Lives::Fixed,
        "a regular expression's group names, read once when it is compiled; never grown",
    ),
    (
        "extract/compile.rs",
        "CompiledSchema",
        "props",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledRoot",
        "stages",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledRecords",
        "root",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/compile.rs",
        "CompiledRecords",
        "props",
        Lives::Fixed,
        BUILT,
    ),
    (
        "extract/transform/mod.rs",
        "static",
        "CATALOGUE",
        Lives::Process,
        "the catalogue's transforms, registered once when it is first read; never grown",
    ),
    (
        "hermetic.rs",
        "static",
        "ADMITTED",
        Lives::Process,
        "the addresses a test harness admits: in a test build only, one per container the \
         end-to-end harness starts, a handful a test; nothing else writes it",
    ),
    (
        "linkextractor.rs",
        "LinkExtractor",
        "allow",
        Lives::Fixed,
        BUILT,
    ),
    (
        "linkextractor.rs",
        "LinkExtractor",
        "attrs",
        Lives::Fixed,
        BUILT,
    ),
    (
        "linkextractor.rs",
        "LinkExtractor",
        "deny",
        Lives::Fixed,
        BUILT,
    ),
    (
        "linkextractor.rs",
        "LinkExtractor",
        "restrict_css",
        Lives::Fixed,
        BUILT,
    ),
    (
        "linkextractor.rs",
        "LinkExtractor",
        "tags",
        Lives::Fixed,
        BUILT,
    ),
    (
        "markup.rs",
        "static",
        "WORKER",
        Lives::Short,
        "a `task_local!`: one per worker task, the statistics and the body counted last, dropped \
         with the task",
    ),
    (
        "middleware/builtin/cookies.rs",
        "Jar",
        "stamps",
        Lives::Crawl,
        "one per cookie held: at most `MAX_COOKIES_PER_DOMAIN` (180) per domain and \
         `MAX_COOKIES` (3300) in all, evicted past either",
    ),
    (
        "middleware/builtin/default_headers.rs",
        "DefaultHeadersMiddleware",
        "by_origin",
        Lives::Fixed,
        "one entry per `with_origin_headers` call the program made when it built the middleware",
    ),
    (
        "middleware/builtin/httpauth.rs",
        "HttpAuthMiddleware",
        "warned",
        Lives::Crawl,
        "one per plain-`http` host its credentials were withheld from, so at most the hosts the \
         crawl requests under the credentials' domain",
    ),
    (
        "middleware/builtin/random_user_agent.rs",
        "RandomUserAgentMiddleware",
        "agents",
        Lives::Fixed,
        BUILT,
    ),
    (
        "middleware/builtin/retry.rs",
        "RetryMiddleware",
        "codes",
        Lives::Fixed,
        BUILT,
    ),
    (
        "middleware/builtin/robotstxt.rs",
        "RobotsTxtMiddleware",
        "cache",
        Lives::Crawl,
        "one entry per origin; the sweep drops one unrequested for a verdict's lifetime \
         (`robotstxt_cache_secs`, an hour by default) past its expiry, so it holds the origins \
         requested within about two lifetimes",
    ),
    (
        "middleware/builtin/signin.rs",
        "Ignored",
        "warned",
        Lives::Crawl,
        "at most `IGNORED_ORIGINS_NAMED` (64) origins named by the warning about ignored URL \
         credentials; past it no origin is added, and `signin/url_credentials_ignored` counts on",
    ),
    (
        "middleware/builtin/signin.rs",
        "SignIns",
        "origins",
        Lives::Crawl,
        "one per origin a start request's URL carried a user name or password for, so at most \
         the number of requests `Spider::start_requests` gave, plus any a program records with \
         `SignIns::take_from`; a link, a callback's request, an idle round, a redirect or a \
         queued row adds none",
    ),
    (
        "middleware/downloader.rs",
        "DownloaderMiddlewareChain",
        "items",
        Lives::Fixed,
        BUILT,
    ),
    (
        "middleware/spider.rs",
        "SpiderMiddlewareChain",
        "items",
        Lives::Fixed,
        BUILT,
    ),
    (
        "pipeline/mod.rs",
        "PipelineChain",
        "items",
        Lives::Fixed,
        BUILT,
    ),
    (
        "request.rs",
        "Request",
        "meta",
        Lives::Short,
        "one request's metadata, as long as the request",
    ),
    (
        "scheduler/dupefilter.rs",
        "Recent",
        "order",
        Lives::Crawl,
        "the fingerprints remembered, at most the filter's capacity, the oldest forgotten past \
         it: `dupefilter_max_fingerprints` (a million by default) in the filter a `run_forever` \
         crawl's default scheduler makes; unlimited for a crawl that ends, and for a filter a \
         program makes with `MemoryDupeFilter::new`",
    ),
    (
        "scheduler/dupefilter.rs",
        "Recent",
        "depths",
        Lives::Crawl,
        "the same fingerprints as `order`, each with its smallest depth, added and forgotten \
         with them",
    ),
    (
        "scheduler/memory.rs",
        "Queue",
        "heap",
        Lives::Crawl,
        "the frontier: one entry per request accepted and not yet handed out, removed by `next`, \
         and a URL the duplicate filter remembers at its depth or a smaller one is not queued \
         twice. A frontier larger than memory needs a persistent scheduler",
    ),
    (
        "scheduler/memory.rs",
        "Queue",
        "waiting",
        Lives::Crawl,
        "one entry per distinct URL in `heap`, added with its first entry there and removed by \
         `next` with its last, so never larger than `heap`",
    ),
    (
        "scheduler/memory.rs",
        "Offers",
        "seen",
        Lives::Crawl,
        "one id per exempt (`dont_filter`) request pushed: a retry, a request handed back, a seed \
         polled again. Kept as long as the duplicate filter's record, since a request pushed may \
         be handed out before its offer comes again, and at most the filter's capacity of them \
         when it has one (`MemoryScheduler::bounded`, a `run_forever` crawl's)",
    ),
    (
        "scheduler/memory.rs",
        "Offers",
        "order",
        Lives::Crawl,
        "`seen` in the order pushed, kept only when bounded, the oldest dropped with it past the \
         bound",
    ),
    ("settings.rs", "Settings", "feeds", Lives::Fixed, BUILT),
    (
        "settings.rs",
        "Settings",
        "retry_http_codes",
        Lives::Fixed,
        BUILT,
    ),
    (
        "settings.rs",
        "Settings",
        "strip_query",
        Lives::Fixed,
        BUILT,
    ),
    (
        "middleware/builtin/redirect.rs",
        "HopPolicy",
        "strip_query",
        Lives::Fixed,
        BUILT,
    ),
    (
        "settings.rs",
        "Settings",
        "user_agents",
        Lives::Fixed,
        BUILT,
    ),
    (
        "signals.rs",
        "Signal",
        "RequestsScheduled",
        Lives::Short,
        "the URLs one page offered the scheduler: at most the links one page yields, sent once",
    ),
    (
        "signals.rs",
        "SignalBus",
        "sender",
        Lives::Crawl,
        "a broadcast channel holding at most `signal_buffer` signals per subscriber; one further \
         behind loses the oldest, counted in `engine/signals_lagged`",
    ),
    (
        "spiders/link.rs",
        "LinkSpider",
        "allowed_domains",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/link.rs",
        "LinkSpider",
        "start_urls",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/meta.rs",
        "MetaSpider",
        "allowed_domains",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/meta.rs",
        "MetaSpider",
        "start_urls",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/rule.rs",
        "RuleSpider",
        "allowed_domains",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/rule.rs",
        "RuleSpider",
        "callbacks",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/rule.rs",
        "RuleSpider",
        "rules",
        Lives::Fixed,
        BUILT,
    ),
    (
        "spiders/rule.rs",
        "RuleSpider",
        "start_requests",
        Lives::Fixed,
        BUILT,
    ),
    (
        "stats.rs",
        "Stats",
        "values",
        Lives::Crawl,
        "one value per statistic key: the named counters; one per HTTP status in the counters \
         kept by status (`downloader/response_status_count/<code>` and its kin, at most a \
         thousand each); one per request depth up to 100 and one per retry reason, a status or \
         a kind of error; and the keys plug-ins write",
    ),
];

/// Whether `token` is `>` closing a generic list rather than the end of `->`.
fn closes_generics(tokens: &[Token], at: usize) -> bool {
    tokens[at].is(">") && !(at > 0 && tokens[at - 1].is("-"))
}

/// The index just past the generic list opening at `at`, or `at` when there
/// is none.
fn past_generics(tokens: &[Token], at: usize) -> usize {
    if !is_at(tokens, at, "<") {
        return at;
    }
    let mut depth = 0_usize;
    for index in at..tokens.len() {
        if tokens[index].is("<") {
            depth += 1;
        } else if closes_generics(tokens, index) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index + 1;
            }
        }
    }
    tokens.len()
}

/// `tokens`, split at the commas outside every bracket, generics included.
fn split_top_level(tokens: &[Token]) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (at, token) in tokens.iter().enumerate() {
        if token.is("(") || token.is("[") || token.is("{") || token.is("<") {
            depth += 1;
        } else if token.is(")") || token.is("]") || token.is("}") || closes_generics(tokens, at) {
            depth = depth.saturating_sub(1);
        } else if token.is(",") && depth == 0 {
            parts.push(&tokens[start..at]);
            start = at + 1;
        }
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts
}

/// `part` without the attributes and the visibility in front of it.
fn bare(mut part: &[Token]) -> &[Token] {
    loop {
        if is_at(part, 0, "#") && is_at(part, 1, "[") {
            part = &part[closing(part, 1).min(part.len())..];
        } else if is_at(part, 0, "pub") {
            part = &part[1..];
            if is_at(part, 0, "(") {
                part = &part[closing(part, 0).min(part.len())..];
            }
        } else {
            return part;
        }
    }
}

/// Every word in `tokens`.
fn words(tokens: &[Token]) -> Vec<String> {
    tokens
        .iter()
        .filter_map(Token::word)
        .map(ToOwned::to_owned)
        .collect()
}

/// A struct or an enum of the crate: where it is, and each field or variant
/// payload with the words of its type.
struct Shape {
    /// The file, relative to `crawl/src`.
    file: String,
    /// Each field, tuple position or variant, with the words of its type.
    parts: Vec<(String, Vec<String>)>,
}

/// Every struct and enum in `tokens`, by name.
fn shapes(file: &str, tokens: &[Token], into: &mut BTreeMap<String, Shape>) {
    for at in 0..tokens.len() {
        let is_enum = tokens[at].is("enum");
        if !(tokens[at].is("struct") || is_enum) {
            continue;
        }
        let Some(name) = tokens.get(at + 1).and_then(Token::word) else {
            continue;
        };
        let mut body = past_generics(tokens, at + 2);
        while body < tokens.len() && !["{", "(", ";"].iter().any(|text| tokens[body].is(text)) {
            body += 1;
        }
        if body >= tokens.len() || tokens[body].is(";") {
            continue;
        }
        let end = closing(tokens, body);
        let inside = &tokens[body + 1..end.saturating_sub(1).max(body + 1)];
        let tuple = tokens[body].is("(");
        let mut parts = Vec::new();
        for (index, part) in split_top_level(inside).into_iter().enumerate() {
            let part = bare(part);
            if part.is_empty() {
                continue;
            }
            if tuple {
                parts.push((index.to_string(), words(part)));
            } else if is_enum {
                let Some(variant) = part[0].word() else {
                    continue;
                };
                parts.push((variant.to_owned(), words(&part[1..])));
            } else if let Some(field) = part[0].word()
                && is_at(part, 1, ":")
            {
                parts.push((field.to_owned(), words(&part[2..])));
            }
        }
        into.insert(
            name.to_owned(),
            Shape {
                file: file.to_owned(),
                parts,
            },
        );
    }
}

/// Every `type Name = ...;` at the top level of `tokens`, by name, as the
/// words it stands for.
fn aliases(tokens: &[Token], into: &mut BTreeMap<String, Vec<String>>) {
    let mut depth = 0_usize;
    for at in 0..tokens.len() {
        if tokens[at].is("{") {
            depth += 1;
        } else if tokens[at].is("}") {
            depth = depth.saturating_sub(1);
        } else if depth == 0
            && tokens[at].is("type")
            && let Some(name) = tokens.get(at + 1).and_then(Token::word)
        {
            let start = past_generics(tokens, at + 2);
            if !is_at(tokens, start, "=") {
                continue;
            }
            let end = (start..tokens.len())
                .find(|&index| tokens[index].is(";"))
                .unwrap_or(tokens.len());
            into.insert(name.to_owned(), words(&tokens[start + 1..end]));
        }
    }
}

/// `words`, with every alias replaced by what it stands for, to the end.
fn expanded(words: &[String], aliases: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut pending: Vec<String> = words.to_vec();
    while let Some(word) = pending.pop() {
        if !out.insert(word.clone()) {
            continue;
        }
        if let Some(stands_for) = aliases.get(&word) {
            pending.extend(stands_for.iter().cloned());
        }
    }
    out
}

/// Every type named after `for` in an `impl` of a trait in
/// [`PLUG_IN_TRAITS`] in `tokens`.
fn plug_in_types(tokens: &[Token], into: &mut BTreeSet<String>) {
    for at in 1..tokens.len() {
        if !tokens[at].is("for")
            || !tokens[at - 1]
                .word()
                .is_some_and(|name| PLUG_IN_TRAITS.contains(&name))
        {
            continue;
        }
        let header_start = (0..at)
            .rev()
            .find(|&index| tokens[index].is(";") || tokens[index].is("{") || tokens[index].is("}"))
            .map_or(0, |index| index + 1);
        if !(header_start..at).any(|index| tokens[index].is("impl")) {
            continue;
        }
        // `for Name {`, `for Name<T> {` or `for path::Name {`: the last word
        // before the generics or the body.
        let mut last = None;
        for token in &tokens[at + 1..] {
            if token.is("<") || token.is("{") || token.is("where") {
                break;
            }
            if let Some(word) = token.word() {
                last = Some(word);
            }
        }
        if let Some(name) = last {
            into.insert(name.to_owned());
        }
    }
}

/// Every `static NAME: Type` in `tokens`, as the name and the words of its
/// type. A lifetime such as `'static` reads as the word `static` too, but is
/// never followed by a name and a single `:`.
fn statics(tokens: &[Token]) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for at in 0..tokens.len() {
        if !tokens[at].is("static") {
            continue;
        }
        let name_at = if is_at(tokens, at + 1, "mut") {
            at + 2
        } else {
            at + 1
        };
        let Some(name) = tokens.get(name_at).and_then(Token::word) else {
            continue;
        };
        if !is_at(tokens, name_at + 1, ":") || is_at(tokens, name_at + 2, ":") {
            continue;
        }
        let end = (name_at + 2..tokens.len())
            .find(|&index| tokens[index].is("=") || tokens[index].is(";"))
            .unwrap_or(tokens.len());
        found.push((name.to_owned(), words(&tokens[name_at + 2..end])));
    }
    found
}

/// Every `let` in the body of `fn name` in `tokens` whose statement names a
/// collection, as the name it binds and the words of its statement.
fn loop_locals(tokens: &[Token], name: &str) -> Option<Vec<(String, Vec<String>)>> {
    let start = (0..tokens.len()).find(|&at| tokens[at].is("fn") && is_at(tokens, at + 1, name))?;
    let body = (start..tokens.len()).find(|&at| tokens[at].is("{"))?;
    let end = closing(tokens, body);
    let mut found = Vec::new();
    for at in body..end {
        if !tokens[at].is("let") {
            continue;
        }
        let binding = if is_at(tokens, at + 1, "mut") {
            at + 2
        } else {
            at + 1
        };
        let Some(bound) = tokens.get(binding).and_then(Token::word) else {
            continue;
        };
        // The statement's words, less those inside a block in it, such as the
        // body of a task it spawns: a `let` in there is found on its own.
        let mut depth = 0_usize;
        let mut blocks = 0_usize;
        let mut statement = Vec::new();
        for token in &tokens[at..end] {
            if token.is("(") || token.is("[") || token.is("{") {
                depth += 1;
                blocks += usize::from(token.is("{"));
            } else if token.is(")") || token.is("]") || token.is("}") {
                depth = depth.saturating_sub(1);
                blocks = blocks.saturating_sub(usize::from(token.is("}")));
            } else if token.is(";") && depth == 0 {
                break;
            } else if blocks == 0
                && let Some(word) = token.word()
            {
                statement.push(word.to_owned());
            }
        }
        found.push((bound.to_owned(), statement));
    }
    Some(found)
}

/// Proves every collection that lives for a crawl or a process has a row
/// saying what bounds it or when it is released, and that every row still
/// names one.
#[test]
fn every_long_lived_collection_has_a_row() -> anyhow::Result<()> {
    let sources = sources()?;
    let mut all_shapes = BTreeMap::new();
    let mut all_aliases = BTreeMap::new();
    let mut roots: BTreeSet<String> = CRAWL_TYPES.iter().map(|name| (*name).to_owned()).collect();
    // `(file, owner, part)` for every collection found, with its words.
    let mut found: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();
    for file in &sources {
        shapes(&file.path, &file.tokens, &mut all_shapes);
        aliases(&file.tokens, &mut all_aliases);
        plug_in_types(&file.tokens, &mut roots);
    }
    for file in &sources {
        for (name, type_words) in statics(&file.tokens) {
            let type_words = expanded(&type_words, &all_aliases);
            roots.extend(type_words.iter().cloned());
            found.insert((file.path.clone(), "static".to_owned(), name), type_words);
        }
        if file.path == ENGINE {
            for (name, shape) in &all_shapes {
                if shape.file == ENGINE {
                    roots.insert(name.clone());
                }
            }
            for function in LOOPS {
                let locals = loop_locals(&file.tokens, function).ok_or_else(|| {
                    anyhow::anyhow!("scratchy/src/{ENGINE} has no `fn {function}` any more")
                })?;
                for (bound, statement) in locals {
                    let statement = expanded(&statement, &all_aliases);
                    if COLLECTIONS.iter().any(|kind| statement.contains(*kind)) {
                        found.insert(
                            (ENGINE.to_owned(), (*function).to_owned(), bound),
                            statement,
                        );
                    }
                }
            }
        }
    }
    let mut visited = BTreeSet::new();
    let mut pending: Vec<String> = roots.into_iter().collect();
    while let Some(name) = pending.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        let Some(shape) = all_shapes.get(&name) else {
            continue;
        };
        for (part, type_words) in &shape.parts {
            let type_words = expanded(type_words, &all_aliases);
            pending.extend(
                type_words
                    .iter()
                    .filter(|word| all_shapes.contains_key(*word) && !visited.contains(*word))
                    .cloned(),
            );
            if COLLECTIONS.iter().any(|kind| type_words.contains(*kind)) {
                found.insert((shape.file.clone(), name.clone(), part.clone()), type_words);
            }
        }
    }
    ensure!(
        visited.len() > CRAWL_TYPES.len(),
        "the scan reached no type beyond its roots, so it is not reading the source right"
    );
    let mut problems = Vec::new();
    for ((file, owner, part), type_words) in &found {
        let row = ROWS
            .iter()
            .find(|(path, holder, name, _, _)| path == file && holder == owner && name == part);
        match row {
            None => problems.push(format!(
                "scratchy/src/{file}: `{owner}::{part}` ({}) lives for a crawl or longer and has no \
                 row in ROWS: say what bounds it or when it is released",
                type_words
                    .iter()
                    .filter(|word| COLLECTIONS.contains(&word.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            Some((_, _, _, _, bound)) if bound.trim().is_empty() => problems.push(format!(
                "scratchy/src/{file}: the row for `{owner}::{part}` does not say what bounds it"
            )),
            Some(_) => {}
        }
    }
    for (file, owner, part, _, _) in ROWS {
        if !found.contains_key(&((*file).to_owned(), (*owner).to_owned(), (*part).to_owned())) {
            problems.push(format!(
                "ROWS has `{owner}::{part}` in crawl/src/{file}, which the scan no longer finds \
                 there; remove the row"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
