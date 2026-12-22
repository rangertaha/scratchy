Differences from Scrapy
=======================

.. figure:: ../_static/imgs/scrapy-differences.svg
   :alt: Mechanism by mechanism, what Scrapy does, what crawl does and whether they are the same, differ, or crawl has a gap or something Scrapy lacks
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences.svg

   **Every mechanism, side by side.** Each row is a section below: what
   Scrapy does, what ``crawl`` does, and whether the two are the same, differ, or
   one has what the other lacks.

The ``crawl`` library follows Scrapy's architecture closely enough that Scrapy's documentation
is a useful second reference. This page lists, mechanism by mechanism, where
the two behave the same and where they differ, with the Scrapy source the
comparison was checked against.

Duplicate filtering
-------------------

.. figure:: ../_static/imgs/scrapy-differences-dupefilter.svg
   :alt: Side by side: Scrapy asks its dupe filter only for a request without dont_filter, crawl asks for every request and records it, then rejects only a seen request without dont_filter
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-dupefilter.svg

   **Who gets recorded.** Scrapy skips the filter for a ``dont_filter``
   request; ``crawl`` asks it for every request, so an exempt request still leaves
   its fingerprint behind.

**Scrapy.** ``Scheduler.enqueue_request`` calls ``RFPDupeFilter.request_seen``
only when ``dont_filter`` is unset; a duplicate is logged, ``enqueue_request``
returns ``False``, and the engine fires ``request_dropped``. A ``dont_filter``
request is never recorded.

**crawl.** ``Scheduler::enqueue`` always calls ``DupeFilter::seen``, then rejects
only when the request was seen *and* is not ``dont_filter``.

**Why it matters.** ``crawl`` records the fingerprints of unfiltered requests too.
A re-seeded start URL therefore blocks later links back to itself, and a
resumed crawl re-checks its seeds without refetching their children
(:doc:`jobs`).

Retry
-----

Both copy the request, increment ``retry_times`` in meta, adjust the priority,
and set ``dont_filter``. Without that flag the duplicate filter would reject
every retry, because the original request's fingerprint is already recorded.
Source: ``scrapy/downloadermiddlewares/retry.py``, ``get_retry_request``;
``crawl/src/middleware/builtin/``, ``RetryMiddleware::retry``.

Redirects and start requests
----------------------------

.. figure:: ../_static/imgs/scrapy-differences-redirects.svg
   :alt: Scrapy copies dont_filter from each redirect hop to the next, while crawl marks a start request as a seed and reset_for_hop drops per-hop state but keeps the seed key, so the chain stays exempt from offsite
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-redirects.svg

   **A flag inherited against a fact recorded.** Scrapy's exemption is
   ``dont_filter``, copied to each hop. ``crawl`` clears the hop's state in
   ``reset_for_hop`` and keeps only what belongs to the request, the seed
   mark among it.

**Scrapy.** ``RedirectMiddleware`` builds the next hop with
``_build_redirect_request``, which calls ``source_request.replace(url=..., cookies=None)`` -- so the new request keeps everything except the cookies --
and then ``_redirect`` assigns ``redirected.dont_filter = request.dont_filter``
outright. A start request is created with ``dont_filter=True``, so the
exemption follows the whole redirect chain without anything having to work
out where the chain came from. Source:
``scrapy/downloadermiddlewares/redirect.py``, ``_build_redirect_request`` and
``_redirect``.

**crawl.** The next hop is derived by ``Request::reset_for_hop``, which clears
the state belonging to the hop just completed: ``retry_times``, the cache
marker, the ``Cookie`` header the cookie jar filled in (a header the spider set
comes back), the ``Referer`` on an https-to-http downgrade, and, when the
origin changes, every credential header (a name in
``request::CREDENTIAL_HEADERS`` or a value marked sensitive, a ``Cookie`` the
spider set among them) and the ``ignore_robots`` exemption. Its
default is to drop rather than to keep, so the exemption cannot ride along
by accident and the middleware has to know whether this chain began at a
start request. The engine records that when it
schedules one (``Request::mark_as_seed``, meta key ``seed``), and the key is
excluded from ``PER_HOP_META`` so it survives every hop.

**Why it matters.** The behaviour ends up matching Scrapy's -- a seed's
whole redirect chain stays re-fetchable and exempt from the offsite check --
but ``crawl`` arrives at it by recording a fact rather than by inheriting a flag.
Four separate defects came from earlier attempts to infer it from
``dont_filter``, ``depth`` and the hop count instead; the consequence in each
case was a ``--forever`` poller that silently stopped seeing new pages.

Two consequences follow, and both match Scrapy. A redirect loop between two
start URLs is stopped by ``max_redirects`` rather than by the duplicate
filter. And a seed's chain is exempt from the offsite check for its whole
length, so a start URL may resolve through a consent page on somebody
else's domain; Scrapy's offsite check exempts ``dont_filter`` requests, which
its redirects inherit, and arrives at the same place. ``crawl`` counts each such
hop as ``offsite/seed_allowed``, so a crawl that came back with pages from an
unexpected site says so in its report rather than leaving the operator to
notice from the item URLs.

Middleware order
----------------

.. figure:: ../_static/imgs/scrapy-differences-middleware-order.svg
   :alt: Scrapy orders middlewares by number, with offsite a downloader middleware at 50; crawl orders them as registered, defaults first, request hooks forward and response hooks in reverse, with offsite a spider middleware
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-middleware-order.svg

   **The same onion, numbered or listed.** Requests travel from the engine
   to the download through the chain in order and responses come back
   through it in reverse, in both; only how the order is written, and where
   offsite sits, differ.

**Scrapy.** Numeric orders; lower numbers sit closer to the engine.
``process_request`` runs in ascending order, ``process_response`` and
``process_exception`` in descending order. Spider middleware input runs
ascending, output descending.

**crawl.** Registration order, defaults first; request-side hooks run forward,
response-side hooks in reverse. The same onion without numbers
(:doc:`downloader-middleware`, :doc:`spider-middleware`).

**Why it matters.** Current Scrapy runs ``OffsiteMiddleware`` as a *downloader*
middleware at order 50, so an offsite request is scheduled and dropped only
when it comes up for download. ``crawl`` keeps offsite as a spider middleware, the
pre-2.11 placement, which drops it on its way out of the spider, before the
scheduler sees it.
Redirects are handled the same way in both: a ``RedirectMiddleware`` turns the
3xx response into a new request, so the target passes ``robots.txt`` and the
rest of the chain, rather than the HTTP client following it silently.
Depth (order 900 in Scrapy, last-registered in ``crawl``) runs its output hook
before offsite in both, which is why depth statistics count requests that
offsite then drops.

Selectors
---------

**Scrapy.** ``Selector`` offers ``.css()``, ``.xpath()``, ``.re()`` and
chaining, over lxml.

**crawl.** CSS through ``scraper``. XPath through libxml2, the same engine lxml
uses, behind the optional ``xpath`` feature. ``JSONPath`` over a JSON body
through ``Response::json_path``. No ``re()`` helper: the ``regex`` crate
applies to the text a selector returns.

**Why it matters.** The ``xpath`` feature is off by default because libxml2
is a C library, which a pure-Rust build and a cross-compiled release are both
better off without unless asked for. There is no popular pure-Rust XPath
engine that copes with real-world HTML; the alternatives are XML-only and
stop dead on tag soup, so the choice was libxml2 behind a feature or nothing.

Content encodings
-----------------

**Scrapy.** ``HttpCompressionMiddleware`` handles gzip, deflate, brotli and
zstd.

**crawl.** No compression middleware: the HTTP client negotiates and decodes,
which is the one place it should happen. It asks for ``zstd,gzip,br`` and
decodes all three.

**Why it matters.** ``deflate`` is a gap, and enabling it in the client makes
things worse rather than better. The client then advertises deflate, and a
server that takes it up produces a hard download error rather than a decoded
body, measured against both the zlib and the raw-DEFLATE flavours the
encoding is used for in practice. Off, a server sending deflate unasked
leaves a body nothing decodes, which is silent but rare. Neither is right;
not asking is the safer of the two until the client can honour it.

Generic spiders
---------------

.. figure:: ../_static/imgs/scrapy-differences-spiders.svg
   :alt: Scrapy's five generic spiders beside crawl's Spider trait and RuleSpider, with no equivalent for the XML, CSV and sitemap spiders, plus LinkSpider and MetaSpider, and how RuleSpider's first matching rule claims a link
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-spiders.svg

   **Five spiders against a trait and three.** The red rows are the gap; the
   lower panel is how ``RuleSpider`` decides which rule a link belongs to.

**Scrapy.** Ships five spiders to subclass: ``Spider``, ``CrawlSpider`` (rules
built from ``LinkExtractor``, each with its own callback and ``follow`` flag),
``XMLFeedSpider``, ``CSVFeedSpider`` and ``SitemapSpider``.

**crawl.** Ships the ``Spider`` trait and three implementations. ``LinkSpider``
follows every ``<a href>``, bounded by ``allowed_domains`` and the depth limit,
and ``with_follow(false)`` turns following off. ``RuleSpider`` is the
``CrawlSpider`` equivalent (:doc:`spiders`): an ordered list of ``Rule`` values,
each a ``LinkExtractor`` (:doc:`link-extractors`) with a callback and a
``follow`` flag, where the first rule to match a link claims it, ``follow``
defaults on only for a rule with no callback, and ``parse_start_url`` handles
the start pages before the rules run on them. ``MetaSpider`` records each
page's structured metadata and follows what a ``LinkExtractor`` allows; it has
no Scrapy counterpart (see `Structured metadata`_ below). Nothing reads a
sitemap, an XML feed or a CSV.

``RuleSpider`` differs from ``CrawlSpider`` in ways a port will meet:

- A callback is a name registered on the builder, not a method, and ``build()``
  refuses a name nothing is registered under rather than letting the crawl
  parse no pages. A queued request whose callback is gone by the time it is
  fetched, as after a rename between runs of a persistent crawl, is kept queued
  and fails the run rather than being parsed into nothing.
- A request records its rule's ``follow`` decision, not the rule's index,
  because a persisted request can outlive an edit to the rule list.
- ``process_link`` sees one link at a time, and a link it drops stays dropped.
  Scrapy's ``process_links`` sees the list, and a link it drops can then be
  claimed by a later rule.
- A link is claimed by request fingerprint, so two rules that spell one URL
  differently make one claim; a rewritten link is claimed under both URLs.
- There is no ``cb_kwargs``, ``errback`` or ``process_request``. Data reaches a
  callback in request metadata; ``link_text`` is set as it is in Scrapy.

**Why it matters.** A crawl that follows some kinds of link and scrapes others
is a few rules and a callback per kind of page, not a ``parse`` full of
branches. Three of Scrapy's five generic spiders — ``XMLFeedSpider``,
``CSVFeedSpider`` and ``SitemapSpider`` — have no equivalent here. This is a
gap, not a deliberate difference: the trait is the seam they would be built on,
and nothing in the design prevents them.

Structured metadata
-------------------

**Scrapy.** Has nothing built in. The usual answer is the separate
`extruct <https://github.com/scrapinghub/extruct>`__ library, called from a
spider's ``parse``, which reads JSON-LD, microdata, RDFa, Open Graph,
microformats and Dublin Core into a dictionary keyed by syntax.

**crawl.** ``scratchy::metadata::Metadata`` reads prefixed ``<meta>`` tags (Open
Graph, Twitter Cards, Dublin Core), JSON-LD, microdata and RDFa Lite, and
``MetaSpider`` runs it on every page of a crawl (:doc:`metadata`). The item is
likewise grouped by syntax. It differs from extruct's output in three ways:
every key is always present; microdata and RDFa share one shape, the JSON the
WHATWG microdata specification defines; and a ``skipped`` list records what
was found and not kept, and why.

**Why it matters.** extruct reads microformats, which ``crawl`` does not, and runs
full RDFa through rdflib, where ``crawl`` reads RDFa Lite. In the other direction,
``crawl`` caps what one page can make it allocate, per syntax, and says so in the
item when a cap is reached, which a crawl of pages nobody vetted needs.

Middleware coverage
-------------------

.. checked-by: default_middleware_lists_match_the_builder omits signin random_user_agent

Every middleware Scrapy installs by default has a ``crawl`` counterpart:
robots.txt, download timeout, user agent, retry, meta refresh, redirect,
cookies and HTTP cache on the downloader side; HTTP error, offsite, referer,
URL length and depth on the spider side. Scrapy's ``HttpAuthMiddleware`` and
``HttpProxyMiddleware`` are inert without configuration, so ``crawl`` ships them as
opt-in types rather than defaults; ``HttpCompressionMiddleware`` is the HTTP
client's own decompression; Scrapy's ``DownloaderStats`` counters are recorded by the engine itself; the deprecated
``AjaxCrawlMiddleware`` has no counterpart.

``crawl`` adds a rotating user agent, which Scrapy leaves to third-party packages;
it is inert until ``user_agents`` lists strings.

Scheduler ordering and persistence
----------------------------------

.. figure:: ../_static/imgs/scrapy-differences-scheduler.svg
   :alt: Requests pushed at one priority come out last-first from Scrapy's LIFO queues and first-first from crawl's heap; Scrapy's JOBDIR adds a disk tier beside memory where a program swaps the whole scheduler for SqliteScheduler
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-scheduler.svg

   **Last in first out, against first in first out.** Three requests at one
   priority leave Scrapy's queue newest first and ``crawl``'s heap oldest first;
   persistence is a second tier in Scrapy and a different scheduler in ``crawl``.

**Scrapy.** ``DownloaderAwarePriorityQueue`` chooses among per-domain queues by
downloader load. Within one priority the default disk queue is LIFO, so a
crawl proceeds depth-first. ``JOBDIR`` adds a disk queue beside the memory
queue; ``next_request`` drains memory first, then disk, and the dupefilter's
seen set is written to ``requests.seen``.

**crawl.** One heap ordered by priority then FIFO, so breadth-first within a
priority. Persistence replaces the whole scheduler with the opt-in
``SqliteScheduler`` instead of adding a disk tier (:doc:`scheduler`, :doc:`data-model`).

**Why it matters.** LIFO versus FIFO decides what a partial crawl contains.
Both persistent modes keep a seen set that only grows.

Engine loop and idle
--------------------

.. figure:: ../_static/imgs/scrapy-differences-engine-loop.svg
   :alt: Scrapy pulls requests while needs_backout, which counts downloads and responses waiting in the scraper, is false; crawl's crawl_loop spawns workers while the JoinSet is below concurrent_requests, and asks Spider idle for more when the queue is empty
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-engine-loop.svg

   **What holds the loop back.** Scrapy's backout counts parsing as well as
   downloading; ``crawl`` caps the number of workers, each of which fetches,
   parses and runs the pipelines for one request.

**Scrapy.** ``_start_scheduled_requests`` pulls from the scheduler while
``needs_backout`` is false, which checks downloader *and* scraper capacity.
When ``spider_is_idle`` it fires ``spider_idle``; a handler that raises
``DontCloseSpider``, usually after scheduling more requests, keeps the spider
open.

**crawl.** ``crawl_loop`` spawns while the ``JoinSet`` is below
``concurrent_requests``; when the queue is empty and nothing is in flight,
``Spider::idle`` is called and any requests it returns keep the crawl alive.
``run_forever`` is the standing form of that (:doc:`architecture`).

**Why it matters.** Scrapy's backout also counts responses waiting in the
scraper, so a slow ``parse`` throttles downloading. ``crawl`` counts workers only.

.. _page-limit:

Page limit
----------

.. figure:: ../_static/imgs/scrapy-differences-page-limit.svg
   :alt: With a page limit of four, Scrapy counts responses and asks to close, so requests already in flight overshoot it; crawl starts a request only while pages scraped plus requests in flight are below the limit, so it stops at exactly four
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-page-limit.svg

   **A limit of four pages.** Scrapy counts responses and asks to close, so
   what is already in flight lands after the limit; ``crawl`` counts what is in
   flight before it starts another request.

Scrapy's ``CloseSpider`` extension counts ``response_received`` signals and asks
the engine to close; its documentation warns the limit is exceeded by
requests already in flight. ``crawl`` counts requests in flight against
``close_spider_page_count``: it starts a request only while the pages already
scraped plus the requests in flight are fewer than the limit, so the crawl
stops at exactly that many pages. A request that ends without a response,
such as a failed download, a dropped request or a retry, does not count, nor
does one the spider refuses as unhandled, and another request is started in
its place. The ``crawl`` limit is a hard cap; Scrapy's is not.

Shutdown and in-flight work
---------------------------

.. figure:: ../_static/imgs/scrapy-differences-shutdown.svg
   :alt: On a stop Scrapy waits for in-flight downloads to finish and be processed, while crawl cancels its token, aborts in-flight fetches and hands their requests back to the queue, letting workers already past the fetch finish
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-shutdown.svg

   **Finish, or hand back.** Scrapy lets in-flight downloads complete; ``crawl``
   aborts them and returns their requests to the queue, while a worker
   already past its fetch finishes.

**Scrapy.** ``close_spider_async`` marks the slot as closing and waits for
``inprogress`` to empty, so in-flight downloads finish and are processed. A
second Ctrl-C forces the stop.

**crawl.** Cancelling the token aborts in-flight fetches and hands their
requests back to the scheduler; workers already past the fetch finish their
parse and pipelines.

**Why it matters.** With a persistent queue neither loses a request on a
graceful stop. Scrapy finishes the downloads in flight; ``crawl`` abandons them and
fetches those URLs again when the crawl resumes.

Stats and signals
-----------------

.. figure:: ../_static/imgs/scrapy-differences-signals.svg
   :alt: Scrapy sends each signal synchronously to every handler, so the engine waits; crawl counts the signal where it is emitted and broadcasts it to a dispatcher task, so the engine never waits and the counters stay exact
   :figclass: dgm
   :target: ../_static/imgs/scrapy-differences-signals.svg

   **Where the engine waits.** Both count exactly; Scrapy by running every
   handler before it goes on, ``crawl`` by counting at the emit and leaving
   delivery to a task of its own.

**Scrapy.** Signals dispatch synchronously through ``send_catch_log``, so the
core counters are exact and a slow handler blocks the engine.

**crawl.** Signals go through a broadcast channel to a dispatcher task, so a
handler never blocks the engine. The core counters are exact all the same:
the engine records each one synchronously where it emits the signal, not
where the signal is received, so an extension that lags behind the channel
misses signals only for itself (:doc:`signals`, :doc:`stats`).

Defaults that differ
--------------------

============================== ============= ====================================
Setting                        Scrapy        ``crawl``
============================== ============= ====================================
Download timeout               180 s         30 s
robots.txt obeyed              false         true
Depth limit                    0 (unlimited) 10
Order within one priority      LIFO          FIFO
Basic auth over plain ``http`` sent          withheld unless ``allow_insecure()``
============================== ============= ====================================

Concurrency (16), per-domain concurrency (8), retries (2) and the retry
status list are identical.

The last row is a deliberate departure. Scrapy's ``HttpAuthMiddleware``
matches on the domain alone, so a redirect from ``https`` to ``http`` on the
same host sends the password in a form anyone on the path can read; ``crawl``
withholds it and logs a warning instead. A host that really has no TLS opts
back in with one method call.
