Tutorial
========

.. figure:: ../_static/imgs/tutorial.svg
   :alt: The tutorial's six steps, each what the reader writes on the left and what it produces on the right, from a new cargo project to a spider that polls a news page for ever
   :figclass: dgm
   :target: ../_static/imgs/tutorial.svg

   **Six steps, each producing something you can run.** Left, what you
   write or type; right, what it gives you. Each step below is one row.

This tutorial writes a news-style spider step by step, runs it, exports its
items, and turns it into a long-lived poller. It assumes a working Rust
toolchain (see :doc:`install`).

Creating a project
------------------

.. code:: sh

   cargo new headlines && cd headlines
   cargo add crawl --git https://github.com/Rangertaha/gns
   cargo add tokio --features rt-multi-thread,macros
   cargo add serde --features derive

Our first spider
----------------

.. figure:: ../_static/imgs/tutorial-spider.svg
   :alt: The News spider: start_requests gives the first request, the engine downloads it, and parse turns the response into one Output item per article headline, reading the link text and resolving the link against the page URL
   :figclass: dgm
   :target: ../_static/imgs/tutorial-spider.svg

   **From a page to items.** ``start_requests`` hands the engine the first
   request; the engine downloads it and calls ``parse`` with the response, which
   selects each headline link and returns one ``Output::item`` for it.

A spider is a type implementing :doc:`/crawler/spiders`: a name, the start
requests, and a ``parse`` method that turns a response into items and further
requests.

.. code:: rust

   use scratchy::prelude::*;

   #[derive(serde::Serialize)]
   struct Headline { title: String, url: String }

   struct News;

   #[async_trait]
   impl Spider for News {
       fn name(&self) -> &str { "news" }

       fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
           Ok(vec![Request::get("https://example.com/news")?])
       }

       async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
           let doc = response.html();
           let mut out = Vec::new();
           for a in doc.select(&css("article h2 a")?) {
               let href = a.attr_string("href").unwrap_or_default();
               out.push(Output::item(&Headline {
                   title: a.inner_text(),
                   url: response.follow(&href)?.url.to_string(),
               })?);
           }
           Ok(out)
       }
   }

``css("…")`` compiles the selector the figure shows; see
:doc:`/crawler/selectors`.

Running it
----------

.. code:: rust

   #[tokio::main]
   async fn main() -> scratchy::Result<()> {
       Crawler::builder(News)
           .exporter(FeedExporter::file(JsonLinesFormat::new(), "headlines.jsonl"))
           .build()?
           .run()
           .await?;
       Ok(())
   }

``cargo run`` fetches ``robots.txt`` once, downloads the page, and writes one
JSON object per headline to ``headlines.jsonl``. Logs go to stderr through
``tracing``; set ``RUST_LOG``-style filters with a ``tracing_subscriber`` of your
own (:doc:`/crawler/logging`). The program needs nothing else: no database,
no service, no other binary.

.. note::

   **With gns.** gns is one user of the library, not something a crawl needs.
   Its ``gns`` binary runs a crawl like this one without code of your own,
   ``gns crawl start https://example.com/news --output headlines.jsonl --log
   debug``, but with its own ``LinkSpider`` rather than ``News``.

Following links
---------------

.. figure:: ../_static/imgs/tutorial-links.svg
   :alt: A link parse returns as a request passes the spider middlewares back to front, where the depth middleware stamps its depth and the offsite middleware drops other hosts, then the scheduler refuses a URL already seen, and what survives is downloaded and parsed in turn
   :figclass: dgm
   :target: ../_static/imgs/tutorial-links.svg

   **Where a followed link can stop.** A request ``parse`` returns passes the
   spider middlewares' output side back to front, then the scheduler's duplicate
   filter; each red box is a drop and the statistic that counts it. What
   survives is downloaded and parsed like the first page.

Return ``Output::Request`` values from ``parse`` to crawl further, and name
the hosts the offsite middleware keeps in ``allowed_domains``:

.. code:: rust

   fn allowed_domains(&self) -> Vec<String> { vec!["example.com".into()] }

   // inside parse:
   out.extend(response.links().into_iter().map(Request::from_url).map(Output::Request));

Storing the scraped data
------------------------

.. figure:: ../_static/imgs/tutorial-storing.svg
   :alt: A scraped item passes the item pipelines, which may change or drop it, and then every registered exporter; a feed exporter pairs a format, JSON lines, CSV or XML, with a storage, standard output, a file or Google Cloud Storage
   :figclass: dgm
   :target: ../_static/imgs/tutorial-storing.svg

   **An item's way out.** Item pipelines run first, in the order added, and may
   change or drop it; every exporter registered then gets every item that
   survives. A ``FeedExporter`` is one format paired with one storage.

Any type implementing ``serde::Serialize`` becomes an ``Item``. The formats
and storages are in :doc:`/crawler/feed-exports`; work that changes or drops
an item before it is written is an :doc:`/crawler/item-pipeline`.

Keeping it running
------------------

.. figure:: ../_static/imgs/tutorial-forever.svg
   :alt: When the queue drains the engine calls the spider's idle hook, raced against cancellation; a request it returns marked without_filter is scheduled and the crawl goes on, and with nothing scheduled the crawl finishes unless run_forever is on, in which case the engine waits and polls again
   :figclass: dgm
   :target: ../_static/imgs/tutorial-forever.svg

   **The idle loop.** When the queue drains, the engine asks the spider's
   ``idle`` hook for more work. A request it returns that is scheduled keeps the
   crawl going; when nothing is scheduled, the crawl finishes unless
   ``run_forever`` is on, and cancellation ends it at any point.

A news site changes; re-fetch it when the queue drains. Implement ``idle`` to
re-seed the crawl and mark the seed ``without_filter()`` so the duplicate
filter lets it through, then enable ``run_forever`` so an empty queue does not
end the run:

.. code:: rust

   async fn idle(&self) -> scratchy::Result<Vec<Request>> {
       tokio::time::sleep(std::time::Duration::from_secs(60)).await;
       Ok(vec![Request::get("https://example.com/news")?.without_filter()])
   }

.. code:: rust

   let settings = Settings { run_forever: true, ..Settings::default() };
   Crawler::builder(News).settings(settings).build()?.run().await?;

Cancelling the crawl interrupts the sleep, because the idle hook is raced
against cancellation. The program above installs no Ctrl-C handler; to stop it
cleanly on Ctrl-C, take ``Crawler::cancellation_token`` before ``run`` and
cancel it from a task awaiting ``tokio::signal::ctrl_c``, as the
``resumable_crawl`` example does.

With ``run_forever`` set, the in-memory duplicate filter keeps at most
``dupefilter_max_fingerprints`` fingerprints and forgets the oldest past
that, so a page seen long ago can be fetched once more. See
:doc:`/crawler/broad-crawls` for every bound a long-running crawl has.

Next steps
----------

-  Persist the queue so an interrupted crawl resumes, with the opt-in
   ``sqlite`` feature's ``SqliteScheduler``: :doc:`/crawler/jobs`.
-  Add a cache, a proxy, or a custom retry policy: :doc:`/crawler/downloader-middleware`.
-  Export metrics: :doc:`/crawler/extensions`.
