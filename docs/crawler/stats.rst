Stats collection
================

The statistics collector mirrors Scrapy's: one mutex-guarded map of named
counters, gauges and labels, shared by every component through
``Arc<Stats>``, readable during the run through ``Crawler::stats()`` and
snapshotted into the final ``CrawlReport``.

.. _c-stats:

**Responsibility.** One mutex-guarded map of named counters, gauges and labels,
snapshotted into the final report.

.. figure:: ../_static/imgs/stats.svg
   :alt: One write path into Stats: middlewares, the engine, and the engine's own signal emissions all write directly and synchronously
   :figclass: dgm
   :target: ../_static/imgs/stats.svg

   **One door into the map.** Every counter is written directly and
   synchronously, including the core ones, which ``CrawlContext::emit`` records
   before it hands the signal to the bus. Extensions still receive signals and
   a slow one may still miss some, but that no longer affects the crawl's own
   numbers. This closed :finding-closed:`F3`, where the counters Scrapy users
   look at first were the ones travelling over the lossy bus.

.. rst-class:: spec

:Where it lives: ``crawl/src/stats.rs``. Shared as ``Arc<Stats>`` in
   ``CrawlContext``, readable during a run through ``Crawler::stats()``.
:Invariants: ``add`` on a non-integer key overwrites it with the delta; ``max``
   likewise. Keys are free strings; nothing checks spelling.
:Bounds: Unbounded key space; status-code keys are created per distinct status.
:Extension point: Any component holding the ``Arc`` can write. New counters
   need no registration; the full key list is in :ref:`4.5 <d-stats>`.

.. _d-stats:

Every key the workspace writes
------------------------------

Every key the workspace writes, grouped by writer. All of them are written
directly and synchronously, so all of them are exact. Keys once marked "bus"
arrived through the signal channel and could undercount under lag; that was
:finding-closed:`F3`, and the engine now records them at the point it emits
each signal.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Key
     - extractor
     - Path
     - Writer
   * - ``start_time``, ``finish_time``
     - text (unix seconds)
     - direct
     - ``engine.rs``
   * - ``finish_reason``, ``elapsed_time_seconds``
     - text, float
     - direct
     - ``engine.rs``
   * - ``engine/worker_failures``, ``engine/signals_lagged``,
       ``engine/signals_undelivered``, ``engine/hooks_given_up``,
       ``engine/hook_panics``, ``engine/workers_stopped``,
       ``engine/requests_abandoned``, ``engine/requests_unhandled``,
       ``engine/requests_quarantined``, ``engine/scheduler_conflicts``
     - int
     - direct
     - ``engine.rs``
   * - ``engine/settles``
     - int
     - direct
     - ``engine.rs``
   * - ``engine/settle_seconds_p50``, ``engine/settle_seconds_p95``,
       ``engine/settle_seconds_p99``
     - float
     - direct
     - ``engine.rs``
   * - ``pipeline/stopped``, ``pipeline/panics``, ``exporter/stopped``
     - int
     - direct
     - ``engine.rs``
   * - ``item_undelivered_count``
     - int
     - direct
     - ``engine.rs``
   * - ``exporter/errors``, ``exporter/panics``
     - int
     - direct
     - ``engine.rs``
   * - ``extension/panics``
     - int
     - direct
     - ``engine.rs``
   * - ``scheduler/enqueued``, ``dupefilter/filtered``,
       ``downloader/request_dropped``
     - int
     - direct
     - ``context.rs``
   * - ``scheduler/acks_not_held``
     - int
     - direct
     - ``engine.rs``
   * - ``downloader/response_count``, ``downloader/response_status_count/<n>``,
       ``downloader/response_bytes``, ``downloader/exception_count``
     - int
     - direct
     - ``context.rs``
   * - ``response_received_count``, ``response_ignored_count``,
       ``item_scraped_count``, ``item_dropped_count``, ``item_error_count``,
       ``spider_exceptions``, ``spider_idle_count``
     - int
     - direct
     - ``context.rs``
   * - ``markup/refused_too_deep``
     - int
     - direct
     - ``markup.rs``
   * - ``retry/count``, ``retry/reason_count/<reason>``, ``retry/max_reached``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``robotstxt/request_count``, ``robotstxt/response_count``,
       ``robotstxt/response_status_count/<n>``, ``robotstxt/error_count``,
       ``robotstxt/forbidden``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``httperror/response_ignored_count``,
       ``httperror/response_ignored_status_count/<n>``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``offsite/filtered``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``offsite/seed_allowed``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``signin/url_credentials_ignored``
     - int
     - direct
     - ``middleware/builtin/signin.rs``
   * - ``robotstxt/redirect_loop``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``robotstxt/crawl_delay_ms``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``robotstxt/crawl_delay_refused``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``downloader/crawl_delay_ms``
     - int
     - direct
     - ``downloader/http.rs``
   * - ``robotstxt/stale_rules_kept``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``robotstxt/unreachable_allowed``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``robotstxt/forbidden_undecided``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``depth/filtered``, ``request_depth_max``, ``request_depth_count/<n>``
     - int
     - direct
     - ``middleware/builtin/``
   * - ``redirect/count``, ``redirect/reason_count/<n>``,
       ``redirect/max_reached``
     - int
     - direct
     - ``middleware/builtin/redirect.rs``
   * - ``metarefresh/count``, ``metarefresh/reason_count/<n>``,
       ``metarefresh/max_reached``
     - int
     - direct
     - ``middleware/builtin/metarefresh.rs``
   * - ``urllength/request_ignored_count``
     - int
     - direct
     - ``middleware/builtin/urllength.rs``
   * - ``cookies/evicted``
     - int
     - direct
     - ``middleware/builtin/cookies.rs``
   * - ``httpcache/hit``, ``httpcache/miss``, ``httpcache/store``,
       ``httpcache/error``, ``httpcache/full``
     - int
     - direct
     - ``middleware/builtin/httpcache.rs``

.. rst-class:: note

**Reading the counters by status or reason.** A key ending in ``<n>`` or
``<reason>`` breaks a counter down, and its members add up to that counter
exactly: ``downloader/response_status_count/*`` to
``downloader/response_count``, ``retry/reason_count/*`` to ``retry/count``,
``redirect/reason_count/*`` to ``redirect/count``,
``metarefresh/reason_count/*`` to ``metarefresh/count``,
``robotstxt/response_status_count/*`` to ``robotstxt/response_count``, and
``httperror/response_ignored_status_count/*`` to
``httperror/response_ignored_count``. ``request_depth_count/*`` is the one
breakdown with no counter of its whole. Each family's ``Sum`` in ``MAPPING``
declares this, and ``every_breakdown_adds_up_to_its_total`` runs a crawl that
reaches each family and fails if one does not add up.
``robotstxt/response_status_count/<n>`` counts every ``robots.txt`` fetch that
ended in a response, 200 included, by the status of the response it ended in,
its redirects followed; it once left out the successes. A fetch that timed out
or failed to connect, once the retries were spent, has no status and counts in
``robotstxt/error_count`` instead, and one abandoned after more than five
redirects in ``robotstxt/redirect_loop``. Every ``robots.txt`` fetch, counted
in ``robotstxt/request_count``, ends in exactly one of those three.

.. rst-class:: note

**Reading the depth counters.** ``request_depth_count/<n>`` and
``request_depth_max`` count requests the depth middleware kept, not pages
fetched. The URL-length and offsite filters run later on the same output path
and the duplicate filter after them, so a crawl with off-site links shows a
depth count higher than ``scheduler/enqueued``; the two differ by no one
counter, because ``scheduler/enqueued`` also counts start requests and the
retries and redirect targets the downloader middlewares send again, which never
pass the depth middleware. This is deliberate and matches Scrapy: the two
middlewares answer different questions, one recording how deep the spider's
links reached and the other how many were followed. Recorded as
:finding-closed:`F14`, since resolved as documentation.

.. rst-class:: note

**Reading the settle times.** ``engine/settles`` counts the pages the crawl
loop settled: what a page's worker found enqueued in one call, its items made
durable by the exporters, then the page acknowledged, in that order. Pages
settle concurrently, each counting against ``concurrent_requests`` until it is
settled, and a page's time includes waiting for an exporter's write that
another page's flush began. ``engine/settle_seconds_p50``, ``_p95`` and ``_p99``
are the percentiles of the time one settle took, from a histogram kept at two
significant figures, written on each heartbeat and as the loop ends; the
Prometheus endpoint shows them as ``gns_engine_settle_seconds`` with a
``quantile`` label. ``make bench`` reports them (see ``CONTRIBUTING.rst``).

.. rst-class:: note

**Reading the request counters.** ``engine/requests_abandoned`` counts requests
given up on after their worker failed twice; each is acknowledged and lost.
``engine/requests_unhandled`` counts requests the spider returned
``Error::Unhandled`` for, such as a ``RuleSpider`` request naming a callback
nothing is registered under, which is what a queued request carries when its
callback was renamed between runs of a persistent crawl. Each of those is left
queued rather than acknowledged, so restoring the callback and resuming fetches
it; until then it is fetched and counted again on every open, without counting
against ``close_spider_page_count``. ``engine/requests_quarantined`` counts the
unhandled requests the scheduler gave up on in this run: ``SqliteScheduler``
quarantines a row on the third run that cannot handle it, and no later run is
handed it (:doc:`Jobs <jobs>` shows how to list and clear them). It is also
counted in ``engine/requests_unhandled``. Either of the first two counters
above zero closes the crawl with an error rather than ``finished``.
``engine/scheduler_conflicts`` counts the times the scheduler answered a
call with a transaction conflict it could not retry its way past, which
crawls sharing a queue, and one crawl's own calls on a store busy under load,
produce; the engine waits briefly and asks again, and only a minute of them
in a row (``engine::SCHEDULER_CONFLICT_LIMIT``) with no other answer between
them gives up: on ``next`` that closes the crawl with an error. ``scheduler/acks_not_held`` counts pages the engine acknowledged that
the scheduler no longer held: the claim on the page's row had lapsed and
another holder was handed the same request, so the page was fetched, and its
items exported, more than once. ``SqliteScheduler`` answers so and logs the
row; ``MemoryScheduler``, and a scheduler of your own that implements only
``ack``, never count it.

.. rst-class:: note

**Reading the download counters.** A ``robots.txt`` fetch is a download and not
a page, and is counted as one, as in Scrapy, whose download counters come from
a downloader middleware and so include it. Each ``robots.txt`` download,
retries and redirect hops included, counts in ``downloader/response_count``,
``downloader/response_status_count/<n>``, ``downloader/response_bytes``,
``downloader/exception_count`` and ``downloader/request_dropped``, and in the
counters of the downloader middlewares it passes: ``retry/*`` when it is
retried, ``httpcache/*`` when the cache is on, ``cookies/evicted``. It never
counts in ``redirect/*`` or ``metarefresh/*``, because the robots middleware
follows its redirects itself; each hop is a download under its 3xx status. It
counts in no page counter: not ``response_received_count``,
``response_ignored_count``, the ``item_*`` counters or ``spider_exceptions``,
not against ``close_spider_page_count``, and no signal about it reaches an
extension. ``robotstxt/request_count`` counts the verdicts fetched, one per
origin per cache period, each of which may be several downloads.

**Reading the** ``Crawl-delay`` **counters.** ``robotstxt/crawl_delay_ms`` is
the longest ``Crawl-delay`` the rules of any origin of the crawl asked and its
requests were held to, a high-water mark; ``downloader/crawl_delay_ms`` sums
how long requests waited for their host's slot past ``download_delay_ms``,
the time those delays cost. A crawl a site slows to a page a minute says so
in both. ``robotstxt/crawl_delay_refused`` counts the requests dropped because
their origin's ``Crawl-delay`` is past ten times ``most_crawl_delay_secs``: a
delay no crawl could keep, read as the origin asking not to be crawled.
``robotstxt/stale_rules_kept`` counts the refetches that failed, with a network
error or a 5xx once the retries were spent, for an origin whose rules the crawl
already held: those rules are obeyed still, not replaced by disallowing
everything, until a refetch gets an answer. A crawl where it keeps rising is
obeying rules that some site can no longer serve.
``robotstxt/unreachable_allowed`` counts the fetches of ``robots.txt`` that
got no answer at all, a network error once the retries were spent, for an
origin with no rules held: the origin is crawled without rules until a
refetch, on the failure's schedule, gets an answer. A server that cannot be
reached for its ``robots.txt`` mostly cannot be reached for its pages either,
which then fail on their own; a crawl where it keeps rising while its pages
are fetched is crawling sites whose ``robots.txt`` it never read.
``robotstxt/forbidden_undecided`` counts the requests dropped because no
verdict on them could be reached. Mostly that is an origin whose ``robots.txt``
could not be read, with no rules held for it: a 5xx or a 429 once the retries
were spent, a downloader middleware that dropped the fetch, or a parser that
panicked on the file. RFC 9309 reads that as disallowing everything, until a
refetch on the failure's schedule gets an answer. A network error is not
counted here: nothing answered, and the origin is allowed without rules
instead (``robotstxt/unreachable_allowed``). It also
counts requests to an origin no ``robots.txt`` URL can be made for, and
requests whose check against a large rule set panicked, each refused, and
requests to an origin whose ``robots.txt`` a replaying HTTP cache
(``httpcache_ignore_missing``) does not hold, each refused as not in the
cache rather than as unread. A crawl
where it keeps rising is being kept off a site whose ``robots.txt`` it cannot
read.

.. rst-class:: note

**Reading the markup counter.** ``markup/refused_too_deep`` counts responses
that were markup but were not parsed, because parsing them would cost minutes:
nested more than 512 levels deep in the tree the HTML parser builds (not as
their tags add up), making the parser create elements and attributes past a
budget that grows with the body, or making it search its open elements tag
after tag past another such budget. The parser itself does the counting, and
its parse is stopped at the point a limit is passed, so the counter cannot be
fooled by markup the parser reads in a mode a model of it would not; the
refused page costs what its parse cost up to there. The parse runs off the
async worker. Such a page gives up its links, title, metadata and meta refresh;
``LinkSpider`` still reports it, with no links. Each response counts once,
although the meta-refresh middleware and the spider both refuse it. A crawl
whose pages stop yielding links with this counter rising is meeting such pages,
not failing to reach them.

.. rst-class:: note

**Reading the item counters.** An item counts in ``item_scraped_count`` only
once the pipelines accepted it, at least one exporter wrote it (a crawl with no
exporters counts it when the pipelines accept it), and no destination reported
itself gone. An item every exporter failed or panicked on, or one a destination
was gone before receiving, is an ``ItemDropped`` signal instead: it counts in
``item_dropped_count`` and also in ``item_undelivered_count``, which separates
items lost from items dropped on purpose. One exporter failing while another
writes the item leaves it scraped, with the failure under ``exporter/errors``,
as Scrapy leaves a feed-storage error. A pipeline panic costs one item and
counts in ``pipeline/panics`` and ``item_error_count``.

.. rst-class:: note

**Reading the panic counters.** No plug-in's panic ends a crawl without closing
it: the engine catches every one and treats it as a failure of that call
(:ref:`what each becomes <hook-panics>`), and counts it once, in one of four
counters. ``pipeline/panics`` counts panics in ``ItemPipeline::process_item``,
``exporter/panics`` panics in an exporter's ``export`` or ``flush``,
``extension/panics`` panics in an extension's ``on_signal`` or ``close``, and
``engine/hook_panics`` every other: the spider's hooks, the middlewares, the
downloader, the scheduler, and the ``open`` and ``close`` of every plug-in. A
panic in a downloader middleware, the downloader, a spider middleware over a
response or ``parse`` also fails its worker, so it counts in
``engine/worker_failures`` as well; its page is fetched once more, and a second
panic abandons it, which ``engine/requests_abandoned`` counts and which closes
the crawl with an error.

.. _prometheus:

Scraping the statistics with Prometheus
---------------------------------------

A crawl that finishes prints its counters in the final ``CrawlReport``. A
``run_forever`` crawl never finishes, so it never prints one, and its numbers
stay in a mutex inside a process nothing can ask. The ``prometheus`` cargo
feature adds an extension that serves them at ``/metrics`` for a monitoring
system to poll:

.. code:: rust

   use std::net::SocketAddr;

   use scratchy::metrics::PrometheusMetrics;
   use scratchy::prelude::*;

   let address: SocketAddr = ([127, 0, 0, 1], 9184).into();
   Crawler::builder(spider)
       .extension(PrometheusMetrics::new(address))
       .build()?;

The feature is off by default because it opens a listening socket, which a
batch crawl has no use for. Enable it with
``crawl = { git = "https://github.com/Rangertaha/gns", features = ["prometheus"] }``.

The listen address is a constructor argument rather than a setting. Every key
in :doc:`settings` changes what a default crawl does; a ``metrics_address``
key would change nothing unless the binary was *also* built with the feature
and the extension was *also* registered, leaving anyone who set it and got no
endpoint unable to tell which of the three steps they had missed.

The endpoint is pulled, not pushed to a gateway. A push gateway exists for
jobs too short-lived to be scraped, which is the opposite of the case here; a
scrape also reads the value at the moment it asks, and reports a dead crawler
by failing rather than by leaving stale values behind for ever.

Binding failure stops the crawl. A crawler whose metrics port is already taken
should say so rather than run for a fortnight with nobody able to see it.

How a key becomes a metric
~~~~~~~~~~~~~~~~~~~~~~~~~~

No statistic key above is a legal Prometheus metric name, and turning each one
into a name of its own would be wrong anyway:
``downloader/response_status_count/200`` and ``.../404`` are not two metrics,
they are one metric at two values of one dimension. Which part of a key names
a metric and which part is a dimension cannot be worked out from the string —
``downloader/response_count`` and ``httpcache/hit`` are structurally identical
and mean different things — so the whole mapping is a table, ``MAPPING`` in
``crawl/src/metrics.rs``, with one row per key. Four shapes cover every key:

=================== ===================================================================== =============================================================
Shape               Example key                                                           Becomes
=================== ===================================================================== =============================================================
``Bare``            ``item_scraped_count``                                                ``gns_items_scraped_total``
``Suffix(l, sum)``  ``downloader/response_status_count/404``                               ``gns_downloader_response_status_total{status="404"}``
``Member(l, v)``    ``httpcache/hit``                                                     ``gns_httpcache_events_total{event="hit"}``
``Label(label)``    ``finish_reason`` (a *text* value)                                    ``gns_crawl_finish_reason_info{reason="finished"} 1``
=================== ===================================================================== =============================================================

Every name starts with ``gns_``, the library's ``metrics::NAMESPACE``,
whichever program runs the crawl.

A ``Suffix`` row also declares its ``Sum``: the bare counter its members add
up to (``Sum::Total``), or why none does (``Sum::Untotalled``). A family's
help says it counts something "by status code", which promises that each
such event lands in exactly one member; ``metrics::breakdown_mismatches``
checks a crawl's statistics against every declared total.

Values that are not numbers are handled rather than dropped. ``finish_reason``
is text and becomes the conventional Prometheus "info" series: a sample fixed
at ``1`` whose content is its label, which keeps it visible and joinable onto
other series. ``start_time`` and ``finish_time`` are text holding Unix seconds
and are parsed back into ``gns_crawl_start_time_seconds`` and
``gns_crawl_finish_time_seconds`` gauges.

Anything left over — a key with no row, or a row promising a number over a
value that is not one — is counted in ``gns_stats_unexported_keys`` and named,
up to twenty of them, in ``gns_stats_unexported_key_info``. Alert on that gauge
being above zero: it is how the table says it has fallen behind the crawl,
instead of a metric quietly never appearing. Tests hold the line as well.
``the_table_is_internally_consistent`` checks the table against itself.
``every_statistic_a_crawl_produces_reaches_the_exporter`` runs a real crawl and
fails if that gauge is not zero, which covers the keys a healthy crawl writes.
``every_statistic_key_the_source_writes_is_documented`` and
``every_statistic_key_the_source_writes_has_a_prometheus_mapping`` start from
the code instead: they read every call that writes a statistic under
``crawl/src`` and fail if its key is missing from the table above or from
``MAPPING``. That catches the keys only a failing crawl writes, such as
``extension/panics``, which went unlisted in both places because nothing that
started from the documentation or from a healthy crawl could see it.

**Adding a counter means adding a row.** A new key written in ``context.rs`` or
a middleware needs an entry in the table above this section *and* a row in
``MAPPING``; the tests named above fail otherwise.

How long the endpoint answers
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

The endpoint keeps answering after the crawl has been told to stop, and stops
only when the engine closes the extension, which is the last thing it does.
Stopping any earlier would hide the part of the run most worth watching. After
Ctrl-C, or after a pipeline or exporter asks the crawl to stop, the in-flight
work drains, the exporters and pipelines flush and close, and only then are
``finish_reason``, ``finish_time`` and ``elapsed_time_seconds`` written; all of
it can be scraped. ``gns_exporter_stopped_total`` in particular is written the
moment a destination gives up, and is readable for as long as that destination
takes to close.

Once those three keys are written, the spider's ``closed`` hook runs, the last
signals are delivered, and the extensions close in the order they were
registered. That gap is usually milliseconds, so a scraper polling every
fifteen seconds sees a short batch crawl's finish reason only by luck; a
``run_forever`` crawl, or one whose exporters take time to flush, leaves a
correspondingly longer window.
