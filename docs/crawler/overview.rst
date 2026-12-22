scratchy at a glance
====================

scratchy is a modular, asynchronous web crawling library for Rust modelled on
`Scrapy <https://scrapy.org>`__'s architecture. Any program can use it, and it
needs no database.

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
