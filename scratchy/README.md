# crawl

A modular, asynchronous web crawling library for Rust, modelled on
[Scrapy](https://docs.scrapy.org/en/latest/topics/architecture.html). It is
general-purpose and stands alone: any program that crawls the web can use
it, and it depends on nothing else in the workspace it lives in.

It needs no database. With the default features (`default = []`) a crawl
runs whole in one process: the in-memory `MemoryScheduler` and duplicate
filter, the HTTP downloader, the built-in middlewares, and file and stream
exporters. Every part is pluggable, and the library ships a default of each
that needs nothing else; storage is something a program adds when it builds
its crawl. `SqliteScheduler`, behind the `sqlite` feature, is one such
part: a durable queue, on SQLite or PostgreSQL, a program may choose instead
of the default.

## Architecture

```text
▓▓▓ middleware            ┌───────────────────────────┐
                          │          SPIDERS          │           (  INTERNET  )
                          └──┬──────────┬──────────┬──┘                 ┆
                             │          ▲          │                    ┆
                         (7) │      (6) │          │ (1)                ┆
    spider middlewares     ▓▓│▓▓▓▓▓▓▓▓▓▓│▓▓▓▓▓▓▓▓▓▓│▓▓                  ┆
              items/requests │          │ response │ requests           ┆
                             ▼          │          ▼   (4) requests     ▼
                          ╔══╧══════════╧══════════╧══╗    ▓▓▓    ┌────────────┐
┌────────────────┐  items ║                           ║────▓▓▓───▶│            │
│ ITEM PIPELINES │◀───────║           ENGINE          ║    ▓▓▓    │ DOWNLOADER │
└────────────────┘   (8)  ║                           ║◀───▓▓▓────│            │
                          ╚══╤══════════╤══════════╤══╝    ▓▓▓    └────────────┘
                             │          ▲          │   (5) response
                         (8) │      (3) │          │ (2)
                             │          │          │     downloader middlewares
                    requests │          │ requests │ requests
                             ▼          │          ▼
                          ╭──┴──────────┴──────────┴──╮
                          │         SCHEDULER         │
                          ╰───────────────────────────╯

every step ──▶ signal bus (tokio broadcast) ──▶ extensions
```

The picture is Scrapy's, drawn for this crate, and the numbers are the data
flow, which the engine controls:

1. The engine takes the start requests from the spider's `start_requests`,
   through the `SpiderMiddleware` chain's `process_start_requests`.
2. It offers them to the `Scheduler` (`enqueue`), which records each
   request's fingerprint and queues it by priority.
3. The engine asks the scheduler for the next request (`next`) and spawns a
   worker for it into a tokio `JoinSet`, up to `concurrent_requests` at once.
4. The worker sends the request through the `DownloaderMiddleware` chain
   (`process_request`) to the `Downloader`.
5. The response comes back through the same chain in reverse
   (`process_response`, or `process_error` on failure, which is where retry
   lives).
6. The response goes through the spider middlewares (`process_input`) into
   the spider's `parse`.
7. The spider's items and new requests come back through the spider
   middlewares in reverse (`process_output`).
8. Items go through the `ItemPipeline` chain and new requests to the
   scheduler, and the loop repeats from step 3 until the queue is empty and
   nothing is in flight.

Every step emits a `Signal` on a broadcast bus that `Extension`s observe.
When the queue drains, the spider's `idle` hook can re-seed the crawl; with
`run_forever` the engine keeps polling the scheduler instead of stopping.

## Plug-in points

<!-- checked-by: default_middleware_lists_match_the_builder -->
| Trait | Replace it to... | Default |
| --- | --- | --- |
| `Spider` | define what to crawl and how to parse it | `spiders::LinkSpider` |
| `Scheduler` | change queue storage or ordering | `MemoryScheduler`; `SqliteScheduler` (feature `sqlite`) is opt-in |
| `DupeFilter` | change how duplicates are detected | `MemoryDupeFilter` |
| `Downloader` | swap the transport (headless browser, fixtures) | `HttpDownloader` (reqwest, HTTP/2, rustls) |
| `DownloaderMiddleware` | rewrite, cache, sign, or drop requests and responses | robots.txt, sign-in, download timeout, user agent, random user agent, retry, meta refresh, redirect, cookies, HTTP cache (opt-in) |
| `SpiderMiddleware` | filter what reaches or leaves the spider | HTTP error, offsite, referer, URL length, depth |
| `ItemPipeline` | validate, deduplicate, or enrich items | (none built in) |
| `Exporter` | write finished items out, concurrently, after the pipelines | `FeedExporter` over `JsonLinesFormat`/`CsvFormat`/`XmlFormat` and `StdoutStorage`/`FileStorage`/`GcsStorage` (feature `gcs`); `NatsExporter` (feature `nats`); any of them from a feed URI with `Feed` |
| `Extension` | observe signals for metrics, alerts, or control | `LogStats` |

Every setting, commented out at its default, is in
`config/settings.default.toml`, which the crate exposes as
`scratchy::settings::DEFAULT_TOML`; every duration is refused past ten years.

Components are registered on the `CrawlerBuilder`, one method per kind:
`scheduler` and `downloader` replace the default, and `downloader_middleware`,
`spider_middleware`, `pipeline`, `exporter` and `extension` add to the chain.
Defaults are added first; user components follow, so a custom downloader
middleware sees requests after the retry middleware has processed them and
responses before it does. The engine never branches on which components it
was given.

```rust
use std::net::SocketAddr;
use std::sync::Arc;

use scratchy::metrics::PrometheusMetrics;
use scratchy::prelude::*;
use scratchy::scheduler::MemoryScheduler;

// Your own components arrive as anything implementing the trait. The
// scheduler given here is the default one, named to show where another goes.
async fn crawl(
    spider: impl Spider,
    sign_requests: impl DownloaderMiddleware + 'static,
    drop_paywalled: impl SpiderMiddleware + 'static,
    dedupe: impl ItemPipeline + 'static,
    metrics_address: SocketAddr,
) -> scratchy::Result<CrawlReport> {
    Crawler::builder(spider)
        .settings(Settings::from_file("settings.toml")?)
        .scheduler(Arc::new(MemoryScheduler::new()))
        .downloader_middleware(sign_requests)
        .spider_middleware(drop_paywalled)
        .pipeline(dedupe)
        .exporter(FeedExporter::file(JsonLinesFormat::new(), "items.jsonl"))
        .extension(PrometheusMetrics::new(metrics_address))
        .build()?
        .run()
        .await
}
```

## Examples

`examples/` holds small, complete programs, each showing one part of the
crate. Each takes the URL to start from as its first argument, obeys
`robots.txt` and stops after a few pages; with no argument it crawls
`https://example.com/`. Point them at a site you are allowed to crawl, such as
a directory of HTML pages served with `python3 -m http.server 8000`:

```sh
# A hand-written Spider: items and follow-up requests from parse, as JSON lines
cargo run -p crawl --example basic_spider -- http://127.0.0.1:8000/
# RuleSpider: LinkExtractor allow and deny rules routing pages to a callback
cargo run -p crawl --example link_rules -- http://127.0.0.1:8000/
# ItemPipelines that clean and drop items, and a CSV feed of what is left
cargo run -p crawl --example item_pipeline -- http://127.0.0.1:8000/ items.csv
# A DownloaderMiddleware of your own, adding a header and counting statuses
cargo run -p crawl --example downloader_middleware -- http://127.0.0.1:8000/
# An Extension printing progress from signals, and totals at close
cargo run -p crawl --example extension_signals -- http://127.0.0.1:8000/
# MetaSpider: Open Graph, JSON-LD and microdata from every page
cargo run -p crawl --example metadata -- http://127.0.0.1:8000/
# SqliteScheduler on disk: three pages per run, and each run resumes the last
cargo run -p crawl --features sqlite --example resumable_crawl -- http://127.0.0.1:8000/ crawl-queue
```

`docs/crawler/examples.rst` says what each one shows and what it prints, and
`tests/it/docs_references.rs` fails when that page or this list disagrees with the
directory.

## Extraction

`scratchy::extract` is the extraction pipeline a declarative extractor compiles
into: typed props, each found by selectors (`css`, `attr`, `regex`,
`xpath`, `jsonld`, `microdata`) refined by nested stages and parameterised
transforms (`docs/crawler/extraction.rst`). Dates have one reader,
`scratchy::extract::date`: the `date` transform and a `date` prop's type read
with it, and so does anything that must agree with them, such as the
service's training. Without a `format` the whole text must be one date
(RFC 3339 or ISO 8601, RFC 2822, a year-first date, or a month in words
such as `Sept 24, 2026`); text around a date is no date, and an order of
numbers two conventions read two ways (`09/10/2026`) is never guessed.

## Durable and distributed crawls (opt-in)

`Request` is serialisable, and the scheduler is a trait, so a queue can live
outside the process. A program that wants one adds it when it builds the
crawl; nothing in the engine knows a store exists. The library's own is
`SqliteScheduler`, behind the `sqlite` feature:

```rust
use std::sync::Arc;

use scratchy::prelude::*;
use scratchy::scheduler::SqliteScheduler;

async fn resumable(spider: impl Spider) -> scratchy::Result<CrawlReport> {
    Crawler::builder(spider)
        // A directory: the queue keeps its one SQLite file there.
        .scheduler(Arc::new(SqliteScheduler::open("crawl-queue").await?))
        .exporter(FeedExporter::file(JsonLinesFormat::new(), "items.jsonl"))
        .build()?
        .run()
        .await
}
```

`SqliteScheduler` stores the queue in a `queue_request` table ordered by
priority and insertion, and the duplicate set in a `queue_seen` table keyed by
the crawl and the request's fingerprint; an enqueue is one transaction a chunk
of requests. Opened on a directory it keeps one SQLite file there
(`queue.db`), locked against a second process, so an interrupted crawl
resumes from its queue with no server. Every row carries the key of its
crawl, so one database holds any number of crawls, each its own queue
(`SqliteScheduler::with_db` takes a database the program opened itself, a
`db::Db` on SQLite or PostgreSQL: the statements read the same on both), and
`SqliteScheduler::purge` deletes a
finished crawl's rows a batch at a time. Every claim names its scheduler's row
in a `queue_holder` table, whose lease the scheduler renews while a crawl has
it open; once a lease runs out, whichever scheduler over the database beats
next puts that holder's claims back in the queue.

The scheduler is the only part that uses a database today. An item pipeline,
duplicate filter and extensions that keep a crawl's state and stats there are
planned, each to be added the same way, by the program that wants it; none is
built yet.

## Feature flags

| Feature | Adds |
| --- | --- |
| `sqlite` | `SqliteScheduler`: a durable queue and duplicate set through SeaORM, on the `db` crate's database (SQLite, or PostgreSQL through `with_db`), and the directory lock (`scratchy::lock`); nothing else needs it |
| `prometheus` | `metrics::PrometheusMetrics`, an extension serving the crawl's statistics at `/metrics`; the builder example above needs it. Off by default because it opens a listening socket |
| `xpath` | `Response::xpath` and `Response::xpath_attr`, on libxml2, the engine Scrapy uses through lxml. Building it needs libxml2's headers |
| `gcs` | `GcsStorage`: `gs://bucket/key` feeds, the finished export uploaded to Google Cloud Storage |
| `nats` | `NatsExporter`: `nats://host/subject` feeds, each item published as one NATS message |
| `schemars` | `JsonSchema` for `settings::Rotation`, for a program that publishes a JSON Schema of its settings; the service's API does |
| `hermetic` | Tests only: every client reaches `localhost` and loopback addresses and nothing else, so a test that names a real host or address fails instead of reaching the network. The workspace's crates turn it on for their tests; a program must not, or it can crawl only `localhost` |

## Concurrency model

* Workers run on tokio in a `JoinSet` capped at `concurrent_requests`.
* The downloader holds a semaphore per domain (`concurrent_requests_per_domain`)
  and enforces `download_delay_ms` between requests to the same host.
* Signals fan out on a `tokio::sync::broadcast` channel; a slow extension
  never blocks a worker, it only risks missing signals if it lags past the
  buffer. Once the crawl has closed, `run` waits for extensions no longer
  than `engine::SIGNAL_DRAIN_LIMIT` and `engine::EXTENSION_CLOSE_LIMIT`, and
  counts what it did not deliver in `engine/signals_undelivered`.
* Cancellation is a `CancellationToken`: in-flight downloads abort, workers
  drain, then the exporters, the pipelines and the scheduler close, the
  spider's `closed` hook runs, and the extensions close last.
* No plug-in can keep a cancelled crawl from ending. Every call into one goes
  through one routine that stops waiting when its phase allows: an opening
  hook at the cancel, a page's hooks `engine::WORKER_DRAIN_LIMIT` after the
  crawl loop ends (the page goes back to the queue), and each scheduler call,
  flush and close after `engine::PLUGIN_CALL_LIMIT`, cancelled or not. What
  a limit gave up on is counted in `engine/hooks_given_up`.

## Testing

Unit tests live beside each module. `tests/it/crawl.rs` runs whole crawls against
a `wiremock` server and asserts on the stats every default middleware records.
