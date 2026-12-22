Review findings
===============

.. note::

   This is a design record, not a user guide. It records what the
   architecture review found and what has been fixed since, for whoever
   works on the code. Its confirmation steps drive the crawl library through
   the ``gns`` CLI, one user of the library. For how to use the library, start
   at :doc:`tutorial`; for the gns service, at :doc:`../quickstart`.

What drawing the system exposed, ranked by consequence. Each names its
location in the source, what actually goes wrong, and how to confirm it.
Findings marked *Resolved* were fixed after the review. Other pages reference
these by number.

.. _findings:

.. figure:: ../_static/imgs/findings.svg
   :alt: Findings pinned onto the architecture map by component
   :figclass: dgm
   :target: ../_static/imgs/findings.svg

   **The findings, clustered.** The engine loop and the new scheduler
   carry most of the consequential ones; the rest are hygiene.

.. _f1:

.. container:: finding

   .. rubric:: F1 · Page limit counts joined workers, not fetched pages

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed: in-flight workers count against the limit.

   ``crawl/src/engine.rs``. ``close_spider_page_count`` is compared only when a
   worker joins, and up to ``concurrent_requests`` workers are already running.
   With the default 16 workers, ``--max-pages 5`` produced 16 pages in one run
   and 9 in another during this session's smoke test. The existing test only
   passes because it sets ``concurrent_requests: 1`` (``tests/it/crawl.rs``).
   **Confirm:** run ``gns crawl https://quotes.toscrape.com -n 5`` and count
   lines. **Fix shape:** check the limit in the spawn loop against pages plus
   in-flight, or stop spawning once ``pages + workers.len() ≥ limit``.

.. _f6:

.. container:: finding

   .. rubric:: F6 · In-flight requests are lost on cancellation, which defeats resume

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed: cancelled in-flight requests are returned to the scheduler.

   ``crawl/src/engine.rs`` drops a cancelled download and returns
   ``Stage::Done``; ``surreal.rs`` already deleted the row when it was popped.
   Ctrl-C on a ``--db`` crawl therefore loses up to 16 requests silently, and
   those URLs are also in ``seen``, so they are never fetched by a later run
   either. **Confirm:** start a crawl with ``--db``, interrupt it mid-run,
   compare ``seen`` rows against the union of ``request`` rows and output
   lines. **Fix shape:** on cancel, return the request in
   ``WorkerResult.requests`` with ``dont_filter`` so the loop re-enqueues it
   before closing; or move to a claim-then-ack model in the scheduler.

.. _f17:

.. container:: finding

   .. rubric:: F17 · A plain ``cargo update`` breaks the build

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed by raising the minimum supported Rust version to 1.88, which is what
   the code actually requires. The held-back dependencies were then updated.

   ``Cargo.lock``. SurrealDB depends on ``async-graphql``, whose newest
   MSRV-compatible release is 7.0.16 (7.0.17 needs Rust 1.86, 7.1+ needs 1.89)
   while its ``-derive``, ``-parser`` and ``-value`` crates declare no MSRV and
   resolve to 7.2.1. The mismatch fails compilation inside ``async-graphql``.
   The lockfile now pins all four to 7.0.16, but nothing in ``Cargo.toml``
   records why. **Confirm:** ``cargo update -p async-graphql-derive && cargo
   build``. **Fix shape:** either add the three helper crates as explicit
   workspace dependencies pinned with ``=7.0.16`` and a comment, or raise the
   MSRV to 1.89.

.. _f2:

.. container:: finding

   .. rubric:: F2 · Four structures grow without bound in a long-lived crawl

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed, each with a setting that can turn the bound off: the in-memory
   duplicate filter keeps at most ``dupefilter_max_fingerprints`` and forgets
   the oldest past that; a per-host slot unused for ``slot_idle_secs`` is
   dropped, but only while nothing holds it and no download is in flight on it;
   a ``robots.txt`` verdict expires after ``robotstxt_cache_secs``, which also
   means a site that changes its file is finally heard; and depth counters past
   100 share one bucket, which was the only stat key built from unbounded
   input. Defaults are generous enough that a crawl which ends never reaches
   them.

   The duplicate set (``dupefilter.rs`` or the ``seen`` table, ``surreal.rs``),
   the per-domain slot map (``slots.rs``, one ``String`` plus a semaphore and
   mutex per host ever seen, never evicted), the robots.txt cache
   (``builtin/``) and the stats key space. None expire or cap. For a bounded
   crawl this is fine; for the stated goal of a ``--forever`` news poller it is
   a slow leak, and the robots cache also means a site's changed ``robots.txt``
   is never re-read. **Confirm:** run ``--forever --allow-offsite`` with an
   idle hook that re-seeds, and watch RSS. **Fix shape:** a TTL or LRU on the
   slot map and robots cache; a time-bucketed or bloom-style seen set for the
   long-running mode.

.. _f3:

.. container:: finding med

   .. rubric:: F3 · Core statistics travel over a lossy channel; two write paths into one map

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: ``CrawlContext::emit`` records the counter before handing the signal
   to the bus, so the increment is synchronous and cannot be dropped, and there
   is no other way to emit. That closes both halves, since the
   signal-to-counter mapping now lives in one function. The ``CoreStats``
   extension is deleted, because keeping it would double every counter.

   ``extension.rs`` counts ``item_scraped_count``,
   ``downloader/response_count`` and friends from signals delivered by one
   dispatcher task that awaits each extension serially (``engine.rs``). If it
   lags more than ``signal_buffer`` (4096) behind, signals are skipped and the
   counters silently undercount, recorded only as ``engine/signals_lagged``.
   Middleware counters (``retry/*``, ``depth/*``) are written directly and are
   exact, so the same report mixes exact and approximate numbers. **Confirm:**
   register an extension that sleeps 10 ms per signal and crawl a fast local
   server with 16 workers; compare ``item_scraped_count`` to output lines.
   **Fix shape:** count core stats directly in the engine where the signal is
   emitted, and leave the bus for observers.

.. _f4:

.. container:: finding med

   .. rubric:: F4 · The idle hook cannot be cancelled

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: the idle hook is raced against the cancel token.

   ``crawl/src/engine.rs`` awaits ``spider.idle()`` without racing the cancel
   token. The README's own example (``README.md:64``) sleeps 60 s inside
   ``idle``, so Ctrl-C during that sleep waits up to a minute. **Confirm:** run
   the README spider, press Ctrl-C while idle. **Fix shape:**
   ``tokio::select!`` the hook against ``cancel.cancelled()``, as the idle
   sleep already does at ``:237``.

.. _f5:

.. container:: finding med

   .. rubric:: F5 · One scheduler error ends the crawl

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Partly fixed: SurrealScheduler retries write conflicts, and a conflict that
   outlasts the retries is reported as ``Error::SchedulerConflict``, which the
   engine asks again after (every call but ``next``, ``open`` and ``close``,
   ``engine::asked_again``) until conflicts alone have come for
   ``SCHEDULER_CONFLICT_LIMIT`` (a minute); other scheduler errors still end
   the crawl.

   ``crawl/src/engine.rs`` and ``:194`` propagate ``next()`` and ``enqueue()``
   errors with ``?``, producing ``CloseReason::Error``. The memory scheduler is
   infallible so this never surfaced; the SurrealDB scheduler can fail
   transiently (a write conflict, a disk hiccup) and with ``with_db(remote)`` a
   network blip would stop a service. **Confirm:** make a test scheduler return
   ``Err`` once from ``next()``. **Fix shape:** treat scheduler errors like
   download errors: log, count, back off, and only stop after N consecutive
   failures.

.. _f7:

.. container:: finding med

   .. rubric:: F7 · The embedded store has no lock and releases its directory asynchronously

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: ``SurrealScheduler::open`` takes an operating-system advisory lock on
   the directory, so a second process gets a clear error instead of corrupting
   the store.

   The SurrealDB queue (since deleted). SurrealKV does not lock the directory,
   and the engine shuts down in a background task after the last handle drops.
   Opening the same directory from a second handle while the first is still
   releasing it reads a torn log ("Invalid revision 0"), reproduced in this
   session and worked around in the test with a delay. Two ``gns crawl --db X``
   processes at once are not prevented by anything. **Confirm:** run two
   instances on one directory. **Fix shape:** take an advisory lock file in
   ``open()``, and document that the process, not the handle, is the unit of
   ownership.

.. _f8:

.. container:: finding med

   .. rubric:: F8 · Popping from the SurrealDB queue sorts the whole table

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: the pop reads the first row of the ``request_queue`` index over a
   computed ``queue_key`` (``WHERE queue_key > '' ORDER BY queue_key ASC
   LIMIT 1``), so it stops at one row at any depth; a test asserts the plan,
   because the cost is invisible to a behavioural test. An earlier fix, an
   index over ``(pending, priority, seq)``, named an index but still sorted
   every pending row.

   The SurrealDB queue (since deleted) selected ``ORDER BY priority DESC, seq ASC
   LIMIT 1``. The ``request_order`` index is defined at ``:40``, but nothing
   verifies the planner uses it for this ordering, and SurrealDB's index
   support for ``ORDER BY`` is limited. With a 100k-row backlog every pop could
   be a full sort. **Confirm:** prefix the query with ``EXPLAIN`` on a large
   table and time ``next()`` against queue size. **Fix shape:** a single
   computed ``score`` column with a unique index and a range query, or a
   bucketed queue.

.. _f15:

.. container:: finding med

   .. rubric:: F15 · The new dependency's licence conflicts with the project's stated policy

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Settled by decision, not by code: the project, GPL-3.0-only then and
   GPL-3.0-or-later since, grants
   an additional permission under section 7 allowing it to be combined with
   SurrealDB (at the top of ``LICENSE``). SurrealDB's licence already permits
   redistribution; the conflict was only that the GPL forbids a distributor
   attaching the one restriction it carries.

   ``deny.toml``. The workspace is GPL-3.0-only and the config comments say
   dependencies must be permissive so the combined work is distributable under
   the GPL. ``surrealdb`` and ``surrealdb-core`` 2.6.5 are Business Source
   License 1.1, which is neither. An explicit exception was added this session
   to keep CI green, with a comment saying a licensing review is needed.
   **Confirm:** ``cargo deny check licenses`` after removing the exception.
   **Resolution:** a decision, not code: accept BUSL for the embedded feature,
   or gate the feature off release builds.

.. _f9:

.. container:: finding low

   .. rubric:: F9 · The engine's "pending" flag is a local guess about a possibly shared queue

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: the loop re-polls the scheduler on every heartbeat, so rows another
   engine added are picked up even while this one has a slow download in
   flight. One extra ``next`` per heartbeat, which is what lets two engines
   share a database.

   ``crawl/src/engine.rs``. Once ``next()`` returns ``None``, the loop stops
   polling until a local worker schedules something or all workers finish and
   idle runs. Rows added by another producer to a shared scheduler are not
   noticed while any local download is in flight. Harmless today; matters for
   ``with_db(remote)``. **Confirm:** two engines on one remote database with
   slow downloads on one side.

.. _f13:

.. container:: finding low

   .. rubric:: F13 · ``gns fetch`` bypasses the middleware chain

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Documented: the ``fetch`` help text stated that the command bypasses the
   middleware chain. The command has since been removed.

   ``cli/src/`` constructs ``HttpDownloader`` directly. Robots.txt and retry do
   not apply, while ``--ignore-robots`` is still accepted for this command and
   does nothing. Reasonable for a debugging tool; worth saying in ``--help``.
   **Confirm:** ``gns fetch`` a path that robots.txt disallows.

.. _f14:

.. container:: finding low

   .. rubric:: F14 · Depth statistics count requests that offsite then drops

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Resolved as documentation, not behaviour: the ordering matches Scrapy and
   the two middlewares answer different questions. The depth module header and
   the statistics reference now both say what the counters count, and that the
   gap against ``scheduler/enqueued`` is exactly ``offsite/filtered``.

   ``crawl/src/middleware/builtin/`` runs before ``:321`` on output because the
   chain reverses. The smoke crawl showed ``request_depth_count/1: 49`` against
   ``scheduler/enqueued: 47`` and ``offsite/filtered: 2``. This mirrors
   Scrapy's ordering, so it is a documentation point more than a bug.
   **Confirm:** any crawl with offsite links.

.. _f11:

.. container:: finding low

   .. rubric:: F11 · ``process_error`` is documented for a case the engine never sends it

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: errors from ``process_request`` and ``process_response`` now go
   through ``process_error``.

   ``crawl/src/middleware/downloader.rs`` says the hook is called "when the
   downloader or an earlier middleware fails"; ``engine.rs`` turns a
   request-side middleware error straight into ``DownloadError`` without
   calling it. Either the doc or the engine should change. **Confirm:** a
   middleware whose ``process_request`` returns ``Err`` and another whose
   ``process_error`` counts calls.

.. _f10:

.. container:: finding low

   .. rubric:: F10 · The engine and extensions import a type from the layer above them

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: ``CrawlContext`` moved to ``context.rs`` and ``CrawlReport`` to
   ``engine.rs``, so no module imports from ``crawler.rs``.

   ``crawl/src/engine.rs`` and ``extension.rs`` import ``CrawlContext`` from
   ``crawler.rs``, the assembly module that itself imports ``engine::run``. It
   is the one upward arrow on the map in section 2. **Fix shape:** move
   ``CrawlContext`` to its own ``context.rs``; no behaviour changes.

.. _f12:

.. container:: finding low

   .. rubric:: F12 · ``bot_name`` is a setting nothing reads

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: bot_name is the robots.txt agent token.

   ``crawl/src/settings.rs``; the only other mention is
   ``settings.example.toml:4``. Scrapy uses ``BOT_NAME`` in the default user
   agent; here ``user_agent`` is a separate key. Either wire it into the
   default user agent or drop it.

.. _f18:

.. container:: finding med

   .. rubric:: F18 · A panicking worker loses the request it was handed

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: the engine keeps a copy of every in-flight request keyed by the
   worker's task id, and ``join_next_with_id`` gives the id back even when the
   task panicked. The request is re-enqueued and its row acknowledged, in that
   order, so the "every popped request is acknowledged or returned" invariant
   now has no holes.

   ``crawl/src/engine.rs``, ``process``. The worker task owns the only copy of
   the popped request, so when the task panics the engine substitutes an empty
   result: the request is neither acknowledged nor re-enqueued. **Confirm:** a
   spider whose ``parse`` panics on one page; that URL is gone for the rest of
   the run and the only trace is ``engine/worker_failures``. **Fix shape:**
   keep the request on the coordinator, keyed by the ``JoinSet`` task id, and
   re-enqueue it when the task fails. This is the last hole in the "every
   popped request is acknowledged or returned" invariant.

.. _f19:

.. container:: finding med

   .. rubric:: F19 · No ``<meta charset>`` fallback when the header omits one

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: ``Response::text`` pre-scans the first kilobyte for a declared
   charset when the header carries none, as the specification does. The
   consequence turned out to be worse than a garbled title: a link whose path
   held non-ASCII characters decoded to replacement characters, which were then
   percent-encoded into a request for a URL that never existed, so the real
   page was unreachable and nothing said why.

   ``crawl/src/response.rs``, ``text``. The charset comes only from
   ``Content-Type``; without one the body is decoded as UTF-8. **Confirm:**
   serve ``text/html`` with no charset and a windows-1251 body declaring
   ``<meta charset="windows-1251">``; every non-ASCII character becomes U+FFFD
   in the exported item, and the raw bytes are not kept, so the corruption is
   permanent. Scrapy reads the meta tag. **Fix shape:** sniff the first
   kilobyte for a meta charset when the header has none.

.. _f20:

.. container:: finding med

   .. rubric:: F20 · A crawl keeps fetching after its output is gone

   :state-prog:`Resolved` :sev-med:`Medium`

   .. rst-class:: note

   Fixed: ``PipelineFlow::Stop`` lets a pipeline say that the destination, not
   the item, is finished. The engine cancels the crawl, so in-flight work lands
   and the pipelines still close in order.

   ``crawl/src/pipeline/mod.rs``, ``ItemPipeline``. A pipeline can pass an item
   on, drop it, or fail, but it has no way to say "stop the crawl". So when the
   output destination dies, the exporter can only refuse each remaining item
   one at a time. ``gns crawl … | head -1`` closes the pipe after one line and
   the crawler goes on to fetch every page of the site, spending the operator's
   bandwidth and the site's, with nobody left to read a single item.
   **Confirm:** pipe a crawl into ``head -1`` and watch
   ``response_received_count`` reach the whole site. **Fix shape:** hand the
   pipeline chain the crawl's cancellation token, or add a variant to
   ``PipelineFlow`` meaning "this destination is finished", and have the
   exporter use it when it latches a failure. The exit code and the report are
   already correct (fixed alongside this); what remains is the wasted work.

.. _f16:

.. container:: finding low

   .. rubric:: F16 · Exported surface that nothing in the workspace exercises

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: ``Signal::Custom`` and ``Crawler::context`` each carry a compiled doc
   example now, so the build fails if either stops working.

   ``Signal::Custom`` is reserved for user code and nothing in the workspace
   emits it, and ``Crawler::context`` has no in-tree caller beyond the
   documentation example. The other items originally listed here
   (``DefaultHeadersMiddleware`` without a setting, ``Scheduler::len``,
   ``SignalBus::receiver_count``, ``Stats::clear``, the unused error variants)
   were either removed in the clean-up pass or gained callers. **Fix shape:** a
   doc test for each remaining item.
