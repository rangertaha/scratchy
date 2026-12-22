//! Assembling a crawl: the [`CrawlerBuilder`] wires components together,
//! the [`Crawler`] runs the engine, and the [`CrawlReport`] summarises the
//! result.
//!
//! This module sits between user code and the engine. A user starts with
//! `Crawler::builder(spider)`, optionally swaps or appends components, then
//! calls `build()` to validate settings and produce a `Crawler`. Calling
//! `run()` on that hands the assembled `CrawlContext` to `engine::run_for`,
//! which is where the actual loop lives (see `engine.rs`).
//!
//! `CrawlContext` is the single struct that every part of the engine shares:
//! the spider, the settings, the scheduler, the downloader, the middleware
//! chains, the pipelines, the exporters, the extensions, the stats collector,
//! the signal bus and the cancellation token. It is wrapped in an `Arc` so that each worker
//! task can hold a cheap handle to it without copying anything.
//!
//! The builder follows the "consuming builder" pattern: every setter takes
//! `self` by value and returns it, which allows chaining and makes it a
//! compile error to keep using a builder after `build()` moved it.
//!
//! Read `spider.rs` first to see what the user supplies, then `engine.rs` to
//! see how the context built here is consumed.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::downloader::{Downloader, HttpDownloader};
use crate::engine;
use crate::error::Result;
use crate::export::uri::{Entry, refuse_shared_destinations};
use crate::export::{Exporter, ExporterSet, Feed};
use crate::extension::{Extension, LogStats};
use crate::middleware::{
    CookiesMiddleware, DepthMiddleware, DownloadTimeoutMiddleware, DownloaderMiddleware,
    DownloaderMiddlewareChain, HttpCacheMiddleware, HttpErrorMiddleware, MetaRefreshMiddleware,
    OffsiteMiddleware, RandomUserAgentMiddleware, RedirectMiddleware, RefererMiddleware,
    RetryMiddleware, RobotsTxtMiddleware, SignInMiddleware, SignIns, SpiderMiddleware,
    SpiderMiddlewareChain, UrlLengthMiddleware, UserAgentMiddleware,
};
use crate::pipeline::{ItemPipeline, PipelineChain};
use crate::scheduler::{MemoryScheduler, Scheduler};
use crate::settings::Settings;
use crate::signals::SignalBus;
use crate::spider::Spider;

// `pub use` both brings the type into scope for this file and keeps the old
// path `scratchy::crawler::CrawlContext` working for callers. The definition
// now lives in `context.rs`, below both this module and the engine, so the
// engine no longer has to import from the layer that calls it.
pub use crate::context::CrawlContext;
// `CrawlReport` is produced by the engine, so it is defined there; this
// re-export keeps the familiar `scratchy::crawler::CrawlReport` path.
pub use crate::engine::CrawlReport;
use crate::stats::Stats;

/// Builds a [`Crawler`] from a spider and optional components.
///
/// <!-- checked-by: default_middleware_lists_match_the_builder -->
/// Default components mirror Scrapy's: the `robots.txt`, sign-in, download
/// timeout, user agent, random user agent, retry, meta refresh, redirect,
/// cookies and, when enabled, HTTP cache downloader middlewares; the HTTP
/// error, offsite, referer, URL length and depth spider middlewares; and
/// the [`LogStats`] extension. Sign-in is installed in every crawl,
/// `without_defaults` included. User components are appended after the
/// defaults.
///
/// The builder is consumed by `build()`. Until then it owns every component
/// the user has added; `build()` moves them into the `CrawlContext`.
pub struct CrawlerBuilder {
    /// The spider to run. Boxed into an `Arc<dyn Spider>` immediately in
    /// `new` so the builder does not need a generic parameter.
    spider: Arc<dyn Spider>,
    /// Settings to validate and freeze at `build()` time.
    settings: Settings,
    /// A user-supplied scheduler, or `None` to use `MemoryScheduler`.
    scheduler: Option<Arc<dyn Scheduler>>,
    /// A user-supplied downloader, or `None` to build an `HttpDownloader`.
    downloader: Option<Arc<dyn Downloader>>,
    /// Downloader middlewares added by the user, in insertion order.
    downloader_middlewares: Vec<Arc<dyn DownloaderMiddleware>>,
    /// Spider middlewares added by the user, in insertion order.
    spider_middlewares: Vec<Arc<dyn SpiderMiddleware>>,
    /// Item pipelines added by the user, in insertion order.
    pipelines: Vec<Arc<dyn ItemPipeline>>,
    /// Exporters added by the user. The order is only used for opening and
    /// closing them; items reach all of them at once.
    exporters: Vec<Arc<dyn Exporter>>,
    /// Destinations added with `feed`, built into exporters at `build()`.
    feeds: Vec<Feed>,
    /// Extensions added by the user, in insertion order.
    extensions: Vec<Arc<dyn Extension>>,
    /// Whether to install the Scrapy-like default middlewares and extensions
    /// in front of the user's. `true` unless `without_defaults` was called.
    defaults: bool,
}

impl CrawlerBuilder {
    /// Starts a builder for `spider` with default settings.
    ///
    /// `impl Spider` in argument position means "any concrete type that
    /// implements `Spider`"; the caller passes their struct by value and the
    /// builder takes ownership of it. It is wrapped in an `Arc` here because
    /// the engine will later share it between worker tasks.
    pub fn new(spider: impl Spider) -> Self {
        Self {
            // `Arc::new(spider)` coerces from `Arc<ConcreteSpider>` to
            // `Arc<dyn Spider>` because the field type asks for the trait
            // object; the concrete type is forgotten from here on.
            spider: Arc::new(spider),
            settings: Settings::default(),
            scheduler: None,
            downloader: None,
            downloader_middlewares: Vec::new(),
            spider_middlewares: Vec::new(),
            pipelines: Vec::new(),
            exporters: Vec::new(),
            feeds: Vec::new(),
            extensions: Vec::new(),
            defaults: true,
        }
    }

    /// Replaces the settings.
    ///
    /// Like every setter on this builder, it takes `mut self` by value and
    /// returns `Self`, so calls chain: `builder.settings(s).pipeline(p)`.
    /// `#[must_use]` makes the compiler warn if the returned builder is
    /// dropped, because that would silently discard the change.
    #[must_use]
    pub fn settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// Uses a custom scheduler instead of the in-memory one.
    ///
    /// Takes an `Arc` rather than a value so the caller can keep a handle to
    /// the scheduler, for example to inspect a persistent queue afterwards.
    #[must_use]
    pub fn scheduler(mut self, scheduler: Arc<dyn Scheduler>) -> Self {
        self.scheduler = Some(scheduler);
        self
    }

    /// Uses a custom downloader instead of [`HttpDownloader`].
    #[must_use]
    pub fn downloader(mut self, downloader: Arc<dyn Downloader>) -> Self {
        self.downloader = Some(downloader);
        self
    }

    /// Appends a downloader middleware.
    ///
    /// The `'static` bound means the middleware may not borrow anything with
    /// a shorter lifetime, because it will live inside an `Arc` shared with
    /// tasks that outlive the caller's stack frame.
    #[must_use]
    pub fn downloader_middleware(
        mut self,
        middleware: impl DownloaderMiddleware + 'static,
    ) -> Self {
        self.downloader_middlewares.push(Arc::new(middleware));
        self
    }

    /// Appends a spider middleware.
    #[must_use]
    pub fn spider_middleware(mut self, middleware: impl SpiderMiddleware + 'static) -> Self {
        self.spider_middlewares.push(Arc::new(middleware));
        self
    }

    /// Appends an item pipeline.
    #[must_use]
    pub fn pipeline(mut self, pipeline: impl ItemPipeline + 'static) -> Self {
        self.pipelines.push(Arc::new(pipeline));
        self
    }

    /// Adds an exporter.
    ///
    /// Exporters are not a chain: every one added here receives every item
    /// the pipelines let through, concurrently, and the engine waits for all
    /// of them before the item counts as scraped. Add two and the crawl
    /// writes both, with no ordering between them and no way for one to hide
    /// an item from the other.
    ///
    /// ```no_run
    /// use scratchy::prelude::*;
    /// use scratchy::spiders::LinkSpider;
    ///
    /// let crawler = Crawler::builder(LinkSpider::new(&["https://example.com/"])?)
    ///     .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
    ///     .exporter(FeedExporter::file(CsvFormat::new(), "items.csv"))
    ///     .build()?;
    /// # Ok::<(), scratchy::Error>(())
    /// ```
    #[must_use]
    pub fn exporter(mut self, exporter: impl Exporter + 'static) -> Self {
        self.exporters.push(Arc::new(exporter));
        self
    }

    /// Adds a destination described by a [`Feed`].
    ///
    /// The same thing a `feeds` entry in the settings does, for code that has
    /// already parsed a destination; the command line's `--output` is one.
    /// The exporter is built in [`CrawlerBuilder::build`], but a destination
    /// this build cannot serve is refused by [`CrawlerBuilder::check`] as
    /// well, exactly as a `feeds` entry is, alongside every other
    /// configuration error, rather than being dropped.
    #[must_use]
    pub fn feed(mut self, feed: Feed) -> Self {
        self.feeds.push(feed);
        self
    }

    /// Appends an extension.
    #[must_use]
    pub fn extension(mut self, extension: impl Extension + 'static) -> Self {
        self.extensions.push(Arc::new(extension));
        self
    }

    /// Skips the default middlewares and extensions.
    ///
    /// Useful in tests or when a user wants full control over the chain;
    /// without the defaults nothing obeys `robots.txt`, retries, or follows
    /// redirects unless the user adds those middlewares back.
    ///
    /// `SignInMiddleware` stays, first in the chain: the engine takes the
    /// user name and password out of every request URL in every crawl, a
    /// start URL's into the sign-in for its origin, and that middleware is
    /// what sends the sign-in on. With nothing to sign in to it changes no
    /// request.
    #[must_use]
    pub fn without_defaults(mut self) -> Self {
        self.defaults = false;
        self
    }

    /// The downloader middlewares Scrapy would install after `robotstxt`, in
    /// Scrapy's order.
    ///
    /// Order matters: requests pass through the list front to back and
    /// responses back to front, so the cache middleware (last) can answer a
    /// request before any of the earlier ones see a response.
    ///
    /// `robotstxt`, the outermost default, is not in this list. It is built
    /// in `build` once every middleware that comes after it is known, because
    /// those are what its own fetch has to pass through, and
    /// `RobotsTxtMiddleware::new` takes them as its first argument. Nor is
    /// `SignInMiddleware`, which `build` puts between `robotstxt` and these.
    ///
    /// Takes `&Arc<Stats>` (a reference to the `Arc`) rather than the `Arc`
    /// itself so the caller keeps its handle; each middleware that needs one
    /// gets its own `Arc::clone`.
    fn default_downloader_middlewares(
        settings: &Settings,
        stats: &Arc<Stats>,
    ) -> Result<Vec<Arc<dyn DownloaderMiddleware>>> {
        // The explicit type annotation is needed so that `push(Arc::new(..))`
        // coerces each concrete middleware into the trait object; without it
        // the first push would fix the element type to that concrete struct.
        let mut middlewares: Vec<Arc<dyn DownloaderMiddleware>> = Vec::new();
        middlewares.push(Arc::new(DownloadTimeoutMiddleware::new(
            settings.download_timeout_secs,
        )));
        // `?` unwraps the `Result`, returning the error to the caller early
        // if the user agent string is not a valid header value.
        middlewares.push(Arc::new(UserAgentMiddleware::new(&settings.user_agent)?));
        // Right after `user_agent`, whose header it replaces with one drawn
        // from `user_agents`; inert while that list is empty.
        middlewares.push(Arc::new(RandomUserAgentMiddleware::new(
            &settings.user_agents,
            settings.user_agent_rotation,
            Some(settings.crawl_key.trim()).filter(|key| !key.is_empty()),
        )?));
        if settings.retry_enabled {
            middlewares.push(Arc::new(RetryMiddleware::new(
                settings.retry_times,
                &settings.retry_http_codes,
                settings.retry_priority_adjust,
                Arc::clone(stats),
            )));
        }
        // Meta refresh is a form of redirect, so it shares the redirect cap;
        // a cap of zero disables both.
        if settings.metarefresh_enabled && settings.max_redirects > 0 {
            middlewares.push(Arc::new(
                MetaRefreshMiddleware::new(
                    settings.metarefresh_maxdelay_secs,
                    settings.max_redirects,
                    Arc::clone(stats),
                )
                .with_priority_adjust(settings.redirect_priority_adjust)
                .with_strip_query(settings.strip_query.clone()),
            ));
        }
        if settings.max_redirects > 0 {
            middlewares.push(Arc::new(
                RedirectMiddleware::new(settings.max_redirects, Arc::clone(stats))
                    .with_priority_adjust(settings.redirect_priority_adjust)
                    .with_strip_query(settings.strip_query.clone()),
            ));
        }
        if settings.cookies_enabled {
            middlewares.push(Arc::new(CookiesMiddleware::new(Arc::clone(stats))));
        }
        if settings.httpcache_enabled {
            middlewares.push(Arc::new(
                HttpCacheMiddleware::new(
                    &settings.httpcache_dir,
                    settings.httpcache_expiration(),
                    Arc::clone(stats),
                )
                .ignore_missing(settings.httpcache_ignore_missing)
                .max_entries(settings.httpcache_max_entries),
            ));
        }
        Ok(middlewares)
    }

    /// The spider middlewares Scrapy would install, in Scrapy's order.
    ///
    /// <!-- checked-by: default_middleware_lists_match_the_builder -->
    /// These filter responses on the way into the spider (HTTP error) and
    /// requests on the way out (offsite, referer, URL length, depth).
    fn default_spider_middlewares(
        settings: &Settings,
        stats: &Arc<Stats>,
    ) -> Vec<Arc<dyn SpiderMiddleware>> {
        let mut middlewares: Vec<Arc<dyn SpiderMiddleware>> = Vec::new();
        middlewares.push(Arc::new(HttpErrorMiddleware::new(
            settings.httperror_allow_all,
            Arc::clone(stats),
        )));
        middlewares.push(Arc::new(OffsiteMiddleware::new(Arc::clone(stats))));
        if settings.referer_enabled {
            middlewares.push(Arc::new(RefererMiddleware::new()));
        }
        middlewares.push(Arc::new(UrlLengthMiddleware::new(
            settings.urllength_limit,
            Arc::clone(stats),
        )));
        middlewares.push(Arc::new(DepthMiddleware::new(
            settings.depth_limit,
            Arc::clone(stats),
        )));
        middlewares
    }

    /// Refuses what [`CrawlerBuilder::build`] would refuse about the feeds and
    /// the settings, without building anything.
    ///
    /// For a program that must say no before it acquires something `build`
    /// needs: `gns crawl start --db` would otherwise create a database directory
    /// for a crawl it then refuses.
    ///
    /// # Why `resuming` is still an argument
    ///
    /// `build` asks the scheduler whether it is
    /// [persistent](Scheduler::persistent). A program calling this has often
    /// not made its scheduler yet, because making it is the very thing it
    /// wants to avoid for a refused crawl: `gns crawl start --db` would create the
    /// database directory by opening its `SqliteScheduler`. So `resuming`
    /// carries the answer the scheduler will give once it is supplied.
    ///
    /// A scheduler already supplied is asked too, and the crawl is checked
    /// as resuming if either says so. That way this check never passes a
    /// feed `build` then refuses, and `false` is the right argument for a
    /// program that has handed its scheduler over already.
    ///
    /// # Errors
    ///
    /// A feed that does not parse, cannot serve a crawl that resumes, or
    /// needs a feature this build lacks; two feeds writing to one
    /// destination; and anything [`Settings::validate`] refuses.
    pub fn check(&self, resuming: bool) -> Result<()> {
        Self::resolve_feeds(
            &self.settings,
            self.feeds.clone(),
            resuming || self.may_resume(),
        )?;
        self.settings.validate()
    }

    /// Whether this crawl may be picking up where an earlier run stopped:
    /// whether the scheduler it was given says it is persistent.
    ///
    /// # Why the scheduler is asked, and not guessed about
    ///
    /// A crawl resumes when its queue outlives the process, which is what a
    /// persistent scheduler such as `SqliteScheduler` is for and what
    /// `gns crawl start --db` selects. A scheduler arrives here as
    /// `Arc<dyn Scheduler>`, a *trait object* whose concrete type has been
    /// erased, so the builder cannot tell a database from a heap by looking;
    /// the scheduler has to say, through [`Scheduler::persistent`].
    ///
    /// Before that method existed the builder guessed that any scheduler
    /// passed to [`CrawlerBuilder::scheduler`] might resume. A program that
    /// passed an in-memory one explicitly then had its file feeds appended
    /// to where they had always been emptied, and its bucket feeds refused,
    /// on a guess. With no scheduler supplied the builder makes a
    /// `MemoryScheduler`, which cannot resume.
    fn may_resume(&self) -> bool {
        self.scheduler
            .as_ref()
            .is_some_and(|scheduler| scheduler.persistent())
    }

    /// Every feed of this crawl, in the form this crawl must open it.
    ///
    /// # Why this is the one place the resume decision is made
    ///
    /// A feed reaches a crawl two ways — [`CrawlerBuilder::feed`], which the
    /// command line's `--output` and any program use, and the `feeds`
    /// setting — and the decision to append rather than truncate, or to
    /// refuse a bucket object that cannot be appended to, was once made in
    /// the command line for `--output` alone. A `feeds` entry in a settings
    /// file then emptied its file at the start of a resumed crawl, losing the
    /// first run's items for good because the database would not fetch those
    /// pages again. Making the decision here, where both routes meet, is what
    /// keeps a third route from missing it.
    ///
    /// The same holds for whether this build can serve a feed at all. That
    /// was checked for a `feeds` entry by [`Settings::validate`], and for a
    /// feed from [`CrawlerBuilder::feed`] only when `build` made its exporter,
    /// so [`CrawlerBuilder::check`] passed `--output nats://…` in a build
    /// without `nats`, and `gns crawl start --db` created its database directory
    /// before `build` refused it. Every feed from either route is now held to
    /// `Feed::for_crawl`, the one rule, which appends for a crawl that
    /// resumes and then checks the feature, in that order: a feed from code
    /// directly, and the `feeds` setting, whose refused entry is named by its
    /// index.
    /// Only the feeds this crawl uses are checked, so an entry the command
    /// line's `--output` replaced is never asked about.
    ///
    /// # Why the feeds are compared here, as a set
    ///
    /// Every rule above looks at one feed, and nothing once compared one feed
    /// with another: two `feeds` entries naming one file, or one in JSON Lines
    /// and one in CSV, each emptied it and wrote it from its start, and the
    /// crawl finished with one feed's items in the file and the other's lost.
    /// Here is where every route's feeds are together, so once each is
    /// resolved they are refused when two write to one destination
    /// (`refuse_shared_destinations`, which says when two destinations are
    /// one, and what it cannot see), each named by where it was configured:
    /// `feeds[N]`, or its index among the feeds added with
    /// [`CrawlerBuilder::feed`].
    pub(crate) fn resolve_feeds(
        settings: &Settings,
        feeds: Vec<Feed>,
        resuming: bool,
    ) -> Result<Vec<Feed>> {
        let mut resolved = Vec::with_capacity(feeds.len() + settings.feeds.len());
        for (index, feed) in feeds.into_iter().enumerate() {
            resolved.push((Entry::Added(index), feed.for_crawl(resuming)?));
        }
        for (index, uri) in settings.feeds.iter().enumerate() {
            let feed = Feed::parse(uri)
                .and_then(|feed| feed.for_crawl(resuming))
                .map_err(|err| Settings::feed_entry_error(index, err))?;
            resolved.push((Entry::Setting(index), feed));
        }
        let named: Vec<(Entry, &Feed)> = resolved
            .iter()
            .map(|(entry, feed)| (*entry, feed))
            .collect();
        refuse_shared_destinations(&named)?;
        Ok(resolved.into_iter().map(|(_, feed)| feed).collect())
    }

    /// Validates the settings and wires every component.
    ///
    /// Takes `self` by value: after this call the builder no longer exists
    /// and all of its components have been moved into the `CrawlContext`.
    /// Fails if a feed cannot be used for this crawl, the settings are
    /// inconsistent, or a default component cannot be constructed (for
    /// example an invalid user agent).
    ///
    /// Every feed, from [`CrawlerBuilder::feed`] or from the `feeds`
    /// setting, is opened the way a crawl that may resume needs: when the
    /// scheduler says it is [persistent](Scheduler::persistent), a file is
    /// appended to and a bucket object is refused. See `may_resume` for why
    /// the scheduler is the one asked.
    pub fn build(self) -> Result<Crawler> {
        let resuming = self.may_resume();
        // Moves `self.feeds` out of the builder; the other fields stay
        // usable, because Rust tracks a move per field of an owned struct.
        let feeds = Self::resolve_feeds(&self.settings, self.feeds, resuming)?;
        self.settings.validate()?;
        // From here on settings are frozen and shared, so they move into an
        // `Arc`. `self.settings` is moved out of `self`, which is allowed
        // because `self` is owned and is being taken apart field by field.
        let settings = Arc::new(self.settings);
        let stats = Arc::new(Stats::new());
        // `match` on the `Option` rather than `unwrap_or_else` because the
        // fallback constructor can fail and needs `?`, which closures cannot
        // propagate to the enclosing function.
        let downloader: Arc<dyn Downloader> = match self.downloader {
            Some(downloader) => downloader,
            None => Arc::new(HttpDownloader::new(&settings)?.counting(Arc::clone(&stats))),
        };
        // `unwrap_or_else` takes a closure that is only run when the option
        // is `None`, so the default scheduler is not built needlessly.
        let scheduler: Arc<dyn Scheduler> = self.scheduler.unwrap_or_else(|| {
            // The bound applies only to a crawl that does not end, because
            // for one that does it is not a bound but a livelock.
            //
            // Forgetting a fingerprint means the URL can be discovered again
            // from any page that links to it, fetched again, and its links
            // enqueued again, which evicts more fingerprints. Once the
            // reachable set is larger than the capacity a finite crawl never
            // settles: measured on a three-page site with a capacity of two,
            // 2,671 fetches in eight seconds and still going, against three
            // fetches and a clean finish when the filter is unlimited.
            //
            // A `run_forever` crawl has no finish to protect, and the bound
            // is what stops the set growing until the process dies. Even
            // there the capacity should exceed the reachable URL set, or the
            // crawl spends its time re-fetching rather than idling.
            let capacity = if settings.run_forever {
                settings.dupefilter_max_fingerprints
            } else {
                0
            };
            Arc::new(MemoryScheduler::bounded(capacity))
        });

        // Every downloader middleware that runs after `robotstxt`: the other
        // defaults, then the user's. Collected before the chain is built
        // because the robots middleware's own fetch must pass through exactly
        // these, and it is built first.
        let mut after_robots: Vec<Arc<dyn DownloaderMiddleware>> = Vec::new();
        // The crawl's table of origins it signs in to, shared by the engine,
        // which fills it from start request URLs, and the middleware, which
        // sends it. First after `robotstxt`, so the `robots.txt` fetch is
        // signed in as a page is, and before every middleware the program
        // adds, so a program's `HttpAuthMiddleware` leaves the URL's origin to
        // it. Not gated on `defaults`: the engine takes credentials out of
        // URLs in every crawl. See `middleware/builtin/signin.rs`.
        let sign_ins = Arc::new(SignIns::new(Arc::clone(&stats)));
        after_robots.push(Arc::new(SignInMiddleware::new(Arc::clone(&sign_ins))));
        let mut spider_middlewares = SpiderMiddlewareChain::new();
        let mut extensions: Vec<Arc<dyn Extension>> = Vec::new();
        // Defaults go first so user middlewares run "inside" them: a user
        // downloader middleware sees requests after the user agent and
        // cookies have been applied, mirroring Scrapy's ordering numbers.
        if self.defaults {
            after_robots.extend(Self::default_downloader_middlewares(&settings, &stats)?);
            for middleware in Self::default_spider_middlewares(&settings, &stats) {
                spider_middlewares.push(middleware);
            }
            extensions.push(Arc::new(LogStats::new()));
        }
        // `extend` consumes the vector and moves each element out, which is
        // fine because the builder is being dismantled anyway.
        after_robots.extend(self.downloader_middlewares);

        let mut downloader_middlewares = DownloaderMiddlewareChain::new();
        if self.defaults && settings.robotstxt_obey {
            // The fetch of `robots.txt` goes through every middleware after
            // this one, so a proxy, a user agent, a timeout or credentials
            // that a page gets, `robots.txt` gets too. Fetched with the bare
            // downloader it left from the crawler's own address behind a
            // proxy, or not at all where only the proxy can reach out, and a
            // failed fetch allows everything. The chain is a list of `Arc`s,
            // so these are the crawl's own instances, and it does not hold
            // the robots middleware, so the fetch cannot come back into it.
            let mut inner = DownloaderMiddlewareChain::new();
            for middleware in &after_robots {
                inner.push(Arc::clone(middleware));
            }
            downloader_middlewares.push(Arc::new(
                RobotsTxtMiddleware::with_lifetime(
                    inner,
                    Arc::clone(&downloader),
                    settings.robots_agent(),
                    Arc::clone(&stats),
                    settings.robots_cache_lifetime(),
                )
                .with_most_crawl_delay(settings.most_crawl_delay()),
            ));
        }
        for middleware in after_robots {
            downloader_middlewares.push(middleware);
        }
        for middleware in self.spider_middlewares {
            spider_middlewares.push(middleware);
        }
        extensions.extend(self.extensions);

        let mut pipelines = PipelineChain::new();
        for pipeline in self.pipelines {
            pipelines.push(pipeline);
        }
        let mut exporters = ExporterSet::new();
        for exporter in self.exporters {
            exporters.push(exporter);
        }
        // Destinations become exporters here, after validation, which is what
        // makes one this build cannot serve an error before the crawl rather
        // than an output that silently never appears. `resolve_feeds`, above,
        // is the one reader of `settings.feeds`.
        for feed in feeds {
            exporters.push(feed.into_exporter()?);
        }

        let owner = CancellationToken::new();
        let context = CrawlContext {
            spider: self.spider,
            // The bus is created before `settings` is moved into the struct
            // on the next line, because it needs to read the buffer size.
            signals: SignalBus::new(settings.signal_buffer),
            settings,
            stats,
            scheduler,
            downloader,
            downloader_middlewares,
            sign_ins,
            spider_middlewares,
            pipelines,
            exporters,
            extensions,
            // A child of the owner's token: cancelling the owner's cancels
            // this one, and the engine cancelling this one, as it does at
            // the end of every crawl, leaves the owner's alone.
            cancel: owner.child_token(),
        };
        Ok(Crawler {
            context: Arc::new(context),
            owner,
        })
    }
}

/// A fully assembled crawl, ready to run once.
///
/// `run` takes `self` by value, so a `Crawler` cannot be started twice. The
/// state is the shared context, kept behind an `Arc` so that accessors like
/// `stats()` can hand out handles that stay valid while the engine owns the
/// context, and the token `cancellation_token()` hands out.
pub struct Crawler {
    /// The shared context the engine will run.
    context: Arc<CrawlContext>,
    /// The token the crawl's owner cancels; `context.cancel` is its child.
    ///
    /// # Why the owner's token is not the context's own
    ///
    /// The engine cancels `context.cancel` itself once the crawl loop ends,
    /// to stop what is still in flight, so by the time `run` waits for the
    /// extensions that token has always been cancelled and a cancel from the
    /// owner could not be told from the engine's. An extension that never
    /// returned then kept `run` from returning, and cancelling did nothing.
    /// A parent token is cancelled only by its holder, so `run` can end that
    /// wait when the owner asks; see `engine::SIGNAL_DRAIN_LIMIT`.
    owner: CancellationToken,
}

impl Crawler {
    /// Starts a builder for `spider`.
    ///
    /// A convenience so users can write `Crawler::builder(MySpider)` without
    /// importing `CrawlerBuilder`.
    pub fn builder(spider: impl Spider) -> CrawlerBuilder {
        CrawlerBuilder::new(spider)
    }

    /// A token that stops the crawl when cancelled, for example from a
    /// signal handler.
    ///
    /// Cloning a `CancellationToken` gives a second handle to the same
    /// underlying flag, so cancelling the clone from a Ctrl-C handler stops
    /// the crawl. The engine holds a child of it, `CrawlContext::cancel`,
    /// which cancelling this token cancels too.
    ///
    /// Cancelled while `run` waits for the extensions after the crawl has
    /// closed, it ends that wait at once; see `engine::SIGNAL_DRAIN_LIMIT`.
    /// The engine never cancels this token itself, so once `run` has returned
    /// it says only whether its holder cancelled.
    #[must_use]
    pub fn cancellation_token(&self) -> CancellationToken {
        self.owner.clone()
    }

    /// A token cancelled when the crawl stops, whoever stops it: its owner
    /// (through [`Crawler::cancellation_token`]), or the engine itself (an
    /// exporter's destination gone, a crawl that runs for ever holding a
    /// page for close, the end of the crawl). For a plug-in waiting on
    /// something outside the crawl, to end that wait when the crawl stops,
    /// after the engine has seen the stop.
    ///
    /// A child of the engine's own token, so cancelling it stops nothing:
    /// it only reports.
    #[must_use]
    pub fn stopping_token(&self) -> CancellationToken {
        self.context.cancel.child_token()
    }

    /// The statistics collector, readable while the crawl runs.
    ///
    /// Returns a fresh `Arc` (a reference-count bump) rather than a borrow,
    /// so the caller can move it into another task, for example a
    /// progress reporter, while `run` owns `self`.
    #[must_use]
    pub fn stats(&self) -> Arc<Stats> {
        Arc::clone(&self.context.stats)
    }

    /// The shared context.
    ///
    /// Borrowed rather than cloned; callers that need to keep it past this
    /// borrow can `Arc::clone` it themselves. This is how a program reaches
    /// the pieces the builder assembled, for example to emit a signal of its
    /// own or to read a setting the crawl resolved:
    ///
    /// ```
    /// use scratchy::prelude::*;
    /// use scratchy::spiders::LinkSpider;
    ///
    /// let crawler = Crawler::builder(LinkSpider::new(&["https://example.com/"])?)
    ///     .settings(Settings {
    ///         concurrent_requests: 4,
    ///         ..Settings::default()
    ///     })
    ///     .build()?;
    ///
    /// let context = crawler.context();
    /// assert_eq!(context.settings.concurrent_requests, 4);
    /// assert_eq!(context.spider.name(), "link");
    /// # Ok::<(), scratchy::Error>(())
    /// ```
    #[must_use]
    pub fn context(&self) -> &Arc<CrawlContext> {
        &self.context
    }

    /// Runs the crawl to completion.
    ///
    /// `async fn` returns a future; nothing happens until the caller
    /// `.await`s it inside a tokio runtime. Consuming `self` moves the
    /// context into the engine, which is why the accessors above return
    /// clones: they are the only way to keep watching the crawl afterwards.
    pub async fn run(self) -> Result<CrawlReport> {
        engine::run_for(self.context, self.owner).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::FeedFormat;
    use crate::request::Request;
    use crate::spiders::LinkSpider;

    /// A builder for a crawl that will never run, only be built.
    fn builder() -> Result<CrawlerBuilder> {
        Ok(Crawler::builder(LinkSpider::new(&[
            "https://example.com/",
        ])?))
    }

    /// A scheduler that says it persists, over a queue that does not.
    ///
    /// The builder only reads the answer, so a database would add nothing
    /// but the `sqlite` feature to these tests. `SqliteScheduler`'s own
    /// tests prove it gives this answer for a store on disk.
    #[derive(Default)]
    struct Persistent(MemoryScheduler);

    #[async_trait::async_trait]
    impl Scheduler for Persistent {
        async fn enqueue(&self, request: Request) -> Result<bool> {
            self.0.enqueue(request).await
        }
        async fn next(&self) -> Result<Option<Request>> {
            self.0.next().await
        }
        async fn len(&self) -> usize {
            self.0.len().await
        }
        fn persistent(&self) -> bool {
            true
        }
    }

    /// What an earlier run left in the file feed of the tests below.
    const EARLIER_RUN: &str = "{\"url\":\"https://example.com/earlier\"}\n";

    /// The contents of a file feed that held [`EARLIER_RUN`], after a crawl
    /// built with `scheduler` has opened and closed its exporters.
    ///
    /// Opening the exporters is the moment a file is emptied or kept, and the
    /// engine does it before its first request, so this sees what a real run
    /// would do to the file without fetching anything.
    async fn file_feed_after_opening(scheduler: Arc<dyn Scheduler>) -> Result<String> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        std::fs::write(&path, EARLIER_RUN)?;
        let crawler = builder()?
            .feed(Feed::file(FeedFormat::JsonLines, &path, false))
            .scheduler(scheduler)
            .build()?;
        let context = crawler.context();
        context.exporters.open(context.spider.as_ref()).await?;
        context.exporters.close(context.spider.as_ref()).await?;
        Ok(std::fs::read_to_string(&path)?)
    }

    /// Proves an in-memory scheduler passed to the builder explicitly empties
    /// a file feed at open, as the default one does.
    ///
    /// Its queue goes with the process, so a later run cannot resume and
    /// starts afresh; keeping the file would mix two unrelated crawls in one
    /// output. The builder once guessed that any scheduler it was handed
    /// might resume, and appended here.
    #[tokio::test]
    async fn an_in_memory_scheduler_given_explicitly_empties_a_file_feed() -> Result<()> {
        let contents = file_feed_after_opening(Arc::new(MemoryScheduler::new())).await?;
        assert_eq!(
            contents, "",
            "an in-memory scheduler cannot resume, so its file feed must be emptied at open like \
             any fresh crawl's; the earlier run's items were kept instead"
        );
        Ok(())
    }

    /// Proves a persistent scheduler keeps what a file feed already held.
    ///
    /// A resumed crawl does not fetch the pages the earlier run finished, so
    /// emptying the file at open would lose those items for good.
    #[tokio::test]
    async fn a_persistent_scheduler_keeps_what_a_file_feed_held() -> Result<()> {
        let contents = file_feed_after_opening(Arc::new(Persistent::default())).await?;
        assert_eq!(
            contents, EARLIER_RUN,
            "a persistent scheduler may resume, so its file feed must keep the earlier run's items"
        );
        Ok(())
    }

    /// Proves an in-memory scheduler passed explicitly may export to a bucket,
    /// from either route, both when the program asks early and when it builds.
    ///
    /// An object cannot be appended to, which only matters to a crawl that
    /// resumes, and this one cannot. Only a build with `gcs` can build a
    /// bucket feed at all, so only that build can show the refusal is gone.
    #[cfg(feature = "gcs")]
    #[test]
    fn an_in_memory_scheduler_given_explicitly_accepts_a_bucket_feed() -> Result<()> {
        let bucket = "gs://crawl-bucket/items.jsonl";
        let routes = [
            ("from code", builder()?.feed(Feed::parse(bucket)?)),
            (
                "from the settings",
                builder()?.settings(Settings {
                    feeds: vec![bucket.to_owned()],
                    ..Settings::default()
                }),
            ),
        ];
        for (route, given) in routes {
            let given = given.scheduler(Arc::new(MemoryScheduler::new()));
            if let Err(err) = given.check(false) {
                panic!(
                    "an in-memory scheduler cannot resume, so a bucket feed {route} must pass \
                     check: {err}"
                );
            }
            if let Err(err) = given.build() {
                panic!(
                    "an in-memory scheduler cannot resume, so a bucket feed {route} must build: \
                     {err}"
                );
            }
        }
        Ok(())
    }

    /// Proves a crawl that may resume appends to every file feed, whichever
    /// route the feed arrived by, and a crawl that cannot resume leaves each
    /// as it was given.
    ///
    /// Truncating a file at the start of a resumed crawl destroys the items
    /// the interrupted run wrote, and the persistent queue will not fetch
    /// those pages again, so they are gone for good. The decision was once
    /// made for the command line's `--output` alone.
    #[test]
    fn a_crawl_that_may_resume_appends_to_a_file_from_either_route() -> Result<()> {
        let settings = Settings {
            feeds: vec!["file:///tmp/from-settings.jsonl".to_owned()],
            ..Settings::default()
        };
        let given = Feed::file(FeedFormat::JsonLines, "/tmp/from-code.jsonl", false);
        assert_eq!(
            CrawlerBuilder::resolve_feeds(&settings, vec![given.clone()], true)?,
            [
                Feed::file(FeedFormat::JsonLines, "/tmp/from-code.jsonl", true),
                Feed::file(FeedFormat::JsonLines, "/tmp/from-settings.jsonl", true),
            ],
            "both the builder's feed and the settings feed must be appended to"
        );
        assert_eq!(
            CrawlerBuilder::resolve_feeds(&settings, vec![given.clone()], false)?,
            [
                given,
                Feed::file(FeedFormat::JsonLines, "/tmp/from-settings.jsonl", false),
            ],
            "and a crawl that cannot resume must leave them as given"
        );
        Ok(())
    }

    /// Asserts a feed whose cargo feature this build lacks is refused by
    /// `check` and by `build` alike, whether it was added with `feed` or named
    /// in the `feeds` setting.
    #[cfg(any(not(feature = "gcs"), not(feature = "nats")))]
    fn refused_alike_from_either_route(uri: &str, feature: &str, resuming: bool) -> Result<()> {
        let routes = [
            ("added with feed", builder()?.feed(Feed::parse(uri)?)),
            (
                "named in the feeds setting",
                builder()?.settings(Settings {
                    feeds: vec![uri.to_owned()],
                    ..Settings::default()
                }),
            ),
        ];
        let named = format!("`{feature}` cargo feature");
        for (route, given) in routes {
            let Err(err) = given.check(resuming) else {
                panic!(
                    "a feed {route} that needs the `{feature}` feature must be refused by check \
                     (resuming: {resuming}): a caller acts on a check that passes, as \
                     `gns crawl start --db` creates its database directory, before build refuses it"
                );
            };
            assert!(
                err.to_string().contains(&named),
                "check must name the feature for a feed {route} (resuming: {resuming}): {err}"
            );
            let Err(err) = given.build() else {
                panic!("and build must refuse a feed {route} the same way");
            };
            assert!(
                err.to_string().contains(&named),
                "build must name the feature for a feed {route}: {err}"
            );
        }
        Ok(())
    }

    /// Proves `check` refuses a `nats:` feed in a build without `nats` from
    /// either route, for a crawl that resumes and one that does not.
    ///
    /// The feature was once checked for a `feeds` entry alone, through
    /// `Settings::validate`, so `gns crawl start --db DIR --output nats://…` passed
    /// `check`, created `DIR`, and was refused only by `build`.
    #[cfg(not(feature = "nats"))]
    #[test]
    fn a_nats_feed_without_its_feature_is_refused_alike_from_either_route() -> Result<()> {
        for resuming in [false, true] {
            refused_alike_from_either_route("nats://127.0.0.1/crawl.items", "nats", resuming)?;
        }
        Ok(())
    }

    /// Proves the same for a `gs:` feed in a build without `gcs`, on a crawl
    /// that does not resume. One that resumes refuses a bucket for a reason
    /// no feature changes, which the test after this one proves.
    #[cfg(not(feature = "gcs"))]
    #[test]
    fn a_bucket_feed_without_its_feature_is_refused_alike_from_either_route() -> Result<()> {
        refused_alike_from_either_route("gs://crawl-bucket/items.jsonl", "gcs", false)
    }

    /// Proves a program that supplies a persistent scheduler gets the same
    /// refusal of a bucket feed as `gns crawl start --db`, from either route, both
    /// when it asks early and when it builds.
    ///
    /// A resumed crawl uploading to an object replaces what the earlier run
    /// uploaded. A persistent scheduler is the only thing that makes a crawl
    /// resumable, so it is what the builder goes by; see `may_resume`.
    #[test]
    fn a_persistent_scheduler_refuses_a_bucket_feed_from_either_route() -> Result<()> {
        let bucket = "gs://crawl-bucket/items.jsonl";
        let from_settings = builder()?
            .settings(Settings {
                feeds: vec![bucket.to_owned()],
                ..Settings::default()
            })
            .scheduler(Arc::new(Persistent::default()));
        // `false`, because the scheduler is already supplied and `check` asks
        // it: a check that trusted the argument alone would pass a feed
        // `build` then refuses.
        let Err(err) = from_settings.check(false) else {
            panic!("a bucket in the settings must be refused for a crawl that resumes");
        };
        assert!(
            err.to_string().contains("feeds[0]") && err.to_string().contains("cannot be appended"),
            "the entry must be named by index, with the reason: {err}"
        );
        let Err(err) = from_settings.build() else {
            panic!("and build must refuse it the same way");
        };
        assert!(
            err.to_string().contains("cannot be appended"),
            "whatever features this build has: {err}"
        );

        let from_code = builder()?
            .feed(Feed::parse(bucket)?)
            .scheduler(Arc::new(Persistent::default()));
        let Err(err) = from_code.build() else {
            panic!("a bucket given in code must be refused for a crawl that resumes");
        };
        assert!(err.to_string().contains("cannot be appended"), "{err}");

        // A program that has not made its scheduler yet, as `gns crawl start --db`
        // has not when it checks, says with `true` that it will be persistent.
        let Err(err) = builder()?.feed(Feed::parse(bucket)?).check(true) else {
            panic!("a bucket must be refused when the caller says the crawl will resume");
        };
        assert!(err.to_string().contains("cannot be appended"), "{err}");

        // With no scheduler supplied the crawl cannot resume, so whatever
        // happens to the bucket, it is not this refusal.
        if let Err(err) = builder()?.feed(Feed::parse(bucket)?).check(false) {
            assert!(
                !err.to_string().contains("cannot be appended"),
                "a crawl that cannot resume must not be refused as one that does: {err}"
            );
        }
        Ok(())
    }

    /// The `file://` URI of an absolute path.
    fn file_uri(path: &std::path::Path) -> Result<String> {
        Ok(url::Url::from_file_path(path)
            .map_err(|()| crate::Error::other("the path is absolute"))?
            .to_string())
    }

    /// Proves two feeds writing to one destination are refused by `check`,
    /// for a crawl that resumes and one that does not, and by `build`, from
    /// the `feeds` setting, from `CrawlerBuilder::feed` and from the two
    /// together, each feed named by where it was configured and neither
    /// quoted.
    ///
    /// Every feed is its own exporter, and each of two on one file empties
    /// it and writes it from its start: `feeds = [X, X]` finished a crawl with
    /// one feed's items in the file. `crawl.rs` crawls such a pair to show
    /// what is lost when it is not refused.
    #[test]
    fn two_feeds_writing_to_one_destination_are_refused_from_either_route() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        let uri = file_uri(&path)?;
        let Some(text) = path.to_str() else {
            panic!("a temporary directory's path is UTF-8 here");
        };
        let here = file_uri(&std::env::current_dir()?.join(NEVER_WRITTEN))?;
        let jsonl = |path: &std::path::Path| Feed::file(FeedFormat::JsonLines, path, false);
        let dot = format!("./{NEVER_WRITTEN}");
        let cases = [
            SharedCase::settings(
                "one path twice in the settings",
                vec![uri.clone(), uri.clone()],
            ),
            SharedCase::code("one path twice in code", vec![jsonl(&path), jsonl(&path)]),
            SharedCase::code(
                "`./x` and `x` in code",
                vec![
                    Feed::parse_or_path(&dot)?,
                    Feed::parse_or_path(NEVER_WRITTEN)?,
                ],
            ),
            SharedCase::both(
                "`./x` in code and the file:// URI of `x` in the settings",
                Feed::parse_or_path(&dot)?,
                here,
            ),
            SharedCase::both(
                "a path in code and its file:// URI in the settings",
                Feed::parse_or_path(text)?,
                uri.clone(),
            ),
            SharedCase::settings(
                "JSON Lines and CSV on one path in the settings",
                vec![format!("{uri}?format=jsonl"), format!("{uri}?format=csv")],
            ),
            SharedCase::code(
                "JSON Lines and CSV on one path in code",
                vec![jsonl(&path), Feed::file(FeedFormat::Csv, &path, false)],
            ),
            SharedCase::settings(
                "stdout: twice in the settings",
                vec!["stdout:".to_owned(), "stdout:?format=csv".to_owned()],
            ),
            SharedCase::code(
                "standard output twice in code",
                vec![
                    Feed::stdout(FeedFormat::JsonLines),
                    Feed::stdout(FeedFormat::Csv),
                ],
            ),
            SharedCase::both(
                "standard output in code and stdout: in the settings",
                Feed::stdout(FeedFormat::JsonLines),
                "stdout:".to_owned(),
            ),
        ];
        let quoted = |message: &str| {
            message.contains("items.jsonl")
                || message.contains(NEVER_WRITTEN)
                || message.contains(&dir.path().display().to_string())
        };
        for case in &cases {
            case.refused_by_check_and_build(quoted)?;
        }
        Ok(())
    }

    /// A relative file name, resolved against the working directory. The
    /// tests that use it open nothing, so the file is never made.
    const NEVER_WRITTEN: &str = "gns-never-written.jsonl";

    /// Two feeds on one destination, configured one way, and how the refusal
    /// must name them.
    struct SharedCase {
        /// What the case is, for a failure.
        what: &'static str,
        /// The feeds added with `CrawlerBuilder::feed`.
        added: Vec<Feed>,
        /// The `feeds` setting.
        feeds: Vec<String>,
        /// How the later of the two must be named.
        later: &'static str,
        /// How the earlier of the two must be named.
        earlier: &'static str,
    }

    impl SharedCase {
        /// The name of the feed added at index 0.
        const ADDED_0: &str = "the feed added at index 0 with CrawlerBuilder::feed";

        /// Two `feeds` entries.
        fn settings(what: &'static str, feeds: Vec<String>) -> Self {
            Self {
                what,
                added: Vec::new(),
                feeds,
                later: "feeds[1]",
                earlier: "feeds[0]",
            }
        }

        /// Two feeds added in code.
        fn code(what: &'static str, added: Vec<Feed>) -> Self {
            Self {
                what,
                added,
                feeds: Vec::new(),
                later: "the feed added at index 1 with CrawlerBuilder::feed",
                earlier: Self::ADDED_0,
            }
        }

        /// A feed added in code and a `feeds` entry.
        fn both(what: &'static str, added: Feed, entry: String) -> Self {
            Self {
                what,
                added: vec![added],
                feeds: vec![entry],
                later: "feeds[0]",
                earlier: Self::ADDED_0,
            }
        }

        /// A builder holding the case's feeds.
        fn builder(&self) -> Result<CrawlerBuilder> {
            let mut given = builder()?.settings(Settings {
                feeds: self.feeds.clone(),
                ..Settings::default()
            });
            for feed in self.added.clone() {
                given = given.feed(feed);
            }
            Ok(given)
        }

        /// Asserts `check`, resuming or not, and `build` refuse the case,
        /// naming the later feed and then the earlier, quoting neither by
        /// what `quoted` looks for.
        fn refused_by_check_and_build(&self, quoted: impl Fn(&str) -> bool) -> Result<()> {
            let Self {
                what,
                later,
                earlier,
                ..
            } = self;
            let expected = format!("{later} writes to the same ");
            for resuming in [false, true] {
                let Err(err) = self.builder()?.check(resuming) else {
                    panic!(
                        "{what}: check (resuming: {resuming}) must refuse two feeds writing to \
                         one destination"
                    );
                };
                // The message itself, without `Error`'s prefix: a refusal of
                // a `feeds` entry must begin with the key, which is how `gns`
                // finds the settings file it came from.
                let crate::Error::Config(message) = err else {
                    panic!("{what}: a refusal of the feeds is a configuration error: {err}");
                };
                assert!(
                    message.starts_with(&expected) && message.contains(&format!(" as {earlier}:")),
                    "{what}: the refusal must name {later} and then {earlier}: {message}"
                );
                assert!(
                    !quoted(&message),
                    "{what}: the refusal must not quote a destination: {message}"
                );
            }
            let Err(crate::Error::Config(message)) = self.builder()?.build() else {
                panic!("{what}: build must refuse the pair as check does");
            };
            assert!(
                message.starts_with(&expected),
                "{what}: build must give check's refusal: {message}"
            );
            Ok(())
        }
    }

    /// Proves feeds writing to distinct places, from the `feeds` setting and
    /// `CrawlerBuilder::feed` together, pass `check` for a crawl that resumes
    /// and build: one name in two formats, standard output, and a relative
    /// path beside them.
    #[test]
    fn feeds_writing_to_distinct_places_pass_from_either_route() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let distinct = builder()?
            .settings(Settings {
                feeds: vec![
                    file_uri(&dir.path().join("items.jsonl"))?,
                    file_uri(&dir.path().join("items.csv"))?,
                    "stdout:".to_owned(),
                ],
                ..Settings::default()
            })
            .feed(Feed::parse_or_path(NEVER_WRITTEN)?);
        if let Err(err) = distinct.check(true) {
            panic!("four feeds writing to four places must pass check: {err}");
        }
        if let Err(err) = distinct.build() {
            panic!("and must build: {err}");
        }
        Ok(())
    }

    /// Opens `feed` as a resumed run would, and says whether it could.
    ///
    /// Opening is where a destination and a format refuse what an earlier
    /// run left. Nothing is exported, and the exporter is not closed, so
    /// nothing is written: a document begins with its first item.
    async fn reopen(feed: Feed, spider: &dyn Spider) -> Result<()> {
        feed.into_exporter()?.open(spider).await
    }

    /// Proves `check` for a crawl that resumes accepts a feed exactly when a
    /// resumed run can reopen what an earlier run of it wrote, for every
    /// format over every kind of destination.
    ///
    /// A local destination is really opened: an earlier run writes an item
    /// and closes, and a later one opens the feed in the form a resumed crawl
    /// opens it. This once decided by destination alone, so `check(true)`
    /// passed an XML file whose reopen was refused, the resumed crawl ending
    /// before its first page.
    ///
    /// A remote destination is reasoned about, as neither can be reached
    /// from here. A `gs:` object is replaced whole by each upload, so a
    /// resumed run never keeps what the earlier one uploaded, in any format:
    /// `check(true)` refuses it in every build. A `nats:` feed publishes each
    /// item as a message on its own, JSON Lines being the only format it
    /// takes, so a resumed run adds messages as the first one did: whether
    /// the crawl resumes must change nothing `check` says of it.
    ///
    /// | format     | regular file | not a regular file | standard output | gs: object | nats: subject |
    /// |------------|--------------|--------------------|-----------------|------------|---------------|
    /// | JSON Lines | accepted     | accepted           | accepted        | refused    | accepted      |
    /// | CSV        | accepted     | accepted           | accepted        | refused    | not a feed    |
    /// | XML        | refused      | accepted           | accepted        | refused    | not a feed    |
    #[tokio::test]
    async fn a_crawl_that_resumes_accepts_a_feed_exactly_when_it_can_be_reopened() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let item = crate::item::Item::new(&serde_json::json!({
            "url": "https://example.com/",
            "title": "Home",
        }))?;
        let formats = [FeedFormat::JsonLines, FeedFormat::Csv, FeedFormat::Xml];
        let mut places = vec![("a regular file", dir.path().join("items"))];
        // A character device: written as a stream, with nothing to add to.
        #[cfg(unix)]
        places.push((
            "a path that is not a regular file",
            std::path::PathBuf::from("/dev/null"),
        ));
        let mut table = Vec::new();
        for format in formats {
            for (place, path) in &places {
                let earlier = Feed::file(format, path, false).into_exporter()?;
                earlier.open(&spider).await?;
                earlier.export(&item, &spider).await?;
                earlier.close(&spider).await?;
                let reopened = reopen(Feed::file(format, path, true), &spider).await;
                table.push((place, format, Feed::file(format, path, false), reopened));
            }
            // Standard output is not written: an opened exporter writes
            // nothing until an item or its close.
            let reopened = reopen(Feed::stdout(format), &spider).await;
            table.push((&"standard output", format, Feed::stdout(format), reopened));
        }
        let mut wrong = Vec::new();
        for (place, format, feed, reopened) in table {
            let checked = builder()?.feed(feed).check(true);
            if checked.is_ok() != reopened.is_ok() {
                wrong.push(format!(
                    "{} over {place}: check(true) says {checked:?}, and a reopen after an \
                     earlier run says {reopened:?}",
                    format.name()
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));

        for format in formats {
            let object = Feed::parse(&format!("gs://crawl-bucket/items.{}", format.name()))?;
            let Err(err) = builder()?.feed(object).check(true) else {
                panic!("a gs: object in {} cannot be resumed", format.name());
            };
            assert!(
                err.to_string().contains("cannot be appended"),
                "for that reason, in every build: {err}"
            );
        }
        let subject = || Feed::parse("nats://127.0.0.1:1/crawl.items");
        assert_eq!(
            builder()?.feed(subject()?).check(true).is_ok(),
            builder()?.feed(subject()?).check(false).is_ok(),
            "resuming must change nothing check says of a nats: feed"
        );
        Ok(())
    }
}
