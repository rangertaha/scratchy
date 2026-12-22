Settings
========

One validated struct configures a crawl. Every field has a default, so
``Settings::default()`` works; a TOML file overrides defaults, and a program
may set fields after reading it. Settings are read at build time and frozen.

.. code:: rust

   let settings = Settings::from_file("settings.toml")?;
   Crawler::builder(spider).settings(settings).build()?;

Settings reference
------------------

Every field of ``Settings`` in ``scratchy/src/settings.rs``, written by hand
from its doc comment. Every key is optional in a TOML file; unknown keys are
rejected, and every duration (a key ending in ``_secs`` or ``_ms``) is refused
past ten years.

================================== =============== ================================================================== =========================================================================================================================================================================================
Key                                Type            Default                                                            Meaning
================================== =============== ================================================================== =========================================================================================================================================================================================
``bot_name``                       ``String``      empty, derived from ``user_agent``                                 Name of the bot: the token matched against ``User-agent`` groups in ``robots.txt``. Empty means "derive it from ``user_agent``". No unit.
``user_agent``                     ``String``      ``"scratchy/<version> (+https://github.com/rangertaha/scratchy)"`` ``User-Agent`` header sent with every request. Sites use it to identify the crawler, so it should name the project and a contact URL.
``user_agents``                    ``Vec<String>`` ``[]``                                                             ``User-Agent`` strings the ``random_user_agent`` middleware draws from in place of ``user_agent``; empty sends ``user_agent``, and the crate ships none. Each must be a non-empty header value. The ``robots.txt`` group matched is still ``Settings::robots_agent``'s, whatever is sent.
``user_agent_rotation``            ``Rotation``    ``"host"``                                                         When a string is drawn from ``user_agents``: ``"host"``, once per host and kept for every request to it; ``"request"``, for every request; ``"crawl"``, once for the crawl. The ``"host"`` and ``"crawl"`` draws are per crawl identity (``crawl_key``), shared by every instance and resume.
``crawl_key``                      ``String``      empty                                                              The crawl's identity, shared by every instance and every resume of one crawl: the ``random_user_agent`` middleware derives its ``"host"`` and ``"crawl"`` draws from it, so they all send a host the same string. Empty draws them afresh each time the crawl is built. The service sets it to the run's id. No unit.
``concurrent_requests``            ``usize``       ``16``                                                             Maximum number of requests in flight across all domains. Bounds the number of worker tasks the engine spawns. Must be between ``1`` and ``100000``.
``concurrent_requests_per_domain`` ``usize``       ``8``                                                              Maximum number of requests in flight per domain. Enforced by the per-domain slot in the downloader (``slots.rs``). Must be between ``1`` and ``100000``.
``download_delay_ms``              ``u64``         ``0``                                                              Minimum delay between two requests to the same domain, in milliseconds. ``0`` means no delay; raise it to be polite to small sites.
``download_timeout_secs``          ``u64``         ``30``                                                             Time allowed for one download, in seconds, from sending the request to receiving the last body byte. Must be at least ``1``.
``download_max_bytes``             ``u64``         ``1073741824 (1 GiB)``                                             Largest response body accepted, in bytes; larger bodies fail the download without being buffered. ``0`` means unlimited.
``max_redirects``                  ``usize``       ``10``                                                             Maximum number of redirects followed per request by the redirect middleware; ``0`` disables redirect following and meta refresh. Count, no unit.
``redirect_priority_adjust``       ``i32``         ``2``                                                              Priority adjustment applied to a redirect's target, and a meta refresh's, over its request's. Positive by default (Scrapy's ``REDIRECT_PRIORITY_ADJUST``) so a hop is followed next rather than behind every request queued meanwhile: a hop is not a page, and is counted as none.
``metarefresh_enabled``            ``bool``        ``true``                                                           Whether ``<meta http-equiv="refresh">`` tags are followed like redirects.
``metarefresh_maxdelay_secs``      ``u64``         ``100``                                                            Longest meta-refresh delay, in seconds, that is still followed. Pages that ask for a longer wait are treated as final, not as redirects.
``cookies_enabled``                ``bool``        ``true``                                                           Whether cookies set by responses are stored and sent back on later requests to the same site.
``referer_enabled``                ``bool``        ``true``                                                           Whether follow-up requests carry a ``Referer`` header naming the page they were found on.
``urllength_limit``                ``usize``       ``2083``                                                           Longest URL, in characters, that is scheduled; longer ones are dropped. ``0`` means unlimited. The default matches an old Internet Explorer limit that many servers still enforce.
``strip_query``                    ``Vec<String>`` ``[]``                                                             Query keys removed from every request before it is queued, besides the ``utm_*`` ones, which always are: a site's own tracking parameters that name no other page.
``httpcache_enabled``              ``bool``        ``false``                                                          Whether responses are cached on disk and served from the cache on the next run, which makes re-running a crawl during development free.
``httpcache_dir``                  ``String``      ``".scratchy-cache"``                                                   Directory of the HTTP cache, relative to the working directory unless absolute.
``httpcache_expiration_secs``      ``u64``         ``0``                                                              Seconds after which a cached response expires; ``0`` means never.
``httpcache_ignore_missing``       ``bool``        ``false``                                                          Whether a request the cache cannot answer is dropped, with the reason ``httpcache::MISSING``, instead of fetched (Scrapy's ``HTTPCACHE_IGNORE_MISSING``), so a crawl replays what an earlier one stored and reaches no network.
``httpcache_max_entries``          ``u64``         ``0``                                                              The most responses the cache stores in one crawl; once it has stored this many it stores no more, and still serves what it holds. ``0`` means no bound. Count.
``retry_enabled``                  ``bool``        ``true``                                                           Whether failed or error-status responses are retried.
``retry_times``                    ``u32``         ``2``                                                              Maximum retries per request, not counting the first attempt. Count.
``retry_http_codes``               ``Vec<u16>``    ``[500, 502, 503, 504, 522, 524, 408, 429]``                       HTTP status codes that trigger a retry. Server errors and rate limiting by default; ``4xx`` client errors other than ``408``/``429`` are not retried because they are unlikely to change.
``retry_priority_adjust``          ``i32``         ``-1``                                                             Priority adjustment applied to each retry. Negative by default so a retried request is downloaded after fresh ones.
``depth_limit``                    ``u32``         ``10``                                                             Maximum link depth to follow; ``0`` means unlimited. Start requests are depth ``0``, links found on them depth ``1``, and so on. 10 by default: a crawl pointed at a site stops ten links from where it started.
``robotstxt_obey``                 ``bool``        ``true``                                                           Whether ``robots.txt`` rules are honoured. Disallowed URLs are dropped before download.
``allow_private``                  ``bool``        ``true``                                                           Whether a request may reach a private address: loopback, link-local or a private range. Off, an address written in a URL is refused before it is sent, and a name that resolves to one is refused too, each as a dropped request.
``robotstxt_cache_secs``           ``u64``         ``3600``                                                           How long a fetched ``robots.txt`` verdict is kept before it is fetched again, from when it was decided; ``0`` means for ever. A fetch that fails (a 5xx, a 429 or a network failure) is kept for less: a minute, or ten times as long as it took, at most this (an hour when ``0``); meanwhile the origin is disallowed after a 5xx or a 429 and allowed without rules after a network failure, or, if it was the refetch of rules already held, those rules are obeyed. Seconds.
``most_crawl_delay_secs``          ``u64``         ``60``                                                             A ``robots.txt`` ``Crawl-delay`` longer than this is honoured, logged as a warning naming the origin, counted in the run's ``crawl_delay_secs`` and named by a probe finding; one longer than ten times this is read as the origin asking not to be crawled, and its requests are dropped (``robotstxt/crawl_delay_refused``). The robots middleware hands an origin's ``Crawl-delay`` to the downloader's per-host delay, which keeps the longer of it and ``download_delay_ms``. Seconds.
``dupefilter_max_fingerprints``    ``usize``       ``1000000``                                                        How many fingerprints the in-memory duplicate filter keeps; ``0`` means unlimited. Applies only when ``run_forever`` is set.
``slot_idle_secs``                 ``u64``         ``300``                                                            How long a per-host throttling slot is kept after its last request; ``0`` means for ever. Seconds.
``httperror_allow_all``            ``bool``        ``false``                                                          Whether non-2xx responses are passed to the spider. When ``false`` they are dropped with an ``Error::Dropped`` after the retry middleware has had its chance.
``close_spider_page_count``        ``u64``         ``0``                                                              Stop the crawl after this many responses; ``0`` means unlimited. Count.
``log_stats_interval_secs``        ``u64``         ``60``                                                             Interval between periodic stats log lines, in seconds. Also the period of the ``Signal::Heartbeat`` event.
``signal_buffer``                  ``usize``       ``4096``                                                           Capacity of the signal broadcast channel, in messages per subscriber. A subscriber that falls this far behind misses the oldest signals. Must be between ``1`` and ``1000000``.
``run_forever``                    ``bool``        ``false``                                                          Keep running when idle, polling the scheduler for requests enqueued by the spider's idle hook or by another producer sharing the scheduler.
``idle_poll_interval_ms``          ``u64``         ``1000``                                                           How often an idle engine polls the scheduler, in milliseconds. Only relevant when ``run_forever`` is set.
``scheduler_silence_limit_secs``   ``u64``         ``300``                                                            How long the scheduler may answer no call before the crawl ends for it, in seconds, counted from the first call given up on (``engine::PLUGIN_CALL_LIMIT``) since its last answer. Until then each call gets the whole limit again. Must be at least ``1``.
``exporter_close_limit_secs``      ``u64``         ``60``                                                             How long each exporter's ``close`` may take before the crawl fails for it, in seconds. Longer than any built-in exporter waits on its own; the service gives its sink's close the bounds of its writes. Must be at least ``1``.
``feeds``                          ``Vec<String>`` ``[]``                                                             Where finished items are exported, as feed URIs (``stdout:``, ``file:///…``, ``gs://bucket/key``, ``nats://host/subject``). A URI carrying a credential is refused. See :doc:`feed-exports`.
================================== =============== ================================================================== =========================================================================================================================================================================================

Every key, commented out at its default, in
``scratchy/config/settings.default.toml``, which the crate exposes as
``scratchy::settings::DEFAULT_TOML``. Parsed as it stands it sets nothing, and a
line uncommented as it stands changes nothing
(``the_defaults_file_is_every_default_commented_out``). A program reads it
with ``Settings::from_file`` or builds ``Settings`` in code; nothing else is
needed:

.. literalinclude:: ../../scratchy/config/settings.default.toml
   :language: toml

.. _c-settings:

Settings and Error
------------------

**Responsibility.** ``Settings`` is the single, validated configuration struct;
``Error`` is the single error type every component returns.

.. figure:: ../_static/imgs/settings-1.svg
   :alt: Settings sources merge into one validated struct; Error variants and which are retryable
   :figclass: dgm
   :target: ../_static/imgs/settings-1.svg

   **Three sources, one gate.** Every settings source goes through
   ``validate()``; the retry middleware decides what to
   retry by asking the error, not by matching strings.

.. rst-class:: spec

:Where it lives: ``scratchy/src/settings.rs``, ``scratchy/src/error.rs``.
:Interface: ``Settings::default()``, ``from_toml``, ``from_file``,
   ``validate``, and duration helpers that clamp: ``idle_poll_interval()``
   floors at 10 ms, ``log_stats_interval()`` at 1 s.
:Invariants: A built ``Crawler`` always holds validated settings:
   ``CrawlerBuilder::build`` calls ``validate()`` before it builds any
   component (``crawler.rs``). Settings are immutable after build (``Arc``).
:Failure modes: Unknown TOML keys are rejected (``deny_unknown_fields``), so a
   misspelled key fails loudly. Every duration, each key ending in ``_secs`` or
   ``_ms``, is refused past ten years (``MAX_DURATION_SECS``), because a
   duration is added to an ``Instant`` or handed to a timer and both panic past
   what the clock holds: ``log_stats_interval_secs = 9223372036854775807`` made
   tokio's interval panic on its first late tick.
   ``validate_bounds_every_duration`` fails on a duration key ``validate()``
   leaves out. ``bot_name`` is the ``robots.txt`` agent token.
:Bounds: Every key is tabulated in :ref:`7.1 <x-config>` with its default and
   reader.
:Extension point: Add a field with a doc comment and a default in ``Default``;
   add a check to ``validate()`` if zero or negative is meaningless; read it in
   exactly one place. No test fails if the reader is forgotten.

.. _x-config:

Who reads which key
-------------------

.. figure:: ../_static/imgs/settings-2.svg
   :alt: Map from each settings key to the one place that reads it, grouped by reader; bot_name feeds the robots.txt agent token
   :figclass: dgm
   :target: ../_static/imgs/settings-2.svg

   **Each key is read only where the table below says.** Settings are consumed at build time
   and frozen; nothing re-reads them during a crawl.

================================== ================================================================ =============================================== ========================================
Key                                Default                                                          Validated                                       Read by
================================== ================================================================ =============================================== ========================================
``bot_name``                       empty                                                            no                                              ``Settings::robots_agent``: the ``robots.txt`` User-agent token; empty derives it from ``user_agent``
``user_agent``                     ``scratchy/<version> (+https://github.com/rangertaha/scratchy)`` a valid header value                            reqwest client ``http.rs``; robots matcher and UA middleware ``crawler.rs``
``user_agents``                    [] (none)                                                        each a non-empty header value                   ``crawler.rs``: the ``random_user_agent`` middleware's strings
``user_agent_rotation``            ``"host"``                                                       ``host``, ``request`` or ``crawl``              ``crawler.rs``: when ``random_user_agent`` draws
``crawl_key``                      empty                                                            no                                              ``crawler.rs``: the key ``random_user_agent`` derives its draws from
``concurrent_requests``            16                                                               1 to 100000                                     ``engine.rs``
``concurrent_requests_per_domain`` 8                                                                1 to 100000                                     ``http.rs``
``download_delay_ms``              0                                                                at most ten years                               ``http.rs``
``download_timeout_secs``          30                                                               1 s to ten years                                ``crawler.rs``: the timeout the download timeout middleware writes into a request; ``http.rs``: the client's timeout
``download_max_bytes``             1073741824 (1 GiB; 0 = unlimited)                                no                                              ``HttpDownloader::fetch``: Content-Length and streamed size checked
``max_redirects``                  10                                                               no                                              ``crawler.rs``: installs the redirect and meta-refresh middlewares, 0 neither, and caps both; ``HttpDownloader::with_redirects``
``redirect_priority_adjust``       2                                                                no                                              ``crawler.rs``
``retry_enabled``                  true                                                             no                                              ``crawler.rs``
``retry_times``                    2                                                                no                                              ``crawler.rs``
``retry_http_codes``               [500, 502, 503, 504, 522, 524, 408, 429]                         no                                              ``crawler.rs``
``retry_priority_adjust``          −1                                                               no                                              ``crawler.rs``
``depth_limit``                    10 (0 = unlimited)                                               no                                              ``crawler.rs``
``robotstxt_obey``                 true                                                             no                                              ``crawler.rs``
``allow_private``                  true                                                             no                                              ``http.rs``: ``downloader/public.rs``'s guard when off
``httperror_allow_all``            false                                                            no                                              ``crawler.rs``
``close_spider_page_count``        0 (unlimited)                                                    no                                              ``engine.rs``
``log_stats_interval_secs``        60                                                               at most ten years; floored to 1 when read       ``engine.rs``
``signal_buffer``                  4096                                                             1 to 1000000                                    ``crawler.rs``
``run_forever``                    false                                                            no                                              ``engine.rs``
``idle_poll_interval_ms``          1000                                                             at most ten years; floored to 10 when read      ``engine.rs``
``scheduler_silence_limit_secs``   300                                                              1 s to ten years                                ``engine.rs``: how long a scheduler answering no call is asked again before the crawl ends
``exporter_close_limit_secs``      60                                                               1 s to ten years                                ``engine.rs``: how long each exporter's close is waited for
``cookies_enabled``                true                                                             no                                              ``crawler.rs``: installs the cookie middleware
``referer_enabled``                true                                                             no                                              ``crawler.rs``: installs the referer middleware
``metarefresh_enabled``            true                                                             no                                              ``crawler.rs``: installs the meta-refresh middleware
``metarefresh_maxdelay_secs``      100                                                              at most ten years                               ``metarefresh.rs``: refreshes slower than this are left to the spider
``urllength_limit``                2083                                                             no                                              ``urllength.rs``: longer URLs are dropped
``strip_query``                    [] (none; ``utm_*`` always)                                      no                                              ``engine.rs``: keys taken out of a request's query before it is queued
``httpcache_enabled``              false                                                            no                                              ``crawler.rs``: installs the on-disk cache
``httpcache_dir``                  ``.scratchy-cache``                                                   no                                              ``httpcache.rs``: where entries are written
``httpcache_expiration_secs``      0 (never)                                                        at most ten years                               ``httpcache.rs``: how long an entry is served
``httpcache_ignore_missing``       false                                                            no                                              ``httpcache.rs``: a miss dropped, not fetched
``httpcache_max_entries``          0 (no bound)                                                     no                                              ``httpcache.rs``: past it a response is not stored
``robotstxt_cache_secs``           3600                                                             at most ten years                               ``robotstxt.rs``: how long a verdict is kept before it is fetched again; 0 means for ever; a failed fetch is kept for less
``most_crawl_delay_secs``          60                                                               at most ten years                               ``robotstxt.rs``: a ``Crawl-delay`` past it is logged, and one past ten times it refuses its origin; the others are kept by ``slots.rs``
``dupefilter_max_fingerprints``    1000000                                                          no                                              ``crawler.rs``: bounds the in-memory duplicate filter; 0 means unlimited
``slot_idle_secs``                 300                                                              at most ten years                               ``http.rs``: drops a per-host slot unused for this long; 0 means for ever
``feeds``                          [] (none)                                                        each URI parsed; credentials refused; see below ``crawler.rs``: one exporter per URI
================================== ================================================================ =============================================== ========================================

Besides parsing each ``feeds`` URI and refusing credentials in it, a feature
the build lacks, a feed a crawl that resumes could not reopen, and two feeds
writing to one destination are refused by ``CrawlerBuilder::check`` and
``build``, for the feeds a crawl uses.
