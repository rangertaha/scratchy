The crawl library
=================

.. figure:: ../_static/imgs/architecture-1.svg
   :alt: The crawl library's architecture in the style of the Scrapy overview: the engine in the centre, scheduler on the left, downloader above, spiders on the right, item pipelines below, with the eight numbered data-flow steps, and SqliteScheduler as an opt-in scheduler a user adds
   :figclass: dgm
   :target: ../_static/imgs/architecture-1.svg

   **The crawler: the engine in the centre moves every request
   and response between the scheduler, the downloader, the spiders and the
   item pipelines.** The numbered steps are one request's path; the pages below
   take each component in turn.

The ``crawl`` library is a standalone, general-purpose crawling library,
modelled on Scrapy, that any Rust program can use: an engine, a scheduler, a
downloader, middleware, spiders, item pipelines, exporters, signals and
extensions. It needs no database: with its default features a crawl runs
whole in one process, on an in-memory scheduler and duplicate filter, writing
its items to files or streams. Every part is pluggable, with a default that
needs nothing else (:ref:`plugs-in`); storage is something a program adds
when it builds its crawl, such as the durable ``SqliteScheduler`` behind the
``sqlite`` feature.

gns is one user of the library. Its service builds its crawler and spiders
on it and extends the engine only through the library's extension points,
and ``gns crawl start`` runs it directly, as a one-off crawl with no service.
To run the service and watch it crawl instead, the :doc:`../quickstart`
takes five steps.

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
   Understand what the crawl library is and how it can help you.
:doc:`install`
   Add the crawl library to your crate, or install the gns binary that uses it.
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
   Learn how to pause and resume crawls with the durable scheduler.
:doc:`broad-crawls`
   Tune a crawl for long-running and broad crawls, and know its bounds.
:doc:`practices`
   Get familiar with common practices: stopping, retries, choosing a plug-in.

Extending crawl
---------------

.. toctree::
   :caption: Extending crawl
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
   Understand the crawl library's architecture, diagram by diagram.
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
   The durable tables and in-memory structures.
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
