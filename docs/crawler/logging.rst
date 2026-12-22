Logging
=======

The crawl library logs through the `tracing <https://docs.rs/tracing>`__
crate and installs no subscriber of its own: a program that wants the lines
installs one in ``main``:

.. code:: rust

   tracing_subscriber::fmt()
       .with_env_filter("info,crawl=debug")
       .with_writer(std::io::stderr)
       .init();

The ``gns`` binary, one user of the library, installs
``tracing_subscriber::fmt`` writing to stderr with the filter from ``--log``
(``GNS_LOG``), through ``tracing_appender::non_blocking``: a thread of its
own writes the lines from a bounded buffer, and a line is dropped when the
buffer is full, so a stderr nobody reads never blocks a thread that logs.

========= ============================================================================================================================================
Level     What is logged
========= ============================================================================================================================================
``info``  crawl start (with the component lists), progress every ``log_stats_interval_secs``, crawl finish with reason and elapsed time
``warn``  recoverable failures: a download that no middleware rescued, a pipeline or extension error, a failed close hook, a lagging signal dispatcher
``error`` a spider callback failure, a worker task panic, an engine or open failure
``debug`` per-request verdicts: filtered duplicates, dropped requests and responses, retries
========= ============================================================================================================================================

There are no spans and no request ids; correlate by URL. A crawl's request
URLs hold no user name or password: the crawl takes them out of a start URL
that signs in to a site before the request is scheduled. Any URL is logged
without them all the same, through ``scratchy::request::RedactedUrl``, or
``scratchy::request::RedactedUrlText`` for a URL held as text, since a proxy
URL, a link or a URL a spider has not handed over yet can hold them; a
spider or plug-in logging a URL should do the same. ``Debug`` of a request,
a response, a signal or a link does so already, so logging one of those with
``?value`` is safe. ``Debug`` of a request or a response also prints every
credential header as ``Sensitive`` (a name in ``request::CREDENTIAL_HEADERS``,
such as ``Authorization``, ``Proxy-Authorization`` or ``Set-Cookie``, or a
value marked sensitive) and the body of a request or a response as its length. Logs are one of
three observability channels; the other two are statistics and signals.

A URL's query string is logged as it is. The query is part of the page's
identity, so the crawl rewrites it only to take out the ``utm_*`` keys and
the ones ``strip_query`` names, and a token written there reaches
the log, the queue, the HTTP cache and the exported items. A secret does not
belong in a query string: send it in a header the spider marks sensitive, or
as the URL's user name and password, which the crawl takes out and signs in
with.

.. _x-observe:

Observability and trust boundaries
----------------------------------

.. figure:: ../_static/imgs/logging.svg
   :alt: Three observability channels (tracing to stderr, stats snapshot, signals) and the trust boundary: untrusted HTML, robots.txt and settings file enter; no authentication anywhere
   :figclass: dgm
   :target: ../_static/imgs/logging.svg

   **Three channels out, four inputs in.** The framework is a client, not a
   server: its trust question is what it fetches, and the answer is that
   fetched bytes are only ever parsed.
