# scratchy

[![Go version](https://img.shields.io/github/go-mod/go-version/rangertaha/scratchy)](go.mod)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

![Scratchy](docs/scratchy.jpeg)

A web crawler made of microservices that talk over NATS. You, or an AI agent,
submit a job written in HCL; scratchy crawls the sites and stores what it
extracts.

- **One binary.** Every service runs in one process with NATS and SQLite built
  in, or spread over many machines with a NATS cluster and PostgreSQL.
- **Made for agents.** An MCP server, over HTTP or stdio, lets an agent try a
  spec on one page, submit it and read the items.
- **Declarative.** Rules say which pages to read, selectors what to take from
  them. Without rules a job crawls its whole domain and keeps everything.
- **Polite.** It obeys robots.txt and crawl delays, limits requests to each
  host, and pauses a job that mostly fails.
- **Extensible.** Middlewares, as in Scrapy, run around scheduling, downloading,
  reading and storing pages.
- **Durable.** A crawl picks up where it was after a restart or a crash.

## Quick start

```sh
make build
./bin/scratchy serve &

./bin/scratchy submit --wait examples/books.hcl   # prints the job's id
./bin/scratchy items <job>
```

Or name what you want and where:

```sh
./bin/scratchy get -t recipe https://www.example.com/lasagne   # one page, no server needed
./bin/scratchy crawl -t article example.com                    # a site
```

`scratchy types` lists what there is, and any type of schema.org works too, as in
`-t schema:Hotel`.

## Jobs

The shortest job crawls a site and extracts everything on it:

```hcl
job "quotes" {
  start_urls = ["https://quotes.toscrape.com/"]
}
```

Rules and extractors narrow that down:

```hcl
job "books" {
  domains    = ["books.toscrape.com"]
  start_urls = ["https://books.toscrape.com/"]

  rule {
    allow = ["^/$", "/page-\\d+\\.html$"]
  }

  rule {
    allow     = ["^/catalogue/[^/]+_\\d+/index\\.html$"]
    follow    = false
    extractor = "book"
  }

  extractor "book" {
    prop "price" {
      type = "number"
      selector {
        kind  = "css"
        value = ".product_main .price_color"
      }
    }
  }
}
```

[docs/jobs.md](docs/jobs.md) describes everything a job can hold, and
[examples](examples) has more. `scratchy validate` checks a file, and
`scratchy try job.hcl <url>` shows what it finds on one page; neither needs a
server. `scratchy probe <url>` reads just the start of a page and tells what it is.

A job can be submitted in several ways:

| How | |
|-----|---|
| Command line | `scratchy submit job.hcl` |
| HTTP | `curl -H 'Content-Type: application/hcl' --data-binary @job.hcl localhost:7410/v1/jobs` |
| MCP | the `submit_job` tool |
| JSON | the same with `Content-Type: application/json` and the spec as `scratchy saved show` prints it |
| File | put it in `/etc/scratchy/jobs.d/` and run `systemctl reload scratchy` |

To run a job again and again, give it a `schedule` and save it:

```sh
scratchy saved import job.hcl
```

[jobs](jobs) holds some 21,000 jobs for news sites, by country, 4,000 of them about finance. None runs until
it is saved, and then only by hand or on its schedule.

Jobs live in the database. A file in `jobs.d` is imported there and queued once,
and again when its content changes. `scratchy saved edit <name>` changes a job in
place.

To crawl many domains, import them and give each a job:

```sh
scratchy domains import news domains.txt    # or .csv; the first column counts
scratchy domains crawl news
```

You or an AI agent can check a job, correct what it finds and undo a change, and jobs can
share patterns, selectors and extractors. [docs/running.md](docs/running.md#improving-a-job) says how.

[docs/running.md](docs/running.md#many-domains) says how to tune them one by one, or to
crawl a whole list as one job.

`scratchy stream --type article` prints new items as they come in. Jobs can also
[open pages in a browser](docs/deploy.md#the-browser) that are empty without JavaScript,
and be sorted by [IPTC topics](docs/types.md#topics). There are item types for most things found
online, and others can be made from [schema.org, Open Graph, Twitter Cards and
more](docs/types.md#metadata-standards).

## Agents

Point an MCP client at `http://127.0.0.1:7410/mcp`, or have it run
`scratchy mcp`. An agent finds there:

- **Tools** to make jobs (`draft_job`, `try_job`, `submit_job`), improve them
  (`check_job`, `compare_job`, `save_job`), read and review items
  (`get_items`, `get_item`, `review_item`), find sites and topics
  (`list_topics`, `find_sites`), and manage the server
  (`list_services`, `get_metrics`, `nats_status`). Each has a schema for what it
  takes and returns. A job can be given in HCL or as an object.
- **Resources** to read for context: [these guides](docs/README.md), the schema of a
  job, the item types, any saved job (`scratchy://jobs/{name}`) and site
  (`scratchy://sites/{name}`).
- **Prompts** to start it on a task: `create_job`, `fix_job`, `improve_job`, `review_items`,
  `diagnose_run`, `tune_performance` and `define_item_type`.

## Building on it

A Go program can import `github.com/rangertaha/scratchy` and add services, middlewares,
storage and databases of its own. A service can also run elsewhere, in any language, and
join over NATS. [docs/extending.md](docs/extending.md)
has examples.

## Managing NATS

`scratchy watch <job>` follows a crawl live. `scratchy nats` manages the server
the way the `nats` tool does:

```sh
scratchy nats info
scratchy nats stream ls
scratchy nats stream view SCRATCHY_DEAD --last 5
scratchy nats consumer ls SCRATCHY_WORK
scratchy nats kv get scratchy_stats <job>
scratchy nats sub 'scratchy.event.>'
```

What deletes or changes data needs `--force`. `--nats` and `--nats-token`, or
`SCRATCHY_NATS` and `SCRATCHY_NATS_TOKEN`, point it at another server. The `nats`
tool itself works too, on `nats://127.0.0.1:7411`.

## Install

```sh
make build
sudo make install
sudo systemctl enable --now scratchy
```

| What | Where |
|------|-------|
| Settings | `/etc/scratchy/scratchy.hcl` |
| Secrets | `/etc/scratchy/scratchy.env` |
| Jobs | `/etc/scratchy/jobs.d/*.hcl` |
| Item types | `/etc/scratchy/types.d/*.hcl` |
| Topics besides those of IPTC | `/etc/scratchy/topics.d/*.hcl` |
| Data | `/var/lib/scratchy` |

Run by a user, scratchy reads `~/.config/scratchy` first and keeps its data in
`~/.local/share/scratchy`.

The API listens on `127.0.0.1:7410`. It refuses to listen anywhere else without
a token. Prometheus finds [the metrics](docs/deploy.md#metrics) of all services at `/metrics`.

### Containers and Kubernetes

```sh
make image
docker run -d -p 7410:7410 -v scratchy:/var/lib/scratchy -e SCRATCHY_TOKEN=... scratchy:<version>

helm install scratchy charts/scratchy --set image.repository=registry.example.com/scratchy
```

[docs/deploy.md](docs/deploy.md) says how to run several, with PostgreSQL and a browser.

## Architecture

```mermaid
flowchart TB
  you([you or an AI agent]) -- job --> api --> job --> scheduler
  scheduler -- page to fetch --> downloader -- page --> spiders
  spiders -- links --> scheduler
  spiders -- records --> pipeline --> exporter --> items[["items"]]
  downloader <--> web((sites))
```

Each box is a service of its own that talks to the others over NATS.
[docs/architecture.md](docs/architecture.md) explains them.

## Documentation

| Page | About |
|------|-------|
| [jobs.md](docs/jobs.md) | Writing a job: rules, extractors, selectors, settings |
| [types.md](docs/types.md) | Item types, metadata standards, topics |
| [running.md](docs/running.md) | Trying, running, checking and improving jobs |
| [deploy.md](docs/deploy.md) | One server, several, containers and Kubernetes, metrics |
| [extending.md](docs/extending.md) | Services, middlewares and backends of your own |
| [architecture.md](docs/architecture.md) | The services, and what is kept where |
| [implementation.md](docs/implementation.md) | A walk through the code |

## Development

```sh
make check   # format, vet, staticcheck and the tests
```

## License

The topics in `internal/topics/iptc.json` are the IPTC Media Topics, by the International
Press Telecommunications Council, under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

`internal/standards/schema.json` is made from the vocabulary of [schema.org](https://schema.org),
under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/); see the NOTICE
beside it.

Copyright (C) 2026 Rangertaha

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

You should have received a copy of the GNU General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.
