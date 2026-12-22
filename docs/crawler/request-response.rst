Requests and responses
======================

``Request`` and ``Response`` carry one unit of work through the system.
``Request`` is serialisable so a scheduler can store it outside the process;
``Response`` is not, and carries the request that produced it.

.. _c-types:

**Responsibility.** Carry one unit of work through the system in a shape every
plug-in can read, and make the request serialisable so a scheduler can store it
outside the process.

.. figure:: ../_static/imgs/request-response.svg
   :alt: Request, Response and Item types and how one becomes the next
   :figclass: dgm
   :target: ../_static/imgs/request-response.svg

   **A request becomes a response becomes items and more requests.** The
   fingerprint is what the duplicate filters key on: fragment stripped, query
   sorted but never decoded, headers ignored, so two links that differ only in
   parameter order are the same page and two whose parameters differ in any
   byte are not.

.. rst-class:: spec

:Where it lives: ``crawl/src/request.rs``, ``response.rs``, ``item.rs``, plus
   ``selector.rs`` (the ``css()`` helper and ``ElementExt``).
:Interface: Builders ``Request::get/post/new/from_url`` and ``with_*`` setters;
   typed meta accessors ``depth()``, ``retries()``, ``meta_flag()``.
   ``Response::text()`` decodes by declared charset (encoding_rs), ``html()``
   parses with scraper, ``read_document(read)`` parses the body and runs
   ``read`` over the tree, both on tokio's blocking pool (how the crate's own
   spiders read a page, and the one to prefer for arbitrary pages, since a page
   can make a reader do far more work than its size), ``json()``, ``follow()``,
   ``links()`` (absolute, http(s) only, de-duplicated, fragments dropped).
:Invariants: A ``Request`` always has a parsed ``Url``; ``Request::get`` and
   ``Request::post`` are the fallible constructors, and both fail only on
   parsing the URL; ``new`` and ``from_url`` take a parsed ``Url``. Depth and
   retry counts live in ``meta`` as JSON numbers, so they survive serialisation
   to a store. ``fingerprint()`` is persisted by the SQLite scheduler (the
   keys of ``queue_seen``) and as the HTTP cache's file names, and nothing recomputes
   a stored one, so a change to what it hashes re-fetches pages after an
   upgrade; ``fingerprints_are_pinned_because_they_are_persisted`` fails on
   one, and the change must say in the changelog what an existing database and
   cache do. Its canonical form is one routine, ``canonical.rs``, shared with
   ``LinkExtractor::canonicalize``.
:Failure modes: Bad URL → ``Error::Url``. Bad header → ``Error::Header``. Bad
   selector → ``Error::Selector``. Undecodable body never fails: replacement
   characters.
:Bounds: Body size is bounded by the downloader, which reads the body into
   memory up to ``download_max_bytes``, or up to a request's
   ``body_read_limit`` meta value (``BODY_READ_LIMIT_KEY``) when that is
   smaller, cutting the body there without an error (see :ref:`3.4
   <c-downloader>`). A URL built from page input goes through ``host::join``,
   which refuses a result longer than ``host::MAX_URL_BYTES`` (8 KiB), checked
   on the base and the reference before the join and on the result after it;
   ``crawl/clippy.toml`` refuses ``Url::join`` anywhere else in the crate. A
   link's text is cut at ``linkextractor::MAX_LINK_TEXT_BYTES`` (1 KiB), at a
   character boundary.
:Extension point: Add a new meta key as a ``pub const`` next to ``DEPTH_KEY``
   (``request.rs``) with a typed accessor; middlewares read it with
   ``meta_flag`` or ``meta_value``. Decide whether it belongs in
   ``PER_HOP_META``, which ``reset_for_hop`` clears when a request moves to a
   new URL: ``retry_times`` does, ``seed`` deliberately does not, because
   descending from a start request is a property of the whole redirect chain.

.. _d-request-json:

Request wire format
-------------------

The ``payload`` column and any future broker message carry this JSON, produced
by serde from ``request.rs``. It is also the shape a custom ``Scheduler``
should store.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Field
     - JSON type
     - Default on read
     - Source
   * - ``url``
     - string
     - required
     - ``url::Url`` with serde feature. Written without a user name or
       password. A crawl takes them out of every request URL before the
       scheduler sees the request. Those in a start request's URL sign the
       crawl in to the URL's origin (``CrawlContext::sign_ins``, the ``signin``
       row of :doc:`downloader middleware <downloader-middleware>`). Those in
       any other request's URL, a link found on a page, a request a spider
       builds, a redirect, are ignored: nothing is signed in with them or sent
       with them, and ``signin/url_credentials_ignored`` counts them. So a
       queue holds neither them nor the ``Authorization`` header a sign-in is
       sent as, and a resumed crawl signs in again from its start URLs (see
       :doc:`jobs <jobs>`). Serialisation leaves them out of a URL that still
       holds them. A row an earlier release wrote with them is read back with
       them, and the engine takes them out when the scheduler hands it out,
       without using them. ``Debug`` of the request, of its response, of a
       signal and of every other type holding a URL, every log line and every
       item a built-in spider exports show any URL without them, through
       ``RedactedUrl``, or ``RedactedUrlText`` for a URL held as text or a list
       of them.
   * - ``method``
     - string, e.g. ``"GET"``
     - required
     - ``http_serde::method``
   * - ``headers``
     - object of string → string or array
     - required (may be ``{}``)
     - ``http_serde::header_map``. A value marked sensitive
       (``HeaderValue::set_sensitive``) is never written, so the ``Cookie`` and
       ``Authorization`` headers the middlewares add stay out of the queue and
       are added again on the next download. Nor is a header only a server
       sends (``set-cookie``, ``set-cookie2``, ``www-authenticate``,
       ``proxy-authenticate``). A header the spider set is written unless the
       spider marked it sensitive, ``Authorization``, ``Proxy-Authorization``
       and ``Cookie`` included, so a resumed crawl sends it again: **marking a
       header sensitive is how a spider keeps it off disk**. Printing and
       forwarding do not wait for the mark: every credential header, a name in
       ``request::CREDENTIAL_HEADERS`` or a value marked sensitive, is printed
       by ``Debug`` as ``Sensitive``, dropped when a redirect or a meta refresh
       goes to another origin, and left out of the HTTP cache. A header no
       standard names, such as ``X-Api-Key``, is a credential once the spider
       marks it, and an ordinary header until then.
   * - ``body``
     - array of byte values or ``null``
     - ``null``
     - ``bytes::Bytes`` serde. Written as it is, so a resumed ``POST`` sends it
       again. ``Debug`` prints its length, never its bytes, since a login form
       carries a password.
   * - ``priority``
     - integer
     - 0
     -
   * - ``dont_filter``
     - boolean
     - false
     -
   * - ``callback``
     - string or ``null``
     - ``null``
     -
   * - ``meta``
     - object
     - ``{}``
     - Keys used by built-ins: ``depth``, ``retry_times``, ``redirect_times``,
       ``download_timeout_secs``, ``body_read_limit``, ``crawl_delay_ms``,
       ``handed_out`` (numbers);
       ``ignore_robots``, ``allow_offsite``, ``dont_redirect``,
       ``handle_httpstatus_all``, ``dont_merge_cookies``, ``dont_cache``,
       ``cached``, ``seed`` (bool);
       ``proxy`` (string, written without its user name and password; a proxy
       ``HttpProxyMiddleware`` filled in is not written at all, and is filled
       in again on the next download); ``spider_cookie`` (string or ``null``:
       present while the ``Cookie`` header is the one the cookie jar built, and
       holding the ``Cookie`` header the spider set, or ``null`` when it set
       none; written as ``null`` when the spider marked its header sensitive);
       ``offer`` (string, ``OFFER_KEY``: the engine's id for an offer to the
       scheduler, taken out of the request a scheduler stores)

.. rst-class:: note

Round trip is covered by ``request.rs`` (JSON) and ``sqlite/tests.rs`` test
``round_trips_every_request_field`` (through the table). The body is stored as
a JSON array of numbers, which is roughly four times its size; a binary column
would be smaller, but nothing today sends bodies through the queue except
``POST`` requests a custom spider creates.

.. rst-class:: note

**A secret does not belong in a query string.** The URL is the page's identity:
it is written to the queue and the ``seen`` table, hashed into the fingerprint
that names an HTTP cache entry, printed by ``Debug``, logged and exported as it
is, less a user name and password and the ``utm_*`` and ``strip_query``
keys, and nothing else takes a token out of ``?api_key=…``. Send a token in a header the spider marks sensitive, or as the
user name and password of a start URL, which the crawl takes out of the URL and
signs in with (see :doc:`jobs <jobs>`).
