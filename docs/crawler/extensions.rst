Extensions
==========

Extensions observe the crawl through signals. They have no fixed place in
the data flow, see every signal in order on a dedicated task, and can never
slow a worker; the price is that a slow extension delays the other extensions
and, past the buffer, loses events.

.. checked-by: the_stated_signal_order_is_the_order_a_crawl_emits

Nor can one hold ``Crawler::run`` open for long once the crawl has ended.
``run`` waits for the signals still queued to reach the extensions for no
longer than ``engine::SIGNAL_DRAIN_LIMIT``, then for each extension's
``close`` for no longer than ``engine::EXTENSION_CLOSE_LIMIT``, five seconds
each. A call still running when a limit passes is cancelled at its next
``.await``. The signals not given to every extension, which can include
``SpiderClosed`` and ``EngineStopped``, are counted in
``engine/signals_undelivered`` and logged as a warning, and ``run`` returns the
report; nothing the crawl produced is affected, since the exporters and the
scheduler have closed by then. Cancelling ``Crawler::cancellation_token``
during the wait for the signals ends it at once, which is what the first
Ctrl-C does in the gns CLI, one user of the library. A crawl that was already cancelled when it closed
still gets the wait, so its extensions are told how it ended.

``Extension::open`` runs before the crawl fetches anything and has no limit:
a cancel ends the wait for it at once, the crawl closes as cancelled, and the
extension's ``close`` still runs. An ``open`` that panics fails the open
instead of unwinding ``run``. A signal or a ``close`` given up on because a
limit passed is counted in ``engine/hooks_given_up`` as well.

Signals reach only the extensions whose ``open`` succeeded, and only once
every extension's ``open`` has answered. An extension whose ``open`` failed,
panicked or was cut short by a cancel, and every extension registered after
it, is given no signal at all, not even ``EngineStopped``: nothing but its
``close``, and that only if its ``open`` began. A signal emitted while the
extensions open, by an extension's own ``open`` say, waits on the bus and is
delivered then, to each extension that opened, the one that emitted it
included.

Activating an extension
-----------------------

.. code:: rust

   use std::net::SocketAddr;

   use scratchy::metrics::PrometheusMetrics;

   let address: SocketAddr = ([127, 0, 0, 1], 9184).into();
   Crawler::builder(spider)
       .extension(PrometheusMetrics::new(address))

.. _c-signals:

**Responsibility.** Tell observers what happened without letting them slow the
crawl. Extensions are the observers; the bus is a tokio broadcast channel; one
dispatcher task hands each signal to every extension's own queue, and a
long-lived task per extension delivers it.

.. figure:: ../_static/imgs/extensions.svg
   :alt: Workers emit signals into a broadcast channel; a single dispatcher task delivers them to extensions in order; lag drops signals
   :figclass: dgm
   :target: ../_static/imgs/extensions.svg

   **Decoupled at the cost of certainty.** Emitting never blocks a worker,
   and a slow extension delays only itself; the price is that past its
   queue's buffer it loses events, and past the bus's every extension does.

.. rst-class:: spec

.. checked-by: stated_setting_defaults_match_settings_default

:Where it lives: ``crawl/src/signals.rs``, ``crawl/src/extension.rs``,
   dispatcher in ``engine.rs``.
:Interface: ``Extension { name, open(&CrawlContext), on_signal(&Signal), close }``.
   ``SignalBus::{subscribe, emit}``; anything can subscribe, not only
   extensions.
:Invariants: Extensions see signals in emission order, one at a time, and only
   once every extension's ``open()`` has answered. An extension whose
   ``open()`` did not succeed is given no signal. ``close()`` runs after the
   dispatcher drained, or after ``run`` stopped waiting for it to, for each
   extension whose ``open()`` began.
:Failure modes: An extension error is logged and skipped. Lag is counted, not
   prevented (``engine/signals_lagged``, in signals, not the URLs they carry).
   A signal or a ``close()`` still running when its limit passes after the
   crawl closed is cancelled; one that blocks its thread (a ``std`` lock,
   ``thread::sleep``) cannot be, and its task is left behind while ``run``
   returns. The signals are counted in ``engine/signals_undelivered``. ``Signal::Custom`` exists for user code;
   nothing in the workspace emits it.
:Bounds: ``signal_buffer`` = 4096 per subscriber, and per extension's
   queue. ``open()``: until the crawl
   is cancelled. After the crawl closes: ``engine::SIGNAL_DRAIN_LIMIT`` = 5 s
   for the queued signals, ended at once by a cancel, and
   ``engine::EXTENSION_CLOSE_LIMIT`` = 5 s per ``close()``.
:Extension point: ``CrawlerBuilder::extension`` ("Writing your own", below).

Writing your own
----------------

.. code:: rust

   use std::sync::{Arc, OnceLock};
   use scratchy::crawler::CrawlContext;

   #[derive(Default)]
   struct ItemCounter { stats: OnceLock<Arc<Stats>> }

   #[async_trait]
   impl Extension for ItemCounter {
       fn name(&self) -> &str { "item_counter" }

       async fn open(&self, context: &CrawlContext) -> Result<()> {
           let _ = self.stats.set(Arc::clone(&context.stats));
           Ok(())
       }

       async fn on_signal(&self, signal: &Signal) -> Result<()> {
           if let (Signal::ItemScraped(_), Some(stats)) = (signal, self.stats.get()) {
               stats.inc("my/items");
           }
           Ok(())
       }
   }

Grab what you need from ``CrawlContext`` in ``open`` (stats, settings, the cancel
token, the scheduler) and keep it in a ``OnceLock``, as the built-ins do.

Built-in extensions
-------------------

====================== ==============================================================================
Name                   Does
====================== ==============================================================================
``log_stats``          Logs a progress line on every heartbeat (``log_stats_interval_secs``).
``prometheus_metrics`` Serves the crawl's statistics at ``/metrics`` for a Prometheus scraper.
                       Behind the ``prometheus`` cargo feature and registered by hand, not by
                       default, because it opens a listening socket. See :ref:`prometheus`.
====================== ==============================================================================

``prometheus_metrics`` is the exception to everything above: it ignores every
signal, because a scrape reads the counters at the instant it arrives and there
is nothing for the extension to do in between. What it needs from the extension
machinery is the other two hooks — ``open`` for the ``Arc<Stats>`` and the
cancellation token, ``close`` to shut the server down and free the port before
the crawl returns.
