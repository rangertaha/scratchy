# scratchy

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
server.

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

[jobs](jobs) holds some 17,000 jobs for news sites, by country. None runs until
it is saved, and then only by hand or on its schedule.

Jobs live in the database. A file in `jobs.d` is imported there and queued once,
and again when its content changes. `scratchy saved edit <name>` changes a job in
place.

To crawl many domains, import them and give each a job:

```sh
scratchy domains import news domains.txt    # or .csv; the first column counts
scratchy domains crawl news
```

Jobs improve their own rules from run to run, and can share patterns and
extractors. [docs/jobs.md](docs/jobs.md#learning) says how.

[docs/jobs.md](docs/jobs.md#many-domains) says how to tune them one by one, or to
crawl a whole list as one job.

## Agents

Point an MCP client at `http://127.0.0.1:7410/mcp`, or have it run
`scratchy mcp`. The tools are `try_job`, `submit_job`, `get_job`, `list_jobs`,
`control_job`, `get_items`, `import_domains`, `crawl_domains`,
`list_domain_lists`, `get_saved_job`, `revert_saved_job`, `list_shared`, `save_shared`,
`list_services`, `save_job`, `list_saved_jobs`, `run_saved_job`, `get_metrics`,
`nats_status`, `nats_stream`, `nats_kv`, `nats_kv_delete` and `nats_purge`.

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
| Data | `/var/lib/scratchy` |

Run by a user, scratchy reads `~/.config/scratchy` first and keeps its data in
`~/.local/share/scratchy`.

The API listens on `127.0.0.1:7410`. It refuses to listen anywhere else without
a token.

## Architecture

![Architecture](docs/crawler.svg)

[docs/architecture.md](docs/architecture.md) explains the services, how
instances share work, how to run more than one server, and how to add a
storage backend, a database or a downloader.

## Development

```sh
make check   # format, vet, staticcheck and the tests
```

## License

Copyright (C) 2026 Rangertaha

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

You should have received a copy of the GNU General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.
