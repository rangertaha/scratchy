# Architecture

![The services](crawler.svg)

The picture is drawn in [crawler.dia](crawler.dia). Each box is a folder under
`services/` with two packages:

```
services/scheduler/service   what it does
services/scheduler/client    how the others reach it
```

A client owns its service's subjects and message types, so nothing else knows
them. What the services share is under `pkg/`.

| Service | Does |
|---------|------|
| `api` | The HTTP API and MCP server. Copies jobs into the database. |
| `job` | Starts runs, moves them between states, imports `jobs.d`, keeps domain lists. |
| `scheduler` | Loads saved jobs from the database when their cron time comes, and keeps each run's frontier: what was seen, what is next, how fast. |
| `downloader` | Fetches pages, obeys robots.txt, caches. |
| `htmlspider`, `xmlspider` | Apply a job's rules to a page: links and records. |
| `pipeline` | Checks records and gives each a stable id. |
| `exporter` | Stores records in the database and writes finished jobs to files. |
| `analyzer` | Turns events into a report: statuses, errors, how often props are found. Improves a job's rules by what its run showed. |
| `instrumentation` | Collects the metrics every service emits. |
| `manager` | Knows which instances are alive. |
| `operator` | Pauses jobs that mostly fail, and requeues work that kept failing. |

## A page's way through

1. The scheduler hands a page to the downloader.
2. The downloader fetches it, or finds it in the cache, and passes it to the
   spider for its content type.
3. The spider sends the records to the pipeline, then the page's outcome with
   its links to the scheduler.
4. The scheduler stores the new links, then marks the page as finished.
5. When no page is left, the job service waits for the last records to be
   stored and completes the job.

Links travel in the same message as the outcome, and records are queued before
it, so a job never looks finished while there is something left to do.

## How a job starts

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
| `priority` | The page with the highest priority, then the lowest depth, then the oldest. The default. |
| `fifo` | The oldest: breadth first. |
| `lifo` | The newest: depth first. |

Priorities come from the [`priority` middleware](#middleware); without one all
pages are equal. A host still gets its delay, and at most `per_host` pages at once.
`scheduler.RegisterQueue` adds another order. The queue is kept in NATS
key/value, so another scheduler goes on in the same order when one dies.

## Sharing work between instances

Any service can run any number of times, and each instance of these handles
several messages at once:

```hcl
workers {
  downloader = 16
  spider     = 8 # one for each CPU unless set
  pipeline   = 4
  exporter   = 1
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
- **Jobs** of the scheduler and the analyzer are divided between their
  instances, each held by a lease. When an instance dies its jobs move to the
  others within about ten seconds. Jobs do not move to an instance that joins
  later; new ones do.

Messages can arrive twice, after a crash for example. Every step allows for
that, and a record is stored once.

`per_host` and `delay` apply to each job. Two jobs on the same site each get
their own, unless the [throttle](#middleware) is on.

## Clients

The command line and the MCP server use two connections:

- **The API**, port 7410, for jobs, items, saved jobs and metrics.
- **NATS**, port 7411, to look into and manage the server itself, and to follow
  a job live. The built-in server listens on this machine only. `listen = "off"`
  closes it. It takes the API's token unless it has its own.

## Metrics

Each service adds its metrics to a set (`env.Metrics`). Every instance sends its
set to the instrumentation service every few seconds, and the API asks that
service for them:

| | |
|-|-|
| `GET /metrics` | All of them, for Prometheus. |
| `GET /v1/metrics?service=downloader` | One service's, as JSON. |
| `scratchy metrics -s downloader` | The same as a table. |

A metric is named after its service, as in `scratchy_downloader_responses_total`.
Every service also has `scratchy_messages_total`, `scratchy_errors_total`,
`scratchy_busy` and `scratchy_uptime_seconds`. An instance that stops drops out
after 15 seconds.

## What is kept where

| Store | Holds |
|-------|-------|
| Database | Jobs, runs and their reports, and records |
| NATS key/value | What the services share about runs: state, frontiers, leases, the pace of each host, robots.txt; domain lists |
| Cache | Downloaded pages, in the folder `<data_dir>/cache` unless set |
| File store | `exports/<job>.jsonl` |

What is in NATS cleans itself up. A finished run expires after a day, robots.txt
after an hour, a host's pace after ten minutes, and what an abandoned run left
after 90 days. Only domain lists and the record of loaded job files stay.

Pages in the local cache are deleted once their `cache_ttl` has passed; the
downloader looks every hour. To share the cache between servers, use one of the
[file stores](#adding-to-it) with a lifecycle rule to delete old pages:

```hcl
cache "s3" {
  bucket = "my-cache"
}
```

Leases, live instances and metrics are kept in memory, as they are renewed every
few seconds.

The database has a table `job` of saved jobs, with `job_rule`, `job_topic` and
`revision`, laid out as the spider tables of gns are. `run` holds each crawl.
`pattern` and
`extractor` are what jobs share, tied to them by `job_pattern` and `job_extractor`.
The columns for what scratchy does not do, such as `score`,
keep their defaults.

## More than one server

Give every process the same database, file store, cache and NATS. Any NATS 2.11 server
with JetStream will do:

```hcl
services = ["downloader"]

nats {
  url = "nats://nats.internal:4222"
}
```

`systemctl enable --now scratchy@downloader` runs a single service. The built-in
NATS servers can also form a cluster; `packaging/scratchy.hcl` shows how. With
`replicas = 3` a crawl survives the loss of one of three nodes.

SQLite is for one server. Use PostgreSQL when `api`, `job`,
`scheduler` or `exporter` run on more.

NATS connections are not encrypted by scratchy itself. Keep them on a private
network, or use a `tls://` URL to a server set up for it.

## Adding to it

Backends register themselves by name, and the settings block with that label
picks one:

| To add | Call | Picked by |
|--------|------|-----------|
| A file store | `files.Register` | `storage "name" { ... }` or `cache "name" { ... }` |
| A database | `store.Register` | `database "name" { ... }` |
| An order for the queue | `scheduler.RegisterQueue` | `scheduler { queue = "name" }` |
| A downloader | `downloader.Register` | `downloader { type = "name" }` |

The function gets the block and decodes its own settings from it.
`pkg/files/local.go` is a short example. A program that imports `pkg/app` and
its own backends is a complete scratchy with them built in.

### Middleware

A middleware runs around what a service does, as in Scrapy. It is switched on
with a block in `scratchy.hcl`, and needs a restart:

```hcl
middleware "scheduler" "strip_params" {}

middleware "downloader" "headers" {
  order   = 400        # the lowest comes first; 500 unless set
  jobs    = ["news-*"] # only these jobs; all unless set
  headers = { Accept-Language = "en" }
}
```

| Stage | Runs around | In Scrapy |
|-------|-------------|-----------|
| `api` | an HTTP request, before its token is checked | |
| `job` | the start of a run | |
| `scheduler` | a link or start URL joining the queue | `process_start`, the dupe filter |
| `downloader` | a download | downloader middleware |
| `spider` | reading a page, HTML or XML | spider middleware |
| `pipeline` | an item, before it is checked | item pipeline |
| `exporter` | storing an item | feed exporter |

These come with scratchy:

| Block | Does | Settings |
|-------|------|----------|
| `"job" "limits"` | Holds every job to the server's limits, whatever its spec says | `page_limit`, `depth_limit`, `delay`, `obey_robots` |
| `"scheduler" "url_length"` | Drops long URLs | `max` (2083) |
| `"scheduler" "strip_params"` | Removes query parameters that do not change the page | `params` (`utm_*`, `fbclid`, `gclid`) |
| `"scheduler" "priority"` | Crawls some pages of a host before others | `match "regex" { priority = 10 }` |
| `"downloader" "throttle"` | Sets one pace for each host, whatever the number of jobs and downloaders, and adapts it to how fast the host answers | `min_delay` (0s), `max_delay` (60s), `start_delay` (1s), `concurrency` (1), `randomize` (true) |
| `"downloader" "headers"` | Sets request headers | `headers` |
| `"downloader" "random_user_agent"` | Sends a random user agent with each request: common browsers, or your own list | `agents` |
| `"downloader" "http_auth"` | Logs in with HTTP basic authentication | `domains`, `user`, `password` |

The throttle follows Scrapy's AutoThrottle: a host that needs 400 ms to answer
is asked every 400 ms, or every 200 ms with `concurrency = 2`. For a fixed pace
make `min_delay` and `max_delay` the same. The time between two requests varies
from half the delay to one and a half times that, unless `randomize = false`. It slows down on a 429 or 503 and
waits as long as `Retry-After` says. A job's own `delay` and the `Crawl-delay` of
robots.txt still hold, the latter now for all jobs together. Pages from the
cache do not wait. The pace is kept in NATS and goes by the time of day, so the
servers' clocks should agree.

`random_user_agent` changes what the pages of a site see. robots.txt is still read
and obeyed under the name in `user_agent`. The browsers it knows grow old, so give
a list of your own now and then.

To write one, register a function that wraps the next handler. What it does
before `next` is Scrapy's `process_request`, after it `process_response`, and
with its error `process_exception`:

```go
package main

import (
	"context"

	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/middleware"
	pipeline "github.com/rangertaha/scratchy/services/pipeline/service"
)

func init() {
	pipeline.Middleware.Register("cheap", func(b *config.Middleware) (func(pipeline.Handler) pipeline.Handler, error) {
		var cfg struct {
			Max float64 `hcl:"max"`
		}
		if err := b.Decode(&cfg); err != nil {
			return nil, err
		}
		return func(next pipeline.Handler) pipeline.Handler {
			return func(ctx context.Context, i *pipeline.Item) (struct{}, error) {
				if price, ok := i.Values["price"].(float64); ok && price > cfg.Max {
					return struct{}{}, middleware.Ignore("too expensive")
				}
				return next(ctx, i)
			}
		}, nil
	})
}
```

- `middleware.Ignore` drops a thing for good, like `IgnoreRequest` and
  `DropItem`. The job's report counts the reason.
- Any other error means trying again: a download as often as the job's
  `retries`, the spider, pipeline and exporter five times. The scheduler drops
  the link, and the job service refuses the run.
- robots.txt, the check for private addresses and the job's domains and limits
  come after the middlewares, so none can get around them.
- `scratchy try` uses the downloader's and spider's middlewares too.
- Every server that runs a service needs the same blocks for it.

The analyzer, operator, manager and instrumentation services have no stage.
