Spider middleware
=================

The spider middleware is a framework of hooks into the spider processing
mechanism: what reaches the spider, and what leaves it.

Activating a spider middleware
------------------------------

.. code:: rust

   Crawler::builder(spider)
       .spider_middleware(MyMiddleware::new())

A registered one runs last on input and first on output, so it sees the
spider's raw output before depth or offsite touch it.

.. _c-spmw:

.. checked-by: default_middleware_lists_match_the_builder

**Responsibility.** Filter what reaches the spider and what leaves it.
Defaults: HTTP error filtering on the way in; offsite, referer, URL length and
depth on the way out.

.. figure:: ../_static/imgs/spider-middleware.svg
   :alt: Spider middleware: process_input runs forward into the spider, process_output runs in reverse from it
   :figclass: dgm
   :target: ../_static/imgs/spider-middleware.svg

   **Input forward, output backward.** The chain has no short-circuit verdicts:
   every output middleware sees the whole ``Vec<Output>`` and returns what
   survives.

.. rst-class:: spec

:Where it lives: ``crawl/src/middleware/spider.rs``; built-ins one per file
   under ``middleware/builtin/``.
:Interface: ``SpiderMiddleware { name, process_input, process_output, process_start_requests }``.
:Invariants: Every request leaving a spider carries a depth (depth middleware
   sets it unconditionally, ``builtin/``). Non-2xx responses never reach
   ``parse`` unless ``httperror_allow_all`` or the request's
   ``handle_httpstatus_all`` flag says so.
:Failure modes: Input ``Err`` → ``ResponseIgnored`` signal. Output ``Err`` →
   ``SpiderError`` signal and every output of that page is lost, items
   included.
:Bounds: ``depth_limit`` (10 by default; 0 = unlimited).
:Extension point: ``CrawlerBuilder::spider_middleware`` ("Activating a spider
   middleware", above).

Writing your own
----------------

Inside the framework every built-in middleware is one file under
``crawl/src/middleware/builtin/``, and that module's documentation is the
recipe for adding another: file, export, default registration, setting,
stats counter, test, and docs row. A middleware in your own crate needs only
the first step and a builder call.

.. code:: rust

   use scratchy::middleware::SpiderMiddleware;

   struct DropPaywalled;

   #[async_trait]
   impl SpiderMiddleware for DropPaywalled {
       fn name(&self) -> &str { "drop_paywalled" }

       async fn process_input(&self, response: Response, _spider: &dyn Spider) -> Result<Response> {
           if response.text().contains("subscribe to continue") {
               return Err(Error::dropped("paywalled"));
           }
           Ok(response)
       }
   }

Returning ``Err`` from ``process_input`` drops the response with a
``ResponseIgnored`` signal. ``process_output`` receives the whole ``Vec<Output>``
and returns the survivors; ``process_start_requests`` runs once at open.

Built-in spider middlewares
---------------------------

============= ============================ ====================================================================================================================================
Name          Settings                     Does
============= ============================ ====================================================================================================================================
``httperror`` ``httperror_allow_all``      Drops non-2xx responses before the spider unless the request carries the ``handle_httpstatus_all`` meta flag.
``offsite``   spider's ``allowed_domains`` Drops requests to hosts outside the allowed domains; an empty list allows everything. A domain names exactly its host, and a pattern's ``*`` labels stand for one or more whole labels (``*.example.com`` for its subdomains, never ``example.com`` itself). Each is read as a host: leading dots and a trailing dot trimmed, lower-cased, a Unicode name in its IDNA (``xn--``) form; one ``scratchy::host::check_domain`` refuses (``*.com``, ``*example.com``) matches nothing. A request with the ``allow_offsite`` meta flag (Scrapy's) is kept, and the redirect middleware follows its redirects off the domains too: a fetch that lives elsewhere by nature, such as a page's image on a CDN.
``referer``   ``referer_enabled``          Sets ``Referer`` on follow-up requests to the page they came from, never from https to http, with fragment and credentials stripped.
``urllength`` ``urllength_limit``          Drops follow-up requests whose URL is longer than the limit (2083 by default).
``depth``     ``depth_limit``              Sets each request's depth to its parent's plus one and drops those past the limit (``0`` = unlimited).
============= ============================ ====================================================================================================================================
