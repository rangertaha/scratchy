//! Honours `robots.txt`, fetched and cached once per origin.
//!
//! This is a request-side middleware and the outermost one in the default
//! chain, so it is the first to see every request, including redirect
//! targets and retries that the engine reschedules. For each `http` or
//! `https` request it works out the origin (scheme, host and port), makes
//! sure the origin's `robots.txt` has been fetched and parsed, and then
//! either lets the request continue or drops it with the reason
//! `forbidden by robots.txt`.
//!
//! # How the file is fetched
//!
//! Through the downloader middlewares *after* this one, and then the same
//! `Downloader` as page requests, with
//! [`DownloaderMiddlewareChain::download`](crate::middleware::DownloaderMiddlewareChain::download).
//! That is Scrapy's rule (its
//! middleware calls `engine.download`), and it matters most where it is
//! least visible. The chain is where a crawl is given its proxy, its user
//! agent, its default headers, its download timeout and its credentials.
//! Fetched around the chain, as it once was, `robots.txt` left behind a proxy
//! from the crawler's own address, or failed to leave at all on a network
//! where only the proxy can reach out. A failed fetch then allowed everything
//! for now, so the crawl went on to fetch, through the proxy, exactly the
//! pages the site had asked it to leave alone.
//!
//! The chain handed over is the one *after* this middleware, so the fetch
//! cannot re-enter it however the chain is arranged; the request also
//! carries the `ignore_robots` flag for any second `robots.txt` middleware a
//! program installs further in. It never reaches the spider middlewares, the
//! spider or the pipelines, emits no signal and is not counted as a page: it
//! is a download, not a scraped response, and counts in the download
//! statistics (`downloader/*`, and `retry/*` or `httpcache/*` as it passes
//! those middlewares), as it does in Scrapy. The chain is a required argument
//! of [`RobotsTxtMiddleware::new`]: a middleware once built without one
//! fetched with the bare downloader, around every proxy, and nothing said
//! so. `CrawlerBuilder` passes every downloader middleware it installs after
//! this one; a program assembling its own chain passes the ones it registers
//! after it.
//!
//! What each default middleware after this one does to that request, in
//! chain order:
//! * `signin` puts on it the sign-in a start URL recorded for its origin, as
//!   on a page, and takes out and ignores credentials a `Location` wrote into
//!   the URL of a hop;
//! * `download_timeout` gives it the crawl's timeout;
//! * `user_agent` gives it the crawl's user agent;
//! * `retry` retries a retryable status or network failure up to
//!   `retry_times`;
//! * `metarefresh` and `redirect` leave it alone, because the request carries
//!   `dont_redirect`: this middleware follows the redirects of the
//!   `robots.txt` URL itself, up to five, across hosts as RFC 9309 asks. Left
//!   to the redirect middleware, a hop to another domain would be refused as
//!   off-site and the rules lost. Each hop is a fresh request for the new
//!   URL, so nothing the chain added for the previous host (an
//!   `Authorization` header, a cookie) is carried to the next;
//! * `cookies` sends and stores cookies like any request;
//! * `httpcache`, when enabled, serves and stores the file like any response.
//!
//! A middleware the program adds treats it as it treats a page:
//! `default_headers` and `httpproxy` give it what they give every request, and
//! `httpauth` adds credentials only when a page at the same URL would get them
//! (right host, `https` unless allowed otherwise), deciding afresh for each
//! redirect hop.
//!
//! <!-- checked-by: default_middleware_lists_match_the_builder -->
//! The spider middlewares (`httperror`, `offsite`, `referer`, `urllength`,
//! `depth`) never see it: it is not something the spider produced, and its
//! status is judged here.
//!
//! Fetching is de-duplicated per origin: many concurrent requests for the
//! same host trigger exactly one download, and the rest wait for it.
//!
//! Every outcome is cached, for as long as it is likely to hold. A file the
//! site does not serve, missing or refused (any 4xx other than 429: a 404 or
//! 410, and a 401, 403 or 451 as well), an unparsable one, and a `Location`
//! chain that never ends all mean "allow everything" for the verdict's
//! lifetime, as RFC 9309 section 2.3.1.3 has it for a file that is
//! unavailable ("the crawler MAY access any resources on the server"),
//! because none of them will read differently on the next attempt. A site
//! that refuses its `robots.txt` to the crawler has said nothing about its
//! pages; a page it refuses is refused by its own status.
//!
//! # `Crawl-delay`
//!
//! The rules' `Crawl-delay`, of the group the agent matched (or `*`'s), is
//! the least time the site asks between two requests. Every request the
//! rules allow carries it to the downloader as its `CRAWL_DELAY_KEY` meta
//! value, filled in for the attempt (`Request::fill_meta`), and the
//! downloader's per-host slot keeps the longer of it and
//! `Settings::download_delay_ms` (`downloader::slots`): one rule, read
//! here, kept there. A delay longer than `Settings::most_crawl_delay_secs`
//! is honoured as well, and logged as a warning naming the origin, so a
//! crawl that a site slows to a page a minute says why; one longer than
//! `REFUSED_DELAY_FACTOR` times it is no delay a crawl could keep (each
//! request waiting it out holds a worker), and its origin's requests are
//! dropped, counted in `CRAWL_DELAY_REFUSED`. RFC 9309 does not
//! define the directive; most sites that write it mean it so.
//!
//! # A server that answers "not now" disallows everything
//!
//! A server error (5xx) or a 429, judged after the chain's retry middleware
//! has had its attempts, means the server answered and would not give the
//! file, and for an origin the crawler has no rules for yet that disallows
//! every request to it (`RobotsOutcome::Unread`, each request dropped counted
//! in `robotstxt/forbidden_undecided`). RFC 9309 section 2.3.1.4 says a
//! crawler MUST assume complete disallow then. A file that was fetched and
//! still could not be read is treated the same way: a downloader middleware
//! further in that drops the fetch or its response (counted in
//! `robotstxt/error_count`), an error of the chain's own (a middleware
//! sending the file back without end), or a parser that panicked on the
//! body. None says what the site allows, and each once allowed everything.
//! Each request refused for it is dropped with a reason naming why the file
//! could not be read (`robots.txt could not be read (HTTP status 503);
//! disallowed until it can be`): the status, the error, the middleware's
//! drop, or the parser's failure.
//!
//! No failure of the middleware's own falls back to allowing either. A check
//! of a URL against a large rule set runs off the worker, and one that
//! panicked once allowed the URL; it now refuses that request. An origin no
//! `robots.txt` URL can be made for refuses its requests, as a URL nothing
//! could be fetched from. `untrusted::off_worker` returns a `Result`, so every
//! caller states what a panic means for its work. The verdict is
//! kept for the shorter time a failure is, below, so the file is tried again
//! on that schedule and the first fetch that gets an answer lifts it. A 429 is
//! read as a refusal rather than as a 4xx because it says "not now", not
//! "there is no file", which is how Google's crawler reads it too.
//!
//! This was once "allow for now": the host was taken to be having a bad
//! moment. A site whose `robots.txt` answered 503 had every page it disallowed
//! fetched, for as long as its file kept failing.
//!
//! **There is no limit on how long.** The RFC lets a crawler fall back to
//! allowing after the file has been unreachable for "a reasonably long period
//! of time", its example being 30 days; this middleware never does. A crawl
//! that cannot read a site's `robots.txt` for a month has no business deciding
//! on the site's behalf that its silence means yes, and the cache is not a
//! record of how long an outage has lasted: the sweep, below, forgets an
//! origin nobody requests. A site that answers again is crawled again. For an
//! origin whose rules the crawler already holds, a failure changes nothing
//! about what is allowed; see the next section but two.
//!
//! # A network failure allows everything, briefly
//!
//! A fetch that gets no answer at all, a network failure (DNS, a refused or
//! reset connection, TLS, a timeout) once the chain's retries were spent,
//! is different: no server said "not now", or anything else. For an origin
//! with no rules held it allows every request (`RobotsOutcome::Unreachable`,
//! counted in `robotstxt/unreachable_allowed` as well as
//! `robotstxt/error_count`), kept only for the shorter time a failure is, so
//! the file is tried again on that schedule and the first fetch that gets an
//! answer replaces the verdict: rules then apply, and a 5xx then disallows.
//!
//! A server that cannot be reached for its `robots.txt` usually cannot be
//! reached for its pages either, so allowing costs nothing there: each page
//! fails with its own download error. Where the pages do answer, as on a
//! site whose edge drops or times out the crawler's `robots.txt` request,
//! disallowing stopped the crawl at a file that never came. A crawl of many
//! sites, such as learning thousands of news sites, should not stop at a
//! `robots.txt` that times out while the pages answer. A refusal the site
//! means comes as a status, which is still obeyed.
//!
//! # A failed fetch is cached too
//!
//! It once was not: the next request to the origin fetched the file again.
//! That cost one download per page while a fetch was one download. Through
//! the chain a fetch is up to `retry_times + 1` downloads, and the rule was
//! not revisited, so a `robots.txt` answering 503 cost three downloads for
//! every page of a crawl run one request at a time (33 for 11 pages), and one
//! that never answered made every request to its origin wait out three
//! timeouts in turn: 11 pages with a 2-second timeout took 13 seconds, against
//! 0.013 with `robots.txt` ignored. It was the redirect-loop defect of an
//! earlier release back again, through retries instead of hops.
//!
//! The chain's retry middleware is now the only retry. A failed verdict is
//! kept for `FAILURE_KEPT_AT_LEAST`, or `FAILURE_KEPT_FOR_FETCHES` times as
//! long as the failing fetch took if that is longer, and never longer than a
//! successful verdict would be; `RobotsTxtMiddleware::keep_failure` has the
//! reasons for each. One failing `robots.txt` then costs one fetch, with its
//! retries, per window per origin.
//!
//! Every verdict's time runs from when it was decided, not from when its
//! fetch began. Counted from the start, a fetch slower than the lifetime
//! produced a verdict that was already expired when it arrived, so every
//! request fetched again: the cycle the cache is there to prevent. Losing an
//! entry, to expiry or to the sweep, then costs one fetch, never a loop.
//!
//! # Rules the crawler holds outlive a failed refetch
//!
//! When an origin's rules run out (`robotstxt_cache_secs`, an hour by
//! default) they are fetched again. They were once thrown away first, so a
//! refetch that met a 503 or a network failure left the origin with what a
//! failure then meant, "allow for now", kept at least a minute: a site that had said
//! `Disallow: /private` had `/private` fetched because its server had a bad
//! moment at the hour. A crawl of one such site served `Disallow: /private`
//! once and 503 after, with a one-second lifetime, fetched `/private.html`
//! and exported it.
//!
//! Now the rules go with the expired entry to the one that replaces it, and a
//! refetch that fails keeps obeying them (`RobotsOutcome::Stale`, counted in
//! `robotstxt/stale_rules_kept`). The failure is kept for the time any failure
//! is, so the file is tried again on the same schedule, and the first refetch
//! that gets an answer, rules or none, replaces them. RFC 9309 allows this:
//! section 2.4 lets a crawler use a cached copy for longer than a day while the
//! file is unreachable, and section 2.3.1.4 lets it continue to use one after
//! the file has been unreachable for "a reasonably long period of time", its
//! example being 30 days.
//!
//! **There is no limit on how long.** The rules are the last word the site
//! gave; the only alternatives at a limit are allowing everything, which is
//! the defect this fixes, or refusing everything, which is what an origin
//! with no rules held gets, and which would block pages the site allowed. A
//! site whose `robots.txt` stays unreachable is obeyed as it last read for as
//! long as the crawl keeps requesting it.
//!
//! **What does forget them is the sweep**, which bounds the cache for a crawl
//! that moves across many hosts. It used to drop an entry the moment its
//! verdict ran out, which could be between an origin's requests, and the next
//! request then fetched with nothing held. An entry holding rules is now
//! dropped only once it has gone unrequested for the length of a successful
//! verdict (`robotstxt_cache_secs`, or an hour when verdicts are kept for the
//! crawl) past its own expiry; `CachedRobots::forgotten` has the rule. An
//! origin that comes back after that is new to the crawler: its file is
//! fetched, and a failure then disallows everything (or, when nothing
//! answers, allows it briefly), as for any origin with no rules.
//! So the cache holds rules for at most the origins requested within about two
//! lifetimes, where it held them for one.
//!
//! Settings: `robotstxt_obey` installs the middleware, and
//! `Settings::robots_agent` supplies the product token the rules are
//! matched against. Stats keys: `robotstxt/request_count`,
//! `robotstxt/response_count`, `robotstxt/response_status_count/<code>`,
//! `robotstxt/error_count`, `robotstxt/redirect_loop`,
//! `robotstxt/stale_rules_kept`, `robotstxt/unreachable_allowed`,
//! `robotstxt/forbidden` and `robotstxt/forbidden_undecided`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use texting_robots::Robot;
use tokio::sync::{Mutex, OnceCell};
use tracing::warn;

use super::redirect::RedirectMiddleware;
use crate::downloader::Downloader;
use crate::error::{Error, Result};
use crate::middleware::downloader::{
    Downloaded, DownloaderMiddleware, DownloaderMiddlewareChain, RequestFlow,
};
use crate::request::{
    BODY_READ_LIMIT_KEY, CRAWL_DELAY_KEY, DONT_REDIRECT_KEY, IGNORE_ROBOTS_KEY, Request,
};
use crate::response::Response;
use crate::shown::shown;
use crate::spider::Spider;
use crate::stats::Stats;
use crate::untrusted;

/// How much of a `robots.txt` file is parsed: RFC 9309's 500 KiB.
///
/// Section 2.5 of the RFC tells a crawler to impose a parsing limit to
/// protect its systems, and says the limit MUST be at least 500 kibibytes;
/// the parser, `texting_robots`, asks its callers for the same. Without one,
/// the only limit was `download_max_bytes`, a gibibyte by default, and the
/// file was parsed on the async worker: 20 MB of wildcard rules held a worker
/// for 14.6 seconds in a release build. 500 KiB of them parse in about 0.4
/// seconds, on the blocking pool.
///
/// Past the limit the file is read up to the last whole line within it, and
/// the rest is ignored, as Google's crawler does. The rules a site put first
/// still apply, which is closer to what it asked than allowing everything.
/// The line the limit cuts is dropped, not read short, because a line read
/// short can say the opposite of what it said: `Disallow: /` of
/// `Disallow: /private`.
const PARSE_LIMIT: usize = 500 * 1024;

/// Rules parsed from at most this many bytes are checked on the async
/// worker; larger rule sets are checked on the blocking pool.
///
/// Checking a URL tries every rule, so it costs in proportion to the file,
/// and the limit above does not make it cheap: in a release build a check
/// against wildcard rules, the costly kind, took 29 µs for 4 KiB, 96 µs for
/// 16 KiB and about 14 ms for 500 KiB, for every request to the origin. Up to
/// 16 KiB a check stays near the tens of microseconds tokio allows between
/// awaits, about what a hop to the blocking pool costs anyway; almost every
/// real `robots.txt` is smaller.
const CHECK_INLINE_BYTES: usize = 16 * 1024;

/// Rules parsed from a `robots.txt` file.
struct ParsedRules {
    /// The rules.
    robot: Robot,
    /// How many bytes they were parsed from, which is what checking a URL
    /// against them costs in proportion to.
    bytes: usize,
    /// When they were parsed, so a warning about obeying them after a failed
    /// refetch can say how old they are.
    fetched: Instant,
    /// The `Crawl-delay` of the group the agent matched, when it names a
    /// positive one: the least time between two requests to the origin.
    delay: Option<Duration>,
}

/// What a `robots.txt` fetch produced for an origin.
///
/// `#[derive(Clone)]` is needed because the value lives inside a shared
/// `OnceCell` and each caller takes its own copy out. Cloning is cheap: the
/// only payload is an `Arc`, so a clone bumps a reference count rather than
/// re-parsing the rules.
#[derive(Clone)]
enum RobotsOutcome {
    /// Rules to apply.
    Rules(Arc<ParsedRules>),
    /// No usable rules (404, unparsable): everything is allowed for the
    /// verdict's lifetime.
    AllowAll,
    /// The file could not be read though something answered or stood in the
    /// way (a 5xx or a 429, a downloader middleware dropping the fetch, a
    /// parser that panicked), for an origin with no rules held: everything is
    /// disallowed, and the file is fetched again after a shorter time; see
    /// `RobotsTxtMiddleware::keep_failure`. The module documentation says why.
    /// It holds the reason each request is refused with, which names why
    /// the file could not be read ([`unread`]).
    Unread(Arc<str>),
    /// The file could not be fetched because nothing answered: a network
    /// failure (DNS, a refused or reset connection, TLS, a timeout) once the
    /// chain's retries were spent, for an origin with no rules held.
    /// Everything is allowed, but only for a failure's time, like `Unread`,
    /// so the file is tried again and the first fetch that gets an answer
    /// replaces the verdict. The module documentation says why.
    Unreachable,
    /// No `robots.txt` URL can be made for the origin: every request to it is
    /// refused, for the verdict's lifetime, since the answer cannot change.
    NoUrl,
    /// The file's own request was refused as a private address, the
    /// downloader kept off private networks (`Settings::allow_private` off,
    /// `downloader::public`): every request to the origin is refused with
    /// that reason, not "could not be read", for the verdict's lifetime,
    /// since every request there would be refused the same way. Only the
    /// origin's own address: a redirect hop to a private address
    /// (`RobotsFetch::RefusedHop`) is `Unread`, kept for a failure's time
    /// and fetched again, since the origin's pages are not refused.
    Private,
    /// The file's own request was dropped by the HTTP cache, replaying with
    /// `httpcache_ignore_missing`, for an origin with no rules held: every
    /// request to the origin is refused with that reason
    /// (`httpcache::MISSING`), not "could not be read", for the verdict's
    /// lifetime, since a replay serves none of them either.
    Uncached,
    /// The file could not be read or fetched (`Unread` or `Unreachable`), for
    /// an origin whose rules the crawler already held: those rules are obeyed
    /// still, and the file is fetched again on the same schedule as `Unread`. The module
    /// documentation says why and for how long.
    Stale(Arc<ParsedRules>),
}

/// A verdict, when it was decided, and how long it holds.
#[derive(Clone)]
struct Verdict {
    /// What the fetch produced.
    outcome: RobotsOutcome,
    /// When the fetch finished. The verdict's time runs from here, not from
    /// when the fetch began; the module documentation says why.
    decided: Instant,
    /// How long after `decided` the verdict holds, or `None` for the life of
    /// the crawl.
    keep: Option<Duration>,
}

/// The per-origin cache: origin string to a cell that is filled exactly once.
///
/// A type alias just gives a long type a short name; it creates no new type.
/// The outer `tokio::sync::Mutex` guards the map for the brief moment it
/// takes to look up or insert an entry. The `OnceCell` inside each entry is
/// what serialises the *fetch*: the first task to call `get_or_init` runs
/// the download and every other task awaits the same cell, so the map lock
/// is never held across a network round trip. The `Arc` around the cell lets
/// a task keep a handle to it after the map lock is released.
type RobotCache = Mutex<HashMap<String, CachedRobots>>;

/// How many lookups pass before expired entries are swept from the cache.
///
/// Sweeping walks the map, so doing it on every lookup would make a cheap
/// check linear in the number of hosts seen. Doing it now and then keeps the
/// map bounded without putting a walk on the hot path.
const SWEEP_EVERY: usize = 64;

/// The shortest time a failed verdict is kept before `robots.txt` is fetched
/// again.
const FAILURE_KEPT_AT_LEAST: Duration = Duration::from_mins(1);

/// How many times as long as the failing fetch took a failed verdict is kept,
/// when that is longer than [`FAILURE_KEPT_AT_LEAST`].
const FAILURE_KEPT_FOR_FETCHES: u32 = 10;

/// The longest a failed verdict is kept when successful ones are kept for
/// the life of the crawl.
const FAILURE_KEPT_AT_MOST: Duration = Duration::from_hours(1);

/// The `Crawl-delay` past which one is logged as a warning, unless
/// [`RobotsTxtMiddleware::with_most_crawl_delay`] says otherwise: a minute,
/// `Settings::most_crawl_delay_secs`'s default.
pub const DEFAULT_MOST_CRAWL_DELAY: Duration = Duration::from_mins(1);

/// The statistic holding the longest `Crawl-delay`, in milliseconds, the
/// rules of any origin of the crawl asked and its requests were held to.
pub const CRAWL_DELAY_ASKED: &str = "robotstxt/crawl_delay_ms";

/// How many times `Settings::most_crawl_delay_secs` a `Crawl-delay` may be
/// and still be kept: past it the origin's requests are refused. A request
/// waiting out its delay holds one of the engine's workers, so a delay of
/// days from one origin would hold them all, and the crawl of every other.
pub const REFUSED_DELAY_FACTOR: u32 = 10;

/// The statistic counting requests refused because their origin's
/// `Crawl-delay` is past [`REFUSED_DELAY_FACTOR`] times
/// `Settings::most_crawl_delay_secs`.
pub const CRAWL_DELAY_REFUSED: &str = "robotstxt/crawl_delay_refused";

/// The statistic counting refetches that failed while the origin had rules,
/// which were kept.
const STALE_RULES_KEPT: &str = "robotstxt/stale_rules_kept";

/// The statistic counting fetches that failed with a network error while the
/// origin had no rules, which allowed the origin without rules for a
/// failure's time.
const UNREACHABLE_ALLOWED: &str = "robotstxt/unreachable_allowed";

/// The statistic counting requests dropped because no verdict on them could
/// be reached: their origin's `robots.txt` could not be read and no rules are
/// held, no `robots.txt` URL can be made for the origin, or checking the URL
/// against the rules failed.
const FORBIDDEN_UNDECIDED: &str = "robotstxt/forbidden_undecided";

/// The outcome of a `robots.txt` that could not be read because of `why`
/// (its status, the download's error, the parser's failure): its reason,
/// what each request to the origin is refused with, says why, so a refusal
/// is never only that the file could not be read.
fn unread(why: impl std::fmt::Display) -> RobotsOutcome {
    RobotsOutcome::Unread(Arc::from(format!(
        "robots.txt could not be read ({why}); disallowed until it can be"
    )))
}

/// The drop reason for a request whose origin no `robots.txt` URL can be
/// made for.
const NO_URL_REASON: &str = "no robots.txt URL can be made for this URL's origin; refused";

/// The drop reason for a request whose origin asks a `Crawl-delay` past
/// [`REFUSED_DELAY_FACTOR`] times `Settings::most_crawl_delay_secs`.
const DELAY_REFUSED_REASON: &str =
    "robots.txt asks a Crawl-delay past ten times most_crawl_delay_secs; the origin is not crawled";

/// The drop reason for a request whose check against the rules failed.
const CHECK_FAILED_REASON: &str = "checking the URL against robots.txt failed; refused";

/// What a request to an origin may do, by the origin's current verdict.
enum Access {
    /// Anything: the origin has no usable `robots.txt`, or none could be
    /// fetched because nothing answered.
    Everything,
    /// What these rules allow.
    Rules(Arc<ParsedRules>),
    /// Nothing, for this reason: no verdict could be reached.
    Refused(Arc<str>),
}

/// One origin's cached verdict.
///
/// The verdict's time is what makes the entry expire. A verdict cached for
/// the life of the process is not only a structure that never shrinks: it
/// means a site that changes its `robots.txt`, perhaps to ask this crawler to
/// stay out of somewhere it used to allow, is never heard for as long as the
/// crawl runs. For a crawl that runs for days, that is the difference between
/// obeying a site and obeying a snapshot of it.
#[derive(Clone)]
struct CachedRobots {
    /// The verdict, filled exactly once by whichever task got there first.
    cell: Arc<OnceCell<Verdict>>,
    /// The rules of the verdict this entry replaced, if it held any: what the
    /// fetch filling `cell` keeps obeying if it fails.
    held: Option<Arc<ParsedRules>>,
    /// When the entry was made, which is how long an entry holding rules and
    /// abandoned by its fetch has gone unrequested.
    made: Instant,
}

impl CachedRobots {
    /// An entry with no verdict yet, holding `held` from the one it replaces.
    fn new(held: Option<Arc<ParsedRules>>, now: Instant) -> Self {
        Self {
            cell: Arc::new(OnceCell::new()),
            held,
            made: now,
        }
    }

    /// The rules this entry obeys or would keep obeying: its verdict's, once
    /// decided, or the ones it was made holding.
    fn rules(&self) -> Option<Arc<ParsedRules>> {
        match self.cell.get() {
            Some(Verdict {
                outcome: RobotsOutcome::Rules(rules) | RobotsOutcome::Stale(rules),
                ..
            }) => Some(Arc::clone(rules)),
            Some(_) => None,
            None => self.held.clone(),
        }
    }

    /// Whether the sweep may drop the entry at `now`.
    ///
    /// An entry with no rules goes once its verdict has run out, or when its
    /// fetch was abandoned: losing it costs one fetch and changes nothing that
    /// is allowed. An entry holding rules goes only once it has gone `grace`
    /// longer than that without a request, because the request that finds it
    /// gone fetches with no rules held, and a failure then disallows
    /// everything, the pages the rules allowed included, or, when nothing
    /// answers, allows everything, the pages they forbade included. The module
    /// documentation says why `grace` is the length of a successful verdict.
    fn forgotten(&self, now: Instant, grace: Duration) -> bool {
        if self.rules().is_none() {
            return self.expired(now) || self.abandoned();
        }
        match self.cell.get() {
            Some(verdict) => verdict.keep.is_some_and(|keep| {
                now.duration_since(verdict.decided) >= keep.saturating_add(grace)
            }),
            None => self.abandoned() && now.duration_since(self.made) >= grace,
        }
    }

    /// Whether the verdict has been decided and has run out at `now`. An
    /// entry whose fetch is still in flight has not.
    fn expired(&self, now: Instant) -> bool {
        self.cell.get().is_some_and(|verdict| {
            verdict
                .keep
                .is_some_and(|keep| now.duration_since(verdict.decided) >= keep)
        })
    }

    /// Whether the entry holds no verdict and nobody is fetching one, which
    /// happens when every task that was fetching it was cancelled. A task
    /// fetching the verdict holds its own handle to the cell, so a cell only
    /// the map holds has nobody to fill it but the next request to the
    /// origin, which would fetch afresh anyway.
    fn abandoned(&self) -> bool {
        self.cell.get().is_none() && Arc::strong_count(&self.cell) == 1
    }
}

/// Honours `robots.txt`, fetching and caching it once per origin.
///
/// `robots.txt` matches `User-agent` groups by exact, case-insensitive
/// token, so the middleware is built with the product token
/// ([`Settings::robots_agent`](crate::settings::Settings::robots_agent)),
/// not the full `User-Agent` header value.
pub struct RobotsTxtMiddleware {
    /// The downloader used to fetch `robots.txt` files. `Arc<dyn Downloader>`
    /// is a shared pointer to whatever concrete downloader the crawler was
    /// built with; the middleware does not care which.
    downloader: Arc<dyn Downloader>,
    /// The downloader middlewares the fetch passes through on its way to
    /// `downloader`: the ones after this middleware in the crawl's chain.
    /// Cloning a chain copies `Arc`s, not middlewares, so these are the
    /// crawl's own instances and share its cookie jar, cache and counters.
    chain: DownloaderMiddlewareChain,
    /// The product token matched against `User-agent:` lines.
    agent: String,
    /// Shared crawl counters.
    stats: Arc<Stats>,
    /// Parsed rules (or the decision to allow all) per origin.
    cache: RobotCache,
    /// How long a verdict is kept before it is fetched again, or `None` to
    /// keep it for the life of the crawl.
    lifetime: Option<Duration>,
    /// Lookups since the map was last swept for expired entries.
    since_sweep: AtomicUsize,
    /// A `Crawl-delay` longer than this is honoured and logged as a warning
    /// (`Settings::most_crawl_delay_secs`).
    most_crawl_delay: Duration,
}

/// What one `robots.txt` download attempt produced.
///
/// Separate from [`RobotsOutcome`], which is the policy; this is only what
/// came back off the wire.
enum RobotsFetch {
    /// A response that is not a redirect, whatever its status.
    Response(Response),
    /// The `Location` chain was still going after the hop limit.
    RedirectLoop,
    /// A middleware discarded the fetch or its response, for this reason.
    Dropped(String),
    /// A redirect hop's target was refused as a private address
    /// (`downloader::public::REFUSED`), where the origin's own address was
    /// not: a failure to read the file, not a verdict on the origin.
    RefusedHop,
}

impl RobotsTxtMiddleware {
    /// Creates the middleware for the `robots.txt` agent token `agent`,
    /// fetching each file through `chain` and then `downloader`.
    ///
    /// `chain` is the downloader middlewares that come *after* this one in
    /// the crawl. `CrawlerBuilder` passes every middleware it installs after
    /// `robotstxt`, the program's own included, so the file goes out the way a
    /// page does: through the proxy, with the user agent, the timeout and the
    /// credentials a page on that host gets. `downloader` is the crawl's, so
    /// the fetch respects the same throttling as page requests.
    ///
    /// Pass only middlewares after this one. The chain is what the fetch runs
    /// through, so a chain holding this middleware would send the fetch back
    /// into it. An empty chain is allowed, and means exactly that: no
    /// middleware applies to the fetch.
    ///
    /// # Why the chain is not optional
    ///
    /// It was once given afterwards, by a `through` method, and a middleware
    /// built without calling it fetched with the bare downloader: behind a
    /// proxy, from the crawler's own address or not at all, and a failed fetch then
    /// allowed everything. Only `CrawlerBuilder` remembered to call it. As an
    /// argument, every caller has to say which chain it means.
    #[must_use]
    pub fn new(
        chain: DownloaderMiddlewareChain,
        downloader: Arc<dyn Downloader>,
        agent: &str,
        stats: Arc<Stats>,
    ) -> Self {
        Self::with_lifetime(chain, downloader, agent, stats, None)
    }

    /// Creates the middleware with verdicts that expire after `lifetime`; the
    /// other arguments are those of [`RobotsTxtMiddleware::new`].
    ///
    /// `None` keeps them for the life of the crawl, which is right for a
    /// crawl that ends and wrong for one that does not. A verdict kept for
    /// the life of the process means a site that changes its `robots.txt`,
    /// perhaps to ask this crawler out of somewhere it used to allow, is
    /// never heard, and the cache is one more structure that only grows.
    #[must_use]
    pub fn with_lifetime(
        chain: DownloaderMiddlewareChain,
        downloader: Arc<dyn Downloader>,
        agent: &str,
        stats: Arc<Stats>,
        lifetime: Option<Duration>,
    ) -> Self {
        Self {
            downloader,
            chain,
            // `to_owned` copies the borrowed `&str` into a `String` the
            // struct can keep after the caller's string is gone.
            agent: agent.to_owned(),
            stats,
            cache: Mutex::new(HashMap::new()),
            lifetime,
            since_sweep: AtomicUsize::new(0),
            most_crawl_delay: DEFAULT_MOST_CRAWL_DELAY,
        }
    }

    /// This middleware, warning of a `Crawl-delay` longer than `most`, which
    /// it still honours; [`DEFAULT_MOST_CRAWL_DELAY`] unless given.
    #[must_use]
    pub fn with_most_crawl_delay(mut self, most: Duration) -> Self {
        self.most_crawl_delay = most;
        self
    }

    /// What requests to `origin` may do, fetching its rules on first use.
    ///
    /// [`Access::Everything`] when the site has no usable `robots.txt`, and
    /// [`Access::Refused`] when no verdict could be reached: the file could
    /// not be read and no rules are held, or no URL can be made for it. `spider` is what the chain's hooks are given, as they
    /// are for a page.
    async fn robot_for(&self, origin: &str, spider: &dyn Spider) -> Access {
        // Scope the lock to this block: `cache` (the guard) is dropped at
        // the closing brace, releasing the mutex before we await the fetch.
        // Holding a lock across an `.await` would stall every other origin.
        let (cell, held) = {
            // `tokio::sync::Mutex` rather than `std::sync::Mutex`: its
            // `lock()` is itself async, so a waiting task yields to the
            // runtime instead of blocking an executor thread.
            let mut cache = self.cache.lock().await;
            let now = Instant::now();
            // Drop expired entries now and then, this origin's included.
            // Checking only the origin being looked at bounds staleness but
            // not the map: an origin visited once and never again keeps its
            // entry, and its parsed rule set, for the life of the process. A
            // crawl wandering across hosts is exactly the case lifetimes were
            // added for, and it is the case where that never happens. An
            // entry nobody is fetching goes too. An entry holding rules is
            // kept for longer; `CachedRobots::forgotten` says how long.
            // `fetch_add` returns the value before the increment, so this
            // fires on every SWEEP_EVERY-th lookup. Relaxed ordering is
            // enough: it is a counter, not a lock, and the map it guards is
            // already held.
            if self.since_sweep.fetch_add(1, Ordering::Relaxed) >= SWEEP_EVERY {
                self.since_sweep.store(0, Ordering::Relaxed);
                let grace = self.lifetime.unwrap_or(FAILURE_KEPT_AT_MOST);
                cache.retain(|_, entry| !entry.forgotten(now, grace));
            }
            // Replace this origin's entry if its verdict has run out, so the
            // fetch below runs again. The replacement holds the rules the old
            // verdict obeyed, so a refetch that fails keeps obeying them.
            if let Some(entry) = cache.get_mut(origin).filter(|entry| entry.expired(now)) {
                *entry = CachedRobots::new(entry.rules(), now);
            }
            // `or_insert_with` inserts an empty entry if the origin is new
            // and returns a `&mut` to whichever is there; cloning gives us
            // our own handles to take out of the block.
            let entry = cache
                .entry(origin.to_owned())
                .or_insert_with(|| CachedRobots::new(None, now));
            (Arc::clone(&entry.cell), entry.held.clone())
        };
        // `get_or_init` runs the closure's future only if the cell is still
        // empty; concurrent callers all await the same initialisation and
        // then read the one stored value.
        match &cell
            .get_or_init(|| self.verdict(origin, spider, held))
            .await
            .outcome
        {
            RobotsOutcome::Rules(rules) | RobotsOutcome::Stale(rules) => {
                Access::Rules(Arc::clone(rules))
            }
            // A network failure is kept like any failure, only for a shorter
            // time: the next request within it is allowed without a fetch.
            RobotsOutcome::AllowAll | RobotsOutcome::Unreachable => Access::Everything,
            // A failure is kept like any verdict, only for a shorter time:
            // the next request within it is refused without a fetch.
            RobotsOutcome::Unread(reason) => Access::Refused(Arc::clone(reason)),
            RobotsOutcome::NoUrl => Access::Refused(Arc::from(NO_URL_REASON)),
            RobotsOutcome::Private => {
                Access::Refused(Arc::from(crate::downloader::public::REFUSED))
            }
            RobotsOutcome::Uncached => Access::Refused(Arc::from(super::httpcache::MISSING)),
        }
    }

    /// Fetches `origin`'s `robots.txt` and decides how long what it produced
    /// holds. `held` is the rules the origin's previous verdict obeyed, which
    /// a failed fetch keeps obeying.
    async fn verdict(
        &self,
        origin: &str,
        spider: &dyn Spider,
        held: Option<Arc<ParsedRules>>,
    ) -> Verdict {
        let started = Instant::now();
        let outcome = match (self.fetch(origin, spider, held.as_deref()).await, held) {
            (RobotsOutcome::Unread(_) | RobotsOutcome::Unreachable, Some(rules)) => {
                self.stats.inc(STALE_RULES_KEPT);
                RobotsOutcome::Stale(rules)
            }
            (RobotsOutcome::Unreachable, None) => {
                self.stats.inc(UNREACHABLE_ALLOWED);
                RobotsOutcome::Unreachable
            }
            (outcome, _) => outcome,
        };
        let decided = Instant::now();
        let keep = match outcome {
            RobotsOutcome::Unread(_) | RobotsOutcome::Unreachable | RobotsOutcome::Stale(_) => {
                Some(self.keep_failure(decided.duration_since(started)))
            }
            RobotsOutcome::Rules(_)
            | RobotsOutcome::AllowAll
            | RobotsOutcome::NoUrl
            | RobotsOutcome::Private
            | RobotsOutcome::Uncached => self.lifetime,
        };
        Verdict {
            outcome,
            decided,
            keep,
        }
    }

    /// How long a failed verdict holds, when the fetch that failed took
    /// `took`.
    ///
    /// Each bound answers a different cost of fetching again:
    ///
    /// * **At least [`FAILURE_KEPT_AT_LEAST`], a minute.** A fetch is up to
    ///   `retry_times + 1` downloads, so a minute holds what a failing server
    ///   is sent for its `robots.txt` to three requests a minute per origin
    ///   with the default two retries, well below what the crawl sends it in
    ///   pages. It is a constant rather than a setting: nobody tunes how
    ///   often to retry a failure they have not seen yet, and the one knob
    ///   there is, `robotstxt_cache_secs`, caps it.
    /// * **At least [`FAILURE_KEPT_FOR_FETCHES`] times the fetch.** While a
    ///   verdict is being fetched, every request to that origin waits for it.
    ///   A `robots.txt` that never answers takes three whole timeouts to fail,
    ///   90 seconds with the default timeout, and a one-minute window would
    ///   have that origin's requests waiting more than half the time. Kept ten
    ///   times as long as it took, a failing fetch holds the origin up for at
    ///   most about a tenth of the crawl.
    /// * **At most the lifetime of a successful verdict**
    ///   (`robotstxt_cache_secs`), so no failure outlives what a success
    ///   would; with verdicts kept for the life of the crawl, at most
    ///   [`FAILURE_KEPT_AT_MOST`], so a failure is still tried again.
    fn keep_failure(&self, took: Duration) -> Duration {
        took.saturating_mul(FAILURE_KEPT_FOR_FETCHES)
            .max(FAILURE_KEPT_AT_LEAST)
            .min(self.lifetime.unwrap_or(FAILURE_KEPT_AT_MOST))
    }

    /// How many redirects of the `robots.txt` URL are followed, RFC 9309's
    /// "at least five".
    ///
    /// The middleware follows them itself rather than leaving them to the
    /// redirect middleware in the chain, which would refuse a hop to another
    /// domain as off-site and so lose the rules; see the module documentation.
    ///
    /// A `const` inside an `impl` block is an associated constant: it is
    /// namespaced under the type (`Self::ROBOTS_REDIRECTS`) instead of
    /// polluting the module, and it costs nothing at run time.
    const ROBOTS_REDIRECTS: usize = 5;

    /// How many times the chain may hand the fetch back to be sent again
    /// (a retry, normally) before the attempt is given up as failed.
    ///
    /// The retry middleware stops itself at `retry_times`; this bound is for a
    /// middleware that never stops, which in the engine would at least have
    /// to go through the queue and here would spin on one task.
    const ROBOTS_RESCHEDULES: usize = 16;

    /// The request for `url` that this middleware sends: exempt from any
    /// `robots.txt` check further in, not to be redirected by the chain, and
    /// read no further than [`PARSE_LIMIT`] and one byte, which says whether
    /// the file went on past it.
    fn robots_request(url: &str) -> Result<Request> {
        Request::get(url)?
            .with_meta(IGNORE_ROBOTS_KEY, &true)?
            .with_meta(DONT_REDIRECT_KEY, &true)?
            .with_meta(BODY_READ_LIMIT_KEY, &(PARSE_LIMIT as u64 + 1))
    }

    /// Sends `request` through the chain, sending again whatever the chain
    /// hands back, and following each `Location` until a non-redirect
    /// response arrives or the hop limit is hit.
    ///
    /// Running out of hops is reported as [`RobotsFetch::RedirectLoop`]
    /// rather than as an error, because the two mean opposite things to the
    /// caller: an error is the host having a bad moment and is retried,
    /// while a chain that never ends is a stable misconfiguration that will
    /// read the same for ever. Treating it as an error cost six downloads
    /// per attempt and never cached the answer, so a single looping
    /// `robots.txt` produced more traffic than the crawl itself.
    async fn fetch_following_redirects(
        &self,
        mut request: Request,
        spider: &dyn Spider,
    ) -> Result<RobotsFetch> {
        let mut hops = 0;
        let mut reschedules = 0;
        loop {
            // `?` propagates a download error (timeout, DNS failure) that the
            // chain's retry middleware gave up on to the caller, which turns
            // it into `Unreachable`. `as_ref()` lends the `Arc`'s contents as
            // the `&dyn Downloader` the chain asks for.
            //
            // The crawl's statistics observe the walk, so each attempt counts
            // in the `downloader/*` counters as the download it is, beside
            // the `retry/*` and `httpcache/*` counts the middlewares give it,
            // and in no page counter.
            let downloaded = self
                .chain
                .download(
                    request,
                    self.downloader.as_ref(),
                    spider,
                    self.stats.as_ref(),
                )
                .await;
            // A refusal of a redirect target is the target's, not the
            // origin's: the origin's own address was fetched, and answered.
            // Only the first request's refusal says every request to the
            // origin would be refused (`RobotsOutcome::Private`).
            let downloaded = match downloaded {
                Err(Error::Dropped(reason))
                    if hops > 0 && reason == crate::downloader::public::REFUSED =>
                {
                    return Ok(RobotsFetch::RefusedHop);
                }
                downloaded => downloaded?,
            };
            match downloaded {
                Downloaded::Response(response) => {
                    if !response.status.is_redirection() {
                        return Ok(RobotsFetch::Response(response));
                    }
                    // Reuse the redirect middleware's `Location` parsing so
                    // both code paths agree on what counts as a followable
                    // target. A 3xx without a usable target is returned as-is
                    // and treated as a non-success status by the caller.
                    let Some(target) = RedirectMiddleware::target(&response) else {
                        return Ok(RobotsFetch::Response(response));
                    };
                    if hops == Self::ROBOTS_REDIRECTS {
                        return Ok(RobotsFetch::RedirectLoop);
                    }
                    hops += 1;
                    // A new request for the target, not the one that came
                    // back. That one has been through the chain, so it may
                    // carry an `Authorization` header or a cookie the chain
                    // gave the previous host. Sending it on would hand the
                    // next host credentials that were never its to have, and
                    // the auth middleware would not take them off: it only
                    // ever adds. Built fresh, the request meets the chain
                    // again and gets exactly what a page at the target would.
                    request = Self::robots_request(target.as_str())?;
                }
                Downloaded::Reschedule(next) => {
                    if reschedules == Self::ROBOTS_RESCHEDULES {
                        return Err(Error::other(format!(
                            "the downloader middlewares sent robots.txt back more than {} times",
                            Self::ROBOTS_RESCHEDULES
                        )));
                    }
                    reschedules += 1;
                    // Sent as the chain derived it: a retry carries its count,
                    // which is how the retry middleware knows when to stop.
                    request = next;
                }
                Downloaded::Dropped { reason, .. } => return Ok(RobotsFetch::Dropped(reason)),
            }
        }
    }

    /// What a `robots.txt` fetch a downloader middleware dropped for
    /// `reason` means for `origin`, whose rules, if it holds any, were
    /// fetched `held_secs` ago.
    fn dropped_outcome(&self, origin: &str, reason: &str, held_secs: Option<u64>) -> RobotsOutcome {
        self.stats.inc("robotstxt/error_count");
        // A replay of the HTTP cache that never stored the file: no request
        // to the origin is in it either, and each says so.
        if reason == super::httpcache::MISSING && held_secs.is_none() {
            warn!(
                origin,
                "robots.txt is not in the HTTP cache this crawl replays; refusing this origin as uncached"
            );
            return RobotsOutcome::Uncached;
        }
        // The file was never read, so nothing says what the site
        // allows: disallowed, as an unreachable file is, and tried
        // again on the failure's schedule, since whatever made the
        // middleware refuse it may change. This once allowed
        // everything, for good.
        if let Some(age) = held_secs {
            warn!(
                origin,
                reason,
                rules_fetched_secs_ago = age,
                "a downloader middleware dropped robots.txt; obeying the rules fetched before until it can be fetched again"
            );
        } else {
            warn!(
                origin,
                reason,
                "a downloader middleware dropped robots.txt; disallowing this origin until it can be fetched"
            );
        }
        unread(format_args!("a downloader middleware dropped it: {reason}"))
    }

    /// What a `robots.txt` fetch that failed with `err`, once the chain's
    /// retries were spent, means for `origin`, whose rules, if it holds any,
    /// were fetched `held_secs` ago.
    ///
    /// A network failure (`Error::Http`, `Error::Timeout`) got no answer, so
    /// it is `Unreachable`, which allows without rules; the module
    /// documentation says why. Any other error is the chain's own (a
    /// middleware sending the file back without end, a redirect target that
    /// is no URL): something stood in the way, as with a drop, so the file
    /// is unread.
    fn failed_outcome(&self, origin: &str, err: &Error, held_secs: Option<u64>) -> RobotsOutcome {
        self.stats.inc("robotstxt/error_count");
        let network = matches!(err, Error::Http(_) | Error::Timeout(_));
        if let Some(age) = held_secs {
            warn!(
                origin,
                error = %shown(err),
                rules_fetched_secs_ago = age,
                "failed to fetch robots.txt; obeying the rules fetched before until it can be fetched again"
            );
        } else if network {
            warn!(
                origin,
                error = %shown(err),
                "failed to fetch robots.txt; allowing this origin without rules until it can be fetched"
            );
        } else {
            warn!(
                origin,
                error = %shown(err),
                "failed to fetch robots.txt; disallowing this origin until it can be fetched"
            );
        }
        if network {
            RobotsOutcome::Unreachable
        } else {
            unread(shown(err))
        }
    }

    /// Downloads and parses `origin`'s `robots.txt`, deciding what the
    /// outcome means for future requests.
    ///
    /// Returns `RobotsOutcome` rather than `Result` because there is no
    /// caller to report an error to: every failure mode maps to a policy.
    /// A file that cannot be read is `Unread`, and one nothing answered for
    /// `Unreachable`, whatever `held` is; `held`, the rules the origin had,
    /// only chooses what the warning says `verdict` will do.
    async fn fetch(
        &self,
        origin: &str,
        spider: &dyn Spider,
        held: Option<&ParsedRules>,
    ) -> RobotsOutcome {
        // How long ago the rules still obeyed were fetched, for the warning.
        let held_secs = held.map(|rules| rules.fetched.elapsed().as_secs());
        // `let ... else` unwraps the `Ok` or takes the `else` branch, which
        // must diverge (here: `return`). An origin no `robots.txt` URL can be
        // made for has no rules anyone could read, and a URL under it is one
        // nothing could be fetched from either, so its requests are refused.
        // This once allowed everything.
        let Ok(request) = Self::robots_request(&format!("{origin}/robots.txt")) else {
            warn!(
                origin,
                "no robots.txt URL can be made for this origin; refusing its requests"
            );
            return RobotsOutcome::NoUrl;
        };
        self.stats.inc("robotstxt/request_count");
        let fetched = self.fetch_following_redirects(request, spider).await;
        // Every fetch that ends in a response counts once, by the status of
        // that response, whatever the status means for the verdict: the two
        // counters are written together, before the arms below part, so
        // `robotstxt/response_status_count/*` always adds up to
        // `robotstxt/response_count` (`metrics::breakdown_mismatches` holds
        // them to it). They were once written in the arms, and the success
        // arm left the status out, so a 200 was never counted.
        if let Ok(RobotsFetch::Response(response)) = &fetched {
            self.stats.inc("robotstxt/response_count");
            self.stats.inc(&format!(
                "robotstxt/response_status_count/{}",
                response.status.as_u16()
            ));
        }
        match fetched {
            // A match guard (`if ...`) narrows the arm: only 2xx responses
            // take this path, other `Ok` responses fall to the next arm.
            Ok(RobotsFetch::Response(response)) if response.is_success() => {
                self.rules(origin, &response.body).await
            }
            Ok(RobotsFetch::Response(response)) => {
                // A 5xx or a 429 is the server answering "not now", which
                // RFC 9309 reads as complete disallow, kept only briefly so
                // a site that answers again is heard; any other 4xx
                // (typically 404) is a stable "no rules".
                if response.status.is_server_error()
                    || response.status == http::StatusCode::TOO_MANY_REQUESTS
                {
                    if let Some(age) = held_secs {
                        warn!(
                            origin,
                            status = %response.status,
                            rules_fetched_secs_ago = age,
                            "robots.txt unreachable; obeying the rules fetched before until it can be fetched again"
                        );
                    } else {
                        warn!(
                            origin,
                            status = %response.status,
                            "robots.txt unreachable; disallowing this origin until it can be fetched"
                        );
                    }
                    unread(format_args!("HTTP status {}", response.status.as_u16()))
                } else {
                    RobotsOutcome::AllowAll
                }
            }
            Ok(RobotsFetch::RedirectLoop) => {
                self.stats.inc("robotstxt/redirect_loop");
                warn!(
                    origin,
                    hops = Self::ROBOTS_REDIRECTS,
                    "robots.txt redirects without end; allowing everything for this origin"
                );
                // Permanent, so it is cached. Retrying would re-enter the
                // whole redirect chain on every request to the host.
                RobotsOutcome::AllowAll
            }
            Ok(RobotsFetch::Dropped(reason)) => self.dropped_outcome(origin, &reason, held_secs),
            Ok(RobotsFetch::RefusedHop) => {
                self.stats.inc("robotstxt/error_count");
                warn!(
                    origin,
                    "robots.txt redirects to a private address this crawl may not reach; \
                     treating the file as unread until it can be fetched"
                );
                unread("it redirects to a private address this crawl may not reach")
            }
            // The downloader refused the file's own address as private (a
            // redirect hop's refusal is `RefusedHop`, above): so it will
            // every request to the origin, and says why.
            Err(Error::Dropped(reason)) if reason == crate::downloader::public::REFUSED => {
                self.stats.inc("robotstxt/error_count");
                warn!(
                    origin,
                    "robots.txt is at a private address this crawl may not reach; refusing this origin"
                );
                RobotsOutcome::Private
            }
            Err(err) => self.failed_outcome(origin, &err, held_secs),
        }
    }

    /// Parses `origin`'s `robots.txt` body into the outcome it stands for,
    /// on the blocking pool and within [`PARSE_LIMIT`].
    async fn rules(&self, origin: &str, body: &Bytes) -> RobotsOutcome {
        let agent = self.agent.clone();
        let parsed = untrusted::parse(body, PARSE_LIMIT, move |body| {
            let bytes = if body.truncated {
                // Back to the end of the last line the limit did not cut; see
                // `PARSE_LIMIT`. RFC 9309 ends a line with CR, LF or both.
                body.bytes
                    .iter()
                    .rposition(|&byte| byte == b'\n' || byte == b'\r')
                    .map_or(&[][..], |end| &body.bytes[..=end])
            } else {
                body.bytes
            };
            let rules = Robot::new(&agent, bytes).ok().map(|robot| ParsedRules {
                // A delay too long for a `Duration` (`1e20`, `inf`) is
                // past every ceiling, never none: read as none, it had the
                // origin crawled at full speed.
                delay: robot
                    .delay
                    .map(|secs| Duration::try_from_secs_f32(secs).unwrap_or(Duration::MAX))
                    .filter(|delay| !delay.is_zero()),
                robot,
                bytes: bytes.len(),
                fetched: Instant::now(),
            });
            (rules, body.truncated)
        })
        .await;
        let outcome = Self::parsed(origin, body.len(), parsed);
        if let RobotsOutcome::Rules(rules) = &outcome
            && let Some(delay) = rules.delay.filter(|delay| *delay > self.most_crawl_delay)
        {
            if self.refuses(rules) {
                warn!(
                    origin,
                    crawl_delay_secs = delay.as_secs_f64(),
                    most_crawl_delay_secs = self.most_crawl_delay.as_secs(),
                    "robots.txt asks a Crawl-delay no crawl could keep; its origin is not crawled"
                );
            } else {
                warn!(
                    origin,
                    crawl_delay_secs = delay.as_secs_f64(),
                    most_crawl_delay_secs = self.most_crawl_delay.as_secs(),
                    "robots.txt asks a Crawl-delay past most_crawl_delay_secs; honouring it"
                );
            }
        }
        outcome
    }

    /// Whether `rules` ask a `Crawl-delay` past [`REFUSED_DELAY_FACTOR`]
    /// times `most_crawl_delay_secs`: one no crawl could keep, read as the
    /// origin asking not to be crawled.
    fn refuses(&self, rules: &ParsedRules) -> bool {
        rules
            .delay
            .is_some_and(|delay| delay > self.most_crawl_delay.saturating_mul(REFUSED_DELAY_FACTOR))
    }

    /// Fills in `request`'s [`CRAWL_DELAY_KEY`] from the `Crawl-delay` of
    /// `rules`, when they name one, for the downloader's per-host delay to
    /// keep (`downloader::slots`); a request with none keeps the
    /// downloader's own.
    ///
    /// The longest one filled in is kept in [`CRAWL_DELAY_ASKED`], so a
    /// probe or a run can say why it was slow.
    fn delayed(&self, request: &mut Request, rules: &ParsedRules) -> Result<()> {
        if let Some(delay) = rules.delay {
            let millis = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
            request.fill_meta(CRAWL_DELAY_KEY, &millis)?;
            self.stats
                .max(CRAWL_DELAY_ASKED, i64::try_from(millis).unwrap_or(i64::MAX));
        }
        Ok(())
    }

    /// Whether a URL checked off the worker is allowed, or `None` when the
    /// check panicked and says nothing about it, which refuses the request.
    ///
    /// A panic was once read as allowed, so a rule set large enough to be
    /// checked off the worker allowed whatever made its check panic.
    fn checked(checked: std::result::Result<bool, untrusted::Panicked>) -> Option<bool> {
        checked.ok()
    }

    /// What a parse of `origin`'s `robots.txt`, `size` bytes long, stands
    /// for: the rules it found, whether the parsing limit cut the file, or
    /// that the parser panicked.
    fn parsed(
        origin: &str,
        size: usize,
        parsed: std::result::Result<(Option<ParsedRules>, bool), untrusted::Panicked>,
    ) -> RobotsOutcome {
        // The parser panicked on this file, so nothing says what the site
        // allows: disallowed, as a file that cannot be fetched is, and parsed
        // again on the failure's schedule. This once allowed everything.
        let Ok((rules, truncated)) = parsed else {
            warn!(
                origin,
                "parsing robots.txt failed; disallowing this origin until it can be read"
            );
            return unread("its parser failed");
        };
        if truncated {
            warn!(
                origin,
                size,
                limit = PARSE_LIMIT,
                "robots.txt is past the parsing limit; obeying the rules within it and ignoring the rest"
            );
        }
        // `map_or(default, f)`: an unparsable file allows everything; parsed
        // rules go in an `Arc` every request shares.
        rules.map_or(RobotsOutcome::AllowAll, |rules| {
            RobotsOutcome::Rules(Arc::new(rules))
        })
    }
}

#[async_trait]
impl DownloaderMiddleware for RobotsTxtMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "robotstxt"
    }

    /// Drops the request when its origin's `robots.txt` forbids the URL, or
    /// when no verdict can be reached (the file cannot be read and no rules
    /// are held, no URL can be made for it, or the check failed), fetching
    /// the rules first if this is the first request to that origin.
    async fn process_request(
        &self,
        mut request: Request,
        spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // Skip requests that opted out (the `robots.txt` fetch itself, or a
        // spider that set the flag) and non-HTTP schemes, which have no
        // `robots.txt` to consult. `matches!` with a `|` pattern tests the
        // scheme against both alternatives in one expression.
        if request.meta_flag(IGNORE_ROBOTS_KEY) || !crate::host::is_fetchable(&request.url) {
            return Ok(RequestFlow::Continue(request));
        }
        // The origin (`https://example.com:8443`) is the cache key and the
        // base of the `robots.txt` URL. ASCII serialisation keeps
        // internationalised host names in their punycode form so the key is
        // stable.
        let origin = request.url.origin().ascii_serialization();
        let allowed = match self.robot_for(&origin, spider).await {
            Access::Everything => true,
            Access::Refused(reason) => {
                self.stats.inc(FORBIDDEN_UNDECIDED);
                return Ok(RequestFlow::Drop {
                    request,
                    reason: reason.to_string(),
                });
            }
            Access::Rules(rules) if self.refuses(&rules) => {
                self.stats.inc(CRAWL_DELAY_REFUSED);
                return Ok(RequestFlow::Drop {
                    request,
                    reason: DELAY_REFUSED_REASON.to_owned(),
                });
            }
            // A small rule set is checked here, where the check costs less
            // than a trip to the blocking pool; see `CHECK_INLINE_BYTES`.
            Access::Rules(rules) if rules.bytes <= CHECK_INLINE_BYTES => {
                self.delayed(&mut request, &rules)?;
                rules.robot.allowed(request.url.as_str())
            }
            Access::Rules(rules) => {
                self.delayed(&mut request, &rules)?;
                let url = request.url.to_string();
                let checked = untrusted::off_worker(move || rules.robot.allowed(&url)).await;
                let Some(allowed) = Self::checked(checked) else {
                    warn!(
                        url = %crate::request::RedactedUrl(&request.url),
                        "checking the URL against robots.txt failed; refusing it"
                    );
                    self.stats.inc(FORBIDDEN_UNDECIDED);
                    return Ok(RequestFlow::Drop {
                        request,
                        reason: CHECK_FAILED_REASON.to_owned(),
                    });
                };
                allowed
            }
        };
        if allowed {
            Ok(RequestFlow::Continue(request))
        } else {
            self.stats.inc("robotstxt/forbidden");
            // The request is moved into the `Drop` variant so the engine
            // can log which URL was refused and why.
            Ok(RequestFlow::Drop {
                request,
                reason: "forbidden by robots.txt".to_owned(),
            })
        }
    }
}

// `#[cfg(test)]` compiles this module only for `cargo test`, so the tests add
// nothing to the library. `use super::*` imports every name from the enclosing
// module, private ones included, because a child module may see its parent's
// private items; that is what lets the tests reach private helpers directly.
#[cfg(test)]
mod tests {
    use super::*;

    /// Proves a cached verdict expires, so a site that changes its
    /// `robots.txt` is heard.
    ///
    /// A verdict kept for the life of the process is not only a map that
    /// never shrinks. A crawl running for days against a site that adds a
    /// `Disallow` would go on fetching what it was asked to leave alone,
    /// which is the whole reason to obey the file in the first place.
    ///
    /// The verdict is seeded into the middleware's own cache as decided
    /// longer ago than its lifetime, rather than left to age for real, so no
    /// timing on the test's side decides the verdict. The origin is a local
    /// server with no `robots.txt`, so the refetch is answered, and seen.
    #[tokio::test]
    async fn a_cached_verdict_expires() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let downloader = Arc::new(crate::downloader::HttpDownloader::new(&Settings::default())?);
        let middleware = RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            downloader,
            "gns",
            Arc::new(Stats::new()),
            Some(lifetime),
        );

        // A loopback server with no `robots.txt`: every path answers 404.
        let server = crate::mock_site::MockSite::start().await;
        let origin = server.uri();
        let origin = origin.as_str();

        // Seed the cache directly with a verdict decided past its lifetime,
        // and remember when.
        let seeded = Instant::now()
            .checked_sub(lifetime + Duration::from_secs(1))
            .ok_or_else(|| Error::other("the clock is too young for this test"))?;
        seed(
            &middleware,
            origin,
            Verdict {
                outcome: RobotsOutcome::AllowAll,
                decided: seeded,
                keep: Some(lifetime),
            },
        )
        .await;
        assert_eq!(
            middleware.cache.lock().await.len(),
            1,
            "the entry must be there, or this test proves nothing"
        );

        // Past the lifetime, looking it up must not reuse the stale entry.
        // Comparing the timestamp rather than an elapsed duration keeps the
        // assertion exact: a refetch that takes a while is still a refetch.
        let spider = crate::middleware::builtin::testing::spider()?;
        let _ = middleware.robot_for(origin, &spider).await;
        let cache = middleware.cache.lock().await;
        let kept_the_old_one = cache
            .get(origin)
            .and_then(|entry| entry.cell.get())
            .is_some_and(|verdict| verdict.decided == seeded);
        assert!(
            !kept_the_old_one,
            "the stale verdict must have been replaced or dropped"
        );
        let refetched = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .any(|request| request.url.path() == "/robots.txt");
        assert!(refetched, "the expired verdict must be fetched again");
        Ok(())
    }

    use crate::settings::Settings;

    /// Proves why the middleware is built with the short product token and
    /// not the full `User-Agent` header. The `robots.txt` text has a group
    /// for `crawl` that forbids everything and a `*` group that allows
    /// everything, so the two parses give opposite answers: only the token
    /// matches the specific group. This is a plain `#[test]` because
    /// parsing needs no async runtime.
    #[test]
    fn robots_matches_the_agent_token() {
        let txt = b"User-agent: crawl\nDisallow: /\n\nUser-agent: *\nAllow: /\n";
        let for_token = Robot::new(Settings::default().robots_agent(), txt).ok();
        let for_header = Robot::new(&Settings::default().user_agent, txt).ok();
        // `is_some_and` fails the assertion both when parsing failed and
        // when the rules gave the wrong answer.
        assert!(for_token.is_some_and(|robot| !robot.allowed("https://example.com/x")));
        assert!(
            for_header.is_some_and(|robot| robot.allowed("https://example.com/x")),
            "the full header value falls back to the * group"
        );
    }

    /// Puts `verdict` in the cache for `origin`, as a fetch would have.
    async fn seed(middleware: &RobotsTxtMiddleware, origin: &str, verdict: Verdict) {
        let entry = CachedRobots::new(None, Instant::now());
        entry.cell.set(verdict).ok();
        middleware
            .cache
            .lock()
            .await
            .insert(origin.to_owned(), entry);
    }

    /// A downloader that answers every request with one status, counts the
    /// requests, and notes when it last answered.
    struct Counted {
        status: http::StatusCode,
        calls: AtomicUsize,
        answered: std::sync::Mutex<Option<Instant>>,
    }

    impl Counted {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::Relaxed)
        }

        /// When the last request was answered, if one was.
        fn answered(&self) -> Option<Instant> {
            *self
                .answered
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }

    #[async_trait]
    impl Downloader for Counted {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            // The clock ticks at least once inside every fetch, so the instant
            // a fetch began and the instant it answered are never the same,
            // however fast the machine: a verdict stamped when its fetch began
            // is then told apart from one stamped when it answered.
            let began = Instant::now();
            while Instant::now() <= began {
                std::hint::spin_loop();
            }
            let mut answer =
                crate::middleware::builtin::testing::response(request.url.as_str(), self.status)?;
            answer.request = request.clone();
            *self
                .answered
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
            Ok(answer)
        }
    }

    /// A middleware with no chain, fetching from a [`Counted`] downloader
    /// answering `status`, with verdicts kept for `lifetime`.
    fn counted(
        status: http::StatusCode,
        lifetime: Option<Duration>,
    ) -> (Arc<Counted>, RobotsTxtMiddleware) {
        let downloader = Arc::new(Counted {
            status,
            calls: AtomicUsize::new(0),
            answered: std::sync::Mutex::new(None),
        });
        let middleware = RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            Arc::clone(&downloader) as Arc<dyn Downloader>,
            "gns",
            Arc::new(Stats::new()),
            lifetime,
        );
        (downloader, middleware)
    }

    /// Proves a failed fetch is kept, so the requests after it are refused
    /// without fetching `robots.txt` again, and fetched again once its window
    /// has passed.
    ///
    /// A failure used to be forgotten at once. Through the chain a fetch is
    /// up to `retry_times + 1` downloads, so a 503 cost three downloads for
    /// every page, and a `robots.txt` that never answered held every request
    /// to its origin for three timeouts.
    #[tokio::test]
    async fn a_failed_fetch_is_kept_and_then_fetched_again() -> Result<()> {
        let (downloader, middleware) = counted(http::StatusCode::SERVICE_UNAVAILABLE, None);
        let spider = crate::middleware::builtin::testing::spider()?;
        let origin = "https://example.com";
        for _ in 0..5 {
            let Access::Refused(reason) = middleware.robot_for(origin, &spider).await else {
                return Err(Error::other("an unreadable robots.txt must refuse"));
            };
            assert_eq!(
                &*reason,
                "robots.txt could not be read (HTTP status 503); disallowed until it can be",
                "the refusal says why the file could not be read"
            );
        }
        assert_eq!(
            downloader.calls(),
            1,
            "a failing robots.txt must be fetched once for its window, not once per request"
        );

        // The same failure, decided longer ago than it is kept.
        let keep = middleware.keep_failure(Duration::ZERO);
        let long_ago = Instant::now()
            .checked_sub(keep + Duration::from_secs(1))
            .ok_or_else(|| Error::other("the clock is too young for this test"))?;
        seed(
            &middleware,
            origin,
            Verdict {
                outcome: unread("HTTP status 503"),
                decided: long_ago,
                keep: Some(keep),
            },
        )
        .await;
        assert!(matches!(
            middleware.robot_for(origin, &spider).await,
            Access::Refused(_)
        ));
        assert_eq!(
            downloader.calls(),
            2,
            "a failure past its window must be fetched again"
        );
        Ok(())
    }

    /// Proves a verdict's lifetime runs from when it was decided, so a fetch
    /// slower than the lifetime does not make every request fetch again.
    ///
    /// Counted from when the entry was made, a verdict whose fetch took
    /// longer than its lifetime was out of date before it was decided: the
    /// next lookup threw it away and fetched again, and so did every lookup
    /// after that.
    ///
    /// No fetch here is slow for real. A 400 ms fetch against a 200 ms
    /// lifetime needed the second lookup within 200 ms of the first one's
    /// answer, which a loaded machine does not promise. So the test checks
    /// the two halves of the rule instead: the verdict is stamped once its
    /// fetch has answered, and an entry made a lifetime and more before its
    /// verdict was decided, as a slow fetch leaves it, still holds.
    #[tokio::test]
    async fn a_verdict_holds_for_its_lifetime_after_a_slow_fetch() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let (downloader, middleware) = counted(http::StatusCode::NOT_FOUND, Some(lifetime));
        let spider = crate::middleware::builtin::testing::spider()?;
        let origin = "https://example.com";
        middleware.robot_for(origin, &spider).await;
        let answered = downloader
            .answered()
            .ok_or_else(|| Error::other("the robots.txt fetch must have been answered"))?;
        let decided =
            made_before_its_verdict(&middleware, origin, lifetime + Duration::from_secs(1)).await?;
        assert!(
            decided >= answered,
            "a verdict must be stamped once its fetch has answered, not when the fetch began"
        );
        middleware.robot_for(origin, &spider).await;
        assert_eq!(
            downloader.calls(),
            1,
            "a verdict must hold for its lifetime after it is decided, however long its fetch took"
        );
        Ok(())
    }

    /// Proves a `robots.txt` past the parsing limit is read to the last whole
    /// line within the limit, and the line the limit cuts is not read short.
    ///
    /// The file forbids `/early`, pads out with comment lines, and then has
    /// `Disallow: /late`, placed so that the limit falls just after
    /// `Disallow: /`. Read short, that line would forbid the whole site.
    #[tokio::test]
    async fn a_robots_txt_past_the_parsing_limit_is_read_to_its_last_whole_line() -> Result<()> {
        let (_, middleware) = counted(http::StatusCode::OK, None);
        let cut_short = b"Disallow: /";
        let mut body = b"User-agent: *\nDisallow: /early\n".to_vec();
        let target = PARSE_LIMIT - cut_short.len();
        while body.len() + 200 < target {
            body.push(b'#');
            body.extend(std::iter::repeat_n(b' ', 98));
            body.push(b'\n');
        }
        let left = target - body.len();
        body.push(b'#');
        body.extend(std::iter::repeat_n(b' ', left - 2));
        body.push(b'\n');
        body.extend_from_slice(b"Disallow: /late\n");
        assert_eq!(
            &body[PARSE_LIMIT - cut_short.len()..PARSE_LIMIT],
            cut_short,
            "the limit must fall inside the last rule, or this test proves nothing"
        );

        let RobotsOutcome::Rules(rules) = middleware
            .rules("https://example.com", &Bytes::from(body))
            .await
        else {
            return Err(Error::other("the rules within the limit must be read"));
        };
        assert!(
            !rules.robot.allowed("https://example.com/early"),
            "a rule within the limit applies"
        );
        assert!(
            rules.robot.allowed("https://example.com/anything"),
            "the line the limit cut must not be read as `Disallow: /`"
        );
        assert!(
            rules.robot.allowed("https://example.com/late"),
            "a rule past the limit is ignored"
        );
        assert!(rules.bytes < PARSE_LIMIT);
        Ok(())
    }

    /// Proves a rule set too large to check on the async worker is checked
    /// on the blocking pool, with the same answers.
    #[tokio::test]
    async fn rules_too_large_to_check_inline_are_still_obeyed() -> Result<()> {
        let (downloader, middleware) = counted(http::StatusCode::OK, None);
        let origin = "https://example.com";
        let mut text = b"User-agent: *\nDisallow: /private\n".to_vec();
        let mut rule = 0;
        while text.len() <= CHECK_INLINE_BYTES {
            text.extend_from_slice(format!("Disallow: /generated/{rule}/*/x$\n").as_bytes());
            rule += 1;
        }
        let RobotsOutcome::Rules(rules) = middleware.rules(origin, &Bytes::from(text)).await else {
            return Err(Error::other("the rules must parse"));
        };
        assert!(
            rules.bytes > CHECK_INLINE_BYTES,
            "the rules must be too large to check inline, or this test proves nothing"
        );
        seed(
            &middleware,
            origin,
            Verdict {
                outcome: RobotsOutcome::Rules(rules),
                decided: Instant::now(),
                keep: None,
            },
        )
        .await;
        let spider = crate::middleware::builtin::testing::spider()?;
        let forbidden = middleware
            .process_request(Request::get("https://example.com/private")?, &spider)
            .await?;
        assert!(matches!(forbidden, RequestFlow::Drop { .. }));
        let open = middleware
            .process_request(Request::get("https://example.com/open")?, &spider)
            .await?;
        assert!(matches!(open, RequestFlow::Continue(_)));
        assert_eq!(
            downloader.calls(),
            0,
            "the seeded rules must be the ones checked"
        );
        Ok(())
    }

    /// A downloader that answers each request with the next of `answers`, a
    /// status and a body, repeating the last one, and counts the requests.
    struct Scripted {
        answers: std::sync::Mutex<std::collections::VecDeque<(http::StatusCode, &'static str)>>,
        calls: AtomicUsize,
    }

    #[async_trait]
    impl Downloader for Scripted {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let (status, body) = {
                let mut answers = self
                    .answers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let next = if answers.len() > 1 {
                    answers.pop_front()
                } else {
                    answers.front().copied()
                };
                next.ok_or_else(|| Error::other("a scripted downloader needs an answer"))?
            };
            let mut answer =
                crate::middleware::builtin::testing::response(request.url.as_str(), status)?;
            answer.body = Bytes::from_static(body.as_bytes());
            answer.request = request.clone();
            Ok(answer)
        }
    }

    /// A downloader as the crawl's is with `allow_private` off, for a site
    /// whose `robots.txt` redirects to a private address: `news.example`
    /// answers 301 to `http://10.0.0.1/robots.txt`, and any other host is
    /// refused as private (`downloader::public::REFUSED`).
    struct RedirectsToPrivate;

    #[async_trait]
    impl Downloader for RedirectsToPrivate {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            if request.url.host_str() != Some("news.example") {
                return Err(Error::Dropped(
                    crate::downloader::public::REFUSED.to_owned(),
                ));
            }
            let mut answer = crate::middleware::builtin::testing::response(
                request.url.as_str(),
                http::StatusCode::MOVED_PERMANENTLY,
            )?;
            answer.headers.insert(
                http::header::LOCATION,
                http::HeaderValue::from_static("http://10.0.0.1/robots.txt"),
            );
            answer.request = request.clone();
            Ok(answer)
        }
    }

    /// Proves a `robots.txt` whose redirect hop is refused as private is a
    /// file not read (`Unread`, kept for a failure's time and fetched
    /// again), not the origin's own address refused (`Private`, kept for
    /// the crawl's life): the origin is public, and its pages are not
    /// refused as private. Any refusal once became `Private`, and every
    /// request to the site was refused for the whole crawl.
    #[tokio::test]
    async fn a_redirect_to_a_private_address_is_a_file_not_read() -> Result<()> {
        let middleware = RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            Arc::new(RedirectsToPrivate),
            "gns",
            Arc::new(Stats::new()),
            None,
        );
        let origin = "https://news.example";
        let spider = crate::middleware::builtin::testing::spider()?;
        let access = middleware.robot_for(origin, &spider).await;
        let verdict = middleware
            .cache
            .lock()
            .await
            .get(origin)
            .and_then(|entry| entry.cell.get().cloned())
            .ok_or_else(|| Error::other("the origin must have a verdict"))?;
        assert!(
            matches!(verdict.outcome, RobotsOutcome::Unread(_)),
            "a refused redirect hop must be a file not read, not the origin refused as private"
        );
        assert!(
            verdict
                .keep
                .is_some_and(|keep| keep <= FAILURE_KEPT_AT_MOST),
            "kept for a failure's time, so the file is fetched again, not for the crawl's life"
        );
        let Access::Refused(reason) = access else {
            return Err(Error::other("an unread file disallows the origin's pages"));
        };
        assert_ne!(
            &*reason,
            crate::downloader::public::REFUSED,
            "the origin's pages are not refused as private"
        );
        Ok(())
    }

    /// The robots.txt every test below starts from.
    const PRIVATE: &[u8] = b"User-agent: *\nDisallow: /private\n";

    /// A verdict holding `PRIVATE`'s rules, decided `ago` and kept for
    /// `keep`, as a successful fetch that long ago would have left.
    async fn rules_decided(
        middleware: &RobotsTxtMiddleware,
        ago: Duration,
        keep: Duration,
    ) -> Result<Verdict> {
        let RobotsOutcome::Rules(rules) = middleware
            .rules("https://example.com", &Bytes::from_static(PRIVATE))
            .await
        else {
            return Err(Error::other("the rules must parse"));
        };
        Ok(Verdict {
            outcome: RobotsOutcome::Rules(rules),
            decided: Instant::now()
                .checked_sub(ago)
                .ok_or_else(|| Error::other("the clock is too young for this test"))?,
            keep: Some(keep),
        })
    }

    /// Whether the middleware drops a request for `url`.
    async fn dropped(middleware: &RobotsTxtMiddleware, url: &str) -> Result<bool> {
        let spider = crate::middleware::builtin::testing::spider()?;
        let flow = middleware
            .process_request(Request::get(url)?, &spider)
            .await?;
        Ok(matches!(flow, RequestFlow::Drop { .. }))
    }

    /// Moves the decision of `origin`'s cached verdict `by` into the past, as
    /// if that much time had gone by since.
    async fn age(middleware: &RobotsTxtMiddleware, origin: &str, by: Duration) -> Result<()> {
        let mut cache = middleware.cache.lock().await;
        let entry = cache
            .get_mut(origin)
            .ok_or_else(|| Error::other("the origin must have an entry to age"))?;
        let mut verdict = entry
            .cell
            .get()
            .cloned()
            .ok_or_else(|| Error::other("the origin's verdict must be decided to age it"))?;
        verdict.decided = verdict
            .decided
            .checked_sub(by)
            .ok_or_else(|| Error::other("the clock is too young for this test"))?;
        let aged = CachedRobots::new(None, Instant::now());
        aged.cell.set(verdict).ok();
        *entry = aged;
        Ok(())
    }

    /// Remakes `origin`'s entry as made `before` its verdict was decided, as a
    /// fetch that took that long leaves it, and returns when the verdict was
    /// decided.
    async fn made_before_its_verdict(
        middleware: &RobotsTxtMiddleware,
        origin: &str,
        before: Duration,
    ) -> Result<Instant> {
        let mut cache = middleware.cache.lock().await;
        let entry = cache
            .get_mut(origin)
            .ok_or_else(|| Error::other("the origin must have an entry"))?;
        let verdict = entry
            .cell
            .get()
            .cloned()
            .ok_or_else(|| Error::other("the origin's verdict must be decided"))?;
        let decided = verdict.decided;
        let made = decided
            .checked_sub(before)
            .ok_or_else(|| Error::other("the clock is too young for this test"))?;
        let remade = CachedRobots::new(entry.rules(), made);
        remade.cell.set(verdict).ok();
        *entry = remade;
        Ok(decided)
    }

    /// Proves rules the crawler holds for an origin are still obeyed when
    /// their refetch fails, instead of everything being allowed.
    ///
    /// The expired rules were once thrown away before the refetch, so a 503
    /// at the hourly refetch left the origin with the failure's "allow for
    /// now", kept at least a minute: a crawl fetched `/private.html`, which
    /// the rules it held forbade, and exported it.
    #[tokio::test]
    async fn rules_held_are_obeyed_when_their_refetch_fails() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let (downloader, middleware) =
            counted(http::StatusCode::SERVICE_UNAVAILABLE, Some(lifetime));
        let origin = "https://example.com";
        let fresh = rules_decided(&middleware, Duration::ZERO, lifetime).await?;
        seed(&middleware, origin, fresh).await;
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "fresh rules forbid /private, or this test proves nothing"
        );
        assert_eq!(downloader.calls(), 0);

        let expired =
            rules_decided(&middleware, lifetime + Duration::from_secs(1), lifetime).await?;
        seed(&middleware, origin, expired).await;
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "the rules held before a refetch that failed must still be obeyed, not replaced by \
             allowing everything"
        );
        assert_eq!(
            downloader.calls(),
            1,
            "the expired rules must have been fetched again"
        );
        assert_eq!(
            middleware.stats.get_int(STALE_RULES_KEPT),
            1,
            "keeping the rules after a failed refetch must be counted"
        );
        assert!(
            dropped(&middleware, "https://example.com/private/2").await?,
            "and obeyed for the rest of the failure's window"
        );
        assert!(!dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(
            downloader.calls(),
            1,
            "a failed refetch is kept like any failure, not repeated per request"
        );
        Ok(())
    }

    /// Proves rules kept after a failed refetch are fetched again on the
    /// failure's schedule, and replaced by the first refetch that succeeds.
    #[tokio::test]
    async fn a_refetch_that_succeeds_replaces_the_rules_held() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let downloader = Arc::new(Scripted {
            answers: std::sync::Mutex::new(
                [
                    (http::StatusCode::SERVICE_UNAVAILABLE, "busy"),
                    (http::StatusCode::OK, "User-agent: *\nDisallow: /other\n"),
                ]
                .into(),
            ),
            calls: AtomicUsize::new(0),
        });
        let middleware = RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            Arc::clone(&downloader) as Arc<dyn Downloader>,
            "gns",
            Arc::new(Stats::new()),
            Some(lifetime),
        );
        let origin = "https://example.com";
        let expired =
            rules_decided(&middleware, lifetime + Duration::from_secs(1), lifetime).await?;
        seed(&middleware, origin, expired).await;
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "the 503 refetch keeps the rules held"
        );

        // Past the failure's window, the next request fetches again.
        age(
            &middleware,
            origin,
            FAILURE_KEPT_AT_LEAST + Duration::from_secs(1),
        )
        .await?;
        assert!(
            !dropped(&middleware, "https://example.com/private").await?,
            "a refetch that succeeds must replace the rules held: the site no longer forbids \
             /private"
        );
        assert!(
            dropped(&middleware, "https://example.com/other").await?,
            "and what it forbids now is obeyed"
        );
        assert_eq!(downloader.calls.load(Ordering::Relaxed), 2);
        assert_eq!(middleware.stats.get_int(STALE_RULES_KEPT), 1);
        Ok(())
    }

    /// Proves a first fetch that answers 503 disallows the whole origin, as
    /// RFC 9309 section 2.3.1.4 requires of an unreachable `robots.txt`.
    ///
    /// It once allowed everything for now, so a site whose `robots.txt`
    /// answered 503 had the pages it disallowed fetched.
    #[tokio::test]
    async fn a_robots_txt_answering_503_disallows_the_origin() -> Result<()> {
        let (downloader, middleware) = counted(
            http::StatusCode::SERVICE_UNAVAILABLE,
            Some(Duration::from_hours(1)),
        );
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "an unreachable robots.txt must disallow everything"
        );
        assert!(dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(downloader.calls(), 1);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 2);
        assert_eq!(middleware.stats.get_int("robotstxt/forbidden"), 0);
        assert_eq!(middleware.stats.get_int(STALE_RULES_KEPT), 0);
        Ok(())
    }

    /// Proves a 429 is read as unreachable and disallows the origin: it says
    /// "not now", not "there is no file".
    #[tokio::test]
    async fn a_robots_txt_answering_429_disallows_the_origin() -> Result<()> {
        let (_, middleware) = counted(
            http::StatusCode::TOO_MANY_REQUESTS,
            Some(Duration::from_hours(1)),
        );
        assert!(
            dropped(&middleware, "https://example.com/open").await?,
            "a 429 must be read as unreachable, not as a missing file"
        );
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 1);
        Ok(())
    }

    /// Proves a 404 still allows everything: RFC 9309 section 2.3.1.3 reads
    /// a 4xx other than 429 as no rules.
    #[tokio::test]
    async fn a_robots_txt_answering_404_allows_the_origin() -> Result<()> {
        let (_, middleware) = counted(http::StatusCode::NOT_FOUND, Some(Duration::from_hours(1)));
        assert!(!dropped(&middleware, "https://example.com/private").await?);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 0);
        Ok(())
    }

    /// Proves a `robots.txt` the site refuses (401, 403, 451) or no longer
    /// has (410) allows the origin, as a 404 does: RFC 9309 section 2.3.1.3
    /// calls every 4xx "unavailable" and lets the crawler access anything.
    /// Only a 429, which says "not now", is read as unreachable.
    #[tokio::test]
    async fn a_robots_txt_refused_with_a_4xx_allows_the_origin() -> Result<()> {
        for status in [
            http::StatusCode::UNAUTHORIZED,
            http::StatusCode::FORBIDDEN,
            http::StatusCode::GONE,
            http::StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
        ] {
            let (_, middleware) = counted(status, Some(Duration::from_hours(1)));
            assert!(
                !dropped(&middleware, "https://example.com/private").await?,
                "a robots.txt answering {status} is unavailable, which allows everything"
            );
            assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 0, "{status}");
        }
        Ok(())
    }

    /// The request `url` comes out of `middleware` as, to the downloader;
    /// `None` when it is dropped.
    async fn passed(middleware: &RobotsTxtMiddleware, url: &str) -> Result<Option<Request>> {
        let spider = crate::middleware::builtin::testing::spider()?;
        let flow = middleware
            .process_request(Request::get(url)?, &spider)
            .await?;
        Ok(match flow {
            RequestFlow::Continue(request) => Some(request),
            _ => None,
        })
    }

    /// A middleware whose every `robots.txt` reads `body`.
    fn serving(body: &'static str) -> RobotsTxtMiddleware {
        RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            Arc::new(Scripted {
                answers: std::sync::Mutex::new([(http::StatusCode::OK, body)].into()),
                calls: AtomicUsize::new(0),
            }),
            "gns",
            Arc::new(Stats::new()),
            Some(Duration::from_hours(1)),
        )
    }

    /// Proves the `Crawl-delay` of the group the agent matches reaches the
    /// downloader on every request the rules allow, as the request's
    /// [`CRAWL_DELAY_KEY`] filled in for the attempt; one past
    /// `most_crawl_delay_secs` is honoured as it is (and logged); rules
    /// with none, or a file with no rules, fill in nothing.
    #[tokio::test]
    async fn the_crawl_delay_of_the_agents_group_reaches_the_downloader() -> Result<()> {
        let delay = |request: &Request| request.meta_value::<u64>(CRAWL_DELAY_KEY);
        let middleware = serving(
            "User-agent: gns\nCrawl-delay: 2.5\nDisallow: /private\n\n\
             User-agent: *\nCrawl-delay: 1\n",
        );
        let request = passed(&middleware, "https://example.com/open").await?;
        let request = request.ok_or_else(|| Error::other("/open was dropped"))?;
        assert_eq!(delay(&request), Some(2500));
        assert!(request.is_filled_meta(CRAWL_DELAY_KEY));
        assert!(
            passed(&middleware, "https://example.com/private")
                .await?
                .is_none()
        );

        let middleware = serving("User-agent: *\nCrawl-delay: 90\n")
            .with_most_crawl_delay(Duration::from_secs(30));
        let request = passed(&middleware, "https://example.com/open").await?;
        assert_eq!(request.as_ref().and_then(delay), Some(90_000));

        for body in [
            "User-agent: *\nDisallow: /private\n",
            "",
            "User-agent: *\nCrawl-delay: 0\n",
        ] {
            let request = passed(&serving(body), "https://example.com/open").await?;
            assert_eq!(request.as_ref().and_then(delay), None, "{body:?}");
        }
        Ok(())
    }

    /// Proves a `Crawl-delay` no crawl could keep (past
    /// [`REFUSED_DELAY_FACTOR`] times `most_crawl_delay_secs`) is read as
    /// the origin asking not to be crawled: its requests are dropped and
    /// counted, none handed to the downloader to wait years on a worker;
    /// one at the ceiling is still honoured.
    #[tokio::test]
    async fn a_crawl_delay_no_crawl_could_keep_refuses_the_origin() -> Result<()> {
        let middleware = serving("User-agent: *\nCrawl-delay: 99999999\n");
        let stats = Arc::clone(&middleware.stats);
        assert!(
            passed(&middleware, "https://example.com/open")
                .await?
                .is_none(),
            "a request held to a delay of three years"
        );
        assert_eq!(stats.get_int(CRAWL_DELAY_REFUSED), 1);
        assert_eq!(stats.get_int(CRAWL_DELAY_ASKED), 0, "no delay was kept");

        // Too long for a `Duration`: refused all the same, never read as
        // no delay at all.
        for huge in ["1e20", "inf", "99999999999999999999"] {
            let middleware = serving(format!("User-agent: *\nCrawl-delay: {huge}\n").leak());
            let stats = Arc::clone(&middleware.stats);
            assert!(
                passed(&middleware, "https://example.com/open")
                    .await?
                    .is_none(),
                "a request held to a delay of {huge} seconds"
            );
            assert_eq!(stats.get_int(CRAWL_DELAY_REFUSED), 1, "{huge}");
        }

        let middleware = serving("User-agent: *\nCrawl-delay: 600\n");
        let request = passed(&middleware, "https://example.com/open").await?;
        assert_eq!(
            request
                .as_ref()
                .and_then(|request| request.meta_value::<u64>(CRAWL_DELAY_KEY)),
            Some(600_000)
        );
        Ok(())
    }

    /// A downloader that fails its first `fails` fetches with `error`, as a
    /// host that refuses or never answers leaves one once the retries are
    /// spent, and answers `PRIVATE` after.
    struct Unconnectable {
        error: fn() -> Error,
        fails: usize,
        calls: AtomicUsize,
    }

    impl Unconnectable {
        /// One that times out `fails` times, a network failure.
        fn timing_out(fails: usize) -> Arc<Self> {
            Arc::new(Self {
                error: || Error::Timeout(Duration::from_secs(1)),
                fails,
                calls: AtomicUsize::new(0),
            })
        }

        /// How many fetches it was asked for.
        fn calls(&self) -> usize {
            self.calls.load(Ordering::Relaxed)
        }

        /// The robots middleware fetching through it, with no other
        /// middleware in the chain.
        fn middleware(self: &Arc<Self>) -> RobotsTxtMiddleware {
            RobotsTxtMiddleware::with_lifetime(
                DownloaderMiddlewareChain::new(),
                Arc::clone(self) as Arc<dyn Downloader>,
                "gns",
                Arc::new(Stats::new()),
                Some(Duration::from_hours(1)),
            )
        }
    }

    #[async_trait]
    impl Downloader for Unconnectable {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            if self.calls.fetch_add(1, Ordering::Relaxed) < self.fails {
                return Err((self.error)());
            }
            let mut answer = crate::middleware::builtin::testing::response(
                request.url.as_str(),
                http::StatusCode::OK,
            )?;
            answer.body = Bytes::from_static(PRIVATE);
            answer.request = request.clone();
            Ok(answer)
        }
    }

    /// Proves a `robots.txt` nothing answers for, a network failure rather
    /// than a status, allows every request to an origin with no rules held,
    /// only for a failure's time: the file is fetched again after it, and
    /// the rules it then gives are obeyed.
    ///
    /// It once disallowed the origin, so a site whose edge timed out the
    /// crawler's `robots.txt` request was never crawled though its pages
    /// answered.
    #[tokio::test]
    async fn a_robots_txt_nothing_answers_for_allows_the_origin_briefly() -> Result<()> {
        let downloader = Unconnectable::timing_out(1);
        let middleware = downloader.middleware();
        assert!(
            !dropped(&middleware, "https://example.com/private").await?,
            "a network failure with no rules held allows everything"
        );
        assert!(
            !dropped(&middleware, "https://example.com/private/2").await?,
            "and goes on allowing for the failure's window without a fetch"
        );
        assert_eq!(downloader.calls(), 1);
        assert_eq!(middleware.stats.get_int("robotstxt/error_count"), 1);
        assert_eq!(middleware.stats.get_int(UNREACHABLE_ALLOWED), 1);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 0);
        let keep = middleware
            .cache
            .lock()
            .await
            .get("https://example.com")
            .and_then(|entry| entry.cell.get().map(|verdict| verdict.keep));
        assert_eq!(
            keep,
            Some(Some(middleware.keep_failure(Duration::ZERO))),
            "the allowing is kept for a failure's time, so the file is tried again"
        );

        age(
            &middleware,
            "https://example.com",
            FAILURE_KEPT_AT_LEAST + Duration::from_secs(1),
        )
        .await?;
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "a refetch that gets the file replaces the allowing with its rules"
        );
        assert!(!dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(downloader.calls(), 2);
        assert_eq!(middleware.stats.get_int(UNREACHABLE_ALLOWED), 1);
        Ok(())
    }

    /// Proves a `robots.txt` answering 503 still disallows an origin with no
    /// rules held, where one nothing answers for allows it: the server
    /// answered "not now" (RFC 9309 section 2.3.1.4).
    #[tokio::test]
    async fn a_robots_txt_answering_503_still_disallows_the_origin() -> Result<()> {
        let (_, middleware) = counted(http::StatusCode::SERVICE_UNAVAILABLE, None);
        assert!(dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 1);
        assert_eq!(middleware.stats.get_int(UNREACHABLE_ALLOWED), 0);
        Ok(())
    }

    /// Proves a fetch failing with an error of the chain's own, not a
    /// network failure, leaves the file unread, which disallows the origin.
    #[tokio::test]
    async fn a_robots_txt_fetch_failing_otherwise_disallows_the_origin() -> Result<()> {
        let downloader = Arc::new(Unconnectable {
            error: || Error::other("not a network failure"),
            fails: usize::MAX,
            calls: AtomicUsize::new(0),
        });
        let middleware = downloader.middleware();
        assert!(dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(middleware.stats.get_int("robotstxt/error_count"), 1);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 1);
        assert_eq!(middleware.stats.get_int(UNREACHABLE_ALLOWED), 0);
        Ok(())
    }

    /// Proves rules held are obeyed still when nothing answers their
    /// refetch, rather than replaced by allowing everything.
    #[tokio::test]
    async fn rules_held_are_obeyed_when_nothing_answers_their_refetch() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let downloader = Unconnectable::timing_out(usize::MAX);
        let middleware = downloader.middleware();
        let expired =
            rules_decided(&middleware, lifetime + Duration::from_secs(1), lifetime).await?;
        seed(&middleware, "https://example.com", expired).await;
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "the rules held must still be obeyed through a network failure"
        );
        assert!(!dropped(&middleware, "https://example.com/open").await?);
        assert_eq!(
            downloader.calls(),
            1,
            "the expired rules were fetched again"
        );
        assert_eq!(middleware.stats.get_int(STALE_RULES_KEPT), 1);
        assert_eq!(middleware.stats.get_int(UNREACHABLE_ALLOWED), 0);
        Ok(())
    }

    /// Proves the disallow an unreachable `robots.txt` imposes is lifted by
    /// the first fetch, on the failure's schedule, that gets the file.
    #[tokio::test]
    async fn a_later_fetch_that_succeeds_lifts_the_disallow() -> Result<()> {
        let downloader = Arc::new(Scripted {
            answers: std::sync::Mutex::new(
                [
                    (http::StatusCode::SERVICE_UNAVAILABLE, "busy"),
                    (http::StatusCode::OK, "User-agent: *\nDisallow: /private\n"),
                ]
                .into(),
            ),
            calls: AtomicUsize::new(0),
        });
        let middleware = RobotsTxtMiddleware::with_lifetime(
            DownloaderMiddlewareChain::new(),
            Arc::clone(&downloader) as Arc<dyn Downloader>,
            "gns",
            Arc::new(Stats::new()),
            Some(Duration::from_hours(1)),
        );
        assert!(dropped(&middleware, "https://example.com/open").await?);
        assert!(
            dropped(&middleware, "https://example.com/open/2").await?,
            "the disallow holds for the failure's window without a fetch"
        );
        assert_eq!(downloader.calls.load(Ordering::Relaxed), 1);

        age(
            &middleware,
            "https://example.com",
            FAILURE_KEPT_AT_LEAST + Duration::from_secs(1),
        )
        .await?;
        assert!(
            !dropped(&middleware, "https://example.com/open").await?,
            "a refetch that gets the file must lift the disallow"
        );
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "and its rules are obeyed"
        );
        assert_eq!(downloader.calls.load(Ordering::Relaxed), 2);
        Ok(())
    }

    /// A downloader middleware that drops every request it is given.
    struct DropsEverything;

    #[async_trait]
    impl DownloaderMiddleware for DropsEverything {
        fn name(&self) -> &str {
            "drops_everything"
        }

        async fn process_request(
            &self,
            request: Request,
            _spider: &dyn Spider,
        ) -> Result<RequestFlow> {
            Ok(RequestFlow::Drop {
                request,
                reason: "refused by a test".to_owned(),
            })
        }
    }

    /// Proves a `robots.txt` fetch a downloader middleware drops leaves the
    /// origin disallowed, on the failure's schedule, and not allowed for good.
    ///
    /// The file was never read, so nothing says what the site allows. It was
    /// once cached as "allow everything" for the verdict's lifetime.
    #[tokio::test]
    async fn a_robots_txt_fetch_a_middleware_drops_disallows_the_origin() -> Result<()> {
        let mut chain = DownloaderMiddlewareChain::new();
        chain.push(Arc::new(DropsEverything));
        let (downloader, _) = counted(http::StatusCode::OK, None);
        let middleware = RobotsTxtMiddleware::with_lifetime(
            chain,
            Arc::clone(&downloader) as Arc<dyn Downloader>,
            "gns",
            Arc::new(Stats::new()),
            Some(Duration::from_hours(1)),
        );
        assert!(
            dropped(&middleware, "https://example.com/open").await?,
            "a robots.txt that was never read must disallow the origin"
        );
        assert_eq!(downloader.calls(), 0, "the fetch never left the chain");
        assert_eq!(middleware.stats.get_int("robotstxt/error_count"), 1);
        assert_eq!(middleware.stats.get_int(FORBIDDEN_UNDECIDED), 1);
        let keep = middleware
            .cache
            .lock()
            .await
            .get("https://example.com")
            .and_then(|entry| entry.cell.get().map(|verdict| verdict.keep));
        assert_eq!(
            keep,
            Some(Some(middleware.keep_failure(Duration::ZERO))),
            "the refusal is kept for a failure's time, so the file is tried again"
        );
        Ok(())
    }

    /// Proves a `robots.txt` the HTTP cache cannot answer, replaying with
    /// `httpcache_ignore_missing`, refuses its origin's requests as not in
    /// the cache (`httpcache::MISSING`), not as a file that could not be
    /// read: a replay lists them as uncached.
    #[tokio::test]
    async fn a_robots_txt_not_in_the_cache_refuses_its_origin_as_uncached() -> Result<()> {
        let mut chain = DownloaderMiddlewareChain::new();
        let cache = tempfile::tempdir()?;
        chain.push(Arc::new(
            crate::middleware::builtin::HttpCacheMiddleware::new(
                cache.path(),
                None,
                Arc::new(Stats::new()),
            )
            .ignore_missing(true),
        ));
        let (downloader, _) = counted(http::StatusCode::OK, None);
        let middleware = RobotsTxtMiddleware::with_lifetime(
            chain,
            Arc::clone(&downloader) as Arc<dyn Downloader>,
            "gns",
            Arc::new(Stats::new()),
            Some(Duration::from_hours(1)),
        );
        let spider = crate::middleware::builtin::testing::spider()?;
        let flow = middleware
            .process_request(Request::get("https://example.com/open")?, &spider)
            .await?;
        let RequestFlow::Drop { reason, .. } = flow else {
            return Err(Error::other("the request must be dropped"));
        };
        assert_eq!(reason, crate::middleware::builtin::httpcache::MISSING);
        assert_eq!(downloader.calls(), 0, "nothing was fetched");
        Ok(())
    }

    /// Proves a parser that panicked on a `robots.txt` leaves the origin
    /// disallowed, where it once allowed everything.
    #[test]
    fn a_parser_panic_disallows_the_origin() {
        let outcome =
            RobotsTxtMiddleware::parsed("https://example.com", 10, Err(untrusted::Panicked));
        assert!(
            matches!(outcome, RobotsOutcome::Unread(_)),
            "a file the parser panicked on was never read"
        );
    }

    /// Proves a URL whose check against the rules panicked is refused,
    /// where it was once allowed.
    #[test]
    fn a_check_that_panicked_refuses_the_url() {
        assert_eq!(
            RobotsTxtMiddleware::checked(Err(untrusted::Panicked)),
            None,
            "a check that panicked says nothing about the URL"
        );
        assert_eq!(RobotsTxtMiddleware::checked(Ok(true)), Some(true));
        assert_eq!(RobotsTxtMiddleware::checked(Ok(false)), Some(false));
    }

    /// Proves an origin no `robots.txt` URL can be made for refuses its
    /// requests, where it once allowed everything.
    #[tokio::test]
    async fn an_origin_with_no_robots_txt_url_refuses_its_requests() -> Result<()> {
        let (downloader, middleware) = counted(http::StatusCode::OK, None);
        let spider = crate::middleware::builtin::testing::spider()?;
        // `Url::origin` serialises an opaque origin as `null`, from which no
        // URL can be made.
        assert!(matches!(
            middleware.robot_for("null", &spider).await,
            Access::Refused(reason) if &*reason == NO_URL_REASON
        ));
        assert_eq!(downloader.calls(), 0);
        Ok(())
    }

    /// Proves the sweep does not forget an origin's rules the moment they
    /// expire, but does once they have gone a lifetime longer unrequested.
    ///
    /// The sweep runs on other origins' lookups. Dropping an expired entry at
    /// once meant a sweep between an origin's requests threw its rules away,
    /// and the next request's refetch had nothing to keep obeying if it failed.
    #[tokio::test]
    async fn the_sweep_keeps_rules_held_until_long_unrequested() -> Result<()> {
        let lifetime = Duration::from_hours(1);
        let (_, middleware) = counted(http::StatusCode::SERVICE_UNAVAILABLE, Some(lifetime));
        let spider = crate::middleware::builtin::testing::spider()?;
        let recent = "https://example.com";
        let long_gone = "https://gone.example.com";
        let expired =
            rules_decided(&middleware, lifetime + Duration::from_secs(1), lifetime).await?;
        seed(&middleware, recent, expired).await;
        let forgotten = rules_decided(
            &middleware,
            lifetime + lifetime + Duration::from_secs(1),
            lifetime,
        )
        .await?;
        seed(&middleware, long_gone, forgotten).await;

        for n in 0..=SWEEP_EVERY {
            let _ = middleware
                .robot_for(&format!("https://other{n}.example.com"), &spider)
                .await;
        }
        let cache = middleware.cache.lock().await;
        assert!(
            cache.contains_key(recent),
            "rules expired only a moment ago must survive the sweep"
        );
        assert!(
            !cache.contains_key(long_gone),
            "rules unrequested for a lifetime past their expiry must be swept, or the cache \
             grows with every origin a wandering crawl has seen"
        );
        drop(cache);
        assert!(
            dropped(&middleware, "https://example.com/private").await?,
            "the rules that survived the sweep are obeyed when their refetch fails"
        );
        Ok(())
    }

    /// Proves the bounds on how long a failure is kept: a minute at least,
    /// ten times the failing fetch if longer, never longer than a successful
    /// verdict, and an hour when those are kept for ever.
    #[test]
    fn how_long_a_failure_is_kept() {
        let fetch = |secs| Duration::from_secs(secs);
        let lifetime = |secs| counted(http::StatusCode::OK, Some(fetch(secs))).1;
        let for_ever = counted(http::StatusCode::OK, None).1;
        assert_eq!(
            for_ever.keep_failure(Duration::from_millis(5)),
            FAILURE_KEPT_AT_LEAST
        );
        assert_eq!(lifetime(3600).keep_failure(fetch(90)), fetch(900));
        assert_eq!(lifetime(3600).keep_failure(fetch(1000)), fetch(3600));
        assert_eq!(for_ever.keep_failure(fetch(1000)), FAILURE_KEPT_AT_MOST);
        assert_eq!(lifetime(10).keep_failure(fetch(1)), fetch(10));
    }
}
