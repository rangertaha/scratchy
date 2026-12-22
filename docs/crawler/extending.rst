Extension points
================

For the two middleware traits the framework's own implementations, one file
each under ``crawl/src/middleware/builtin/``, double as templates, and that
module's documentation lists the steps.

.. _extending:

The traits and the seams that are not traits. For each: what it is for, exactly
what a human adds, and which test notices if a step is skipped. Where no test
notices, that is said. Each trait has a default in the library that needs
nothing else, a database included; :ref:`plugs-in` lists them with their
builder methods. A program that wants storage adds it through these same
doors (``SqliteScheduler`` through ``scheduler``), and so does gns.

.. figure:: ../_static/imgs/extending.svg
   :alt: Extension points on the architecture map, each with the builder method that registers it
   :figclass: dgm
   :target: ../_static/imgs/extending.svg

   **Every trait has one door.** There is no registry, no plugin discovery, and
   no priority number; registration order is the only ordering.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Extension point
     - For
     - A human adds
     - What fails if a step is forgotten
   * - ``Spider`` :mark:`spider.rs`
     - A new site or content type
     - A struct with ``name``, ``start_requests``, ``parse``; optionally
       ``allowed_domains``, ``idle``. Mark re-seeds ``without_filter()``.
     - Nothing in the framework. Write a whole-crawl test against wiremock like
       ``tests/it/crawl.rs``. If ``allowed_domains`` is empty, offsite is
       disabled: the crawl leaves the site.
   * - ``Scheduler`` :mark:`scheduler/mod.rs`
     - A broker, a different store, a different order
     - ``enqueue`` (return ``false`` for duplicates, record even when
       ``dont_filter``, but store nothing and return ``false`` for a second
       offer of an offer id, ``request::OFFER_KEY``, already stored), ``next``,
       ``len``; store ``Request`` as JSON;
       ``ack_outcome`` if a claim on a stored request can lapse, answering
       ``AckOutcome::NotHeld`` for an acknowledgement that deleted nothing
       because another holder has the row; ``ack_many`` if a batch of
       acknowledgements can be one call to the store (the default calls
       ``ack_outcome`` for each). Register with ``.scheduler(Arc::new(..))``.
     - The contract is ``assert_contract`` in ``scheduler/mod.rs``, which both
       built-in schedulers run from their tests; it is crate-private, so copy
       its assertions into a test of your scheduler. If ``dont_filter`` is
       ignored, retries and re-seeds are silently rejected and
       ``idle_hook_can_reseed_the_crawl``-style tests fail. Left at its
       default, ``ack_outcome`` answers ``Forgotten`` for every
       acknowledgement, so a page fetched twice goes uncounted in
       ``scheduler/acks_not_held``; a scheduler wrapping another that delegates
       only ``ack`` loses the wrapped scheduler's answer.
   * - ``DupeFilter`` :mark:`dupefilter.rs`
     - Bloom filter, TTL, shared set
     - ``seen(&Request) → bool``, ``len``; pass to
       ``MemoryScheduler::with_filter``.
     - Nothing. The contract check
       ``rejects_a_duplicate_unless_it_asks_not_to_be`` (``scheduler/mod.rs``)
       runs only inside the crate, against the default filter; copy its
       assertions into a test of ``MemoryScheduler::with_filter`` given your
       filter.
   * - ``Downloader`` :mark:`downloader/mod.rs`
     - Headless browser, recorded fixtures, a proxy fleet
     - ``fetch(&Request) → Result<Response>``; map timeouts to
       ``Error::Timeout`` so retry works; keep per-domain limits yourself or
       reuse ``SlotManager``.
     - Retry stops retrying timeouts if they are not ``Error::Timeout``;
       ``full_crawl_applies_default_middlewares`` asserts ``retry/count == 2``
       and would catch it only if the test used your downloader.
   * - ``DownloaderMiddleware`` :mark:`middleware/downloader.rs`
     - Caching, signing, proxies, custom retry
     - Implement the hooks you need (all default to pass-through). Registered
       last, so it runs after retry on requests and before it on responses.
     - ``custom_middleware_can_short_circuit_downloads`` (``tests/it/crawl.rs``)
       is the template. A middleware that returns ``Err`` on either path is
       offered to ``process_error``, as a download error is, so retry can act
       on it (``middleware_request_errors_are_offered_to_retry``). A middleware
       that fetches something of its own sends it through
       ``DownloaderMiddlewareChain::download`` with a ``DownloadObserver``;
       ``tests/it/one_walker.rs`` fails on any other walk through the hooks.
   * - ``SpiderMiddleware`` :mark:`middleware/spider.rs`
     - Filtering outputs, annotating requests, rate-limiting per page
     - ``process_input`` (Err drops the page) and/or ``process_output`` (return
       the survivors).
     - Nothing; add a unit test at the bottom of the middleware's own file
       under ``middleware/builtin/``, as ``depth.rs`` does. Dropping an
       ``Output::Item`` here loses it silently without a signal.
   * - ``ItemPipeline`` :mark:`pipeline/mod.rs`
     - Validation, dedupe, enrichment
     - ``process_item``; ``open``/``close`` for resources. Return
       ``Drop{reason}`` to reject.
     - Nothing; the ``Collect`` pipeline in ``tests/it/crawl.rs`` is the smallest
       test double. A pipeline that writes items out through a buffer must
       flush it in ``close``, or the output is truncated with no error. No test
       can hold a pipeline to that: the buffer is inside the pipeline, where
       the engine never looks, and a flush left out is code that is not there.
       What the engine owes it is tested: every pipeline is closed, and a close
       that fails fails the crawl
       (``a_pipeline_that_fails_to_close_fails_the_crawl``). A pipeline also
       has no ``flush`` for a persistent crawl to wait on, so the page whose
       items it holds is acknowledged before they are written; write items out
       through an ``Exporter`` instead.
   * - ``Extension`` :mark:`extension.rs`
     - Metrics, alerts, tracing exporters, auto-throttle
     - ``open(&CrawlContext)`` to grab ``Arc``\ s into a ``OnceLock``,
       ``on_signal``, ``close``.
     - Nothing. A slow ``on_signal`` delays only its own extension, which
       loses the signals its queue cannot hold once it falls ``signal_buffer``
       (4096) behind, counted in ``engine/signals_lagged`` (signals, not the
       URLs a ``RequestsScheduled`` carries). The crawl's own
       counters are unaffected, since :finding-closed:`F3` moved them off the
       bus. Once the crawl has closed, ``run`` waits at most
       ``engine::SIGNAL_DRAIN_LIMIT`` for the rest of the signals and
       ``engine::EXTENSION_CLOSE_LIMIT`` for each ``close``, then cancels what
       is still running and counts the signals in
       ``engine/signals_undelivered``.
   * - ``Exporter`` :mark:`export/mod.rs`
     - A destination that is not a document: a message bus, a database, a
       webhook
     - ``name`` and ``export(&Item)``, answering ``ExportFlow::Written``,
       ``ExportFlow::Stop`` when the destination is gone for good, or ``Err``
       for one item that could not be written (counted in ``exporter/errors``);
       ``flush``, answering ``Durability::Durable`` once what it accepted has
       left the process, ``Pending`` of a ``Landing`` while it is in a batch
       still to be written (landing or dropping its ``Lander`` by the end of
       ``close``), and ``AtClose`` when nothing does before close;
       ``open`` and ``close`` for the connection; ``abandon`` if it publishes
       at close. Register with ``CrawlerBuilder::exporter``.
     - ``close`` runs even when ``open`` never did, because an earlier exporter
       failed to open, and must then do nothing. A crawl over a persistent
       queue calls ``flush`` before it forgets a page whose items it accepted,
       so an exporter that answers ``Durable`` while items are still in its
       buffer lets a killed crawl lose them. ``flush`` has no default, so
       leaving it out does not compile; it used to answer ``Durable``, which
       lost exactly those items. An exporter that publishes at close and leaves
       ``abandon`` at its default publishes an empty result over the last one
       when the crawl never started. Templates:
       ``a_failing_or_panicking_exporter_costs_only_itself``,
       ``an_exporter_that_fails_to_close_fails_the_crawl`` and
       ``an_exporter_can_stop_a_crawl_whose_output_is_gone`` in
       ``tests/it/crawl.rs``, and the two refusal checks every built-in exporter
       runs, ``a_refused_item_is_never_delivered`` and
       ``a_refused_items_page_is_never_acknowledged`` in ``export/mod.rs``;
       they are crate-private, so copy them into a test of your exporter with a
       destination that refuses.
   * - ``ItemFormat`` :mark:`export/format.rs`
     - A new document format for files and buckets
     - ``name`` and ``encode(&Item)``; ``begin`` for what precedes the first
       item, ``finish`` for a trailer, ``line_framed`` for a format whose
       records are lines. Pair it with a storage in ``FeedExporter::new``.
     - ``begin`` is handed the ``ExistingDocument`` when a crawl appends. A
       format that ignores it writes a second header or prologue into the
       middle of the file, and one that cannot append must return an error, as
       CSV does in
       ``csv_append_declaring_another_order_than_the_file_is_refused``. Left
       ``false``, ``line_framed`` lets the first appended record join a partial
       last line. That error must never quote the existing document;
       ``no_append_refusal_repeats_the_file`` is the test to copy.
   * - ``Storage`` :mark:`export/storage.rs`
     - Another place a document is written: a cloud bucket, FTP
     - ``name`` and ``open()``, returning ``Opened`` with the ``sink`` to write
       to, the ``existing`` document when appending onto content, and whether
       the destination is a ``stream``.
     - ``stream`` decides per-item flushing: wrong one way, a pipe's reader
       gets items only at close; wrong the other, every item costs a flush
       (``only_a_stream_is_flushed_per_item``). ``existing`` left ``None`` on
       an append makes CSV write its header again. A sink that publishes at
       close must honour ``ByteSink::abandon``, or a crawl that never started
       replaces the old document with an empty one, and must answer ``false``
       from ``ByteSink::durable_on_flush``, or a persistent crawl forgets pages
       whose items a killed process never published.
   * - Default component :mark:`crawler.rs`
     - Making a plug-in part of the standard set
     - One ``push`` in the ``if self.defaults`` block, gated on a new setting;
       a stat key; a line in the README table.
     - ``full_crawl_applies_default_middlewares`` asserts each default's
       counter; extend it or the new default is untested.
   * - Settings key :mark:`settings.rs`
     - Configuring any of the above
     - Field with doc, default in ``Default``, check in ``validate()`` if zero
       is meaningless, exactly one reader, a commented-out line at its default
       in ``crawl/config/settings.default.toml`` (``DEFAULT_TOML``), and, for a
       duration, a place in the ten-year bound of ``validate()``.
     - Nothing fails for a setting nothing reads, as ``bot_name`` was until
       :finding-closed:`F12`; a key missing from
       ``crawl/config/settings.default.toml`` or the settings reference fails
       ``every_setting_is_in_the_example_file_and_the_reference``, a line there
       at another value than the default fails
       ``the_defaults_file_is_every_default_commented_out``, and a duration
       left out of the bound fails ``validate_bounds_every_duration``.
       ``toml_overrides_only_given_keys`` only checks parsing.

The recurring gap is visible in the last column: the framework tests its own
defaults thoroughly and tests nothing about what a user adds, which is correct
for a library. The one structural risk is the settings row: a new key with no
reader compiles, validates, documents itself, and does nothing.

**gns builds on these.** gns, one user of the library, plugs its spiders,
scheduler wrappers and store sink into the doors above, and has extension
points of its own, such as its CLI commands and its pipeline stages. Those
are gns's, not the library's: :doc:`../service/architecture` and
:doc:`../cli/commands` describe them.

.. _hook-lifetimes:

How long the engine waits for a hook
------------------------------------

A plug-in that never returns cannot keep a cancelled crawl from ending. Every
call the engine makes into a ``Spider``, a middleware, an ``ItemPipeline``, an
``Exporter``, an ``Extension`` or the ``Scheduler`` goes through one routine,
``supervised`` in ``engine.rs``, and ``tests/it/hung_plugins.rs`` fails on a call
that does not. What a hook may rely on, and what it must not:

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Hooks
     - Waited for
     - When the engine stops waiting
   * - ``Extension::open``, ``Scheduler::open``, ``ItemPipeline::open``,
       ``Exporter::open``, ``Spider::opened``,
       ``SpiderMiddleware::process_start_requests``
     - Until the crawl is cancelled; no limit. Each runs in a task of its own.
     - The hook is aborted at its next ``.await``, the crawl closes as
       ``cancelled`` without fetching anything, every exporter whose open began
       is abandoned, and every exporter is closed. A panic fails the open.
   * - The downloader middlewares and the downloader; ``Spider::idle``
     - Until the crawl is cancelled; no limit.
     - The download is dropped and its request goes back to the queue; the idle
       hook is dropped and the crawl closes as cancelled.
   * - ``SpiderMiddleware::process_input`` and ``process_output``,
       ``Spider::parse``, ``ItemPipeline::process_item``, ``Exporter::export``
     - No limit while the crawl runs. Once the crawl loop has ended (a cancel,
       the page limit, a failed scheduler), ``engine::WORKER_DRAIN_LIMIT`` = 5
       s.
     - Counted in ``engine/hooks_given_up``, and the page goes back to the
       queue, links found so far included. A middleware or ``parse`` is
       dropped. A pipeline or exporter is left running, not aborted, so it
       never stops half-way through an item; a resumed crawl may write that
       page's items twice. A worker still busy a second later is stopped and
       counted in ``engine/workers_stopped``.
   * - ``Scheduler::enqueue``, ``next``, ``ack``, ``unhandled``;
       ``Exporter::flush``
     - ``engine::PLUGIN_CALL_LIMIT`` = 60 s, cancelled or not.
     - Counted, and the call fails as that call's errors always do: a failed
       ``ack`` or ``flush`` keeps the page's row for a resumed crawl. A
       ``next``, or an ``enqueue`` with the same requests, given up on is
       asked again, each call with the whole limit, until the scheduler has
       answered no call for ``scheduler_silence_limit_secs`` (300 s); then it
       fails, which ends the crawl. A flush that outlasted the limit once is
       not waited for again, nor, once the crawl is stopping, a scheduler with
       a call given up on since its last answer. A call answering
       ``Error::SchedulerConflict`` did nothing, and every one but ``open``
       and ``close`` is asked again, 50 ms times the conflicts in a row
       apart (up to 500 ms), until it answers anything else or a minute of
       conflicts alone has passed (``engine::SCHEDULER_CONFLICT_LIMIT``).
   * - ``Exporter::close``
     - ``exporter_close_limit_secs`` each (``engine::PLUGIN_CALL_LIMIT``
       unless the crawl's builder gives its exporters longer), cancelled or
       not, in a task of its own.
     - As below.
   * - ``ItemPipeline::close``, ``Scheduler::close``, ``Spider::closed``
     - ``engine::PLUGIN_CALL_LIMIT`` each, cancelled or not, in a task of its
       own.
     - Counted, aborted, and a failed close: the crawl is reported as failed
       and the rows held for the exporters stay. The next one is still closed.
       ``Spider::closed`` is only logged.
   * - ``Extension::on_signal``, ``Extension::close``
     - After the crawl closes, ``engine::SIGNAL_DRAIN_LIMIT`` for the signals
       and ``engine::EXTENSION_CLOSE_LIMIT`` per ``close``, 5 s each.
     - Counted and aborted; see :doc:`Extensions <extensions>`.

So a hook that does I/O should still set its own timeouts: nothing but a cancel
ends an ``open``, a ``parse`` or a ``process_item`` while the crawl runs, and a
crawl nobody cancels waits for it. A ``close`` should do what matters most
first, since past the limit it is cut short at its next ``.await``.

.. _hook-panics:

When a hook panics
------------------

A panic in a plug-in never ends ``Crawler::run`` without closing the crawl.
``supervised`` catches the panic of every call it makes, whether the call runs
inline or in a task of its own, and the panic becomes what a failure of that
call already means. The crawl then closes as usual: every exporter, every
pipeline, the scheduler and every extension is closed, what the exporters
accepted is flushed, and ``run`` returns the report. ``tests/it/hung_plugins.rs``
panics in every hook in turn and holds the crawl to the table below, and its
source scan fails on a plug-in call made anywhere but inside ``supervised``.
Before this, a panic in ``Spider::idle`` or in a call to the scheduler unwound
``run``, and a file feed lost every item it had counted as scraped. What a
plug-in may rely on:

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Hooks
     - What the panic becomes
     - Counted in
   * - ``Extension::open``, ``Scheduler::open``, ``ItemPipeline::open``,
       ``Exporter::open``, ``Spider::start_requests``, ``Spider::opened``,
       ``SpiderMiddleware::process_start_requests``
     - The open fails: nothing is fetched, every exporter whose open began is
       told so (``Exporter::abandon``, whose own panic is only logged), every
       exporter is closed, and the crawl is reported as an error.
     - ``engine/hook_panics``
   * - ``Scheduler::next``, ``Scheduler::enqueue``
     - The call fails, which ends the crawl with an error, as a scheduler error
       does. The page whose links were being stored stays claimed.
     - ``engine/hook_panics``
   * - ``Scheduler::ack``, ``Scheduler::unhandled``
     - The call fails, and the row stays claimed for a resumed crawl; the crawl
       goes on.
     - ``engine/hook_panics``
   * - ``Spider::idle``, and the spider middlewares over the requests it
       returns
     - The crawl ends with an error. An ``Err`` from ``idle`` is only logged; a
       panic is a bug in the spider.
     - ``engine/hook_panics``
   * - The downloader middlewares and the downloader;
       ``SpiderMiddleware::process_input`` and ``process_output``,
       ``Spider::parse``
     - The worker fails, before the page's first export: the page is fetched
       once more, and a second panic abandons it, which fails the crawl.
     - ``engine/hook_panics``, and ``engine/worker_failures``
   * - ``ItemPipeline::process_item``
     - That item is lost, reported as ``ItemError``; the page's other items
       carry on.
     - ``pipeline/panics``
   * - ``Exporter::export``, ``Exporter::flush``
     - That exporter's failure on that item or that flush; the other exporters
       keep theirs. A failed flush holds the page's row until the exporters
       have closed.
     - ``exporter/panics``
   * - ``Exporter::close``, ``ItemPipeline::close``, ``Scheduler::close``
     - The close fails, which fails the crawl; the next one is still closed.
     - ``engine/hook_panics``
   * - ``Spider::closed``
     - Logged; the reason is already final.
     - ``engine/hook_panics``
   * - ``Extension::on_signal``, ``Extension::close``
     - Logged; the other extensions keep their signals.
     - ``extension/panics``

The engine does not undo what the panicking hook was in the middle of, and goes
on calling that plug-in as before. A plug-in whose state a panic can leave
half-changed, shared between its calls, must keep it consistent itself, as it
would across an ``Err``: a ``std::sync::Mutex`` it held while panicking is
poisoned for its next call.

.. rst-class:: mut

Source of truth: the ``crawl`` and ``cli`` crates in this repository. File
paths in the diagrams name the module that owns each mechanism; open the file
for the current line.
