gns at a glance
===============

gns is a crawl service and a command-line crawler built on ``crawl``, a
modular, asynchronous web crawling library for Rust modelled on
`Scrapy <https://scrapy.org>`__'s architecture. The library stands alone:
any program can use it, it needs no database, and gns uses it as any other
program would, through its extension points. The workspace's main crates
(beside the test site, the end-to-end tests and the benchmark) are
``crawl``, the library; ``service``, the long-running service that schedules
crawls and stores what they collect, with the crates split out of it
(``model``, ``store``, ``series``, ``ta`` and ``wire``) and its APIs
(``rest`` and ``grpc``); ``client``, a typed HTTP client for the service's
API; and ``gns``, the binary.

Walk-through of an example spider
---------------------------------

The shortest program that does something real. It scrapes every quote on
`quotes.toscrape.com <https://quotes.toscrape.com>`__, follows the "next" link,
and prints one JSON line per quote.

.. code:: rust

   use scratchy::prelude::*;

   #[derive(serde::Serialize)]
   struct Quote { text: String }

   struct Quotes;

   #[async_trait]
   impl Spider for Quotes {
       fn name(&self) -> &str { "quotes" }
       fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
           Ok(vec![Request::get("https://quotes.toscrape.com/")?])
       }
       async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
           let mut outputs = Vec::new();
           let doc = response.html();
           for quote in doc.select(&css("div.quote span.text")?) {
               outputs.push(Output::item(&Quote { text: quote.inner_text() })?);
           }
           if let Some(next) = doc.select(&css("li.next a")?).next().and_then(|a| a.attr_string("href")) {
               outputs.push(response.follow(&next)?.into());
           }
           Ok(outputs)
       }
   }

   #[tokio::main]
   async fn main() -> scratchy::Result<()> {
       let report = Crawler::builder(Quotes)
           .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
           .build()?
           .run()
           .await?;
       eprintln!("{report}");
       Ok(())
   }

What just happened?
~~~~~~~~~~~~~~~~~~~

.. checked-by: default_middleware_lists_match_the_builder

``Crawler::builder`` wired the spider to the default components: an in-memory
priority scheduler, an HTTP downloader with per-domain throttling, the
robots.txt, sign-in, download-timeout, user-agent, random-user-agent, retry,
meta-refresh, redirect and cookies downloader middlewares (the HTTP cache is
there too, off by default), the HTTP-error, offsite, referer, URL-length and
depth spider middlewares, and the ``LogStats`` extension, which logs
statistics. Settings turn the optional ones on or off
(:doc:`/crawler/downloader-middleware`, :doc:`/crawler/spider-middleware`).
``run()`` took the start request, downloaded it, handed the response to
``parse``, sent the items through the pipeline and the follow-up request
back to the scheduler, and repeated until the queue drained. The report
printed at the end is the statistics snapshot.

What else?
----------

-  A command-line crawler, ``gns``, that runs a generic link-following spider
   with no code at all (:doc:`/cli/commands`).
-  An opt-in SQLite scheduler, ``SqliteScheduler`` behind the
   ``sqlite`` feature, that a program adds to make its crawls resumable
   (:doc:`/crawler/jobs`). Without it a crawl needs no database.
-  A service, ``gns service run``, that crawls configured domains on a
   schedule and stores the items they yield, behind a token-authenticated
   REST API, served over HTTPS
   when it is given a certificate (:doc:`/service/account-tables`).
-  Every component behind a trait, with a default that needs nothing else,
   replaceable on the builder (:ref:`plugs-in`).

Reading the diagrams
--------------------

.. container:: legend

   :built:`● built`

   :partial:`◐ partly built`

   :designed:`○ designed only`

   Edges: solid = call · dashed = async/queue · dotted = read

The system in context
---------------------

Who drives a crawl, what it talks to outside the process and the state that
outlives a run are drawn in :ref:`the architecture's context <context>`.
