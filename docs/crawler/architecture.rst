Architecture overview
=====================

This document describes the architecture of the ``crawl`` library and how
its components interact. The picture is Scrapy's, drawn for this codebase:
the engine in the middle, every other component behind a trait with a
default, and requests circulating clockwise. The library needs no database;
the one store drawn, ``SqliteScheduler``, is a scheduler a program opts
into.

.. figure:: ../_static/imgs/architecture-1.svg
   :alt: The crawl library's architecture in the style of the Scrapy overview: the engine in the centre, scheduler on the left, downloader above, spiders on the right, item pipelines below, with the eight numbered data-flow steps, and SqliteScheduler as an opt-in scheduler a user adds
   :figclass: dgm arch-overview
   :target: ../_static/imgs/architecture-1.svg

   **The crawl data flow, drawn as Scrapy draws its own.** Requests circulate
   engine → scheduler → engine → downloader → engine → spider → engine; items
   leave through the pipelines. Extensions watch the whole loop through signals
   without touching it. The dashed scheduler above is opt-in: a program gives
   it to the builder in place of the in-memory default.

Data flow
---------

The data flow is controlled by the execution engine, and goes like
this:

1. The engine gets the initial requests from the spider's ``start_requests``,
   passes them through the spider middlewares' ``process_start_requests``, and
   offers each to the scheduler.
2. The scheduler records each request's fingerprint and queues it by priority
   (``enqueue``).
3. The engine asks the scheduler for the next request (``next``) and spawns a
   worker for it, up to ``concurrent_requests`` at once.
4. The worker sends the request through the downloader middlewares
   (``process_request``, in registration order) to the downloader, which takes
   a per-domain permit and fetches it.
5. The downloader's response comes back through the downloader middlewares
   in reverse order (``process_response``; ``process_error`` on failure, which is
   where retry lives).
6. The response goes through the spider middlewares (``process_input``) into
   the spider's ``parse``.
7. The spider's outputs, items and new requests, come back through the spider
   middlewares in reverse (``process_output``, from the last middleware
   registered to the first).
8. Items go through the item pipelines; new requests go back to the engine
   loop, which offers them to the scheduler, and the process repeats from
   step 3 until the queue is empty and nothing is in flight. Then the
   spider's ``idle`` hook may re-seed it, or ``run_forever`` keeps polling.

Every step emits a signal on a broadcast bus that extensions observe; the
bus is one-way and never blocks a worker.

.. _context:


Context
-------

One process, one crawl: this page is the ``crawl`` library, embedded in a
program of its user's own or in a one-off ``gns crawl start``. The gns
service, which schedules crawls and serves an HTTP API, is another user of
the library (:doc:`/service/index`). The operator drives a crawl from a
shell; a Rust developer embeds it as a library. Everything it talks to
outside the process is drawn with a dashed border.

.. figure:: ../_static/imgs/architecture-2.svg
   :alt: One crawling process, the gns CLI or a program of your own over the crawl library, with its actors and external systems; SQLite is opt-in
   :figclass: dgm
   :target: ../_static/imgs/architecture-2.svg

   **Who talks to what.** For a one-off crawl the CLI is the operator's entry; a
   developer's own binary replaces it and calls the same builder. SQLite is
   opt-in: a directory the process owns only when a program gives the crawl a
   ``SqliteScheduler`` (``gns crawl start --db`` does), and what then lets a
   crawl be interrupted and resumed.

A one-off crawl has no daemon, no HTTP API and, by default, no database.
State that outlives a run lives in at most three places: the embedded
SQLite database directory (queue and seen set, only when a ``SqliteScheduler`` is
given, as ``--db`` does), the HTTP cache directory (only with ``httpcache_enabled``), and the
JSON lines file the crawl writes. The first and the last are described in
:ref:`section 4 <data>`.

.. _architecture:


Layers and dependencies
-----------------------

Six bands, dependency pointing down. Each band is a directory or a small set of
modules in ``crawl/src``. The engine sits in the middle and is the only place
the plug-in traits are called; everything below it is a trait or a plain data
type.

.. figure:: ../_static/imgs/architecture-3.svg
   :alt: Layered architecture of the workspace with dependency arrows pointing down and one arrow pointing up
   :figclass: dgm
   :target: ../_static/imgs/architecture-3.svg

   **Dependencies point down.** ``CrawlContext`` lives in its own module below
   both the assembly layer and the engine, so nothing imports upward: the
   engine and the extension trait both read the context from there rather than
   from the module that calls them.

Three things the map shows that prose usually hides:

- **The engine owns every call into a plug-in.** Middlewares, pipelines,
  spiders and schedulers never call each other. Adding behaviour means adding a
  trait impl, never an engine branch. The CONTRIBUTING file states this rule;
  the diagram shows it is true today.
- **Chains are the only ordering mechanism.** There are no numeric priorities
  as in Scrapy. Order is registration order, defaults first, and the builder is
  the only place that order is decided.
- **Signals are one-way and lossy by design.** The bus is a tokio broadcast
  channel; a slow extension misses events rather than slowing a worker. Section
  :ref:`3.9 <c-signals>` shows what that costs.

.. _plugs-in:

What plugs in
-------------

Every part of a crawl is a trait the engine calls through ``Arc<dyn …>``, with
a builder method and a default that needs nothing else. A program replaces
or adds any of them when it builds the crawl; the engine never branches on
which it was given, and a new kind of part gets the same: a trait and a
builder method, never a setting the engine reads.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Part
     - Trait
     - Builder method
     - Default
   * - Spider
     - ``Spider``
     - ``Crawler::builder(spider)``
     - none: the crawl's own (``LinkSpider``, ``RuleSpider`` and
       ``MetaSpider`` are ready-made)
   * - Scheduler
     - ``Scheduler``
     - ``scheduler(Arc<dyn Scheduler>)``
     - ``MemoryScheduler``; ``SqliteScheduler`` (``sqlite``) is opt-in
   * - Duplicate filter
     - ``DupeFilter``
     - ``MemoryScheduler::with_filter``
     - ``MemoryDupeFilter``
   * - Downloader
     - ``Downloader``
     - ``downloader(Arc<dyn Downloader>)``
     - ``HttpDownloader``
   * - Downloader middleware
     - ``DownloaderMiddleware``
     - ``downloader_middleware``
     - the built-in chain (:doc:`downloader-middleware`)
   * - Spider middleware
     - ``SpiderMiddleware``
     - ``spider_middleware``
     - the built-in chain (:doc:`spider-middleware`)
   * - Item pipeline
     - ``ItemPipeline``
     - ``pipeline``
     - none
   * - Exporter
     - ``Exporter``
     - ``exporter``, ``feed``
     - none; ``FeedExporter`` writes files and streams
   * - Extension
     - ``Extension``
     - ``extension``
     - ``LogStats``

``without_defaults()`` leaves out the default middlewares (all but sign-in)
and extension, so a program assembles the chain itself. :doc:`extending` says what each
trait asks of an implementation.

**SQLite is opt-in.** It is reached only through the ``sqlite``
feature, which is off by default, and today only the scheduler uses it:
``SqliteScheduler``, a durable queue, duplicate set and claims that let a
crawl resume and several schedulers share one queue (:doc:`jobs`). An
item pipeline, a duplicate filter and extensions that
keep a crawl's state and stats there are planned, not built; each will be a
part a program adds the same way. Nothing in the engine knows a store
exists.

**gns is one user.** The gns service builds its crawler and spiders on the
library and plugs its own parts into these doors: its spiders, scheduler
wrappers such as the per-host budget, and its store's sink as an exporter,
with the model worker's sentiment plugged into that sink. It never adds a
branch to the engine; what it needs that any crawler would want is added
to ``crawl`` as a general extension point first.

.. _components:


Components
----------

In dependency order: the data types first, then the plug-ins the engine calls,
then the engine, the assembly, and the binary. Every subsection follows the
same template so a reader can compare bounds and failure modes across
components.

========================== =============================================
Component                  Page
========================== =============================================
Request, Response, Item    :doc:`request-response`, :doc:`items`
Settings and Error         :doc:`settings`, :doc:`exceptions`
Scheduler and DupeFilter   :doc:`scheduler`
Downloader and SlotManager :doc:`downloader`
Downloader middleware      :doc:`downloader-middleware`
Spider                     :doc:`spiders`
Spider middleware          :doc:`spider-middleware`
Item pipelines             :doc:`item-pipeline`
Signals and extensions     :doc:`extensions`, :doc:`signals`
Stats                      :doc:`stats`
CrawlerBuilder and Engine  :doc:`api`
gns CLI                    :doc:`../cli/commands`
========================== =============================================

.. _flows:


Data flows in detail
--------------------

Four paths, each drawn as lanes with numbered steps and the function at each
step, so the code can be followed with the diagram open.

.. _f-page:


One page, end to end
--------------------

.. figure:: ../_static/imgs/architecture-4.svg
   :alt: Sequence: engine loop pops a request, a worker runs it through downloader middlewares, slot manager, site, response middlewares, spider middlewares, spider, pipelines, and hands new requests back to the loop
   :figclass: dgm
   :target: ../_static/imgs/architecture-4.svg

   **Thirteen hops, three of them on the loop task.** Steps 1, 2 and 13 run on
   the engine's own task; everything between runs inside one of up to sixteen
   worker tasks. That split is the whole concurrency design.

#. ``crawl_loop`` calls ``scheduler.next()`` (``engine.rs``).
#. ``start_worker`` spawns ``process(context, request, pages, reservation)``
   into the ``JoinSet``.
#. ``download()`` walks ``DownloaderMiddlewareChain::download``, which runs
   each ``process_request`` in order (``middleware/downloader.rs``).
#. The walk calls ``downloader.fetch(&request)``; ``download()`` races the
   whole walk against the cancel token (``engine.rs``).
#. ``HttpDownloader::fetch`` takes the domain permit, sends, reads the body
   (``http.rs``).
#. Emits ``ResponseDownloaded`` (``engine.rs``).
#. The same walk runs ``process_response`` in reverse
   (``DownloaderMiddlewareChain::download``).
#. ``scrape()`` runs ``SpiderMiddlewareChain::process_input``; emits
   ``ResponseReceived``.
#. ``spider.parse(response.clone())`` (``scrape``).
#. ``process_output`` in reverse: depth annotates and cuts, offsite drops
   (``scrape``).
#. Each ``Output::Item`` goes through ``process_item`` →
   ``PipelineChain::process`` (``process_outputs``).
#. The worker returns ``WorkerResult { requests, responses: 1 }``
   (``process``).
#. Back on the loop, ``schedule()`` enqueues each request and emits
   one ``RequestsScheduled`` for the page, the URLs it accepted and those
   its duplicate filter refused (``schedule``).

.. _f-lifecycle:


Startup and shutdown
--------------------

.. checked-by: the_stated_signal_order_is_the_order_a_crawl_emits

.. figure:: ../_static/imgs/architecture-5.svg
   :alt: Lifecycle sequence: run spawns the dispatcher, open calls extensions, scheduler, pipelines, exporters, then the spider, and schedules start requests; the loop runs; close calls exporters, pipelines, scheduler, then the spider; dispatcher drains and closes extensions
   :figclass: dgm
   :target: ../_static/imgs/architecture-5.svg

   **Open outward, close inward.** The dispatcher is the first thing up and the
   last thing down, so extensions see ``EngineStarted`` and ``EngineStopped``
   both; pipelines close in reverse of open.
