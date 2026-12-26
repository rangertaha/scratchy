# Architecture

Scratchy is a set of small services that talk over NATS, in one program or spread over many.

```mermaid
flowchart TB
  cli([command line]) & agent([AI agent]) --> api
  api --> job -- run --> scheduler
  scheduler -- page to fetch --> downloader
  downloader <--> web((sites))
  downloader <-- "empty without<br/>JavaScript" --> webdriver
  downloader -- page --> spiders["htmlspider, xmlspider"]
  spiders -- links --> scheduler
  spiders -- records --> pipeline --> exporter --> items[["stream of items"]]
  api & job & scheduler & exporter & embedder --> store --> db[("SQLite or<br/>PostgreSQL")]
```

Three more watch all of these: `instrumentation`, `manager` and `operator`.

[crawler.svg](crawler.svg) has more detail on each service. It is drawn in
[crawler.dia](crawler.dia).

- [A page's way through](#a-pages-way-through) and [how a job starts](#how-a-job-starts)
- [The queue](#the-queue), and [sharing work between instances](#sharing-work-between-instances)
- [What is kept where](#what-is-kept-where): [items](#items) and [the database](#the-database)
- [Clients](#clients)

[deploy.md](deploy.md) says how to run it, [extending.md](extending.md) how to add to it and
[implementation.md](implementation.md) walks through the code.

## The services

Each service is a folder under `internal/services/` with two packages:

```
internal/services/scheduler/service   what it does
internal/services/scheduler/client    how the others reach it
```

A client owns its service's subjects and message types, so nothing else knows
them. What the services share is beside them in `internal/`.

| Service | Does |
|---------|------|
| `api` | The HTTP API and MCP server. Turns a reviewer's values into better selectors. |
| `store` | The only service that opens the database. Copies runs into it as they change. |
| `job` | Starts runs, moves them between states and turns their events into a report: statuses, errors, how often props are found. Imports `types.d` and `jobs.d`, keeps domain lists. |
| `scheduler` | Starts saved jobs when their cron time comes, and keeps each run's frontier: what was seen, what is next, how fast. |
| `downloader` | Fetches pages, obeys robots.txt, caches. |
| `webdriver` | Opens pages in Chromium or Firefox for the downloader, when they are empty until their scripts have run. |
| `htmlspider`, `xmlspider` | Apply a job's rules to a page: links and records. |
| `pipeline` | Checks records and gives each a stable id. |
| `exporter` | Gives each item its type, publishes it to the stream of items and writes finished jobs to files. |
| `embedder` | Gives sites, URL patterns, item types and topics their vectors. |
| `instrumentation` | Collects the metrics every service emits. |
| `manager` | Knows which instances are alive. |
| `operator` | Pauses jobs that mostly fail, and requeues work that kept failing. |

The others reach the database with `internal/services/store/client`, over NATS. While no
store is running they keep their work and try again: a record waits for about two
hours before it is set aside as failed.

## A page's way through

```mermaid
sequenceDiagram
  autonumber
  participant S as scheduler
  participant D as downloader
  participant P as spider
  participant I as pipeline
  participant E as exporter
  S->>D: page to fetch
  D->>D: robots.txt, cache, then the site
  D->>P: page
  P->>I: records
  P->>S: outcome with the links
  S->>S: store new links, mark the page finished
  I->>E: records that have what is required
  E->>E: publish each item once
```

1. The scheduler hands a page to the downloader.
2. The downloader fetches it, or finds it in the cache. If it has scripts and next to
   no text, the webdriver service opens it in a browser. The page then goes to the
   spider for its content type.
3. The spider sends the records to the pipeline, then the page's outcome with
   its links to the scheduler.
4. The scheduler stores the new links, then marks the page as finished.
5. The pipeline checks each record, and the exporter publishes it.
6. When no page is left, the job service waits for the last records to be stored and
   completes the job.

Links travel in the same message as the outcome, and records are queued before
it, so a job never looks finished while there is something left to do.

## How a job starts

```mermaid
sequenceDiagram
  participant DB as store
  participant S as scheduler
  participant J as job
  participant O as its scheduler
  loop every second, while fewer than concurrent_jobs run
    S->>DB: which jobs are due?
    DB-->>S: one job, claimed for this scheduler
    S->>J: start it
    J-->>O: new run
    O->>O: take the lease, queue the start URLs
  end
```

Jobs live in the database, one row each. HCL and JSON are only ways to write
one down: `submit`, `saved import`, `saved edit`, the MCP tools and `jobs.d` all
save to that row, and what runs is what the row says.

1. Every second the scheduler looks for enabled jobs whose `next` has passed,
   the highest `priority` first. Cron sets `next`; `saved run --all` and
   `domains crawl` set it to now.
2. While fewer than `concurrent_jobs` are under way, it claims one and has the
   job service start it. With several schedulers the database gives each job to
   one of them.
3. An instance of the scheduler takes the run and queues its start URLs.

A job started by hand does not wait for room to be saved, but its pages do: only
the oldest `concurrent_jobs` runs are crawled.

```hcl
scheduler {
  queue           = "priority"
  concurrent_jobs = 100
}
```

## The queue

The scheduler picks the next page of a run by `queue`:

| `queue` | Next is |
|---------|---------|
| `priority` | The page with the highest priority, then the best [chance](jobs.md#rules) of an item, then the lowest depth, then the oldest. The default. |
| `fifo` | The oldest: breadth first. |
| `lifo` | The newest: depth first. |

Priorities come from the [`priority` middleware](extending.md#middleware); without one all
pages are equal. A host still gets its delay, and at most `per_host` pages at once.
`RegisterQueue` adds another order. The queue is kept in NATS
key/value, so another scheduler goes on in the same order when one dies.

## Sharing work between instances

```mermaid
flowchart LR
  subgraph work["Work: each message to one instance"]
    direction LR
    q[["SCRATCHY_WORK"]] --> d1[downloader 1] & d2[downloader 2]
    d2 -. "no answer for 15 s" .-> q
    q -- "failed 5 times" --> dead[["SCRATCHY_DEAD"]] -- "dead --redrive" --> q
  end
  subgraph runs["Runs: each held by one instance"]
    direction LR
    r1([run A]) & r2([run B]) -- lease --> s1[scheduler 1]
    r3([run C]) -- lease --> s2[scheduler 2]
    s2 -. "gone for 10 s" .-> s1
  end
```

Any service can run any number of times, and each instance of these handles
several messages at once:

```hcl
workers {
  downloader = 16
  spider     = 8 # one for each CPU unless set
  pipeline   = 4
  exporter   = 64
}
```

- **Work** (pages, records) sits in a JetStream queue that all instances of a
  service read, so each message goes to one of them. A worker that dies loses
  its message to another after 15 seconds. A message that fails five times is
  set aside: `scratchy dead` lists these and `scratchy dead --redrive` tries
  them again. A page of a run that is going on is crawled as usual. Once the
  run has finished, the page's items are still stored, but its links are not
  followed and the run's counts and export file stay as they are. Messages of
  a cancelled run, or one that finished over a day ago, are kept and not tried.
- **Requests** go to one instance of the queue group.
- **Jobs** of the scheduler and the job service are divided between their
  instances, each held by a lease. When an instance dies its jobs move to the
  others within about ten seconds. Jobs do not move to an instance that joins
  later; new ones do.

Messages can arrive twice, after a crash for example. Every step allows for
that, and a record is stored once.

`per_host` and `delay` apply to each job. Two jobs on the same site each get
their own, unless the [throttle](extending.md#middleware) is on.

## What is kept where

```mermaid
flowchart LR
  s([services])
  s --> db[("Database<br/>jobs, runs, types, sites, topics")]
  s --> kv[("NATS key/value<br/>what is going on now:<br/>state, frontiers, leases, pace")]
  s --> items[["NATS stream<br/>items, 30 days"]]
  s --> cache["Cache<br/>pages, for cache_ttl"]
  s --> files["File store<br/>exports"]
  kv -- "the store copies runs" --> db
```

| Store | Holds |
|-------|-------|
| Database | Jobs, runs and their reports, item types, sites and topics |
| NATS stream | Items, for 30 days unless set |
| NATS key/value | What the services share about runs: state, frontiers, leases, the pace of each host, robots.txt; domain lists |
| Cache | Downloaded pages, in the folder `<data_dir>/cache` unless set |
| File store | `exports/<job>.jsonl` |

What is in NATS cleans itself up. A finished run expires after a day, robots.txt
after an hour, a host's pace after ten minutes, and what an abandoned run left
after 90 days. Only domain lists and the record of loaded job files stay.

Pages in the local cache are deleted once their `cache_ttl` has passed; the
downloader looks every hour. To share the cache between servers, use one of the
[file stores](extending.md#backends) with a lifecycle rule to delete old pages:

```hcl
cache "s3" {
  bucket = "my-cache"
}
```

Leases, live instances and metrics are kept in memory, as they are renewed every
few seconds.

### Items

Items are not in the database. The exporter publishes each to the JetStream stream
`SCRATCHY_ITEMS`, on the subject

```
scratchy.item.<job>.<run>.<type>.<extractor>.<site>.<key>.<id>
```

so a reader gets just those of a job, a run, a type or a site, and any program that
speaks NATS can follow them. What is not a letter, digit, `-` or `_` in a name is written
as `%` and its code. The oldest items go when they are 30 days old or the stream is full:

```hcl
nats {
  items {
    age  = "720h" # "0" keeps them until there is no more room
    size = "4GB"  # NATS sets this much of the disk aside
  }
}
```

A job with `export_file` also writes its items to a file, which stays.

The `id` of an item is its content: the [CID](https://docs.ipfs.tech/concepts/content-addressing/)
of its `url` and `data` as [DAG-CBOR](https://ipld.io/docs/codecs/known/dag-cbor/), with
SHA-256. The same content has the same id in every run and on every server, and another
id means that something changed. The `key` is what a run stores only one of; see `unique`
in [jobs.md](jobs.md).

### The database

`job` holds the saved jobs, and `run` each crawl.
`pattern`, `selector` and `extractor` are what jobs share, tied to them by `patterns`,
`selectors` and `extractors`. `item_type` holds the kinds of item, and `correction` what
was changed in them, the last ten times for each prop. `domain`, `domains` and
`url_pattern` are what is known of each site.

The metadata standards, such as schema.org, are not in the database but in the program,
in `internal/standards`.

`domain.metrics` has the numbers of a site in its latest run, added up by the job service from
the events. There is no history. They are not among the metrics for Prometheus, which would get a
series for each of thousands of sites.

`topic` holds the [IPTC Media Topics](https://iptc.org/standards/media-topics/), each
with its parent, level and vector. They are
filled from `internal/topics/iptc.json` when the database is made, and again when a newer
list comes with scratchy.
Specs and numbers are JSON columns, which SQLite and PostgreSQL can both look into.
Times are nanoseconds since 1970. A database of an older version is taken over when the
program starts, in one transaction. An older scratchy cannot open it after that. Items
are not taken along: SQLite has them in the copy that is made next to the file, and
PostgreSQL in the schema `scratchy_old`.

## Clients

```mermaid
flowchart LR
  cli([command line, MCP over stdio]) & other([other programs]) & prom([Prometheus]) --> api["API, port 7410<br/>jobs, items, metrics, /mcp"]
  cli --> nats["NATS, port 7411<br/>scratchy nats, scratchy watch"]
  svc([services elsewhere]) --> nats
```

The command line and the MCP server use two connections:

- **The API**, port 7410, for jobs, items, saved jobs and metrics.
- **NATS**, port 7411, to look into and manage the server itself, and to follow
  a job live. The built-in server listens on this machine only. `listen = "off"`
  closes it. It takes the API's token unless it has its own.
