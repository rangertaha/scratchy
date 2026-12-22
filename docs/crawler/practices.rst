Common practices
================

Stopping a crawl
----------------

Every crawl owns a ``CancellationToken``. Cancel it from a signal handler, a
timer, or another task; the engine stops spawning, aborts in-flight downloads,
drains the workers that were past their download, runs every close hook, and
returns a report with ``CloseReason::Cancelled``.

.. code:: rust

   let crawler = Crawler::builder(spider).build()?;
   let cancel = crawler.cancellation_token();
   tokio::spawn(async move {
       tokio::signal::ctrl_c().await.ok();
       cancel.cancel();
   });
   let report = crawler.run().await?;

.. _x-cancel:

How cancellation propagates
---------------------------

.. figure:: ../_static/imgs/practices-1.svg
   :alt: Cancellation token propagation from Ctrl-C or caller to the loop select, in-flight fetches, the idle hook and the idle sleep
   :figclass: dgm
   :target: ../_static/imgs/practices-1.svg

   **One token, five listeners.** The loop, the spawn guard, the fetch, the
   spider's idle hook and the idle sleep all race the token. A cancelled fetch
   hands its request back to the scheduler; a worker already past its fetch
   finishes its parse and pipelines.

.. _f-retry:

How failures are retried
------------------------

.. figure:: ../_static/imgs/practices-2.svg
   :alt: Two retry triggers: a transport error handled by process_error, and a retryable status handled by process_response; both reschedule with incremented retry count until the limit, then fall through
   :figclass: dgm
   :target: ../_static/imgs/practices-2.svg

   **Retries go back through the queue, not around it.** A rescheduled request
   competes with everything else at priority −1, so a flapping host does not
   starve the crawl.

Running several spiders
-----------------------

A ``Crawler`` runs one spider once. To run several, build several crawlers and
``tokio::join!`` their ``run()`` futures; each has its own scheduler, stats and
signal bus. Crawls may share one database, each under its own crawl key
(:doc:`jobs`).

Choosing where a behaviour goes
-------------------------------

============================================================================== =====================
You want to…                                                                   Write a…
============================================================================== =====================
rewrite, answer or drop requests before download; reschedule or drop responses downloader middleware
stop a response reaching the spider, or filter what the spider emits           spider middleware
validate, transform or deduplicate items                                       item pipeline
write items out: to a file, a bucket, a message bus                            exporter
watch the crawl without touching it                                            extension
change what is fetched next, or where the queue lives                          scheduler
change the transport                                                           downloader
============================================================================== =====================
