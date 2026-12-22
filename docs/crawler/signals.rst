Signals
=======

.. figure:: ../_static/imgs/signals.svg
   :alt: The signals and plug-in hooks a crawl of one page emits, in order, in three columns: the crawl opening, one page, the crawl closing
   :figclass: dgm
   :target: ../_static/imgs/signals.svg

   **A crawl of one page, signal by signal.** The shaded boxes are signals;
   the plain ones are the plug-ins' ``open`` and ``close`` hooks, which fall
   between them. :ref:`signal-order` lists the same order as text.

The crawl library uses signals to notify when certain events occur. Every component
emits ``Signal`` values through the ``SignalBus``, a tokio broadcast channel with
capacity ``signal_buffer``; extensions and anything else that subscribes
observe them. Emitting never blocks. Signals carry only cheap data (URLs,
counts, ``Arc``-wrapped items).

Subscribing outside an extension
--------------------------------

.. figure:: ../_static/imgs/signals-bus.svg
   :alt: A signal's path: the engine calls CrawlContext emit, which records its counter synchronously and sends it on the SignalBus, a broadcast channel that the extension dispatcher and any other subscriber each read
   :figclass: dgm
   :target: ../_static/imgs/signals-bus.svg

   **One emit, a counter and every subscriber.** ``CrawlContext::emit`` counts
   the signal before it sends it, so the statistics are exact however far a
   subscriber lags. The extensions share one dispatcher task, which hands
   each signal to a task of each extension's own; code outside an extension
   subscribes for a receiver of its own.

.. code:: rust

   let crawler = Crawler::builder(spider).build()?;
   let mut rx = crawler.context().signals.subscribe();
   tokio::spawn(async move {
       while let Ok(signal) = rx.recv().await {
           if let Signal::ItemScraped(item) = &*signal { println!("{}", item.to_json().unwrap_or_default()); }
       }
   });

Built-in signals
----------------

====================== ============================================================ ==============================
Signal                 Emitted when                                                 Payload
====================== ============================================================ ==============================
``EngineStarted``      every extension's ``open`` succeeded
``EngineStopped``      the crawl closed and its reason is final                     ``reason: CloseReason``
``SpiderOpened``       the spider's ``opened`` hook returned                        ``name``
``SpiderClosed``       the spider's ``closed`` hook returned, or was not called     ``name``, ``reason``
``SpiderIdle``         the queue is empty and nothing is in flight
``RequestsScheduled``  the scheduler answered a page's offer (one signal a page)    ``scheduled``, ``filtered``
``RequestDropped``     a downloader middleware dropped a request                    ``url``, ``reason``
``ResponseDownloaded`` the downloader returned                                      ``url``, ``status``, ``bytes``, ``latency``
``DownloadError``      the download failed and no middleware recovered              ``url``, ``error``, ``timed_out``
``ResponseReceived``   a response passed the spider middlewares' input hooks        ``url``, ``status``
``ResponseIgnored``    a response was dropped and never reached the spider          ``url``, ``status``, ``reason``
``ItemScraped``        an item passed the pipelines and an exporter accepted it     ``Arc<Item>``
``ItemDropped``        a pipeline dropped an item, or no destination has it         ``item``, ``reason``
``ItemError``          a pipeline failed or panicked on an item                     ``error``
``SpiderError``        the spider callback or an output middleware failed           ``url``, ``error``
``Heartbeat``          every ``log_stats_interval_secs``                            
``Custom``             reserved for user code; nothing in the framework emits it    ``name``, ``payload``
====================== ============================================================ ==============================

The enum is ``#[non_exhaustive]``; match with a wildcard arm.

``ItemScraped`` means an exporter accepted the item, or no exporter is
registered. Accepted is not yet delivered: whether everything an exporter
accepted reached its destination is decided when the exporter closes, and a
close that cannot confirm it fails the crawl.

A ``url`` is the URL as it was requested. The crawl takes the user name and
password out of a start URL that signs in to a site before the request is
scheduled, so a signal's URL holds neither. ``Debug`` of a signal shows each
URL through ``RedactedUrl`` all the same, as ``Debug`` of a ``Request`` does,
so an extension may log ``{signal:?}``; an extension formatting a URL from
anywhere else formats it as ``RedactedUrl(url)``.

``RequestDropped`` is not every request the crawl left out. A spider
middleware that drops a request sends no signal and counts it instead: a link
to another host in ``offsite/filtered``, one past the depth limit in
``depth/filtered``, one with a URL too long in
``urllength/request_ignored_count``. An extension that wants the whole number
reads those from the statistics, as ``crawl/examples/extension_signals.rs``
does.

.. _signal-order:

The order of a crawl
--------------------

Signals come in the order the crawl reaches them, and the ``open`` and
``close`` hooks of the plug-ins fall between them. A crawl of one page that
yields one item and links nowhere, with ``robots.txt`` not obeyed so that it
adds no download, goes as below. ``Heartbeat`` is left out: it comes on a
clock, wherever the crawl is.

.. checked-by: the_stated_signal_order_is_the_order_a_crawl_emits

.. code:: text

   Extension::open
   EngineStarted
   Scheduler::open
   ItemPipeline::open
   Exporter::open
   Spider::opened
   SpiderOpened
   RequestsScheduled
   ResponseDownloaded
   ResponseReceived
   ItemScraped
   SpiderIdle
   Spider::idle
   Exporter::close
   ItemPipeline::close
   Scheduler::close
   Spider::closed
   SpiderClosed
   EngineStopped
   Extension::close
