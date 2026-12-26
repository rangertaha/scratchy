# How it is built

A walk through the code, for whoever wants to change it. [architecture.md](architecture.md)
says what each service is for, and [jobs.md](jobs.md) what a job can say.

```mermaid
flowchart TB
  main["cmd/scratchy"] --> cli["internal/cli<br/>commands"]
  cli --> app["internal/app<br/>starts services"]
  cli --> mcp["internal/mcpserver"] --> apic["services/api/client"]
  app --> svc["internal/services/*/service"]
  svc --> cl["internal/services/*/client"] --> bus["internal/bus<br/>NATS"]
  svc --> pure["internal/extract, internal/tune<br/>pages and rules, no NATS or database"]
  svc -- "store only" --> store["internal/store<br/>GORM"]
  pure --> model["internal/model<br/>jobs, items, types"]
```

- [Where things are](#where-things-are)
- [Starting up](#starting-up)
- [How services talk](#how-services-talk)
- [What a job goes through before it runs](#what-a-job-goes-through-before-it-runs)
- [One page, step by step](#one-page-step-by-step)
- [The frontier](#the-frontier)
- [Reading a page](#reading-a-page)
- [Items and their types](#items-and-their-types)
- [Improving a job](#improving-a-job)
- [Pages that need a browser](#pages-that-need-a-browser)
- [Which pages go first](#which-pages-go-first)
- [Saving items](#saving-items)
- [Limits on a run](#limits-on-a-run)
- [Topics](#topics)
- [Vectors](#vectors)
- [The database](#the-database)
- [When something fails](#when-something-fails)
- [The API and the MCP server](#the-api-and-the-mcp-server)
- [Changing it](#changing-it)

## Where things are

```
scratchy.go          what a program of your own can import: services, stages and Register functions
cmd/scratchy         main, nothing else
internal/cli         the commands
internal/mcpserver   tools, resources and prompts for AI agents
internal/app         starts the services a server runs
internal/services    one folder per microservice: service/ does the work, client/ reaches it
internal/bus         everything about NATS
internal/model       jobs, items and types, and reading them from HCL and JSON
internal/extract     applies a job's rules to a page
internal/tune        checks and compares rules, and finds selectors for a correction
internal/items       the stream of items, and their ids
internal/store       the database
configs, init        the settings file and the systemd units that are installed
jobs, examples       job files
docs                 these pages, which the MCP server offers too
```

A service imports the clients of others, never their `service` package.
`internal/extract` and `internal/tune` know neither NATS nor the database, which makes them
easy to test: pages and rules go in, records or changes come out.

## Starting up

`app.Run` in `internal/app/app.go`:

1. Connects to NATS, or starts the built-in server, and makes the streams and
   buckets that are missing.
2. Opens what the services of this server need. Only a server that runs `store`
   opens the database.
3. Gives each service a `micro.Env` (bus, settings, log, metrics) and runs it in a
   goroutine. A service is one function: `func(ctx, env, ready) error`.
4. Tells systemd it is ready once every service has called `ready`.

Each instance then sends a heartbeat and its metrics every few seconds. When one
service returns an error, all stop and the process ends, for systemd to restart.

## How services talk

```mermaid
flowchart LR
  a([service]) -- "Work: waits up to a week" --> w[["SCRATCHY_WORK"]] --> b([one instance])
  a -- "Event: waits up to a day" --> e[["SCRATCHY_EVENTS"]] --> j([job service])
  a <-- "Request: answered or unavailable" --> c([one instance])
  a -. "Signal: may be lost" .-> d([whoever listens])
```

`internal/bus` has four ways, each with its own subjects:

| | For | If nobody listens | Code |
|-|-----|-------------------|------|
| Work | Pages, records, outcomes | It waits, for up to a week | `Send`, `Work` |
| Request | Questions with an answer | The caller waits a few seconds, then gets `unavailable` | `Call`, `Serve` |
| Event | What happened, for a run's report | It waits, for up to a day | `Emit`, `Events` |
| Signal | News that may be lost, such as heartbeats | It is lost | `Signal`, `OnSignal` |

Work is in the stream `SCRATCHY_WORK`, on subjects `scratchy.work.<kind>.<run>`. All
instances of a service read through one durable consumer, so NATS gives each
message to one of them. Outcomes are the exception: the scheduler that owns a run
has a consumer for that run alone.

State that several instances need is in key/value buckets. Two patterns keep it
right without locks:

- **Compare and swap.** A run's state changes only if its revision is still the one
  that was read; otherwise the change starts over (`jobs.update`).
- **Leases.** `Bus.Own` divides runs among the instances of a service. An instance
  creates a key that lives ten seconds, and renews it every two. If it cannot for
  five, it stops working on the run, before anyone else can take it over.

## What a job goes through before it runs

```mermaid
flowchart TB
  in(["HCL or JSON"]) --> dec["DecodeSpec<br/>one form"] --> res["Resolve<br/>put in what is shared"] --> norm["Normalize<br/>defaults, limits"] --> comp["Compile<br/>every selector"] --> ok(["saved as given"])
  dec & res & norm & comp -- mistake --> no(["refused"])
```

However a job arrives, it ends as a `model.Spec`:

1. `model.DecodeSpec` reads HCL or JSON. A `selector` that names its `prop` is
   moved into that prop, so the rest of the code knows one form.
2. `Spec.Resolve` puts in what is shared: `@patterns`, selector sets, extractors.
   Of an extractor with an `item_type` it also takes the type of each property, and
   which are required, from the type.
3. `Spec.Normalize` fills in the defaults and checks the values.
4. `extract.Compile` compiles every expression and selector, so a mistake shows now
   and not on a page.

`extract.Check` does all four. The store does the same in `verify`, inside the
transaction that saves the job, against the types in the database. Everything that
saves a job goes through it, be it a person, an agent or a job file.
What is saved is the spec as it was given; it is resolved anew for each run, so a
change to something shared reaches the jobs that use it. For that reason a changed
type or shared selector is refused if a job that uses it could no longer run.

## One page, step by step

A run's first page, `https://news.example/`:

1. **Scheduler.** `load` admits the start URLs: each gets a fingerprint (a hash of
   its canonical form) and an entry in the bucket `scratchy_frontier`. `crawl` takes
   the next page and sends a `Fetch` as work. The message's id is the run, the page
   and the attempt, so NATS drops a copy sent twice in a short time.
2. **Downloader.** `fetch` runs the middlewares, and at their end `get`: robots.txt,
   the cache, then the site. It records an event, stores a good answer in the cache,
   and passes the page, compressed, to the spider that reads its content type. A
   redirect, an error or a type nobody reads goes straight back to the scheduler as
   an outcome.
3. **Spider.** `page` in `internal/spider` applies the rules. It sends each record to the
   pipeline first, and only then the outcome with the links. In that order a run
   cannot look finished while records are on their way.
4. **Scheduler.** `outcome` stores the new links before it marks the page as done.
   After a crash in between, the outcome comes again and finds the links known.
5. **Pipeline.** `check` drops a record without a required property, and gives the
   others a key: a hash of the run, the extractor and either its `unique` properties
   or the page and the record's place on it.
6. **Exporter.** It finds the item's type (`kinds.go`), which may have unique properties
   and so another key, and publishes the item. NATS takes it only if the run has none
   with that key, so a record that arrives twice is stored once.
7. When no page waits or is away, the scheduler reports the run as **drained**. The
   job service waits until the queues of the pipeline and exporter hold nothing of
   the run, and marks it completed. It, the exporter and the scheduler then clean
   up after it.

## The frontier

```mermaid
stateDiagram-v2
  [*] --> parked: too many domains at once
  [*] --> ready: first page of a host
  parked --> ready: another domain finished
  ready --> asleep: page sent, delay begins
  asleep --> ready: delay is over
  ready --> [*]: no page left
```

`internal/services/scheduler/service/frontier.go` holds one run in memory, and one goroutine
owns it, so it has no locks. The bucket has a copy of every entry for the next owner.

A run may have tens of thousands of hosts, so it never looks through them for the
next page. A host with waiting pages is in one of three heaps (`hosts.go`):

- **ready**: it may be asked now. Hosts take turns.
- **asleep**: ordered by when their delay is over.
- **parked**: its domain waits for one of the `concurrent_domains` to finish.

`place` moves a host after anything about it changed, and `next` takes the first of
the ready ones, both in logarithmic time. Within a host, pages are ordered by the
queue of the settings (`queue.go`).

`admit` is where a link is turned down: seen before, too deep, over `page_limit`, or
outside the domains.

## Reading a page

`internal/extract` compiles a spec into `Rules` once per run, and applies them to each
page (`page.go`):

1. The rules whose hosts, patterns and content types fit the page are found. If
   there are none, the page is skipped.
2. The page is parsed once: HTML with `x/net/html`, XML and feeds with `xmlquery`.
   JSON-LD and microdata are read when a selector first asks for them.
3. Links are made absolute and canonical. Those that some rule allows are followed.
4. Each extractor of the rules that fit runs once. With a `root` it makes a record
   of each match.

A property is read by `prop.read`: its selectors are tried from the highest
priority down, and the first that gives a usable value wins. A selector finds
values, narrows them with `then` blocks, and passes them through its transforms.
The prop's own transforms follow, and `typed` turns the text into a number, date or
bool. Text that cannot be one counts as not found, so the next selector is tried.

`records` blocks and selectors with a `field` make nested objects (`nested.go`) in the same way,
with a limit on how deep they go.

Regular expressions are Go's, which take time in proportion to the text whatever
the page holds. A panic in a parser becomes an error of that one page.

## Items and their types

An item type lists properties: name, type, whether it is required or unique, allowed values.
`internal/model/types.hcl` has the first ones; the database has the ones in use.

Before the exporter publishes an item it finds its type (`extract.Classify`): the one its
extractor declares, or that has the extractor's name, or else the one that most of its
properties fit. `Problems` then lists what is missing or wrong. The exporter reads the
types anew every ten seconds; a changed type counts for the items that come later.

Items never change. A review gives the right values for a page, and `review.go` in the
API service looks for selectors that find them there without spoiling what they find on
other pages. The job gets them, and `correction` a row with the prop before and after.

Types are used in two more ways: `ItemType.Schema` makes a JSON Schema for forms,
and `model.Draft` writes a job that looks for them.

`internal/standards` has the metadata standards: `schema.json`, made by `update-schema.sh`,
and `meta.txt`, kept by hand. `ItemType` turns a type of theirs into an item type, and
`For` in `extractors.go` writes the selectors for one. `find.go` searches them. All of it
is in the binary. When the store opens the database, `firstTypes` and `firstExtractors`
add what is not there yet. The author `type` in the `extractor` table marks those made from
a type, which are made again when it changes; one that somebody edited is left alone.

## Improving a job

`internal/tune` has what people and agents need to improve one. It changes nothing by
itself, and no AI model is involved:

| | |
|-|-|
| `Check` | Says what is wrong with a run, from its report and its latest items. |
| `Compare` | Applies two sets of rules to the same pages, and lists what is lost, found or different. |
| `Correct` | Finds selectors that give the values a reviewer entered. |

The API service calls them. It gets the pages from the cache, so a review works for as long as
`cache_ttl` keeps them. `Correct` takes a selector only if the job's other pages give what
they gave before.

The store writes one `correction` for each prop or field that a save changed, all with
the same time. `Revert` in `correction.go` puts back those of the latest save. It writes corrections
too, so a second revert undoes the first.

## Pages that need a browser

`render.go` in the downloader decides. `needsBrowser` looks for scripts beside next to no
text, or a note that JavaScript is needed. The rendered page has a cache key of its own, so
jobs that do not render share the plain one. If the browser ends up on another site, that is
reported as a redirect and the scheduler applies the job's domains. A page behind a
password from `http_auth` is not rendered, as the browser would need the password too.

In the webdriver service `service.go` keeps a pool of browsers, `browser.go` starts one
and waits until a page stops changing, for ten seconds at most, and `proxy.go` is its only
way to the network. `leash.go` ends a browser and deletes its folder when scratchy
is killed and cannot do so itself.

## Which pages go first

```mermaid
flowchart TB
  link([link]) --> own{"rule of the job<br/>with a chance?"}
  own -- yes --> c["its chance"]
  own -- no --> com["builtin.hcl:<br/>by the address"] --> c
  c --> q["queue: best first"] --> page([page read]) -- "items it gave" --> learn["chance of the rule moves"] --> q
```

Those with the best chance of an item. `chance.go` in the scheduler takes it from the first
rule that has one: of the job, or else of `builtin.hcl`, which goes by the address. The
spider reports how many whole records a page gave, and after 10, 20, 40 pages of a rule and
so on the queue is ordered by what was learned. When a run
is at its `page_limit`, a better link takes the place of the worst page still waiting. On
116 news sites, with 12 pages each, this doubled the articles found.

## Saving items

`internal/items` is all that knows the stream. `Add` publishes with the condition that
nothing matches the run and key yet, which NATS checks and stores in one step. `cid.go`
makes the id. `List` and `Follow` read forward through a consumer that lives as long as
they do. NATS cannot read backwards, so `Latest` halves its way to the number from which
on there are enough items.

## Limits on a run

The scheduler keeps `page_limit` and `depth_limit`, as it knows every page. `byte_limit`
is kept by the downloaders (`budget.go`), which add what they get to one number for
the run in the bucket `scratchy_spent`. Once that is at the limit they skip what is
left without asking the site.

## Topics

`internal/topics` has the tree and finds a topic by code or by name in any of twelve
languages. Jobs name them, to be found by. When it starts, the store adds those of
`topics.d`.

## Vectors

The embedder asks the store for rows without a vector, 64 at a time, turns their
text into vectors and stores them. It never holds up a crawl, and starts over by
itself when the model in the settings changes.

- A **URL pattern's** vector is made from its words, and a **topic's** from its name,
  those above it and its definition.
- A **site's** and a **type's** come from what is written about them and the average of
  their latest 50 items. They are made again when a run of the site or type ends.
- **Items** have none in store. `review --odd` makes those of the latest 500 when asked.

`nearest` in `internal/store/vector.go` compares with every row, in batches. That is
exact and needs no extension, but its time grows with the number of rows. The
built-in model compares words and not meaning; `embedding "name" { ... }` in the
settings chooses another.

## The database

```mermaid
erDiagram
  job }o--o{ domain : domains
  job }o--o{ pattern : patterns
  job }o--o{ selector : selectors
  job }o--o{ extractor : extractors
  job ||--o{ run : has
  domain ||--o{ url_pattern : has
  topic |o--o{ topic : "is above"
```

`internal/store` is the only package that uses GORM, and `internal/services/store` the only
service that uses `internal/store`. All tables are in `internal/store/tables.go`,
and `migrate.go` brings those of an older version up to date.

**Jobs**

| Table | One row is |
|-------|------------|
| `job` | A saved job: its spec, when it runs next, its topics |

**What jobs share**

| Table | One row is |
|-------|------------|
| `pattern`, `selector`, `extractor` | A named part that any job can use, one table for each kind. The extractors of the built-in types are here too |
| `patterns`, `selectors`, `extractors` | A job that uses such a part, so that a change to it reaches the job and one in use is not deleted |

**Runs and types**

| Table | One row is |
|-------|------------|
| `run` | One crawl of a job: its state, progress and report, each with the revision it had in NATS |
| `item_type` | A type such as `article`: its properties, which are required, and a vector to rank pages by |
| `correction` | A prop of an extractor, or a field of a job, before and after somebody changed it: the last ten for each. `revert` undoes the latest. One for the name of a built-in type or extractor says that it was deleted and is not to be added again |

**Sites**

| Table | One row is |
|-------|------------|
| `domain` | A site, with its vector and the numbers of its latest run |
| `domains` | A site of a job |
| `url_pattern` | A kind of URL on a site, such as `/news/*`: how many pages and items it gave, and its vector |
| `topic` | A topic under its parent: those of IPTC, and those of `topics.d` with codes that start with `own:`. With a vector |

The lines in the diagram are foreign keys, but for the topics. A link goes with either end. What is below a site goes when the
site does, and a site goes with its last job. The number of rows does not grow with what
is crawled, but for runs.

Runs live in NATS while they go on. The store service watches three buckets and
copies every change (`mirror`), with the bucket's revision, so an older copy never
replaces a newer one.

With SQLite only one instance in a cluster may run, the one with the file. `alone`
in `internal/services/store/service/owner.go` sees to that with a lease and a note of which
file the cluster uses.

## When something fails

| What | Then |
|------|------|
| A page answers 5xx or 429, or not at all | It is tried again, later each time, up to `retries` |
| A worker dies | Its message goes to another after 15 seconds |
| Handling a message fails | It is tried five times, then set aside in `SCRATCHY_DEAD`; see `scratchy dead` |
| Another service is away | The message is tried for about two hours, as it is not at fault |
| The scheduler of a run dies | Another gets the lease within about ten seconds, reads the frontier from its bucket, and sends out again what was away |
| A page is away for 15 minutes | It counts as lost and is tried again |
| Most pages of a run fail | The operator pauses the run |

Every message can therefore arrive twice. What handles one has to come to the same
result the second time: a stable id, a compare and swap, or a check of what is
already known.

## The API and the MCP server

`internal/services/api/service/api.go` has the routes in one table, from pattern to handler.
A handler returns a value or an error; the kind of the error (`model.KindNotFound`
and so on) decides the status.

The command line uses `internal/services/api/client`, and so does the MCP server in
`internal/mcpserver`. An agent can thus do nothing the API does not allow. There:

- `server.go` has the tools. What a tool takes and returns are Go structs, from
  which the schemas are made. A job can be given as text or as an object.
- `schema.go` makes the schema of a job.
- `context.go` has the instructions, resources, prompts, and the completion of
  their arguments.

## Changing it

**A new setting of a job:** add the field to `Settings` in `internal/model/spec.go` with
its `json` and `hcl` names, its default in `Normalize`, and a line in
[jobs.md](jobs.md).

**A new transform:** add a case to `compileTransform` in `internal/extract/transform.go`.

**A new service** of a program of your own: see [A service](extending.md#a-service). One
that comes with scratchy: make `internal/services/<name>/client` with its subjects and messages, and
`internal/services/<name>/service` with a `Run`. Add it to `services` in `internal/app/app.go` and
to `config.Services`. Metrics added to `env.Metrics` are collected without more.

**A new kind of middleware, storage or database:** see
[extending.md](extending.md).

Tests: `make check` runs all with the race detector. `internal/app` starts whole servers
against local sites and is the place to test what several services do together.
`SCRATCHY_TEST_ALL=1` and `SCRATCHY_TEST_ALL_JOBS=1` check every file in `jobs/`.
