Long-running and broad crawls
=============================

A bounded crawl of one site is the default shape. Two other shapes stress
the bounds differently: a **long-running** crawl (``run_forever``, an ``idle``
hook that re-seeds) and a **broad** crawl (``--allow-offsite``, many hosts).
The diagram shows which limits nest inside which, and which structures have
no limit at all.

.. _x-bounds:

.. figure:: ../_static/imgs/broad-crawls.svg
   :alt: Nested bounds: process, JoinSet of 16 workers, per-domain slot of 8 with delay, per-request timeout and retries, and the long-lived structures outside them with what bounds each
   :figclass: dgm
   :target: ../_static/imgs/broad-crawls.svg

   **Bounds nest; the long-lived structures on the right are what a
   long-running deployment must watch.** No budget is inverted: the per-request
   timeout is smaller than the retry budget, and there is no outer run timeout
   to violate.

Tuning for a broad crawl
------------------------

-  Raise ``concurrent_requests`` and lower ``concurrent_requests_per_domain``: the
   global cap is what bounds memory, the per-domain cap is what bounds
   politeness.
-  Keep ``download_delay_ms`` at 0 and let the per-domain slot do the
   throttling, or set a delay per host when a site asks for one.
-  Set ``depth_limit`` and ``close_spider_page_count``. The page count is a hard
   cap, because requests in flight count against it (:ref:`page-limit`).
-  Reduce ``log_stats_interval_secs`` to watch progress.

Tuning for a long-running crawl
-------------------------------

-  ``MemoryScheduler`` loses the queue with the process, so a restart refetches
   everything. A scheduler of your own that persists avoids that (:doc:`jobs`).
-  Know what bounds each long-lived structure and what reaching the bound
   costs. The defaults are generous enough that a crawl which ends never
   reaches them, and ``0`` turns each bound off.

   -  The in-memory duplicate filter keeps at most
      ``dupefilter_max_fingerprints`` (1,000,000) fingerprints, and only under
      ``run_forever``. Past that it forgets the oldest, so a URL seen long ago
      is fetched once more when a page links to it again. Keep the cap above
      the reachable URL set, or the crawl spends its time re-fetching. The
      durable scheduler's ``seen`` table has no cap (:doc:`data-model`).
   -  A per-host throttling slot unused for ``slot_idle_secs`` (300) is
      dropped, but never while a request holds it or a download is in flight
      on it, and never before ``download_delay_ms`` has passed. The next
      request to that host builds a new slot, which costs an allocation.
   -  A ``robots.txt`` verdict expires after ``robotstxt_cache_secs`` (3600),
      and the next request to that origin fetches the file again: one extra
      request per origin per interval, which is also how a site's changed
      rules are heard. If that refetch fails, the rules held are obeyed
      still. An entry holding rules leaves the cache only once its origin has
      gone unrequested for another ``robotstxt_cache_secs`` past expiry, so
      the cache holds the rules of the origins requested within about two
      intervals.
   -  The queue itself has no bound: a heap in memory.

-  ``idle`` is raced against cancellation: cancelling the crawl's token (as
   a program's Ctrl-C handler might) drops the hook wherever it is waiting and ends the crawl, so a hook should not leave work half done
   across an ``.await``.
