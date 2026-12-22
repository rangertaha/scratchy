//! Crawl configuration, loadable from TOML or built in code.
//!
//! # Where this fits in the crawl
//!
//! A `Settings` value is created once, before the crawl starts, and shared
//! read-only (wrapped in an `Arc`) with every component through the
//! `CrawlContext`. The engine reads the concurrency limits, the downloader
//! reads timeouts and size caps, and each built-in middleware reads the
//! knobs that concern it (retries, redirects, cookies, `robots.txt`).
//!
//! # Defaults, parsing, and validation
//!
//! Every field has a default, so `Settings::default()` is a usable
//! configuration and a TOML file only needs to list what it changes.
//! `#[serde(deny_unknown_fields)]` turns a misspelt key into an error
//! instead of a silently ignored one. After parsing, `validate` rejects
//! values that are syntactically fine but would break the crawl, such as a
//! concurrency of zero.
//!
//! # Units
//!
//! Durations are stored as plain integers with the unit in the field name
//! (`_ms`, `_secs`) because TOML has no duration type. The `download_delay`,
//! `download_timeout`, and similar methods convert them into `Duration` for
//! the code that needs one.
//!
//! # Read next
//!
//! `error.rs` for `Error::Config`, `crawler.rs` for how settings are
//! attached to a crawl, and [`DEFAULT_TOML`], every key annotated at its
//! default (`crawl/config/settings.default.toml`).

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
// The derive names the trait bare, so it must be in scope.

/// Every setting, annotated and commented out at its default: what `gns
/// crawl start --config` reads as a file, and what `gns service run` writes
/// as the `[crawl]` section of a new config file. Parsed as it stands it is
/// an empty table, so it sets nothing; uncommented, it is
/// [`Settings::default`] (`the_defaults_file_is_every_default_commented_out`).
pub const DEFAULT_TOML: &str = include_str!("../config/settings.default.toml");

/// [`Settings::depth_limit`]'s default: a crawl pointed at a site stops
/// ten links from where it started.
pub const DEFAULT_DEPTH_LIMIT: u32 = 10;

use http::HeaderValue;

use crate::error::{Error, Result};
use crate::export::Feed;

/// Configuration for a crawl. Every field has a sensible default, so
/// `Settings::default()` is a working configuration.
///
/// `#[derive(Serialize, Deserialize)]` generates the code that maps each
/// field to a TOML (or JSON) key of the same name, so no parsing code is
/// written by hand; `Debug` and `Clone` are derived so settings can be
/// logged and copied. The container attribute `#[serde(default)]` means any
/// field missing from the input is filled from `Settings::default()`, and
/// `deny_unknown_fields` makes unrecognised keys an error. The `allow` on
/// `struct_excessive_bools` silences a pedantic clippy lint that would
/// otherwise suggest replacing the many `bool` flags with enums; here the
/// flags mirror Scrapy's setting names on purpose.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(clippy::struct_excessive_bools)]
pub struct Settings {
    /// Name of the bot: the token matched against `User-agent` groups in
    /// `robots.txt`. Empty means "derive it from `user_agent`". No unit.
    pub bot_name: String,
    /// `User-Agent` header sent with every request. Sites use it to identify
    /// the crawler, so it should name the project and a contact URL.
    pub user_agent: String,
    /// `User-Agent` strings the `random_user_agent` middleware picks from,
    /// in place of `user_agent`. Empty, the default, sends `user_agent`;
    /// the crate ships no strings of its own. Each entry must be a
    /// non-empty header value. The `robots.txt` group matched is still
    /// [`Settings::robots_agent`]'s, whatever string is sent.
    pub user_agents: Vec<String>,
    /// When the `random_user_agent` middleware draws from `user_agents`:
    /// once per host (`"host"`, the default), per request (`"request"`),
    /// or once per crawl (`"crawl"`). See [`Rotation`].
    pub user_agent_rotation: Rotation,
    /// The crawl's identity, shared by every instance and every resume of
    /// one crawl: the `random_user_agent` middleware derives its `host` and
    /// `crawl` draws from it, so they all send a host the same string.
    /// Empty, the default, draws them afresh each time the crawl is built.
    /// The service sets it to the run's id. No unit.
    pub crawl_key: String,
    /// Maximum number of requests in flight across all domains. Bounds the
    /// number of worker tasks the engine spawns. Must be between `1` and
    /// `100000`.
    pub concurrent_requests: usize,
    /// Maximum number of requests in flight per domain. Enforced with a
    /// per-domain slot in the downloader (`slots.rs`). Must be between `1` and
    /// `100000`.
    pub concurrent_requests_per_domain: usize,
    /// Minimum delay between two requests to the same domain, in milliseconds.
    /// `0` means no delay; raise it to be polite to small sites.
    pub download_delay_ms: u64,
    /// Time allowed for one download, in seconds, from sending the request to
    /// receiving the last body byte. Must be at least `1`.
    pub download_timeout_secs: u64,
    /// Largest response body accepted, in bytes; larger bodies fail the
    /// download without being buffered. `0` means unlimited.
    pub download_max_bytes: u64,
    /// Maximum number of redirects followed per request by the redirect
    /// middleware; `0` disables redirect following and meta refresh. Count, no unit.
    pub max_redirects: usize,
    /// Priority adjustment applied to a redirect's target, and a meta
    /// refresh's, over its request's. Positive by default (Scrapy's
    /// `REDIRECT_PRIORITY_ADJUST`), so a hop is followed next rather than
    /// behind every request queued meanwhile: a hop is not a page, and its
    /// target waiting at the back of the queue spent a probe's seconds on
    /// the wait.
    pub redirect_priority_adjust: i32,
    /// Whether `<meta http-equiv="refresh">` tags are followed like
    /// redirects.
    pub metarefresh_enabled: bool,
    /// Longest meta-refresh delay, in seconds, that is still followed. Pages
    /// that ask for a longer wait are treated as final, not as redirects.
    pub metarefresh_maxdelay_secs: u64,
    /// Whether cookies set by responses are stored and sent back on later
    /// requests to the same site.
    pub cookies_enabled: bool,
    /// Whether follow-up requests carry a `Referer` header naming the page
    /// they were found on.
    pub referer_enabled: bool,
    /// Longest URL, in characters, that is scheduled; longer ones are
    /// dropped. `0` means unlimited. The default matches an old Internet
    /// Explorer limit that many servers still enforce.
    pub urllength_limit: usize,
    /// Query keys removed from every request before it is queued, besides
    /// the `utm_*` ones, which always are: tracking parameters a site adds
    /// to its links (`ref`, `fbclid`) that name no other page. Compared
    /// byte for byte with the text before a parameter's first `=`. See
    /// [`crate::url::strip_query`].
    pub strip_query: Vec<String>,
    /// Whether responses are cached on disk and served from the cache on the
    /// next run, which makes re-running a crawl during development free.
    pub httpcache_enabled: bool,
    /// Directory of the HTTP cache, relative to the working directory unless
    /// absolute.
    pub httpcache_dir: String,
    /// Seconds after which a cached response expires; `0` means never.
    pub httpcache_expiration_secs: u64,
    /// Whether a request the cache cannot answer is dropped instead of
    /// fetched (Scrapy's `HTTPCACHE_IGNORE_MISSING`), so a crawl replays
    /// what an earlier one stored and reaches no network.
    pub httpcache_ignore_missing: bool,
    /// The most responses the cache stores in one crawl; once it has
    /// stored this many it stores no more, and still serves what it holds.
    /// `0` means no bound. Count.
    pub httpcache_max_entries: u64,
    /// Whether failed or error-status responses are retried.
    pub retry_enabled: bool,
    /// Maximum retries per request, not counting the first attempt. Count.
    pub retry_times: u32,
    /// HTTP status codes that trigger a retry. Server errors and rate
    /// limiting by default; `4xx` client errors other than `408`/`429` are
    /// not retried because they are unlikely to change.
    pub retry_http_codes: Vec<u16>,
    /// Priority adjustment applied to each retry. Negative by default so a
    /// retried request is downloaded after fresh ones.
    pub retry_priority_adjust: i32,
    /// Maximum link depth to follow; `0` means unlimited. Start requests are
    /// depth `0`, links found on them depth `1`, and so on. 10 by default: a
    /// crawl pointed at a site stops ten links from where it started.
    pub depth_limit: u32,
    /// Whether `robots.txt` rules are honoured. Disallowed URLs are dropped
    /// before download.
    pub robotstxt_obey: bool,
    /// Whether a request may reach a private address: loopback, link-local
    /// or a private range (`crate::host::is_private_ip`). Off, the
    /// downloader refuses an address written in the URL before sending, and
    /// a name after it resolves to one, each as a dropped request
    /// (`downloader::public`). On by default: a crawl run on one's own
    /// machine may read it; `gns service` turns it off.
    pub allow_private: bool,
    /// How long a fetched `robots.txt` verdict is kept before it is fetched
    /// again; `0` means for ever. Seconds.
    ///
    /// A cache that never expires is not only a slow leak in a long-running
    /// crawl: it means a site that changes its `robots.txt`, perhaps to ask
    /// this crawler to stay out of somewhere, is never heard.
    pub robotstxt_cache_secs: u64,
    /// A `robots.txt` `Crawl-delay` longer than this is honoured, as every
    /// one is, and logged as a warning, naming the origin. Seconds.
    ///
    /// The robots middleware hands an origin's `Crawl-delay` to the
    /// downloader's per-host delay, which keeps the longer of it and
    /// [`Settings::download_delay_ms`]. A site asking a minute between pages
    /// is crawled a page a minute; past this, the log says why a crawl is
    /// that slow.
    pub most_crawl_delay_secs: u64,
    /// How many fingerprints the in-memory duplicate filter keeps; `0` means
    /// unlimited. Count.
    ///
    /// **Applies only when [`Settings::run_forever`] is set.** The filter is
    /// what stops a crawl fetching the same URL twice, and it grows by one
    /// entry per distinct URL seen; for a crawl that ends, that is fine, and
    /// bounding it there would be worse than the leak. Forgetting a
    /// fingerprint lets the URL be discovered again from any page linking to
    /// it, fetched again, and its links enqueued again, which evicts more
    /// fingerprints: once the reachable set exceeds the capacity, a finite
    /// crawl never settles.
    ///
    /// A crawl that never ends has no finish to protect, and there the bound
    /// is what stops the set growing until the process dies. Even there,
    /// **set it larger than the number of URLs the crawl can reach**, or it
    /// will spend its time re-fetching instead of idling.
    ///
    /// The persistent scheduler keeps its own set on disk and ignores this.
    pub dupefilter_max_fingerprints: usize,
    /// How long a per-host throttling slot is kept after its last request;
    /// `0` means for ever. Seconds.
    ///
    /// One slot holds a host's concurrency limit and the time of its last
    /// request. A crawl that wanders across many hosts accumulates one per
    /// host ever seen, so a long run leaks slowly. A slot is only dropped
    /// when nothing is using it, and rebuilding one costs nothing but the
    /// politeness delay it had already served.
    pub slot_idle_secs: u64,
    /// Whether non-2xx responses are passed to the spider. When `false` they
    /// are dropped with an `Error::Dropped` after the retry middleware has
    /// had its chance.
    pub httperror_allow_all: bool,
    /// Stop the crawl after this many responses; `0` means unlimited. Count.
    pub close_spider_page_count: u64,
    /// Interval between periodic stats log lines, in seconds. Also the
    /// period of the `Signal::Heartbeat` event.
    pub log_stats_interval_secs: u64,
    /// Capacity of the signal broadcast channel, in messages per subscriber.
    /// A subscriber that falls this far behind misses the oldest signals.
    /// Must be between `1` and `1000000`.
    pub signal_buffer: usize,
    /// Keep running when idle, polling the scheduler for requests enqueued
    /// by the spider's idle hook or by another producer sharing the scheduler.
    ///
    /// Over a persistent scheduler such a crawl stops, with an error, at the
    /// first page whose items its exporters cannot make durable before they
    /// close (`Exporter::flush` answering `Durability::AtClose`, or failing):
    /// it would otherwise keep that page, and every one like it, for a close
    /// it never reaches on its own.
    pub run_forever: bool,
    /// How often an idle engine polls the scheduler, in milliseconds. Only
    /// relevant when `run_forever` is set.
    pub idle_poll_interval_ms: u64,
    /// How long the scheduler may answer nothing before the crawl ends for
    /// it, in seconds. Must be at least `1`.
    ///
    /// Each call to the scheduler still gets `engine::PLUGIN_CALL_LIMIT`,
    /// and one past it is given up on. A store that is slow under load
    /// answers the next call, though, so one call given up on does not end
    /// the crawl: only a scheduler that has answered no call for this long,
    /// counted from the first call given up on since its last answer, does.
    pub scheduler_silence_limit_secs: u64,
    /// How long each exporter's close may take before the engine gives up
    /// on it, which fails the crawl, in seconds. Must be at least `1`.
    ///
    /// The default is `engine::PLUGIN_CALL_LIMIT`, longer than any wait a
    /// built-in exporter makes on its own. An exporter whose close waits on
    /// work with bounds of its own that add up to more is given those
    /// bounds here by whoever builds the crawl: the service's sink writes
    /// its last batches at close, each reading its articles' sentiment and
    /// vectors from a model worker that may take `[models] request_secs`
    /// over each, and under load on the machine that took over a minute.
    pub exporter_close_limit_secs: u64,
    /// Where finished items are exported, as a list of feed URIs; empty means
    /// none from the settings.
    ///
    /// The scheme picks the backend: `stdout:`, `file:///absolute/path.jsonl`,
    /// `gs://bucket/key.jsonl` (the `gcs` cargo feature) and
    /// `nats://host:port/subject` (the `nats` feature). The extension picks
    /// the format (`.jsonl`, `.csv`, `.xml`) and `?format=` overrides it; a
    /// file also takes `?append=true`. A URI carrying a credential is
    /// refused, because credentials are read from the environment by name.
    /// Every entry is checked by `validate`, so a destination this build
    /// cannot serve fails before the crawl. The command line's `--output`
    /// replaces this list.
    pub feeds: Vec<String>,
}

/// When the `random_user_agent` middleware draws a `User-Agent` from
/// [`Settings::user_agents`]: the settings file's `user_agent_rotation`,
/// written in lower case.
///
/// The `schemars` feature derives `JsonSchema` for it, so the service can
/// describe a spider's own rotation as this type rather than as a copy of
/// it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Rotation {
    /// One string per host, drawn the first time the crawl reaches it and
    /// kept for every later request there: a site sees one browser.
    #[default]
    Host,
    /// A fresh draw for every request.
    Request,
    /// One draw for the whole crawl.
    Crawl,
}

/// Refuses a list of rotating user agents ([`Settings::user_agents`]) with an
/// entry that is empty or not a header value: an empty one would send a
/// header that names no client at all.
///
/// The one check of such a list, which `validate`, the `random_user_agent`
/// middleware and the service's spider settings share, each turning the
/// refusal into its own error.
///
/// # Errors
///
/// A [`UserAgentRefusal`] naming the first such entry by its index.
pub fn check_user_agents(agents: &[String]) -> std::result::Result<(), UserAgentRefusal> {
    for (index, agent) in agents.iter().enumerate() {
        if agent.trim().is_empty() {
            return Err(UserAgentRefusal::Empty(index));
        }
        if HeaderValue::from_str(agent).is_err() {
            return Err(UserAgentRefusal::NotAHeaderValue(index));
        }
    }
    Ok(())
}

/// Why [`check_user_agents`] refused a list: an entry's index and what is
/// wrong with it, never the entry, since a user agent can carry a token and
/// this refusal reaches the terminal. Shown as `user_agents[N] is empty`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAgentRefusal {
    /// The entry at this index is empty, or only white space.
    Empty(usize),
    /// The entry at this index is not a header value.
    NotAHeaderValue(usize),
}

impl std::fmt::Display for UserAgentRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty(index) => write!(f, "user_agents[{index}] is empty"),
            Self::NotAHeaderValue(index) => {
                write!(f, "user_agents[{index}] is not a valid header value")
            }
        }
    }
}

impl From<UserAgentRefusal> for Error {
    /// [`Error::Config`], worded as the refusal is shown.
    fn from(refusal: UserAgentRefusal) -> Self {
        Self::Config(refusal.to_string())
    }
}

/// The defaults are written by hand rather than derived because most values
/// are non-zero and `#[derive(Default)]` would give zeros and empty strings.
impl Default for Settings {
    fn default() -> Self {
        Self {
            // Empty means "derive the robots.txt token from `user_agent`",
            // so a caller that changes only the user agent, as `--user-agent`
            // does, changes the identity `robots.txt` is matched against too.
            // Hard-coding a name here would leave the two disagreeing.
            bot_name: String::new(),
            // `env!` reads a compile-time environment variable; Cargo sets
            // `CARGO_PKG_VERSION` from `Cargo.toml`, so the user agent always
            // reports the real crate version.
            user_agent: format!(
                "scratchy/{} (+https://github.com/rangertaha/scratchy)",
                env!("CARGO_PKG_VERSION")
            ),
            user_agents: Vec::new(),
            user_agent_rotation: Rotation::Host,
            crawl_key: String::new(),
            concurrent_requests: 16,
            concurrent_requests_per_domain: 8,
            download_delay_ms: 0,
            download_timeout_secs: 30,
            // 1 GiB, written as a product so the magnitude is readable.
            download_max_bytes: 1024 * 1024 * 1024,
            max_redirects: 10,
            redirect_priority_adjust: 2,
            metarefresh_enabled: true,
            metarefresh_maxdelay_secs: 100,
            cookies_enabled: true,
            referer_enabled: true,
            urllength_limit: 2083,
            strip_query: Vec::new(),
            httpcache_enabled: false,
            httpcache_dir: ".gns-cache".to_owned(),
            httpcache_expiration_secs: 0,
            httpcache_ignore_missing: false,
            httpcache_max_entries: 0,
            retry_enabled: true,
            retry_times: 2,
            retry_http_codes: vec![500, 502, 503, 504, 522, 524, 408, 429],
            retry_priority_adjust: -1,
            depth_limit: DEFAULT_DEPTH_LIMIT,
            robotstxt_obey: true,
            allow_private: true,
            robotstxt_cache_secs: 3600,
            most_crawl_delay_secs: 60,
            dupefilter_max_fingerprints: 1_000_000,
            slot_idle_secs: 300,
            httperror_allow_all: false,
            close_spider_page_count: 0,
            log_stats_interval_secs: 60,
            signal_buffer: 4096,
            run_forever: false,
            idle_poll_interval_ms: 1000,
            scheduler_silence_limit_secs: 300,
            exporter_close_limit_secs: crate::engine::PLUGIN_CALL_LIMIT.as_secs(),
            feeds: Vec::new(),
        }
    }
}

/// The largest concurrency either setting may ask for.
///
/// Each becomes semaphore permits, and a semaphore panics above an enormous
/// internal limit. A crawler with a hundred thousand requests in flight is
/// already beyond anything a network or a polite crawl would do, so the cap
/// is set where a human typo stops being plausible rather than where the
/// data structure gives way.
const MAX_CONCURRENCY: usize = 100_000;

/// The largest signal buffer that may be asked for.
///
/// The broadcast channel allocates its whole buffer up front, roughly thirty
/// bytes a slot, so a mistyped value aborts the process before the first
/// request with a message naming neither the setting nor the file. A million
/// slots is about thirty megabytes and far more than any extension needs.
const MAX_SIGNAL_BUFFER: usize = 1_000_000;

/// The longest any duration setting may be, in seconds: ten years.
///
/// A duration from the settings is added to an `Instant` or handed to a
/// timer, and both panic on a sum past what the clock can hold:
/// `log_stats_interval_secs = 9223372036854775807` made tokio's interval
/// panic on its first late tick. No crawl waits ten years for anything, so
/// the cap is where a typo stops being plausible, well inside every clock.
const MAX_DURATION_SECS: u64 = 10 * 365 * 24 * 60 * 60;

/// Rejects a value outside `[low, high]`, naming the setting and both ends.
fn range(name: &str, value: usize, low: usize, high: usize) -> Result<()> {
    if value < low || value > high {
        return Err(Error::Config(format!(
            "{name} must be between {low} and {high}, not {value}"
        )));
    }
    Ok(())
}

impl Settings {
    /// Parses settings from a TOML document. Missing keys keep their
    /// defaults; unknown keys are an error, so a misspelling cannot pass
    /// silently.
    pub fn from_toml(document: &str) -> Result<Self> {
        // The `: Self` annotation tells `toml::from_str` which type to
        // deserialise into. A parse failure is a `toml::de::Error`, which
        // `?` converts to `Error::Config` via the `From` impl in `error.rs`.
        let settings: Self = toml::from_str(document)?;
        // Parsing only checks shape; semantic checks live in `validate` so
        // they also apply to settings built in code.
        settings.validate()?;
        Ok(settings)
    }

    /// Reads and parses a TOML settings file.
    ///
    /// `impl AsRef<Path>` accepts `&str`, `String`, `Path`, and `PathBuf`,
    /// the same flexibility the standard library's file functions offer.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        // A missing or unreadable file surfaces as `Error::Io` through `?`.
        let document = std::fs::read_to_string(path)?;
        Self::from_toml(&document)
    }

    /// Checks that the configuration is internally consistent.
    ///
    /// Zero concurrency would leave the engine with no workers, a zero
    /// timeout would fail every download instantly, and a zero signal
    /// buffer is rejected by tokio; each of these is reported up front with
    /// a message naming the offending key.
    ///
    /// # Errors
    ///
    /// An [`Error::Config`] whose message **begins with the key it refuses**
    /// (`feeds[N]` for a feed entry, named by its index), so a program that
    /// merges settings from several sources and validates the result once can
    /// say which source set the value. `gns` does that, naming the flag or the
    /// settings file.
    pub fn validate(&self) -> Result<()> {
        // Both ends of every bound, because only the low end was checked and
        // the high end is where the interesting failures live: a value that
        // passes here goes straight into a structure that panics or tries to
        // allocate, and the crawl then fails in a way that names neither the
        // setting nor the file it came from.
        range(
            "concurrent_requests",
            self.concurrent_requests,
            1,
            MAX_CONCURRENCY,
        )?;
        range(
            "concurrent_requests_per_domain",
            self.concurrent_requests_per_domain,
            1,
            MAX_CONCURRENCY,
        )?;
        range("signal_buffer", self.signal_buffer, 1, MAX_SIGNAL_BUFFER)?;
        // Every duration setting, by its unit. `validate_bounds_every_duration`
        // walks the keys ending in `_secs` or `_ms` and fails on one missing
        // here.
        for (name, secs) in [
            ("download_delay_ms", self.download_delay_ms / 1000),
            ("download_timeout_secs", self.download_timeout_secs),
            ("metarefresh_maxdelay_secs", self.metarefresh_maxdelay_secs),
            ("httpcache_expiration_secs", self.httpcache_expiration_secs),
            ("robotstxt_cache_secs", self.robotstxt_cache_secs),
            ("most_crawl_delay_secs", self.most_crawl_delay_secs),
            ("slot_idle_secs", self.slot_idle_secs),
            ("log_stats_interval_secs", self.log_stats_interval_secs),
            ("idle_poll_interval_ms", self.idle_poll_interval_ms / 1000),
            (
                "scheduler_silence_limit_secs",
                self.scheduler_silence_limit_secs,
            ),
            ("exporter_close_limit_secs", self.exporter_close_limit_secs),
        ] {
            if secs > MAX_DURATION_SECS {
                return Err(Error::Config(format!(
                    "{name} must be at most {MAX_DURATION_SECS} seconds"
                )));
            }
        }
        if self.download_timeout_secs == 0 {
            return Err(Error::Config(
                "download_timeout_secs must be at least 1".into(),
            ));
        }
        if self.scheduler_silence_limit_secs == 0 {
            return Err(Error::Config(
                "scheduler_silence_limit_secs must be at least 1".into(),
            ));
        }
        if self.exporter_close_limit_secs == 0 {
            return Err(Error::Config(
                "exporter_close_limit_secs must be at least 1".into(),
            ));
        }
        // Checked here rather than left to the middleware: a configuration
        // that cannot run should be refused where the settings are read,
        // naming the setting, not two layers down with a message about a
        // header value.
        // The value is not quoted: a user agent can carry a token, and this
        // refusal reaches the terminal.
        if HeaderValue::from_str(&self.user_agent).is_err() {
            return Err(Error::Config(
                "user_agent is not a valid header value".into(),
            ));
        }
        check_user_agents(&self.user_agents)?;
        // Each feed must parse, so a malformed entry or one carrying a
        // credential is refused wherever the settings are read, before
        // anything could print the credential. The entry is
        // named by its index, never quoted: a refused entry may be refused
        // precisely because it holds a credential.
        //
        // Whether this build can serve the destination is deliberately not
        // asked here. Settings are read before anything says which feeds the
        // crawl will use, and `gns crawl start --output` replaces every entry: a
        // `gs:` entry refused here stopped `--config cfg.toml --output
        // items.jsonl` in a build without `gcs`, though no bucket was to be
        // opened. The feeds a crawl does use are held to `Feed::for_crawl`,
        // the one place that rule lives, when the crawl is checked or built.
        for (index, uri) in self.feeds.iter().enumerate() {
            Feed::parse(uri).map_err(|err| Self::feed_entry_error(index, err))?;
        }
        Ok(())
    }

    /// A refusal of the `feeds` entry at `index`, named by its index and
    /// never quoted: an entry may be refused precisely because it holds a
    /// credential.
    pub(crate) fn feed_entry_error(index: usize, err: Error) -> Error {
        let reason = match err {
            Error::Config(message) => message,
            other => other.to_string(),
        };
        Error::Config(format!("feeds[{index}]: {reason}"))
    }

    /// The token matched against `User-agent` groups in `robots.txt`:
    /// [`Settings::bot_name`] when set, otherwise the product token of
    /// [`Settings::user_agent`], everything before the first `/`, space, or
    /// `(`, for example `crawl` for `crawl/0.1.0 (+https://…)`.
    ///
    /// Returns `&str` borrowed from `self`, so no allocation happens on this
    /// hot path (it runs for every request when `robotstxt_obey` is on).
    #[must_use]
    pub fn robots_agent(&self) -> &str {
        let bot_name = self.bot_name.trim();
        if !bot_name.is_empty() {
            return bot_name;
        }
        let agent = self.user_agent.trim();
        // `find` with a closure locates the first byte index of a character
        // matching the predicate. `unwrap_or(agent.len())` covers the case
        // where no separator exists, making the whole string the token.
        let end = agent
            .find(|c: char| c == '/' || c == '(' || c.is_whitespace())
            .unwrap_or(agent.len());
        // Slicing `[..end]` is safe because `find` returns a char boundary.
        let token = agent[..end].trim();
        // A user agent that starts with a separator (unusual but possible)
        // would give an empty token; fall back to the full string then.
        if token.is_empty() { agent } else { token }
    }

    /// The per-domain download delay as a [`Duration`].
    #[must_use]
    pub fn download_delay(&self) -> Duration {
        Duration::from_millis(self.download_delay_ms)
    }

    /// The download timeout as a [`Duration`].
    #[must_use]
    pub fn download_timeout(&self) -> Duration {
        Duration::from_secs(self.download_timeout_secs)
    }

    /// The HTTP cache expiration as a [`Duration`], `None` for never.
    #[must_use]
    pub fn httpcache_expiration(&self) -> Option<Duration> {
        // `bool::then` returns `Some(closure result)` when the bool is
        // `true` and `None` otherwise, a compact way to map `0` to `None`.
        (self.httpcache_expiration_secs > 0)
            .then(|| Duration::from_secs(self.httpcache_expiration_secs))
    }

    /// The idle polling interval as a [`Duration`].
    ///
    /// Clamped to at least 10 ms so a misconfigured `0` cannot turn the idle
    /// loop into a busy spin that burns a CPU core.
    #[must_use]
    pub fn idle_poll_interval(&self) -> Duration {
        Duration::from_millis(self.idle_poll_interval_ms.max(10))
    }

    /// How long the scheduler may answer nothing before the crawl ends for
    /// it, as a [`Duration`]; see [`Settings::scheduler_silence_limit_secs`].
    #[must_use]
    pub fn scheduler_silence_limit(&self) -> Duration {
        Duration::from_secs(self.scheduler_silence_limit_secs)
    }

    /// How long each exporter's close may take, as a [`Duration`]; see
    /// [`Settings::exporter_close_limit_secs`].
    #[must_use]
    pub fn exporter_close_limit(&self) -> Duration {
        Duration::from_secs(self.exporter_close_limit_secs)
    }

    /// The stats logging interval as a [`Duration`].
    ///
    /// Clamped to at least one second for the same reason as
    /// `idle_poll_interval`.
    #[must_use]
    pub fn log_stats_interval(&self) -> Duration {
        Duration::from_secs(self.log_stats_interval_secs.max(1))
    }

    /// How long a `robots.txt` verdict is cached, or `None` for for ever.
    #[must_use]
    pub fn robots_cache_lifetime(&self) -> Option<Duration> {
        (self.robotstxt_cache_secs > 0).then(|| Duration::from_secs(self.robotstxt_cache_secs))
    }

    /// The `Crawl-delay` past which one is logged as a warning.
    #[must_use]
    pub fn most_crawl_delay(&self) -> Duration {
        Duration::from_secs(self.most_crawl_delay_secs)
    }

    /// How long an unused per-host slot is kept, or `None` for for ever.
    #[must_use]
    pub fn slot_lifetime(&self) -> Option<Duration> {
        (self.slot_idle_secs > 0).then(|| Duration::from_secs(self.slot_idle_secs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The message of a refusal by `validate`, which must be `Error::Config`.
    fn config_message(err: Error) -> String {
        match err {
            Error::Config(message) => message,
            other => panic!("validate must refuse with Error::Config, not {other:?}"),
        }
    }

    /// Proves both ends of every bound are checked, and that a setting which
    /// cannot work is refused by name, at the start of the message.
    ///
    /// Only the low end used to be checked, and the high end is where the
    /// interesting failures are: a concurrency above the semaphore's internal
    /// limit panicked every download while the crawl still reported success
    /// and exited zero, and a mistyped signal buffer aborted the process
    /// trying to allocate its channel. Both named neither the setting nor the
    /// file it came from. The key comes first because `gns` reads it there to
    /// say whether a flag or the settings file set the value.
    #[test]
    fn validate_rejects_both_ends_of_every_bound() {
        let bad = [
            (
                "concurrent_requests",
                Settings {
                    concurrent_requests: 0,
                    ..Settings::default()
                },
            ),
            (
                "concurrent_requests",
                Settings {
                    concurrent_requests: usize::MAX,
                    ..Settings::default()
                },
            ),
            (
                "concurrent_requests_per_domain",
                Settings {
                    concurrent_requests_per_domain: 0,
                    ..Settings::default()
                },
            ),
            (
                "concurrent_requests_per_domain",
                Settings {
                    concurrent_requests_per_domain: usize::MAX,
                    ..Settings::default()
                },
            ),
            (
                "signal_buffer",
                Settings {
                    signal_buffer: 0,
                    ..Settings::default()
                },
            ),
            (
                "signal_buffer",
                Settings {
                    signal_buffer: usize::MAX,
                    ..Settings::default()
                },
            ),
            (
                "download_timeout_secs",
                Settings {
                    download_timeout_secs: 0,
                    ..Settings::default()
                },
            ),
            (
                "scheduler_silence_limit_secs",
                Settings {
                    scheduler_silence_limit_secs: 0,
                    ..Settings::default()
                },
            ),
            (
                "exporter_close_limit_secs",
                Settings {
                    exporter_close_limit_secs: 0,
                    ..Settings::default()
                },
            ),
        ];
        for (name, settings) in bad {
            let Err(err) = settings.validate() else {
                panic!("{name} must be refused at this value");
            };
            let message = config_message(err);
            assert!(
                message.starts_with(&format!("{name} ")),
                "the message must begin with the setting: {message}"
            );
        }
        assert!(Settings::default().validate().is_ok());
    }

    /// Proves every duration setting is bounded: each key ending in `_secs`
    /// or `_ms`, found in the settings' own TOML so a new one cannot be left
    /// out, is refused at the largest value TOML holds, naming the key.
    #[test]
    fn validate_bounds_every_duration() -> Result<()> {
        let keys: Vec<String> = toml::Value::try_from(Settings::default())
            .map_err(|err| Error::Config(err.to_string()))?
            .as_table()
            .map(|table| {
                table
                    .keys()
                    .filter(|key| key.ends_with("_secs") || key.ends_with("_ms"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            keys.len() >= 8,
            "the walk must find the durations: {keys:?}"
        );
        for key in keys {
            // `from_toml` validates what it reads.
            let Err(err) = Settings::from_toml(&format!("{key} = {}", i64::MAX)) else {
                panic!("{key} must be refused at {}", i64::MAX);
            };
            let message = config_message(err);
            assert!(
                message.starts_with(&format!("{key} ")),
                "the message must begin with the setting: {message}"
            );
        }
        Ok(())
    }

    /// Proves a user agent that cannot be a header is refused here rather
    /// than two layers down.
    ///
    /// Settings are refused where they are read, not where they are used. A
    /// multi-line user agent, which is what a copy-paste produces, validated
    /// as fine and then failed the crawl with a message about a header value,
    /// naming neither the setting nor the file.
    /// The refusal names the setting and never quotes its value, which can
    /// carry a token.
    #[test]
    fn validate_refuses_a_user_agent_that_is_not_a_header_value() {
        let token = "token-generated-for-this-test";
        let settings = Settings {
            user_agent: format!("Bad\nAgent/1 {token}"),
            ..Settings::default()
        };
        let Err(err) = settings.validate() else {
            panic!("a multi-line user agent must be refused");
        };
        let message = config_message(err);
        assert!(
            !message.contains(token),
            "the refusal quotes the user agent it refused"
        );
        assert!(
            message.starts_with("user_agent "),
            "the message must begin with the setting: {message}"
        );
    }

    /// Proves a rotating user agent that is empty or cannot be a header is
    /// refused by its index, its value never quoted.
    #[test]
    fn validate_refuses_an_empty_or_bad_rotating_user_agent() {
        let token = "token-generated-for-this-test";
        for (agents, reason) in [
            (vec!["Agent/1".to_owned(), "  ".to_owned()], "is empty"),
            (
                vec!["Agent/1".to_owned(), format!("Bad\nAgent/1 {token}")],
                "is not a valid header value",
            ),
        ] {
            let settings = Settings {
                user_agents: agents,
                ..Settings::default()
            };
            let Err(err) = settings.validate() else {
                panic!("user_agents[1] must be refused: {reason}");
            };
            let message = config_message(err);
            assert_eq!(message, format!("user_agents[1] {reason}"));
            assert!(!message.contains(token));
        }
    }

    /// Proves the rotation is written in lower case, `host` by default.
    #[test]
    fn the_rotation_reads_in_lower_case() -> Result<()> {
        assert_eq!(Settings::default().user_agent_rotation, Rotation::Host);
        let settings = Settings::from_toml("user_agent_rotation = \"request\"")?;
        assert_eq!(settings.user_agent_rotation, Rotation::Request);
        assert!(Settings::from_toml("user_agent_rotation = \"Host\"").is_err());
        Ok(())
    }

    /// Proves that the hand-written defaults pass `validate`, so a user who
    /// never touches settings gets a working crawl.
    #[test]
    fn defaults_are_valid() {
        assert!(Settings::default().validate().is_ok());
    }

    /// Proves the `#[serde(default)]` behaviour: keys present in the TOML are
    /// applied and every other field keeps its default.
    #[test]
    fn toml_overrides_only_given_keys() -> Result<()> {
        let settings = Settings::from_toml("concurrent_requests = 4\ndepth_limit = 3\n")?;
        assert_eq!(settings.concurrent_requests, 4);
        assert_eq!(settings.depth_limit, 3);
        assert_eq!(settings.retry_times, Settings::default().retry_times);
        Ok(())
    }

    /// Proves the precedence and parsing rules of `robots_agent`: an
    /// explicit `bot_name` wins, otherwise the product token is cut at the
    /// first `/`, `(`, or space, and a bare name is returned whole.
    /// Proves that changing only the user agent also changes the token
    /// matched against `robots.txt`. The two used to disagree: `bot_name`
    /// defaulted to a fixed name, so a crawler could advertise `NewsBot` on
    /// the wire while still matching the `*` group, and would then ignore a
    /// rule written specifically for it.
    #[test]
    fn the_robots_token_follows_the_user_agent() {
        let settings = Settings {
            user_agent: "NewsBot/1.0 (+https://news.example)".into(),
            ..Settings::default()
        };
        assert_eq!(settings.robots_agent(), "NewsBot");
    }

    #[test]
    fn robots_agent_is_the_product_token() {
        let mut settings = Settings::default();
        assert_eq!(settings.robots_agent(), "scratchy");
        settings.bot_name = "newsbot".into();
        assert_eq!(settings.robots_agent(), "newsbot", "bot_name wins");
        settings.bot_name = String::new();
        settings.user_agent = "Mozilla/5.0 (compatible; NewsBot/2.1)".into();
        assert_eq!(settings.robots_agent(), "Mozilla");
        settings.user_agent = "newsbot".into();
        assert_eq!(settings.robots_agent(), "newsbot");
    }

    /// Proves every feed entry is checked by `validate`, named by its index,
    /// and never quoted back.
    ///
    /// Left to the crawl, a bad destination fails after the settings have
    /// been reported fine; quoted back, one refused for holding a credential
    /// would put that credential in the error.
    #[test]
    fn feeds_are_validated_by_index_without_being_quoted() {
        let secret = crate::export::creds::generated_secret();
        let settings = Settings {
            feeds: vec![
                "stdout:".to_owned(),
                format!("nats://crawler:{secret}@nats.internal/items"),
            ],
            ..Settings::default()
        };
        let Err(err) = settings.validate() else {
            panic!("a feed carrying a credential must be refused by validate");
        };
        let message = config_message(err);
        assert!(
            message.starts_with("feeds[1]: ") && message.contains("credential"),
            "the entry must be named by its index, first, with the reason: {message}"
        );
        assert!(
            !message.contains(&secret),
            "and the entry must not be quoted: {message}"
        );
        assert!(
            Settings {
                feeds: vec!["file:///tmp/items.csv".to_owned()],
                ..Settings::default()
            }
            .validate()
            .is_ok()
        );
    }

    /// Proves `validate` does not ask whether this build can serve a feed:
    /// the crawl that uses the feed does, when it is checked or built.
    ///
    /// Settings are read before anything says which feeds a crawl will use,
    /// and `gns crawl start --output` replaces them all: `validate` refusing a `gs:`
    /// entry in a build without `gcs` stopped a crawl that would never have
    /// opened the bucket.
    #[cfg(not(feature = "gcs"))]
    #[test]
    fn validate_does_not_ask_whether_this_build_serves_a_feed() {
        let settings = Settings {
            feeds: vec![
                "stdout:".to_owned(),
                "gs://crawl-bucket/items.jsonl".to_owned(),
            ],
            ..Settings::default()
        };
        if let Err(err) = settings.validate() {
            panic!(
                "validate must not refuse a feed for a feature the crawl may never need, since \
                 `--output` replaces the feeds: {err}"
            );
        }
    }

    /// Proves every setting appears in the annotated defaults file and in the
    /// reference table of the settings page.
    ///
    /// Both are written by hand, and nothing else tied them to the struct: a
    /// new key could ship with neither, which is how three keys came to be
    /// missing from the reference table before this test existed.
    #[test]
    fn every_setting_is_in_the_example_file_and_the_reference() -> Result<()> {
        const EXAMPLE: &str = DEFAULT_TOML;
        const REFERENCE: &str = include_str!("../../docs/crawler/settings.rst");
        let table: toml::Table = toml::to_string(&Settings::default())
            .map_err(|err| Error::Config(err.to_string()))?
            .parse()?;
        let mut missing = Vec::new();
        for key in table.keys() {
            let in_example = EXAMPLE.lines().any(|line| {
                line.trim_start_matches('#')
                    .trim_start()
                    .starts_with(&format!("{key} ="))
            });
            if !in_example {
                missing.push(format!("{key} (crawl/config/settings.default.toml)"));
            }
            if !REFERENCE.contains(&format!("``{key}``")) {
                missing.push(format!("{key} (docs/crawler/settings.rst)"));
            }
        }
        assert!(
            missing.is_empty(),
            "these settings are missing from their documentation: {missing:?}"
        );
        Ok(())
    }

    /// Proves [`DEFAULT_TOML`] sets nothing as it stands, and is exactly
    /// [`Settings::default`] with every key uncommented.
    ///
    /// It is written into every new service config, so a key it set would
    /// pin that value for good, and a key shown at a value other than its
    /// default would tell a reader something false: uncommenting a line must
    /// change nothing. `user_agent` is compared as the build writes it, since
    /// its default carries this crate's version.
    #[test]
    fn the_defaults_file_is_every_default_commented_out() -> Result<()> {
        let as_is: toml::Table = DEFAULT_TOML.parse()?;
        assert!(
            as_is.is_empty(),
            "the defaults file sets {:?}; every key must be commented out",
            as_is.keys().collect::<Vec<_>>()
        );
        let uncommented: String = DEFAULT_TOML
            .lines()
            .map(|line| {
                let key = line.strip_prefix('#').unwrap_or_default();
                if key.split_once(" =").is_some_and(|(name, _)| {
                    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                }) {
                    key
                } else {
                    ""
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let stated: toml::Table = uncommented.parse()?;
        let default: toml::Table = toml::to_string(&Settings::default())
            .map_err(|err| Error::Config(err.to_string()))?
            .parse()?;
        assert_eq!(
            stated, default,
            "the defaults file, uncommented, must be Settings::default() exactly"
        );
        Ok(())
    }

    /// Proves that `deny_unknown_fields` catches a typo (`depth_limt`) and
    /// reports it as a configuration error.
    #[test]
    fn rejects_unknown_keys() {
        assert!(matches!(
            Settings::from_toml("depth_limt = 3"),
            Err(Error::Config(_))
        ));
    }

    /// Proves that `from_toml` runs `validate`, so a value that parses but is
    /// semantically invalid is still rejected.
    #[test]
    fn rejects_zero_concurrency() {
        assert!(matches!(
            Settings::from_toml("concurrent_requests = 0"),
            Err(Error::Config(_))
        ));
    }
}
