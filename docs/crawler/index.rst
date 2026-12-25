scratchy
========

.. figure:: ../_static/imgs/architecture-1.svg
   :alt: scratchy's architecture in the style of the Scrapy overview: the engine in the centre, scheduler on the left, downloader above, spiders on the right, item pipelines below, with the eight numbered data-flow steps
   :figclass: dgm
   :target: ../_static/imgs/architecture-1.svg

   **The crawler: the engine in the centre moves every request
   and response between the scheduler, the downloader, the spiders and the
   item pipelines.** The numbered steps are one request's path; the pages below
   take each component in turn.

scratchy is a standalone, general-purpose crawling library,
modelled on Scrapy, that any Rust program can use: an engine, a scheduler, a
downloader, middleware, spiders, item pipelines, exporters, signals and
extensions. It needs no database: with its default features a crawl runs
whole in one process, on an in-memory scheduler and duplicate filter, writing
its items to files or streams. Every part is pluggable, with a default that
needs nothing else (:ref:`plugs-in`); storage is something a program adds
when it builds its crawl.

First steps
-----------

.. toctree::
   :caption: First steps
   :hidden:

   overview
   install
   tutorial
   examples

:doc:`overview`
   Understand what scratchy is and how it can help you.
:doc:`install`
   Add scratchy to your crate.
:doc:`tutorial`
   Write your first spider with the library alone.
:doc:`examples`
   Learn more by playing with complete examples.

Basic concepts
--------------

.. toctree::
   :caption: Basic concepts
   :hidden:

   spiders
   selectors
   extraction
   learning
   link-extractors
   metadata
   items
   item-pipeline
   feed-exports
   request-response
   settings
   exceptions

:doc:`spiders`
   Write the rules to crawl your websites.
:doc:`selectors`
   Extract the data from web pages using CSS selectors.
:doc:`extraction`
   Declare typed props found by nested stages and transforms.
:doc:`learning`
   Say what to find without selectors, and record whether it was found right.
:doc:`link-extractors`
   Pull only the links a crawl cares about out of a page.
:doc:`metadata`
   Read Open Graph, Twitter Cards, JSON-LD, microdata and RDFa from every page.
:doc:`items`
   Define the data you want to scrape.
:doc:`item-pipeline`
   Post-process and store your scraped data.
:doc:`feed-exports`
   Output your scraped data as JSON lines, CSV or XML.
:doc:`request-response`
   Understand the classes used to represent HTTP requests and responses.
:doc:`settings`
   Learn how to configure a crawl and see all available settings.
:doc:`exceptions`
   See the one error type and where each error goes.

Built-in services
-----------------

.. toctree::
   :caption: Built-in services
   :hidden:

   logging
   stats

:doc:`logging`
   Learn how to use the tracing-based logging.
:doc:`stats`
   Collect statistics from your crawl.

Solving specific problems
-------------------------

.. toctree::
   :caption: Solving specific problems
   :hidden:

   jobs
   broad-crawls
   practices

:doc:`jobs`
   Learn how a crawl stops and how to resume one.
:doc:`broad-crawls`
   Tune a crawl for long-running and broad crawls, and know its bounds.
:doc:`practices`
   Get familiar with common practices: stopping, retries, choosing a plug-in.

Extending scratchy
------------------

.. toctree::
   :caption: Extending scratchy
   :hidden:

   architecture
   scrapy-differences
   downloader-middleware
   spider-middleware
   extensions
   signals
   scheduler
   downloader
   data-model
   api
   extending

:doc:`architecture`
   Understand scratchy's architecture, diagram by diagram.
:doc:`scrapy-differences`
   Where crawl follows Scrapy and where it deliberately does not.
:doc:`downloader-middleware`
   Customize how pages get requested and downloaded.
:doc:`spider-middleware`
   Customize the input and output of your spiders.
:doc:`extensions`
   Observe the crawl with custom functionality.
:doc:`signals`
   See all available signals and how to work with them.
:doc:`scheduler`
   Understand the scheduler and replace the queue.
:doc:`downloader`
   Replace the transport.
:doc:`data-model`
   The in-memory structures behind the scheduler.
:doc:`api`
   Use crawl in your own crate through the builder and engine API.
:doc:`extending`
   Every extension point, what to add, and what test notices.

.. _review:

Review
------

.. toctree::
   :caption: Review
   :hidden:

   findings

:doc:`findings`
   The current architecture review findings, ranked.
