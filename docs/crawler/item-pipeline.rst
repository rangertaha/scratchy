Item pipeline
=============

After a spider produces an item, it passes through the pipeline chain:
validation, cleaning, de-duplication, enrichment. Each pipeline returns the
item for the next one or drops it with a reason.

Writing items out is **not** a pipeline. It used to be, and the mismatch
showed: two destinations became two links in a chain, running one after the
other, each able to drop the item before the other saw it. Exporters are
their own stage now, running after this one and concurrently with each
other — see :doc:`feed-exports`. A pipeline that writes somewhere as a side
effect is still fine; one that only writes items out belongs there instead.
Such side effects are outside the crawl's delivery guarantee: on a persistent
queue (``--db``) the engine flushes the exporters, not the pipelines, before it
acknowledges a page, so what a pipeline writes on its own can be lost if the
crawl is killed. Anything that must survive that goes through an exporter.

.. _c-pipeline:

**Responsibility.** Validate, transform, drop, or enrich items after the spider
is done with them. Exporting is the separate stage that runs next.

.. figure:: ../_static/imgs/item-pipeline.svg
   :alt: Pipeline chain: items flow forward through pipelines; a Drop stops the chain; the exporter writes one JSON line
   :figclass: dgm
   :target: ../_static/imgs/item-pipeline.svg

   **Forward only, first drop wins.** Pipelines run inside the worker that
   parsed the page, so a slow pipeline slows that worker, not the whole crawl.
   What the chain accepts then fans out to every exporter at once, and the
   worker waits for all of them, so a slow sink applies back pressure rather
   than buffering behind the crawl.

.. rst-class:: spec

:Where it lives: ``crawl/src/pipeline/mod.rs`` (trait, chain,
   ``PipelineFlow``). Exporters live in ``crawl/src/export/``.
:Interface: ``ItemPipeline { name, open(spider), close(spider), process_item }``,
   registered with ``CrawlerBuilder::pipeline``.
:Invariants: Every item that passes the last pipeline reaches every exporter.
   It is then one ``ItemScraped`` signal if at least one exporter wrote it (or
   none is registered) and no destination reported itself gone, and one
   ``ItemDropped`` otherwise. Pipelines close in reverse of open, and all are
   attempted even if one fails (``pipeline/mod.rs``). The at-least-once
   delivery of a persistent crawl covers exporters only; a pipeline has no
   ``flush``, so its own writes are not made durable before a page is
   acknowledged.
:Failure modes: ``Err`` → ``ItemError`` signal, item lost, crawl continues. A
   panic is the same, counted in ``pipeline/panics``; it runs in a task of its
   own, so the page's other items carry on and nothing already exported is
   written twice. ``Drop`` → ``ItemDropped``. ``Stop`` → the crawl is
   cancelled, for a destination that is finished rather than an item that is
   unwanted; the item counts as undelivered and its page is left claimed in a
   persistent queue, so a resumed crawl fetches it again.
:Bounds: The chain holds one item at a time per worker. Time: ``open`` has no
   limit and is cut short by a cancel, and the crawl then closes as cancelled.
   ``process_item`` has no limit while the crawl runs; once the crawl loop has
   ended (a cancel, the page limit), the item in hand gets
   ``engine::WORKER_DRAIN_LIMIT`` = 5 s, then the engine stops waiting, counts
   it in ``engine/hooks_given_up`` and hands the page back to the queue. The
   pipeline's task is left running rather than aborted, so it never stops
   half-way through writing an item. Each ``close`` gets
   ``engine::PLUGIN_CALL_LIMIT`` = 60 s, cancelled or not; one that outlasts
   it, or panics, is a failed close, and the next pipeline is still closed.
:Extension point: ``CrawlerBuilder::pipeline``. ``tests/it/crawl.rs`` has the
   smallest useful one: a collector.
