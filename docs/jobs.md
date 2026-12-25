# Job files

Jobs live in the database. A job file is a way to write one down: importing or
submitting it saves the job, and `scratchy saved show --hcl` gives it back. The
JSON that `scratchy saved show` prints under `spec` can be used instead of HCL.

A file holds one `job` block; its label is the job's name.

| Field | |
|-------|---|
| `start_urls` | Where to begin. |
| `domains` | The hosts to stay on, each with its subdomains. The start URLs' hosts are added. |
| `domain_lists` | Imported lists to crawl as well, each domain from `https://<domain>/`. |
| `rule` | Which pages to read. |
| `extractor` | What to take from them. |
| `settings` | Limits and politeness. |
| `title`, `description`, `lang`, `topics` | What the site is, to find the job by. |
| `place` | `country`, `city` and `wikidata` of the site. |
| `schedule` | When a saved job runs: cron in UTC (`"0 6 * * *"`) or `"@every 6h"`. |
| `priority` | Of jobs that are due, higher ones start first. |
| `enabled` | `false` keeps the job from running at all, and `true` enables it. Without it a saved job stays as it is. |

Backslashes are doubled in HCL strings, so the pattern `\d` is written `"\\d"`,
and a literal `${` is written `$${`.

## Rules

A rule applies to a page when all it says is true:

| Field | |
|-------|---|
| `allow` | Regular expressions; one must match the URL's path and query. Empty: all do. |
| `deny` | Regular expressions; none may match. |
| `hosts` | Only on these hosts. Empty: every domain. |
| `content_types` | `html`, `xml`, or a type such as `application/rss+xml` or `application/*`. Empty: any. |

and says what happens then:

| Field | |
|-------|---|
| `follow` | Queue the page's links. `true` unless set. |
| `extractor` | Take records with this extractor. |
| `id` | A name for error messages. |
| `status` | `active` unless set. A `proposed` or `rejected` rule is kept but not used. |
| `origin`, `reason` | `learned`, and what was changed, once the [analyzer](#learning) has changed the rule. |

Every rule that applies is used. A link is queued only if some rule could apply
to it. Links marked `nofollow`, and links to images, archives, documents and
other files no spider reads, are not followed.

Without rules every page of the domains is crawled, by each extractor the job
defines. Without those either, the built-in `page` extractor takes everything:
title, description, language, text, headings, metadata, images, links, JSON-LD
and microdata; of a feed or sitemap, its entries. A rule can name it too:
`extractor = "page"`.

## Extractors

```hcl
extractor "article" {
  unique = ["url"]

  root {
    many = true
    selector {
      kind  = "css"
      value = "article.card"
    }
  }

  prop "title" {
    required = true
    selector {
      kind     = "jsonld"
      value    = "$.headline"
      priority = 2
    }
    selector {
      kind  = "css"
      value = "h2"
    }
  }
}
```

- `root` says where the records are. With `many` each match is a record,
  otherwise the first alone; without a root the page is one record.
- `unique` names the props that tell records apart. Records that agree on them
  are stored once in a job.
- A `prop` has a `type`: `string` (the default), `number`, `bool`, `date`, or
  `list(...)` of one. `required` drops a record without it. `page = true` reads
  it from the whole page rather than the root.

A prop's selectors are tried from the highest `priority` down, and the first
that yields a value of the prop's type is used.

| `kind` | `value` |
|--------|---------|
| `css` | A CSS selector. HTML only. |
| `xpath` | An XPath expression, for HTML and XML. |
| `attr` | `selector@attribute`, or the attribute's name alone inside `then` or a root. |
| `regex` | A regular expression on the text. With groups, each group is a value. |
| `jsonld`, `microdata` | A JSONPath over the page's items, as one list. |

`then` blocks narrow a match with another selector, and `transform` blocks
change its text:

| Transform | |
|-----------|---|
| `trim`, `lower`, `upper`, `strip_html` | |
| `absolute_url` | Resolve a link against the page. |
| `replace` | `pattern`, `with` (`$1` is a group). |
| `split`, `join` | `on`; `with`. |
| `number` | `decimal`, `thousands`, for numbers such as `1.234,50`. |
| `bool` | `yes`, `on` and `1` are true. |
| `date` | `format` (`%d/%m/%Y`), `timezone`. Without a format, common unambiguous ones are read. |

### Built-in extractors

`article` (url, type, title, description, body, published, modified, authors,
image) and `person` need no definition: `extractor = "article"` in a rule is
enough. `extends` starts from one and changes it. A prop's own selectors are
tried before the built-in ones:

```hcl
extractor "article" {
  extends = "article"

  prop "type" {
    required = true # keep only pages that say they are articles
  }

  prop "title" {
    selector {
      kind  = "css"
      value = "h1.headline"
    }
  }
}
```

## Settings

| Setting | Default | |
|---------|---------|---|
| `page_limit` | 0 | Most pages; 0 is no limit. A page and those that redirect to it count as one. |
| `depth_limit` | 0 | Most links from a start URL, which is at depth 0. `1` crawls the start URLs and the pages they link to; 0 is no limit. A job's report counts its pages by depth. |
| `concurrency` | 8 | Pages in progress at once. |
| `per_host` | 2 | Of those, on one host. |
| `concurrent_domains` | 0 | Domains in progress at once, for a job with many. Another starts when one has no pages left; 0 is no limit. |
| `delay` | `"0s"` | Between two pages of a host. A longer `Crawl-delay` in robots.txt wins. It varies from half to one and a half times this. |
| `retries` | 2 | After a timeout, a 408, a 429 or a 5xx. |
| `obey_robots` | true | |
| `cache_ttl` | `"1h"` | Serve pages fetched this recently, by any job, from the cache. `"0s"` turns it off. |
| `learn` | the server's | Whether the [analyzer](#learning) may improve the rules. |
| `export_file` | false | Write the records to `exports/<job>.jsonl` in the file store. |

The scheduler keeps every URL of a running job in memory. Set a `page_limit`
for sites that never end, such as calendars.

## Saved jobs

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

To improve a job's rules, look at how its runs went and change it:

```sh
scratchy saved show bbc.com   # the spec and the reports of the last five runs
scratchy saved edit bbc.com   # opens it in $EDITOR
```

An AI agent does the same with `get_saved_job`, `try_job` and `save_job`. Each
change is a new revision. If someone else saved the job in the meantime, the save
is refused rather than undoing their work.

## Learning

After a run the analyzer looks for ways to improve the job's rules:

- **URLs to leave out.** At least five pages of one shape, such as `/tag/...`,
  gave no item, and every item can be reached without them: their pattern goes
  into `deny`.
- **URLs to take in.** A rule's extractor finds whole records on pages its `allow`
  leaves out: their pattern goes into `allow`.
- **Selectors.** A prop is missing on more than a fifth of the items. The analyzer
  looks where the value stands on pages that have it, and adds a selector that
  finds it on the others too. It comes after the existing ones, so it only fills
  gaps.

Each change is first tried on up to 48 pages of the run. It is dropped if any
record found before would be lost or have another value. What is left is saved as a new
revision by `analyzer`, for the next run; the report lists it under `learned`.
No AI model is involved. Runs with fewer than five items teach nothing, nor do
jobs that take everything.

```sh
scratchy saved show bbc.com     # revisions, and what each run taught
scratchy saved revert bbc.com   # undo the last change
```

Undoing what the analyzer did also sets `learn = false`, or it would do the same
again. `analyzer { learn = false }` in `scratchy.hcl` turns it off for all jobs
that do not say `learn = true`.

## Sharing patterns and selectors

Jobs can share sets of URL patterns, and extractors with their selectors. A job
can use any number of them, and any number of jobs can use each:

```hcl
patterns "profile" {
  match = ["^/(author|authors|staff)/[^/]+/?$"]
}

extractor "story" {
  extends = "article"

  prop "section" {
    selector {
      kind  = "css"
      value = "nav .current"
    }
  }
}
```

`scratchy shared import shared.hcl` saves them in the database. A rule names a
pattern set with an `@`, among other patterns if need be, and an extractor by its
name:

```hcl
rule {
  deny      = ["@profile", "^/live/"]
  extractor = "story"
}
```

A job can also build on a shared extractor with `extends`. A change to something
shared reaches every job that uses it at its next run. `scratchy shared list`
shows how many jobs that is, and what is in use cannot be deleted. `validate` and
`try` on the command line work without a server, so they know nothing shared; the MCP tool
`try_job` does.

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

## Failed and disabled jobs

After a failed run the next one waits longer, up to a day. Ten failures in a row
disable the job.

A disabled job does not run on its schedule, by hand, when submitted or from
`jobs.d`, until it is enabled: with `scratchy saved enable <name>`, or by saving
or submitting it with `enabled = true`. A run under way when its job is disabled
goes on; `scratchy cancel` stops it.
