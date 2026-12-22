Examples
========

.. figure:: ../_static/imgs/examples.svg
   :alt: The six example programs in reading order, each with what it adds to the ones before and what it prints, run against a local site served with Python, and how to run one
   :figclass: dgm
   :target: ../_static/imgs/examples.svg

   **Six programs, each adding one thing.** Read them top to bottom: the
   middle column is what each introduces that the ones above did not, the right
   one what it prints. All of them take the local site's address as their first
   argument.

``scratchy/examples/`` holds small, complete programs, each showing one part of
the crate. Each needs only the library: no database, no service, no other
binary. Read them in the order below: each introduces one thing the ones
before it did not. Every file opens with a comment saying what it shows, how to
run it and what it prints.

Every example takes the URL to start from as its first argument, and without
one crawls ``https://example.com/``. Every one obeys ``robots.txt`` and stops
after a few pages, so none of them can hammer a site, but point them only at a
site you are allowed to crawl. A local one is best while learning: serve a
directory of HTML pages and pass its address.

.. code:: sh

   python3 -m http.server --bind 127.0.0.1 8000
   cargo run -p scratchy --example basic_spider -- http://127.0.0.1:8000/

The output below comes from a small made-up shop: two category pages of
widgets and one of gadgets, each listing its products as
``<li class="product">`` (one widget is sold out, and one is listed under
gadgets as well); a page per product carrying Open Graph tags and JSON-LD; an
"About" page with a broken link; and a ``robots.txt`` keeping crawlers out of
``/private/``, which the navigation links to.

A hand-written spider
---------------------

``basic_spider.rs`` is this crate's version of the Scrapy tutorial. It
implements ``Spider`` directly: ``start_requests`` names the first page, and
``parse`` yields an item for each product a page lists and a request for each
navigation and "next page" link. ``FeedExporter::stdout`` prints the items as
JSON lines, and the crawl report goes to standard error.

.. code:: sh

   cargo run -p scratchy --example basic_spider -- http://127.0.0.1:8000/

.. code:: text

   {"name":"Gadget 1","price":"$30.00","url":"http://127.0.0.1:8000/product/gadget-1.html"}
   {"name":"Widget 4","price":"Sold out","url":"http://127.0.0.1:8000/product/widget-4.html"}
   …
   crawl finished in 520.81ms
     …
     item_scraped_count: 7
     …
     robotstxt/forbidden: 1
     …

Widget 1 comes out twice, because two pages list it; the pipeline example below
deals with that.

Rules instead of branching
--------------------------

.. figure:: ../_static/imgs/examples-rules.svg
   :alt: In link_rules each link on a page is offered to the rules in order and the first whose LinkExtractor accepts it claims it: product links go to the product callback, category links without a sort parameter are walked through, and any other link is never requested
   :figclass: dgm
   :target: ../_static/imgs/examples-rules.svg

   **The first rule that accepts a link claims it.** The narrow product rule
   is tried first and sends its pages to a callback; the category rule walks
   through the pages it claims; a link neither claims is never requested.

``link_rules.rs`` describes a crawl as data. A ``RuleSpider`` holds ``Rule``
values, each a ``LinkExtractor`` with ``allow`` and ``deny`` patterns plus what
to do with the links it accepts. Each item carries the text of the link that
led to it, which the rule stored on the request.

.. code:: sh

   cargo run -p scratchy --example link_rules -- http://127.0.0.1:8000/

.. code:: text

   {"name":"Widget 2","price":"$8.00","link_text":"Widget 2","url":"http://127.0.0.1:8000/product/widget-2.html"}
   crawl finished in 1.02s: 10 pages, 6 items

Cleaning and dropping items
---------------------------

.. figure:: ../_static/imgs/examples-pipeline.svg
   :alt: In item_pipeline every raw item from a listing page passes CleanPrice, which turns the price into a number or drops the item, then DropDuplicates, which drops a URL seen before, and the five that survive are written to a CSV file by a feed exporter
   :figclass: dgm
   :target: ../_static/imgs/examples-pipeline.svg

   **Two stages, two drops.** Every item passes the pipelines in the order
   they were added; each red box is an item one of them dropped on the example
   shop. Only what both pass reaches the CSV exporter.

``item_pipeline.rs`` adds two ``ItemPipeline`` stages: ``CleanPrice`` turns
``$12.50`` into ``12.5`` and drops an item without a price, and
``DropDuplicates`` drops an item whose URL an earlier one had. What survives is
written to a CSV file by ``FeedExporter::file`` with ``CsvFormat``, and the
example prints the file. The second argument names it.

.. code:: sh

   cargo run -p scratchy --example item_pipeline -- http://127.0.0.1:8000/ items.csv

.. code:: text

   name,price,url
   Widget 1,12.5,http://127.0.0.1:8000/product/widget-1.html
   Widget 2,8.0,http://127.0.0.1:8000/product/widget-2.html
   Gadget 1,30.0,http://127.0.0.1:8000/product/gadget-1.html
   Gadget 2,45.99,http://127.0.0.1:8000/product/gadget-2.html
   Widget 3,15.25,http://127.0.0.1:8000/product/widget-3.html
   crawl finished in 411.66ms: 5 items written, 2 dropped, to items.csv

A downloader middleware
-----------------------

.. figure:: ../_static/imgs/examples-middleware.svg
   :alt: In downloader_middleware the AcceptLanguage middleware is appended after the default downloader middlewares, so it adds its header to every request last and counts every response first, including the robots.txt fetch, which goes through every middleware after the robots one
   :figclass: dgm
   :target: ../_static/imgs/examples-middleware.svg

   **Appended after the defaults.** Requests pass the chain front to back and
   responses back to front, so the example's middleware adds its header last and
   counts each response first. The ``robots.txt`` fetch starts inside the robots
   middleware and passes the rest of the chain, so it is counted too.

``downloader_middleware.rs`` writes a ``DownloaderMiddleware`` that adds an
``Accept-Language`` header in ``process_request`` and counts responses by status
in ``process_response``. ``CrawlerBuilder::downloader_middleware`` appends it
after the default middlewares, as the chain it prints shows, so the
``robots.txt`` fetch, which goes through every middleware after the robots one,
carries the header and is counted too. No hook hands a downloader middleware
the crawl's statistics, so ``main`` gives it ``Crawler::stats`` between
``build`` and ``run``.

.. code:: sh

   cargo run -p scratchy --example downloader_middleware -- http://127.0.0.1:8000/

.. code:: text

   downloader middlewares: robotstxt, signin, download_timeout, user_agent, random_user_agent, retry, metarefresh, redirect, cookies, accept_language
   crawl finished in 1.53s
     accept_language/status/200: 15
     accept_language/status/404: 1

Watching a crawl through signals
--------------------------------

.. figure:: ../_static/imgs/examples-signals.svg
   :alt: In extension_signals the Extension's open, on_signal and close hooks see the crawl; a request a downloader middleware drops sends RequestDropped and a response discarded before the spider sends ResponseIgnored, but a request a spider middleware drops sends no signal, so the totals read those from the statistics
   :figclass: dgm
   :target: ../_static/imgs/examples-signals.svg

   **Which drops an extension hears about.** A downloader middleware's drop
   and a response discarded before the spider each send a signal; a spider
   middleware's drop sends none and shows only in the statistics.

``extension_signals.rs`` writes an ``Extension``. ``open`` reads the shared
``CrawlContext`` before anything is fetched, ``on_signal`` sees every ``Signal``
in order and prints each page and each request or response dropped before it
reached the spider, and ``close`` prints the totals. An extension only watches:
it cannot change the crawl, and a slow one does not hold it up.

.. code:: sh

   cargo run -p scratchy --example extension_signals -- http://127.0.0.1:8000/

.. code:: text

   [progress] spider "link" opened, stopping after 20 pages
   [progress] page 1: 200 http://127.0.0.1:8000/
   [progress] dropped http://127.0.0.1:8000/private/stock.html: forbidden by robots.txt
   [progress] dropped http://127.0.0.1:8000/old-catalogue.html: dropped: HTTP status 404 Not Found
   [progress] spider link closed: finished
   [progress] totals: 14 pages, 14 items, 2 dropped before reaching the spider
   [progress] left out by spider middlewares, with no signal: 3 offsite, 0 too deep, 0 with a URL too long
   crawl finished in …

The ``robots.txt`` refusal above is a downloader middleware's drop, so it
sent ``RequestDropped``; the 404 was discarded before the spider, so it sent
``ResponseIgnored``. A request a spider middleware drops sends no signal, so the
extension reads those from the ``offsite/filtered``, ``depth/filtered`` and
``urllength/request_ignored_count`` statistics instead of counting them as it
goes.

Metadata without parsing code
-----------------------------

``metadata.rs`` runs ``MetaSpider``, which emits what each page publishes about
itself, Open Graph and other ``<meta>`` tags, JSON-LD, microdata and RDFa, and
follows the links its ``LinkExtractor`` allows. A page that publishes nothing
yields no item.

.. code:: sh

   cargo run -p scratchy --example metadata -- http://127.0.0.1:8000/

.. code:: text

   {"url":"http://127.0.0.1:8000/product/widget-1.html","meta":[{"vocabulary":"opengraph","property":"og:title","content":"Widget 1","structured":{}},…],"json_ld":[{"@context":"https://schema.org","@type":"Product","name":"Widget 1",…}],"microdata":[],"rdfa":[],"skipped":[]}
