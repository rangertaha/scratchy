Review findings
===============

.. note::

   This is a design record, not a user guide. It records what the
   architecture review found and what has been fixed since, for whoever
   works on the code. For how to use the library, start at :doc:`tutorial`.

What drawing the system exposed, ranked by consequence. Each names its
location in the source, what actually goes wrong, and how to confirm it.
Findings marked *Resolved* were fixed after the review. Other pages reference
these by number.

.. _findings:

.. figure:: ../_static/imgs/findings.svg
   :alt: Findings pinned onto the architecture map by component
   :figclass: dgm
   :target: ../_static/imgs/findings.svg

   **The findings, clustered.** The engine loop carries most of the
   consequential ones; the rest are hygiene.

.. _f1:

.. container:: finding

   .. rubric:: F1 · Page limit counts joined workers, not fetched pages

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed: in-flight workers count against the limit.

   ``scratchy/src/engine.rs``. ``close_spider_page_count`` is compared only when a
   worker joins, and up to ``concurrent_requests`` workers are already running.
   With the default 16 workers, a page limit of 5 produced 16 pages in one run
   and 9 in another during this session's smoke test. The test of the time only
   passed because it set ``concurrent_requests: 1``.
   **Confirm:** crawl ``https://quotes.toscrape.com`` with
   ``close_spider_page_count`` set to 5 and count the items. **Fix shape:** check the limit in the spawn loop against pages plus
   in-flight, or stop spawning once ``pages + workers.len() ≥ limit``.

.. _f6:

.. container:: finding

   .. rubric:: F6 · In-flight requests are lost on cancellation, which defeats resume

   :state-prog:`Resolved` :sev-high:`High`

   .. rst-class:: note

   Fixed: cancelled in-flight requests are returned to the scheduler.

   ``scratchy/src/engine.rs`` drops a cancelled download and returns
   ``Stage::Done``; the persistent queue of the time had already deleted the row
   when it was popped.
   Ctrl-C on a crawl with that persistent queue therefore lost up to 16
   requests silently, and those URLs were also in ``seen``, so they were never
   fetched by a later run either. **Fix shape:** on cancel, return the request in
   ``WorkerResult.requests`` with ``dont_filter`` so the loop re-enqueues it
   before closing; or move to a claim-then-ack model in the scheduler.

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

   The duplicate set (``dupefilter.rs``),
   the per-domain slot map (``slots.rs``, one ``String`` plus a semaphore and
   mutex per host ever seen, never evicted), the robots.txt cache
   (``builtin/``) and the stats key space. None expire or cap. For a bounded
   crawl this is fine; for the stated goal of a ``run_forever`` news poller it is
   a slow leak, and the robots cache also means a site's changed ``robots.txt``
   is never re-read. **Confirm:** run with ``run_forever`` and an idle hook
   that re-seeds across many hosts, and watch RSS. **Fix shape:** a TTL or LRU on the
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

   ``scratchy/src/engine.rs`` awaits ``spider.idle()`` without racing the cancel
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

   Partly fixed: a scheduler reports a write conflict that outlasts its own
   retries as ``Error::SchedulerConflict``, which the
   engine asks again after (every call but ``next``, ``open`` and ``close``,
   ``engine::asked_again``) until conflicts alone have come for
   ``SCHEDULER_CONFLICT_LIMIT`` (a minute); other scheduler errors still end
   the crawl.

   ``scratchy/src/engine.rs`` and ``:194`` propagate ``next()`` and ``enqueue()``
   errors with ``?``, producing ``CloseReason::Error``. The memory scheduler is
   infallible so this never surfaced; a scheduler over a store can fail
   transiently (a write conflict, a disk hiccup, a network blip), which would
   stop a long-running crawl. **Confirm:** make a test scheduler return
   ``Err`` once from ``next()``. **Fix shape:** treat scheduler errors like
   download errors: log, count, back off, and only stop after N consecutive
   failures.

.. _f9:

.. container:: finding low

   .. rubric:: F9 · The engine's "pending" flag is a local guess about a possibly shared queue

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: the loop re-polls the scheduler on every heartbeat, so rows another
   engine added are picked up even while this one has a slow download in
   flight. One extra ``next`` per heartbeat, which is what lets two engines
   share a queue.

   ``scratchy/src/engine.rs``. Once ``next()`` returns ``None``, the loop stops
   polling until a local worker schedules something or all workers finish and
   idle runs. Rows added by another producer to a shared scheduler are not
   noticed while any local download is in flight. Harmless with
   ``MemoryScheduler``; matters for a queue several engines share.

.. _f13:

.. container:: finding low

   .. rubric:: F13 · A one-off fetch command bypasses the middleware chain

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Documented: the ``fetch`` help text stated that the command bypasses the
   middleware chain. The command has since been removed.

   The command constructed ``HttpDownloader`` directly. Robots.txt and retry
   did not apply, while ``--ignore-robots`` was still accepted for it and did
   nothing. Reasonable for a debugging tool; worth saying in ``--help``.

.. _f14:

.. container:: finding low

   .. rubric:: F14 · Depth statistics count requests that offsite then drops

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Resolved as documentation, not behaviour: the ordering matches Scrapy and
   the two middlewares answer different questions. The depth module header and
   the statistics reference now both say what the counters count, and that the
   gap against ``scheduler/enqueued`` is exactly ``offsite/filtered``.

   ``scratchy/src/middleware/builtin/`` runs before ``:321`` on output because the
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

   ``scratchy/src/middleware/downloader.rs`` says the hook is called "when the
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

   ``scratchy/src/engine.rs`` and ``extension.rs`` import ``CrawlContext`` from
   ``crawler.rs``, the assembly module that itself imports ``engine::run``. It
   is the one upward arrow on the map in section 2. **Fix shape:** move
   ``CrawlContext`` to its own ``context.rs``; no behaviour changes.

.. _f12:

.. container:: finding low

   .. rubric:: F12 · ``bot_name`` is a setting nothing reads

   :state-prog:`Resolved` :sev-low:`Low`

   .. rst-class:: note

   Fixed: bot_name is the robots.txt agent token.

   ``scratchy/src/settings.rs``; the only other mention is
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

   ``scratchy/src/engine.rs``, ``process``. The worker task owns the only copy of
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

   ``scratchy/src/response.rs``, ``text``. The charset comes only from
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

   ``scratchy/src/pipeline/mod.rs``, ``ItemPipeline``. A pipeline can pass an item
   on, drop it, or fail, but it has no way to say "stop the crawl". So when the
   output destination dies, the exporter can only refuse each remaining item
   one at a time. A crawl piped into ``head -1`` closes the pipe after one line and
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
