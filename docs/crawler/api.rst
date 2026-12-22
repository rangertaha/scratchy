Core API
========

This section documents the assembly and engine API: how a crawl is put
together, what the engine guarantees, and every public item a program uses.
The generated rustdoc for each signature is at
`rustdoc/crawl <../rustdoc/crawl/index.html>`__.

.. _i-sdk:


The library surface
-------------------

The ``crawl`` crate is the SDK. There are no endpoints to map methods onto; the
table lists the public surface a program uses and what each call reaches.

.. rst-class:: spec

.. checked-by: stated_setting_defaults_match_settings_default

:Constructor: ``Crawler::builder(spider)`` → ``CrawlerBuilder``; configure;
   ``build()?`` → ``Crawler``; ``run().await?`` → ``CrawlReport``.
:Configuration: ``Settings`` (:ref:`3.2 <c-settings>`), passed with
   ``.settings(…)``. Feature ``sqlite`` adds ``SqliteScheduler``, an
   opt-in scheduler given with ``.scheduler(…)``; with default features the
   library needs no database.
:Error type: ``scratchy::Error``, ``#[non_exhaustive]``; ``scratchy::Result<T>``.
:Retry behaviour: Inside the crawl only, by ``RetryMiddleware``
   (:ref:`5.2 <f-retry>`). ``run()`` asks a scheduler again after a conflict
   or an unanswered call, up to ``SCHEDULER_CONFLICT_LIMIT`` and
   ``scheduler_silence_limit_secs``; any other scheduler error ends the run.
:Timeouts: ``download_timeout_secs`` 30 per request. No overall run timeout;
   use the cancel token.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Item
     - Signature
     - Reaches
     - Source
   * - ``Crawler::builder``
     - ``fn(impl Spider) → CrawlerBuilder``
     - assembly
     - ``crawler.rs``
   * - ``CrawlerBuilder::settings``
     - ``fn(self, Settings) → Self``
     - validated at build
     - ``crawler.rs``
   * - ``CrawlerBuilder::scheduler``
     - ``fn(self, Arc<dyn Scheduler>) → Self``
     - replaces ``MemoryScheduler``
     - ``crawler.rs``
   * - ``CrawlerBuilder::downloader``
     - ``fn(self, Arc<dyn Downloader>) → Self``
     - replaces ``HttpDownloader``; robots uses it too
     - ``crawler.rs``
   * - ``CrawlerBuilder::downloader_middleware``
     - ``fn(self, impl DownloaderMiddleware) → Self``
     - appended after defaults
     - ``crawler.rs``
   * - ``CrawlerBuilder::spider_middleware``
     - ``fn(self, impl SpiderMiddleware) → Self``
     - appended after defaults
     - ``crawler.rs``
   * - ``CrawlerBuilder::pipeline``
     - ``fn(self, impl ItemPipeline) → Self``
     - no defaults exist
     - ``crawler.rs``
   * - ``CrawlerBuilder::extension``
     - ``fn(self, impl Extension) → Self``
     - appended after log_stats
     - ``crawler.rs``
   * - ``CrawlerBuilder::without_defaults``
     - ``fn(self) → Self``
     - no default middlewares or extension, except ``SignInMiddleware``, which
       every crawl keeps; the engine's own counters are unaffected
     - ``crawler.rs``
   * - ``CrawlerBuilder::check``
     - ``fn(&self, bool) → Result<()>``
     - what ``build`` would refuse, without building; the flag says whether the
       crawl resumes
     - ``crawler.rs``
   * - ``CrawlerBuilder::build``
     - ``fn(self) → Result<Crawler>``
     - validate, wire
     - ``crawler.rs``
   * - ``Crawler::run``
     - ``async fn(self) → Result<CrawlReport>``
     - ``engine::run``
     - ``crawler.rs``
   * - ``Crawler::cancellation_token``
     - ``fn(&self) → CancellationToken``
     - stops the run from anywhere
     - ``crawler.rs``
   * - ``Crawler::stopping_token``
     - ``fn(&self) → CancellationToken``
     - says the crawl is stopping, whoever stopped it; cancelling it stops
       nothing (see below)
     - ``crawler.rs``
   * - ``Crawler::stats``
     - ``fn(&self) → Arc<Stats>``
     - live counters
     - ``crawler.rs``
   * - ``Crawler::context``
     - ``fn(&self) → &Arc<CrawlContext>``
     - everything the builder assembled, for example to emit a signal or read a
       resolved setting
     - ``crawler.rs``
   * - ``Settings::{from_file, from_toml, validate}``
     -
     - :ref:`3.2 <c-settings>`
     - ``settings.rs``
   * - ``SqliteScheduler::{open, memory, with_db, define, clear, seen_len, purge, crawls}``
     - feature ``sqlite``
     - :ref:`3.3 <c-scheduler>`
     - ``sqlite/``
   * - ``lock::lock_directory``
     - feature ``sqlite``
     - :ref:`3.3 <c-scheduler>`
     - ``lock.rs``
   * - ``LinkSpider::{new, with_allowed_domains, with_follow}``
     -
     - :ref:`3.6 <c-spider>`
     - ``link.rs``
   * - ``RuleSpider::builder`` ·
       ``RuleSpiderBuilder::{rule, rules, start_urls, start_request, allowed_domains, callback, handler, parse_start_url, build}``
     - ``Rule::{new, callback, follow, process_link}``
     - :ref:`3.6 <rule-based-spiders>`
     - ``rule.rs``
   * - ``MetaSpider::{new, with_allowed_domains, with_link_extractor, with_follow}``
     -
     - :doc:`structured metadata <metadata>`
     - ``spiders/meta.rs``
   * - ``Metadata::{extract, extract_in, is_empty}``
     - ``fn(&Response, &Html) → Metadata``
     - :doc:`structured metadata <metadata>`
     - ``metadata/mod.rs``
   * - ``FeedExporter::{new, stdout, file, append}``
     -
     - :doc:`feed exports <feed-exports>`
     - ``export/feed.rs``
   * - ``JsonLinesFormat · CsvFormat · XmlFormat``
     - ``CsvFormat::with_columns`` declares the header
     - :doc:`feed exports <feed-exports>`
     - ``export/format.rs``
   * - ``StdoutStorage · FileStorage::{truncate, append} · ByteSink``
     -
     - :doc:`feed exports <feed-exports>`
     - ``export/storage.rs``
   * - ``Feed::{parse, parse_or_path, appending, into_exporter} · FeedFormat · Destination``
     -
     - :doc:`feed exports <feed-exports>`
     - ``export/uri.rs``
   * - ``GcsStorage`` (feature ``gcs``) · ``NatsExporter`` (feature ``nats``) ·
       ``GcsCredentials · NatsCredentials · Secret``
     -
     - :doc:`feed exports <feed-exports>`
     - ``export/gcs.rs · export/nats.rs · export/creds.rs``
   * - traits
     - ``Spider · Callback · Scheduler · DupeFilter · Downloader · DownloaderMiddleware · SpiderMiddleware · ItemPipeline · Exporter · ItemFormat · Storage · Extension``
     - section :ref:`10 <extending>`
     -

The shortest complete program, from ``lib.rs`` and compiled as a doc test:

.. code:: rust

   use scratchy::prelude::*;

   #[derive(serde::Serialize)]
   struct Quote { text: String }

   struct Quotes;

   #[async_trait]
   impl Spider for Quotes {
       fn name(&self) -> &str { "quotes" }
       fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
           Ok(vec![Request::get("https://quotes.toscrape.com/")?])
       }
       async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
           let mut outputs = Vec::new();
           let doc = response.html();
           for quote in doc.select(&css("div.quote span.text")?) {
               outputs.push(Output::item(&Quote { text: quote.inner_text() })?);
           }
           if let Some(next) = doc.select(&css("li.next a")?).next().and_then(|a| a.attr_string("href")) {
               outputs.push(response.follow(&next)?.into());
           }
           Ok(outputs)
       }
   }

   #[tokio::main]
   async fn main() -> scratchy::Result<()> {
       let report = Crawler::builder(Quotes)
           .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
           .build()?
           .run()
           .await?;
       println!("{report}");
       Ok(())
   }

.. rst-class:: note

Reference material here is hand-maintained; rustdoc (``make docs``, warnings as
errors) is the generated source of truth for signatures. Checks that failed
while writing this section: none of the three (no unreachable endpoint, no
method to a missing route, no CLI path writing storage around the API) apply,
because there is no API layer to go around.

.. _i-api:


HTTP or RPC API
---------------

.. rst-class:: absent

Absent. The system exposes no HTTP, RPC, MCP, webhook, or event-subscription
surface. A program drives it by linking the library (:ref:`6.3 <i-sdk>`) or by
spawning the CLI. The ``SignalBus`` is in-process only.

.. _c-crawler:


CrawlerBuilder and CrawlContext
-------------------------------

**Responsibility.** Wire one spider, settings, and every component into an
immutable ``CrawlContext``, installing the Scrapy-like defaults first.

.. figure:: ../_static/imgs/api-1.svg
   :alt: build() order: resolve the feeds, validate settings, create downloader and scheduler, install sign-in, push default middlewares then user ones, put robotstxt in front, assemble CrawlContext
   :figclass: dgm
   :target: ../_static/imgs/api-1.svg

   **Order is decided here and nowhere else.** Defaults are pushed before user
   components, which fixes the onion order in :ref:`3.5 <c-dlmw>` and
   :ref:`3.7 <c-spmw>`; there is no priority number to override it.

.. rst-class:: spec

:Where it lives: ``crawl/src/crawler.rs``: ``CrawlerBuilder``, ``Crawler``;
   ``CrawlContext`` in ``crawl/src/context.rs``.
:Interface: ``Crawler::builder(spider)`` then ``settings``, ``scheduler``,
   ``downloader``, ``downloader_middleware``, ``spider_middleware``,
   ``pipeline``, ``extension``, ``without_defaults``, ``build()``. On the
   crawler: ``run()``, ``cancellation_token()``, ``stopping_token()``,
   ``stats()``, ``context()``.

   ``stopping_token()`` is cancelled when the crawl stops, whoever stops
   it: its owner, through ``cancellation_token()``, or the engine itself
   (an exporter's destination gone, a page held for close, the crawl's
   end). It is a child of the engine's own token, so cancelling it stops
   nothing; it only reports. A plug-in that waits on something outside
   the crawl (a shared rate budget, a remote queue) selects on it to end
   that wait once the engine has seen the stop, so a stop is read as a
   cancel rather than as a queue run dry. The service's host budget waits
   on such a token (``spider::plan::crawl_spec``).
:Invariants: A ``Crawler`` runs once (``run(self)``). Every component sees the
   same ``Arc<Stats>`` and the same cancel token.
:Failure modes: ``build()`` fails on a feed this crawl cannot use (one a crawl
   that resumes cannot append to, one that needs a feature this build lacks, or
   one whose exporter cannot be built), invalid settings, an unbuildable
   reqwest client, or an invalid user agent header value.
:Extension point: A new default component is one more ``push`` inside the
   ``if self.defaults`` block, gated on a setting. The whole-crawl test in
   ``tests/it/crawl.rs`` asserts every default's counters, so a new default that
   records nothing goes unnoticed.

.. _c-engine:


Engine
------

**Responsibility.** The loop: pull requests, run each through a worker, feed
results back, notice when there is nothing left, and stop cleanly for one of
four reasons.

.. figure:: ../_static/imgs/api-2.svg
   :alt: crawl_loop state machine: spawn while pending and under the concurrency cap, select on cancel, heartbeat, or worker completion, idle handling, and the four close reasons
   :figclass: dgm
   :target: ../_static/imgs/api-2.svg

   **One task owns the loop; up to** ``concurrent_requests`` **own the work.**
   Every scheduler call happens on the loop task, which is what lets the memory
   scheduler be a plain mutex and keeps the SQLite variant free of write
   contention.

.. rst-class:: spec

.. checked-by: stated_setting_defaults_match_settings_default

:Where it lives: ``crawl/src/engine.rs``: ``run``, ``open``, ``close``,
   ``schedule``, ``crawl_loop``, ``idle``, ``process``, and the dispatcher,
   ``spawn_dispatcher`` and ``Dispatcher::stop``.
:Interface: One public function,
   ``engine::run(Arc<CrawlContext>) → Result<CrawlReport>``, reached through
   ``Crawler::run``.
:Invariants: At most ``concurrent_requests`` workers exist. Every request the
   spider emits is stored by the scheduler at most once (an offer made again
   carries its ``request::OFFER_KEY``). The crawl ends with
   all workers joined and every close hook attempted.
:Failure modes: Worker panic → logged and counted in
   ``engine/worker_failures``; its page is fetched once more, and a second
   panic abandons it (``engine/requests_abandoned``) and closes the crawl with
   an error. Scheduler error → crawl ends. Open error → close hooks still run,
   report says ``Error``. A panic in any plug-in → the failure of that call,
   and the crawl still closes and reports
   (:ref:`what each becomes <hook-panics>`).
:Bounds: ``concurrent_requests`` 16; ``close_spider_page_count`` 0 (requests in
   flight count against it, so a crawl stops at exactly the limit;
   :ref:`page limit <page-limit>`); ``log_stats_interval_secs`` 60;
   ``idle_poll_interval_ms`` 1000.
:Extension point: None by design. New behaviour goes into a plug-in; the engine
   only grows when a new hook is needed in the protocol, and then every chain
   and the whole-crawl test change with it.
