Downloader
==========

The downloader turns a request into a response over the network while
never exceeding the per-domain concurrency and politeness delay. It is a
one-method trait (``fetch``, and ``reserve_place``, which has a default), so a
headless browser, a recorded-fixture player, or a proxy fleet can replace the
HTTP client.

.. code:: rust

   Crawler::builder(spider)
       .downloader(Arc::new(BrowserDownloader::new()))

.. _c-downloader:

**Responsibility.** Turn a ``Request`` into a ``Response`` over HTTP while
never exceeding the per-domain concurrency and politeness delay.

.. figure:: ../_static/imgs/downloader.svg
   :alt: HttpDownloader fetch path through the per-domain slot manager to reqwest
   :figclass: dgm
   :target: ../_static/imgs/downloader.svg

   **Where the politeness lives.** The permit is taken before the request is
   built and held until the body has been read, so the per-domain limit counts
   whole downloads, not just connection attempts.

.. rst-class:: spec

:Where it lives: ``crawl/src/downloader/{mod,http,slots}.rs``; trait
   ``Downloader`` at ``mod.rs``.
:Interface: ``HttpDownloader::new(&Settings)``;
   ``with_client_config(&Settings, configure)`` for the program's own client
   options (default headers, custom TLS roots, client certificates,
   ``https_only``), where ``configure`` is a
   ``Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder``;
   ``with_redirects(&Settings)`` for clients that follow redirects themselves,
   for a fetch outside the middleware chain. A proxy is named per request in
   the ``proxy`` meta (``HttpProxyMiddleware``), not in ``configure``.
:One recipe: The shared client and each per-proxy client (at most
   ``MAX_PROXY_CLIENTS``, 16, one evicted to make room and rebuilt when used
   again) are built by one routine, ``ClientRecipe::client``: settings first,
   then ``configure``, then the request's proxy. So a direct request, a proxied
   one and one through a proxy whose client was evicted are sent with the same
   options. It took a finished ``Client`` before, and a proxied request got a
   client rebuilt from the settings alone, without the program's headers, TLS
   roots or redirect policy. ``crawl/tests/it/one_client.rs`` checks every path,
   and that no other code builds a client.
:Invariants: At most ``concurrent_requests_per_domain`` downloads per host and
   at least ``download_delay_ms`` between two starts on the same host, or the
   request's ``crawl_delay_ms`` meta value when that is longer (the
   ``Crawl-delay`` of its origin's ``robots.txt``, which the robots middleware
   fills in), enforced by ``SlotManager::acquire`` and tested in ``slots.rs``
   unit tests. The requests to one host start in the order the scheduler
   handed them out: the engine numbers each as it takes it from the queue
   (the ``handed_out`` meta value) and reserves its place in its host's slot
   then (``Downloader::reserve_place``, before its task runs), and a slot
   lets its waiters go lowest number first, so a spider's start URLs are
   fetched in the order listed however the runtime wakes the tasks that
   waited for ``robots.txt``. With no delay owed, a request waits for one
   handed out before it and not yet arrived only when that one would take
   the last free place; owed a delay, the first of the queue goes, a place
   reserved ahead waited for one delay at most, and the delay after the
   ``robots.txt`` fetch (a request no scheduler handed out) is counted from
   its completion, so the start requests waiting on it are all there when
   it passes. ``crawl/tests/it/start_order.rs`` crawls eight start URLs with
   and without a delay, and behind a ``robots.txt`` slower than the delay.
   The order is per host: start URLs on two hosts are fetched side by side.
:Failure modes: reqwest errors map to ``Error::Http``; timeouts to
   ``Error::Timeout`` so the retry middleware can tell them apart.
:Bounds: Per-domain 8, delay 0 ms, timeout 30 s, redirects 10, all from
   settings. Body size: at most ``download_max_bytes`` (1 GiB; 0 = unlimited),
   checked against ``Content-Length`` and while streaming; a larger body fails
   the download. A request whose ``body_read_limit`` meta value
   (``BODY_READ_LIMIT_KEY``) is within that cap reads no further than it: the
   body ends at the limit, with no error, and the connection is closed unread;
   a caller that must know whether the body went on asks for one byte more than
   it uses, as ``robots.txt`` does. Slots map: a slot unused for
   ``slot_idle_secs`` (300 s; 0 = for ever) is swept, never while it is held or
   a download is in flight on it (``slots.rs``).
:Extension point: Implement ``Downloader::fetch`` and pass with
   ``CrawlerBuilder::downloader``. The robots.txt middleware fetches through
   whatever downloader is installed (``crawler.rs``), so a headless-browser
   downloader also serves robots requests.
