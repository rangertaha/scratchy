# Architecture

![The services](crawler.svg)

The picture is drawn in [crawler.dia](crawler.dia). Each box is a folder under
`internal/services/` with two packages:

```
internal/services/scheduler/service   what it does
internal/services/scheduler/client    how the others reach it
```

A client owns its service's subjects and message types, so nothing else knows
them. What the services share is beside them in `internal/`. [implementation.md](implementation.md)
walks through the code.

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
`RegisterQueue` adds another order. The queue is kept in NATS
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
- **Jobs** of the scheduler and the job service are divided between their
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

## The browser

The webdriver service needs `chromium` with `chromedriver`, or `firefox` with
`geckodriver`. It speaks the WebDriver protocol to them. Without either it takes no
work, and pages are read as they were sent. In a cluster it can run on a few servers
only: leave `webdriver` out of `services` on the others.

A page is always fetched over HTTP first, for its status, its type and robots.txt, so a
page that needs the browser is asked for twice. All that a browser loads goes through a
proxy in the service, which refuses private addresses as the downloader does and
counts the bytes. A page's cookies and storage are deleted after it. Browsers are kept
for a minute without work, and replaced after 100 pages.

The systemd units forbid what a browser needs. To allow it, for that server alone:

```sh
sudo install -Dm644 /usr/share/doc/scratchy/browser.conf \
  /etc/systemd/system/scratchy.service.d/browser.conf
sudo systemctl daemon-reload && sudo systemctl restart scratchy
```

## Metrics

Each service adds its metrics to a set (`env.Metrics`). Every instance sends its
set to the instrumentation service every few seconds, and the API asks that
service for them:

| | |
|-|-|
| `GET /metrics` | All of them, for Prometheus. |
| `GET /v1/metrics?service=downloader` | One service's, as JSON. |
| `scratchy metrics` | Those of all services, with `scratchy_job_queue`: how much work of each kind waits. |
| `scratchy metrics -s downloader` | The same as a table. |

A metric is named after its service, as in `scratchy_downloader_responses_total`.
Any server that runs `api` answers for all of them, so Prometheus should ask one, with the
token if there is one:

```yaml
scrape_configs:
  - job_name: scratchy
    honor_labels: true
    authorization:
      credentials_file: /etc/prometheus/scratchy-token
    static_configs:
      - targets: ["127.0.0.1:7410"]
```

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

## More than one server

Give every process the same file store, cache and NATS, and those that run
`store` the same database. Any NATS 2.11 server
with JetStream will do:

```hcl
services = ["downloader"]

nats {
  url = "nats://nats.internal:4222"
}
```

Settings can use environment variables, as in `server_name = env.HOSTNAME`, so all servers
can have the same file. A process waits up to two minutes for NATS when it starts.
[deploy.md](deploy.md) has containers and Kubernetes.

`systemctl enable --now scratchy@downloader` runs a single service. The built-in
NATS servers can also form a cluster; `configs/scratchy.hcl` shows how. With
`replicas = 3` a crawl survives the loss of one of three nodes.

With PostgreSQL several stores share the work. With SQLite one `store` runs across
the cluster, on the server that has the file. The cluster remembers which file it
uses, so a store with another one stays idle rather than take over with an empty
database. If that server is lost, nothing is saved until it is back. To move to
another file, delete the key `sqlite` of the bucket `scratchy_database` and restart.

NATS connections are not encrypted by scratchy itself. Keep them on a private
network, or use a `tls://` URL to a server set up for it.

## Adding to it

Backends register themselves by name, and the settings block with that label
picks one:

| To add | Call | Picked by |
|--------|------|-----------|
| A file store | `RegisterStorage` | `storage "name" { ... }` or `cache "name" { ... }` |
| A database | `RegisterDatabase` | `database "name" { ... }` |
| An order for the queue | `RegisterQueue` | `scheduler { queue = "name" }` |
| A downloader | `RegisterDownloader` | `downloader { type = "name" }` |
| A model for vectors | `RegisterEmbedder` | `embedding "name" { ... }` |
| A service | `RegisterService` | `service "name" { ... }`, for its settings |

The function gets the block and decodes its own settings from it.
`internal/files/local.go` is a short example. These functions are in the package
`github.com/rangertaha/scratchy`, the only one other programs can import. A program that
registers its own and calls `scratchy.Main()` is a complete scratchy with them built in.
One with a command line of its own calls `scratchy.Run` instead, and `scratchy.NewClient`
talks to a server that runs elsewhere.

### A service

A service is a function that runs until its context ends. It runs beside the others, or
alone with `serve --service alerts`, and shows up in `scratchy services` and the metrics:

```go
package main

import (
	"context"

	"github.com/rangertaha/scratchy"
)

func init() { scratchy.RegisterService("alerts", alerts) }

func main() { scratchy.Main() }

// alerts logs every new item of a type.
func alerts(ctx context.Context, env *scratchy.Env, ready func()) error {
	var cfg struct {
		Type string `hcl:"type"`
	}
	if err := env.Settings.Decode(&cfg); err != nil {
		return err
	}
	items := scratchy.NewItems(env.Bus)
	next, err := items.Next(ctx)
	if err != nil {
		return err
	}
	ready()
	return items.Follow(ctx, []scratchy.Filter{{Type: cfg.Type}}, next-1, func(r scratchy.Record) error {
		env.Log.Info("new item", "url", r.URL)
		return nil
	}, func() error { return nil })
}
```

```hcl
service "alerts" {
  type = "article"
}
```

| To | Use |
|----|-----|
| Answer other services, one instance for each call | `scratchy.Serve`, and `scratchy.Call` to ask |
| Queue work that must not be lost | `env.Bus.Send`, and `scratchy.Work` to handle it |
| Read or follow items | `scratchy.NewItems` |
| Give each thing to one instance | `env.Bus.Own` |
| Count something | `env.Metrics` |

### A service somewhere else

A service can also be a program of its own, on this server or another, that joins a
running scratchy through its NATS server. The built-in one listens on this machine only;
`listen = "0.0.0.0:7411"` and a `token` in the `nats` block open it to others.

In Go, `Join` runs one with nothing but the address, and `Main` or `Run` with a settings
file whose `nats` block has the `url`:

```go
err := scratchy.Join(ctx, "nats://crawler:7411", token, "alerts", alerts, nil)
```

What joins this way uses the streams as they are and changes none of their limits.

Any other language needs a NATS client and JSON:

| To | Do |
|----|----|
| Answer calls | Subscribe to `scratchy.rpc.<service>.<method>` in the queue group `<service>`. Reply `{"data": ...}`, or `{"error": {"kind": "invalid", "message": "..."}}`; the kinds are `invalid`, `not_found`, `conflict`, `unavailable` and `internal` |
| Ask a service | Send a request to that subject. No responder means that none runs |
| Read items | Read the stream `SCRATCHY_ITEMS`, by a [subject](#items) such as `scratchy.item.*.*.article.>`. A durable consumer goes on where it was |
| Queue work | Publish to `scratchy.work.<kind>.<run>`, with a header `Nats-Msg-Id` so that a copy is dropped |
| Do work | Read `SCRATCHY_WORK` through a durable consumer named `<kind>`, filtered by `scratchy.work.<kind>.*`, and acknowledge each message when it is done |
| Be listed in `scratchy services` | Every 3 seconds publish `{"service", "instance", "version", "pid", "started", "seen"}` to `scratchy.signal.manager.heartbeat`; with `"leaving": true` when it stops |
| Have metrics collected | Publish `{"service", "instance", "text"}` to `scratchy.signal.instrumentation.sample`, the text in the format of Prometheus |

`<service>` and `<kind>` must be names that scratchy does not use. The HTTP API is the
other way in, for programs that start jobs and read what they found.

### Several instances

`Follow` gives every instance all items. With several, let a middleware `OnRecord` queue
them as work. An error that a service returns stops the program.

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
| `"downloader" "random_user_agent"` | Sends a random user agent with each request: one of the browsers in [uagent](https://github.com/rangertaha/uagent), or of your own list | `category` (`browsers`, `mobile` or `recent`), `agents` |
| `"downloader" "http_auth"` | Logs in with HTTP basic authentication | `domains`, `user`, `password` |

The throttle follows Scrapy's AutoThrottle: a host that needs 400 ms to answer
is asked every 400 ms, or every 200 ms with `concurrency = 2`. For a fixed pace
make `min_delay` and `max_delay` the same. The time between two requests varies
from half the delay to one and a half times that, unless `randomize = false`. It slows down on a 429 or 503 and
waits as long as `Retry-After` says. Without a throttle in the settings, a site is asked as fast as the job allows until
it answers 429, and from then on with pauses that grow and shrink again. A 429 also slows down the other hosts of the same
platform, such as those under `blogspot.com`, until they have answered for a while: each
job sees only its own requests, and the platform sees them all. A site that is too busy to
send its robots.txt is asked again after 30 seconds, then a minute, and so on, and its pages
wait. A job's own `delay` and the `Crawl-delay` of
robots.txt still hold, the latter now for all jobs together. Pages from the
cache do not wait. No more than 32 names are looked up at once, as resolvers drop what
they cannot answer when thousands of jobs start together. The pace is kept in NATS and goes by the time of day, so the
servers' clocks should agree.

`random_user_agent` changes what the pages of a site see. robots.txt is still read
and obeyed under the name in `user_agent`. The
browsers of uagent date from 2014 and before, and some sites turn those away or send
them another page. `category = "recent"` has a few newer ones.

To write one, register a function that wraps the next handler. What it does
before `next` is Scrapy's `process_request`, after it `process_response`, and
with its error `process_exception`:

```go
package main

import (
	"context"

	"github.com/rangertaha/scratchy"
)

func init() { scratchy.OnItem.Register("cheap", cheap) }

func main() { scratchy.Main() }

func cheap(b *scratchy.Middleware) (func(scratchy.ItemHandler) scratchy.ItemHandler, error) {
	var cfg struct {
		Max float64 `hcl:"max"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	return func(next scratchy.ItemHandler) scratchy.ItemHandler {
		return func(ctx context.Context, i *scratchy.Item) (struct{}, error) {
			if price, ok := i.Values["price"].(float64); ok && price > cfg.Max {
				return struct{}{}, scratchy.Ignore("too expensive")
			}
			return next(ctx, i)
		}
	}, nil
}
```

The stages are `OnRequest` (`api`), `OnJob`, `OnLink` (`scheduler`), `OnDownload`, `OnPage`
(`spider`), `OnItem` (`pipeline`) and `OnRecord` (`exporter`).

- `scratchy.Ignore` drops a thing for good, like `IgnoreRequest` and
  `DropItem`. The job's report counts the reason.
- Any other error means trying again: a download as often as the job's
  `retries`, the spider, pipeline and exporter five times. The scheduler drops
  the link, and the job service refuses the run.
- robots.txt, the check for private addresses and the job's domains and limits
  come after the middlewares, so none can get around them.
- `scratchy try` uses the downloader's and spider's middlewares too.
- Every server that runs a service needs the same blocks for it.

The operator, manager and instrumentation services have no stage.
