Downloader middleware
=====================

.. checked-by: default_middleware_lists_match_the_builder

The downloader middleware is a framework of hooks into the request and
response processing between the engine and the downloader. Use it to rewrite,
answer or drop requests before download, and to rewrite, reschedule or drop
responses and errors after it. The default set, in order: robots.txt,
sign-in, download timeout, user agent, random user agent, retry, meta refresh,
redirect, cookies, and the HTTP cache when enabled.

Activating a downloader middleware
----------------------------------

.. code:: rust

   Crawler::builder(spider)
       .downloader_middleware(MyMiddleware::new())

User middlewares are appended after the defaults, so a registered one sees
requests after retry and user-agent have processed them, and responses
before they do. ``without_defaults()`` removes the built-ins except
``signin``, which every crawl has: the engine takes the credentials out of
every request URL, and ``signin`` is what sends a start URL's on.

.. _c-dlmw:

.. checked-by: default_middleware_lists_match_the_builder

**Responsibility.** Let plug-ins rewrite, answer, or drop requests before
download and rewrite, reschedule, or drop responses and errors after it.
Default members: robots.txt, sign-in (in every crawl), download timeout, user
agent, random user agent, retry, meta refresh, redirect, cookies.

.. figure:: ../_static/imgs/downloader-middleware.svg
   :alt: The downloader middleware onion: a request passes down through the default middlewares in registration order, then those the program adds, to the downloader; the response or error passes back up through them in reverse
   :figclass: dgm
   :target: ../_static/imgs/downloader-middleware.svg

   **An onion, not a list.** The first middleware registered is the outermost:
   it sees requests first and responses last. That is why a middleware the
   program adds, registered after every default, gets first look at every
   response, and why retry, registered after robots.txt and user agent, can
   reschedule a response before they see it.

.. rst-class:: spec

.. checked-by: stated_setting_defaults_match_settings_default

:Where it lives: Trait and chain: ``crawl/src/middleware/downloader.rs``.
   Built-ins: ``middleware/builtin/`` (also ``DefaultHeadersMiddleware`` in
   ``default_headers.rs``, exported but not installed by default).
:Interface: ``DownloaderMiddleware { name, process_request, process_response, process_error }``,
   all with pass-through defaults. The chain exposes ``names()`` for the
   startup log line, and ``download(request, downloader, spider, observer)``,
   the one walk through it: the engine sends every page through it, and a
   middleware that fetches something of its own sends that through it too, with
   a ``DownloadObserver`` that hears of each download (with its latency),
   each request dropped, each response ignored, and each final failure. ``tests/it/one_walker.rs`` fails on a call to
   ``process_request``, ``process_response`` or ``process_error`` anywhere
   else.
:Invariants: robots.txt is fetched at most once per origin per
   ``robotstxt_cache_secs`` (``OnceCell`` per origin,
   ``builtin/robotstxt.rs``), through every downloader middleware after
   ``robotstxt`` and then the downloader
   (``DownloaderMiddlewareChain::download``), so the proxy, user agent,
   headers, timeout and credentials a page gets apply to it. That chain does
   not contain ``robotstxt``, so the fetch cannot recurse; it also carries
   ``ignore_robots`` for any second robots middleware further in. It never
   reaches the spider middlewares, the spider or the pipelines and is not
   counted as a page. A retried request is exempt from the duplicate filter,
   otherwise it would be rejected as already seen.
:Failure modes: A 5xx or a 429 once the chain's retries are spent is the
   server answering "not now", which disallows every request to an origin the
   crawl has no rules for yet, as RFC 9309 section 2.3.1.4 requires (each drop
   counted in ``robotstxt/forbidden_undecided``). It once allowed them for
   now, so a site whose robots.txt answered 503 had the pages it disallowed
   fetched. A network failure (DNS, a refused or reset connection, TLS, a
   timeout; counted in ``robotstxt/error_count``) got no answer at all, and
   allows the origin without rules instead (``robotstxt/unreachable_allowed``):
   a server that cannot be reached for its robots.txt mostly cannot be reached
   for its pages either, and a crawl of many sites should not stop at a
   robots.txt that times out while the pages answer. Either verdict is cached
   for a shorter while than one that succeeded, so the next requests do not
   fetch it again: at least a minute, or ten times as long as the failing
   fetch took if longer, never longer than ``robotstxt_cache_secs`` (an hour
   when that is 0), and the first refetch that gets an answer replaces it. The
   RFC lets a crawler fall back to allowing after a long outage (it suggests
   30 days); this one keeps disallowing for as long as the server answers
   5xx or 429. When the fetch that fails is the refetch of
   rules the crawl already holds, those rules are obeyed still, for the same
   shorter while and then fetched again, until a refetch gets an answer
   (``robotstxt/stale_rules_kept``). There is no limit on how long: RFC 9309
   lets a crawler keep using a cached copy while the file is unreachable. They
   were once thrown away before the refetch, so a 503 at the refetch allowed
   what they forbade. A middleware that drops the robots.txt fetch or its
   response, or a parser that panics on the file, leaves it unread, which
   disallows the origin on the same schedule as an unreachable file (the drop
   also counts ``robotstxt/error_count``); both once allowed everything, the
   first for good. An origin no robots.txt URL can be made for refuses its
   requests, and a URL whose check against a large rule set panics is refused,
   where it was once allowed; each counts in ``robotstxt/forbidden_undecided``.
   A middleware returning ``Err`` from ``process_request`` or
   ``process_response`` is offered to ``process_error``, as a download error
   is; unclaimed, it ends the request with a ``DownloadError`` signal
   (``middleware_request_errors_are_offered_to_retry``, ``tests/it/crawl.rs``). A
   download cancelled with the crawl hands back the request the queue gave out,
   not what the middlewares made of it, so nothing they added for that attempt
   goes back on the queue.
:Bounds: ``retry_times`` = 2 attempts after the first; ``retry_http_codes`` =
   500, 502, 503, 504, 522, 524, 408, 429. Robots cache: one entry per origin,
   kept for ``robotstxt_cache_secs`` from when the verdict was decided (a
   failed one for the shorter while above). An entry holding rules is swept
   only once it has gone unrequested for another ``robotstxt_cache_secs`` (an
   hour when that is 0) past that, so rules are not forgotten between an
   origin's requests; an origin requested after that is fetched as if new, and
   a failure then disallows it. A robots.txt URL's own redirects: at most five,
   followed by the robots middleware itself.
:Extension point: ``CrawlerBuilder::downloader_middleware(impl DownloaderMiddleware)``.
   Registered after defaults, so it sees requests after retry/user agent and
   responses before them. ``tests/it/crawl.rs`` shows a cache that answers ``/b``
   without a download.

Writing your own
----------------

Inside the framework every built-in middleware is one file under
``crawl/src/middleware/builtin/``, and that module's documentation is the
recipe for adding another: file, export, default registration, setting,
stats counter, test, and docs row. A middleware in your own crate needs only
the first step and a builder call.

.. code:: rust

   use scratchy::middleware::{DownloaderMiddleware, RequestFlow, ResponseFlow, ErrorFlow};

   struct Sign { key: String }

   #[async_trait]
   impl DownloaderMiddleware for Sign {
       fn name(&self) -> &str { "sign" }

       async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
           let signed = request.with_header("x-signature", &self.key)?;
           Ok(RequestFlow::Continue(signed))
       }
   }

Return ``RequestFlow::Respond(response)`` to skip the download,
``RequestFlow::Drop { request, reason }`` to discard the request,
``ResponseFlow::Reschedule(request)`` to put a request back on the queue instead
of the response, and ``ErrorFlow::Reschedule`` or ``ErrorFlow::Respond`` to
recover from a download error.

Built-in downloader middlewares
-------------------------------

===================== =================================================================================== ====================================================================================================================================================================================================================================================
Name                  Settings                                                                            Does
===================== =================================================================================== ====================================================================================================================================================================================================================================================
``robotstxt``         ``robotstxt_obey``, ``robotstxt_cache_secs``, ``user_agent``                        Fetches ``robots.txt`` once per origin, through every downloader middleware after it (so a proxy, user agent, default headers, timeout, credentials, retries, cookies and the cache apply as they do to a page) and then the installed downloader, and drops disallowed requests. The fetch is a download and not a page: no spider middleware, spider or pipeline sees it, and it counts in every download statistic (``downloader/*``, and ``retry/*`` or ``httpcache/*`` as it passes them) and in no page statistic (see :ref:`d-stats`). It follows up to five redirects of the ``robots.txt`` URL itself, to any host, and carries ``dont_redirect`` so the chain does not. The file is downloaded no further than RFC 9309's parsing limit of 500 KiB and one byte, which says whether it went on (the ``body_read_limit`` meta value), so a larger file is never held whole, and parsed off the async worker: a larger file is read to its last whole line within the limit and the rest ignored, and a large rule set is checked against each URL off the worker too. A file the site does not serve, missing or refused (any 4xx other than 429: a 404 or 410, and a 401, 403 or 451 too, which RFC 9309 section 2.3.1.3 calls unavailable and lets a crawler read as no restriction), or one with no rules the parser can read allows everything; a 5xx or a 429, a downloader middleware dropping the fetch, or a parser panic leaves it unread, which disallows every request to the origin (``robotstxt/forbidden_undecided``), and a network failure, where nothing answered, allows every request to it (``robotstxt/unreachable_allowed``), either until a refetch, after a shorter while (at least a minute, or ten times as long as the failing fetch took), gets an answer, except that when rules fetched before are held for the origin they are obeyed still until a refetch gets an answer (``robotstxt/stale_rules_kept``). A request the rules allow carries their ``Crawl-delay``, when the agent's group names one, as its ``crawl_delay_ms`` meta value, filled in for the attempt, and the downloader keeps the longer of it and ``download_delay_ms`` between two requests to the host; one longer than ``most_crawl_delay_secs`` (60) is honoured too, and logged as a warning, up to ten times it: a longer one no crawl could keep (a request waiting out its delay holds a worker), so its origin's requests are dropped (``robotstxt/crawl_delay_refused``). Requests with the ``ignore_robots`` meta flag bypass it.
``signin``            none                                                                                Signs in to an origin with the user name and password written in a start URL, as a browser does. The engine takes them out of each start request's URL (what ``Spider::start_requests`` gives) before the scheduler sees it, and records them in ``CrawlContext::sign_ins`` for the URL's exact origin: scheme, host and port. Credentials in any other request URL are taken out and ignored, nothing recorded and nothing sent with them: a link found on a page, a request a spider builds in a callback or its idle hook, a redirect, a meta refresh, a ``robots.txt`` redirect, and a row a queue from an earlier release holds. Each such URL whose credentials are not its origin's sign-in counts in ``signin/url_credentials_ignored``, and a warning names its origin, never the credentials, once per origin for the first 64. This middleware sends a start URL's credentials as a basic ``Authorization`` header marked sensitive on every request to that origin that has no ``Authorization`` header (links, redirects and meta refreshes within the origin, retries, ``robots.txt``, a request read back from a queue), and never to another host, another port, or the same host over the other scheme; a redirect to another origin is sent without them. The first credentials recorded for an origin stay for the crawl, and other credentials in a later start URL are dropped with a warning. A spider whose own requests need signing in gives the credentials in a start URL for the origin, sets an ``Authorization`` header marked sensitive, adds ``httpauth``, or records them with ``SignIns::take_from``. A plain-``http`` origin is signed in to as written, with one warning. For their own origin they win over ``httpauth``, which runs after this middleware. An origin answering 401 is warned about once and, like any 401, not retried. Installed in every crawl, first after ``robotstxt``, ``without_defaults()`` included. No queue stores the credentials, so a resumed crawl signs in from its start URLs (see :doc:`jobs`).
``user_agent``        ``user_agent``                                                                      Sets the ``User-Agent`` header when the request has none.
``random_user_agent`` ``user_agents``, ``user_agent_rotation``, ``crawl_key``                             Replaces the ``User-Agent`` the ``user_agent`` middleware filled in (or a missing one) with a string drawn from ``user_agents``: once per host by default, per request, or once per crawl, the host and crawl draws per crawl identity (``crawl_key``), shared by every instance and resume. A spider's own header is kept. Inert while ``user_agents`` is empty. The ``robots.txt`` group matched stays ``Settings::robots_agent``'s.
``retry``             ``retry_enabled``, ``retry_times``, ``retry_http_codes``, ``retry_priority_adjust`` Reschedules responses with a retryable status and requests that failed with a retryable error, with ``retry_times`` incremented, priority adjusted, and the duplicate filter bypassed.
``redirect``          ``max_redirects``                                                                   Turns 301, 302, 303, 307 and 308 responses into a new request for the ``Location`` target, so every hop passes the chain and the ``robots.txt`` check, queued ``redirect_priority_adjust`` (2) ahead of its request so it is followed next; a hop is not a page, and counts against no page limit. 301/302/303 change a non-GET request to GET; credentials are dropped when the origin changes. A request with the ``dont_redirect`` meta flag gets its 3xx back untouched. A hop whose target is the page itself, however spelled (the same ``Request::fingerprint``: a cookie check answering ``302 Location: /a`` on ``/a``, a reordered query, another percent-escape case), is followed and not dropped as a duplicate: the engine exempts a request going back on the queue from the duplicate filter when ``Request::is_same_resource`` says it is the popped request, the one comparison the meta refresh check makes too. The hop count still grows, so a true loop stops at ``max_redirects`` (``redirect/max_reached``).
``download_timeout``  ``download_timeout_secs``                                                           Gives every request a ``download_timeout_secs`` meta value unless it has one, which the downloader applies per request.
``metarefresh``       ``metarefresh_enabled``, ``metarefresh_maxdelay_secs``, ``max_redirects``           Follows ``<meta http-equiv="refresh">`` in 2xx markup pages whose delay is within the limit, as a redirect to the named URL, read as the HTML standard reads it: ``url``, ``=`` and the white space around them skipped in any case and spacing, a quoted value ended at its closing quote (``0; URL = '/new'`` is ``/new``). A relative URL resolves against the page's ``<base href>`` where it declares one, as its links do (see :doc:`selectors`). A page is read exactly when ``LinkSpider`` would read it: no ``Content-Type``, or HTML, XHTML or XML; a document nested too deeply to parse safely passes through unread; parsing runs off the async worker. A page is parsed here only when a scan of its text finds an ``http-equiv`` attribute that could name a refresh, and the spider is then handed that tree; any other page's one parse is the spider's. A refresh written inside ``<noscript>`` is not followed, as in Scrapy's default ``METAREFRESH_IGNORE_TAGS``: it sends a client without JavaScript to a page saying JavaScript is required. Nor is one inside a ``<template>``, whose contents a browser keeps out of the document. Where a ``<noscript>`` ends is read from the markup as written, at its ``</noscript>``, not from the parsed tree, where the parser ends one early at text, an ``<img>`` or a ``<p>`` in the head and moves the rest, a refresh included, into the body. That reading models only where the parser switches into raw text, which is exact in HTML; no refresh is followed past the point where it stops being exact: a ``<frameset>``, or, after an ``<svg>`` or ``<math>``, the first raw-text element or ``<![CDATA[``. A refresh before that point, in the head for one, is followed as usual. ``dont_redirect`` meta opts a request out. A refresh to the page itself, asked by fingerprint (``Request::is_same_resource``), so a refresh to ``#main`` or to the query in another order counts, is not followed: the spider gets the page.
``cookies``           ``cookies_enabled``                                                                 Keeps one cookie jar per crawl: stores ``Set-Cookie`` from responses and sends matching cookies with later requests, within a browser's limits (see :ref:`cookie-limits`). A cookie whose ``Domain`` is a public suffix by the Public Suffix List (``com``, ``co.uk``, ``github.io``) is refused, unless the request's host is that very name, where it is kept as host-only, so no site can set a cookie for every other site under its suffix (RFC 6265 section 5.3 step 5). ``dont_merge_cookies`` meta opts a request out. A ``Cookie`` header the spider sets stays the spider's: the pairs the jar accepts also join the jar, and the header is sent as the spider wrote it on every download of that request, with the jar's other cookies for the URL after it, whether the jar is on, off or opted out and whether or not it accepts the pairs. A retry, a redirect or a meta refresh within the origin keeps it; one to another origin drops it, as it drops ``Authorization``. A pair the spider's header gives over ``https`` is stored ``Secure``, so a hop that downgrades to ``http``, which drops the spider's header, does not get it back from the jar in clear text. The header the jar builds is marked sensitive and recorded as the jar's in the ``spider_cookie`` meta key, which holds the spider's own header meanwhile, so every hop removes the jar's header and puts the spider's back, and a persistent queue stores the spider's header but never the jar's. A spider that does not want its own cookie stored marks the header sensitive.
``httpcache``         ``httpcache_enabled``, ``httpcache_dir``, ``httpcache_expiration_secs``             Stores every response on disk by request fingerprint and serves later requests from it (Scrapy's dummy policy). ``dont_cache`` meta opts out; a cached response's request carries ``cached = true``. With ``httpcache_ignore_missing`` a request the cache cannot answer is dropped instead of fetched, and an origin whose ``robots.txt`` it does not hold has every request dropped for the same reason; a retry is served what its page was, and a ``dont_cache`` request is dropped, so a replay reaches no network. Off by default.
``default_headers``   none                                                                                Adds fixed headers to requests that lack them. ``DefaultHeadersMiddleware::new(headers)`` returns a ``Result``, and refuses with ``Error::Config`` a credential header (a name in ``request::CREDENTIAL_HEADERS`` or a value marked sensitive), naming the header and never its value, because these go to every host the crawl reaches. ``with_origin_headers(origin, headers)`` adds headers, credentials among them, to the requests for that one origin (scheme, host and port) and no other, so a redirect to another origin does not get them back; an ``origin`` that is not a URL, or has no origin of its own (``data:``, ``file:``), is refused. What it fills in is recorded as the middleware's, so a retry, a redirect and a queue drop it. Available but not installed by default.
``httpauth``          none                                                                                ``HttpAuthMiddleware::new(user, password, domain)``: HTTP basic authentication for the hosts one configured domain names (``example.com`` exactly, ``*.example.com`` its subdomains), over ``https`` only. The domain is read as every configured domain is (``allowed_domains``, ``scratchy::host::check_domain``): leading dots and a trailing dot trimmed, lower-cased, and a Unicode name in its IDNA (``xn--``) form; one that names no host, such as the empty one an unset setting leaves, or a pattern ``check_domain`` refuses, is refused with ``Error::Config``. Not installed by default. ``.allow_insecure()`` permits a plain-``http`` host that genuinely has no TLS. A request that already has an ``Authorization`` header keeps it, so on an origin a request URL signed in to, ``signin``'s credentials are sent instead; the other hosts of the domain get these.
``httpproxy``         none                                                                                ``HttpProxyMiddleware::new(url)``: sets the ``proxy`` meta value the downloader turns into a proxied client, on a request that names none; credentials may be in the URL. The proxy it fills in is recorded as the middleware's (the ``filled_by_middleware`` meta record), so a queue does not write it at all, and the request read back gets the middleware's proxy, credentials included, on its next download. A proxy a spider pinned is written without the credentials in its URL and comes back without them; give credentials to the middleware rather than to request meta. Not installed by default.
===================== =================================================================================== ====================================================================================================================================================================================================================================================

.. _cookie-limits:

Cookie limits
-------------

A jar that keeps every cookie it is given sends all of them back. A news site
that remembers each article read with a cookie of its own
(``recently_viewed_article_000123=1``) adds one cookie to the ``Cookie``
header per page. Before the limits below, that header reached 8,226 bytes
after 242 pages, the server answered ``400 Request Header Too Large`` to every
further request, and the crawl of the site ended early without an error. The
``cookies`` middleware therefore keeps a browser's limits, which RFC 6265
section 5.3 permits. They are constants in
``scratchy::middleware::builtin::cookies``:

* ``MAX_COOKIE_BYTES`` = 4096. A cookie whose name and value together are
  longer is refused, as Chromium and Firefox refuse it.
* ``MAX_COOKIES_PER_DOMAIN`` = 180, as in Chromium and Firefox. The domain is
  the one the cookie is filed under: a host-only cookie from ``example.com``
  and one set with ``Domain=example.com`` share it; ``www.example.com`` has
  its own.
* ``MAX_COOKIES`` = 3300 in the whole jar, as in Chromium. This is the limit
  a broad crawl reaches.
* ``MAX_COOKIE_HEADER_BYTES`` = 8000, the longest ``Cookie`` header sent. The
  cap per domain does not keep the header small on its own: 180 cookies of
  50 bytes already pass the 8 KiB request header line that nginx and Apache
  accept by default. Browsers have no such bound and rely on a person
  clearing their cookies; a crawler has nobody to do that.

While the cap per domain or in total is exceeded, the jar removes expired
cookies first, then the cookie used least recently (stored, refreshed or sent
longest ago), and among cookies last used at the same moment, which is every
cookie sent on the same request, the one created most recently. These caps
are checked after all of a response's cookies are stored, so a response's own
cookies go only when that one response sets more than the cap.

The tie-break protects a login. A session cookie set once and sent with every
request is used as recently as any cookie, and it is older than every cookie
the site adds page by page afterwards, so those go first. Breaking the tie the
other way, as Chromium does, evicts the session as soon as the domain fills,
and a spider that logs in again is logged out again for as long as the crawl
runs. The cost falls on a cookie set by the previous page and sent once: when
the next page adds a cookie to a full domain, that one goes, and a site that
needs it sets it again.

The header bound goes by sending, not storing. While the cookies for a
request would make a header over 8000 bytes, the jar evicts a cookie never
sent first, then the one sent longest ago, and among those the one created
most recently. A cookie stored after a request was sent is newer than the
cookies that request carried, but it is not in use. Ordered by last use
instead, four cookies of 1950 bytes set by one page pushed out the 200-byte
session that page had been requested with, and a site setting them on every
page logged the crawl out after each login. The cost now falls on the newest
cookies: while the header is full of cookies in use, a new one is evicted
before it is sent, and one the site sets on every response is evicted again
each time. That costs no request, which a lost login does. A cookie in use
leaves when it expires, when the site deletes it, or when requests stop
matching its path, and that makes room.

A ``Cookie`` header the spider set is sent as written and never trimmed. The
jar's cookies fill the room it leaves under the bound, and those that do not
fit are left out of that request rather than evicted.

Unexpired cookies evicted are counted in the ``cookies/evicted`` statistic
(``gns_cookies_evicted_total``). A value that keeps climbing means a site
sets cookies faster than the limits keep them; the crawl carries on. Cookie
names and values are never logged.
