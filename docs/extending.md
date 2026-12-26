# Extending it

Add a middleware, a backend or a service of your own. Scratchy itself stays as it is.

```mermaid
flowchart TB
  q{What do you want?}
  q -- "change what a service does<br/>with a page, link or item" --> m["Middleware"]
  q -- "store, download or rank<br/>in another way" --> b["Backend"]
  q -- "do something new<br/>with items or work" --> s{"In Go, in the<br/>same program?"}
  s -- yes --> r["RegisterService"]
  s -- no --> j["Join, or any NATS client"]
  q -- "start jobs and<br/>read items" --> h["HTTP API"]
```

- [Backends](#backends): file stores, databases, queues, downloaders, models
- [A service](#a-service), and [one somewhere else](#a-service-somewhere-else) in any language
- [Middleware](#middleware), as in Scrapy

## Backends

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

## A service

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

### Several instances

`Follow` gives every instance all items. With several, let a middleware `OnRecord` queue
them as work. An error that a service returns stops the program.

## A service somewhere else

```mermaid
flowchart LR
  subgraph server["scratchy"]
    nats[["NATS, port 7411"]]
    own["its services"] <--> nats
  end
  go["Go program<br/>scratchy.Join"] <--> nats
  py["any language<br/>NATS and JSON"] <--> nats
  app["any program"] --> api["HTTP API, port 7410"] --> own
```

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
| Read items | Read the stream `SCRATCHY_ITEMS`, by a [subject](architecture.md#items) such as `scratchy.item.*.*.article.>`. A durable consumer goes on where it was |
| Queue work | Publish to `scratchy.work.<kind>.<run>`, with a header `Nats-Msg-Id` so that a copy is dropped |
| Do work | Read `SCRATCHY_WORK` through a durable consumer named `<kind>`, filtered by `scratchy.work.<kind>.*`, and acknowledge each message when it is done |
| Be listed in `scratchy services` | Every 3 seconds publish `{"service", "instance", "version", "pid", "started", "seen"}` to `scratchy.signal.manager.heartbeat`; with `"leaving": true` when it stops |
| Have metrics collected | Publish `{"service", "instance", "text"}` to `scratchy.signal.instrumentation.sample`, the text in the format of Prometheus |

`<service>` and `<kind>` must be names that scratchy does not use. The HTTP API is the
other way in, for programs that start jobs and read what they found.

## Middleware

```mermaid
flowchart TB
  job["job<br/>OnJob"] --> sch["scheduler<br/>OnLink"] --> dl["downloader<br/>OnDownload"] --> sp["spider<br/>OnPage"] --> pi["pipeline<br/>OnItem"] --> ex["exporter<br/>OnRecord"]
  api["api<br/>OnRequest"] --> job
  sp -- links --> sch
```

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
| `"job" "limits"` | Holds every job to the server's limits, whatever its spec says | `page_limit`, `depth_limit`, `byte_limit`, `delay`, `obey_robots` |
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
