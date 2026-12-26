# Running and improving jobs

Try a job, run it, see what is wrong, fix it, and run it again.

```mermaid
flowchart TB
  probe["probe<br/>what is this page?"] --> write["types job<br/>write a job"] --> try["try<br/>on one page"]
  try -- wrong values --> write
  try --> run["submit, saved run"] --> check["saved check<br/>what is wrong?"]
  check -- findings --> fix["saved edit, review set"] --> compare["saved compare<br/>what would change?"] --> run
  check -- ok --> schedule(["schedule it,<br/>follow its items"])
```

| To | Command | MCP tool |
|----|---------|----------|
| Look at a page | `scratchy probe URL` | `probe_url` |
| Crawl without a job file | `scratchy crawl -t article SITE` | |
| Write a job | `scratchy types job article --url URL` | `draft_job` |
| Try it on a page | `scratchy try FILE` | `try_job` |
| Run it | `scratchy submit FILE` | `submit_job` |
| Find out what is wrong | `scratchy saved check JOB` | `check_job` |
| Compare new rules with the old | `scratchy saved compare JOB FILE` | `compare_job` |
| Give the right values of a page | `scratchy review set` | `review_item` |
| Undo the last change | `scratchy saved revert JOB` | `revert_saved_job` |
| Follow the items | `scratchy stream --job JOB` | `get_items` |

## Without a job file

A type and an address are enough:

```sh
scratchy get -t recipe https://www.example.com/lasagne   # that page only
scratchy crawl -t article example.com                    # the site, 100 pages of it
scratchy crawl -t product -t review --pages 1000 --save shop shop.example
```

`crawl` prints the items as they are found, one JSON object to a line, and what it is
doing on standard error. Ctrl-C leaves the job running, and `--detach` does so at once.
`--save` keeps it as a saved job that can be changed and scheduled.
`--depth` says how many links to follow, `--bytes 500MB` how much to download, `--data` leaves out all but the values. `get`
works without a server too, with the types that come with scratchy.

To see what a page is before writing a job for its site, read only the start of it:

```sh
scratchy probe news.example
scratchy probe --bytes 16KB https://news.example/feed/
```

It tells the status, where redirects lead, the type, size, title and language, the feeds that
the page announces, and how many entries a feed or sitemap has as far as it was read. The
API has it at `/v1/probe?url=`, and AI agents as `probe_url`.

## Saved jobs

```mermaid
stateDiagram-v2
  [*] --> running: by hand or on schedule
  running --> paused: pause, or most pages fail
  paused --> running: resume
  running --> completed: no page left
  running --> failed: no page could be crawled
  running --> cancelled: cancel
  paused --> cancelled: cancel
  completed --> [*]
  failed --> [*]
  cancelled --> [*]
```

These are the states of a run.

A saved job is kept in the database under its name and can run many times, by
hand or on its `schedule`. Submitting a job saves it too, over one of the same
name.

```sh
scratchy saved import jobs/fr         # a file, or every .hcl under a directory
scratchy saved list --country FR
scratchy saved run bbc.com
scratchy saved run --all --country FR # queue every enabled one; a few run at once
```

The scheduler starts a job when its cron time comes, as long as fewer than
`concurrent_jobs` (100, in `scratchy.hcl`) are under way. The rest wait their turn.

`jobs/dev` has small jobs to develop with:
`articles` and `profiles` (ProPublica's stories and journalists), `comments`, `assets` (companies,
metals and coins by market value), `rates` (the euro's reference rates) and `yields`
(US Treasury bonds). `scratchy try jobs/dev/assets.hcl` needs no server.

To improve a job's rules, look at how its runs went and change it:

```sh
scratchy saved show bbc.com   # the spec and the reports of the last five runs
scratchy saved edit bbc.com   # opens it in $EDITOR
```

An AI agent does the same with `get_saved_job`, `try_job` and `save_job`. Each
job has a number that goes up when it is saved. If someone else saved it in the
meantime, the save is refused rather than undoing their work.

### Failed and disabled jobs

After a failed run the next one waits longer, up to a day. Ten failures in a row
disable the job.

A disabled job does not run on its schedule, by hand, when submitted or from
`jobs.d`, until it is enabled: with `scratchy saved enable <name>`, or by saving
or submitting it with `enabled = true`. A run under way when its job is disabled
goes on; `scratchy cancel` stops it.

## Checking a job

```sh
scratchy saved check news --run
```

runs a job and says what is wrong with it: pages the site refused, extractors that
found nothing, properties that are missing or wrong or hardly ever there, items that all
say the same, and kinds of page that gave nothing. Each comes with example pages and what to do. The
exit code is 1 while the job does not work.

An AI agent gets the same from the tool `check_job`, and fixes the job in a loop:
`check_job`, `compare_job`, `save_job`, and `check_job` again until `ok`. The prompt
`fix_job` starts it. `GET /v1/saved/news/check` is for other programs.

## Improving a job

```mermaid
flowchart TB
  who([a person or an AI agent])
  who -- "changes the job" --> cmp["compare<br/>old and new rules on the pages in the cache"] --> save
  who -- "gives the right values of a page" --> find["finds selectors that give them<br/>and spoil no other page"] --> save
  save["job is saved"] --> corr[("correction<br/>before and after,<br/>the last ten of each prop")]
  save --> next(["the next run uses it"])
  corr -- revert --> save
```

Rules change only when a person or an AI agent changes them. There are two ways.

**Change the job.** Look at what its pages gave, try other rules, and save them:

```sh
scratchy saved evidence bbc.com           # what kinds of URL were good for, the latest items
scratchy saved compare bbc.com new.hcl    # what would be lost, found or different
scratchy saved edit bbc.com
```

`compare` applies the new rules to the job's pages in the cache, so nothing is
downloaded. The MCP tools are `get_job_evidence`, `compare_job` and `save_job`.

**Correct an item.** Give the right values of a page, with `scratchy review set` or the MCP
tool `review_item`; `scratchy review` lists items to check. Scratchy looks for
selectors that find them there without spoiling what they find on the job's other
pages, and puts them in the job's extractor. The item itself stays as it is; the
next run finds the right values.

Either way, what a prop had before and after is kept as a correction, the last ten for each.
There are no older versions of a whole job.

```sh
scratchy saved show bbc.com     # the job, its corrections and its last runs
scratchy saved revert bbc.com   # undo the last change, or the last revert
```

## Following items

```sh
scratchy stream                                # every new item, of all jobs
scratchy stream --job reuters --job bbc --type article
scratchy stream --type price --all             # those there are, and then new ones
scratchy stream --job reuters --stop --data    # those there are, and no more
```

It prints one JSON object on each line and connects again by itself when the server
restarts. Each has a `seq`; `--after <seq>` goes on from there. Over HTTP it is
`GET /v1/items/stream?job=reuters&type=article`.

## How sites are doing

Each site has the numbers of its latest run: pages, bytes, response times, answers by kind of
status, throttling, failed and skipped pages, and items kept and rejected. There is no
history of them.

```sh
scratchy sites metrics                    # the busiest in their latest run
scratchy sites metrics --sort errors      # or by bytes, items, throttled, slow
scratchy sites metrics example.com
```

Agents have `site_metrics`, and other programs `GET /v1/site-metrics?sort=slow`; `GET /v1/sites/<site>`
has those of one site. A running job writes its numbers every 30 seconds, in place of
those of the run before.

## Many domains

As a rule each domain has a job of its own, so that its rules can be tuned:

```sh
scratchy domains import news domains.txt
scratchy domains crawl news pattern.hcl
```

This gives every domain in the list a job named after it, made after
`pattern.hcl`, a job file without `domains` and `start_urls`, and queues them all.
Without a pattern each is crawled whole. A domain that has a job already keeps it
and its rules, unless `--replace` is given. A `schedule` in the pattern applies to
each.

A job can also cover many domains with the same rules. Name them in `domains`, or
a list in `domain_lists`:

```hcl
job "news" {
  domain_lists = ["news"]

  settings {
    concurrency        = 64
    concurrent_domains = 32
  }
}
```
