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
| `extractors` | The same with several, as in `["article", "person"]`. |
| `id` | A name for error messages. |
| `chance` | How likely one of its pages is to hold an item, from 0 to 1. See below. |
| `status` | `active` unless set. A `proposed` or `rejected` rule is kept but not used. |

Every rule that applies is used, and every extractor they name runs, once each. So
one page can give an article and its author, say, as separate items. A link is queued only if some rule could apply
to it. Links marked `nofollow`, and links to images, archives, documents and
other files no spider reads, are not followed.

The pages with the best `chance` are crawled first, which matters when a job has a
`page_limit`:

```hcl
rule {
  id        = "stories"
  allow     = ["^/story/"]
  extractor = "article"
  chance    = 0.9
}

rule {
  id     = "sections"
  allow  = ["^/(tag|people)/"]
  chance = 0.1
}
```

It is only what a run starts from. After ten pages of a rule what they gave counts as much
as the number does, and more from then on. `scratchy check` says when another number
would fit better. A rule with an `allow` goes before one for all pages. Where no rule has
a chance the address decides: a title of four words, a long number or a date is 0.9, a
menu, tag or page about the site 0.1, and the rest 0.5. These are rules too, in
`internal/model/builtin.hcl`.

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
  are stored once in a run, the first of them. Without it the item type decides, if the
  extractor names one: a type marks such props with `unique = true`. An item that lacks
  one of those is told apart by its page and its place there.
- A `prop` has a `type`: `string` (the default), `number`, `bool`, `date`,
  `object`, `dict`, or `list(...)` of one; see [nested data](#nested-data). `required` drops a record without it. `page = true` reads
  it from the whole page rather than the root.

- A prop's own `transform` blocks run on its text whichever selector found it, after
  those of the selector.

The first selector that yields a value of the prop's type is used. Give each a `chance`
from 0 to 1, of how likely it is to be right, and the best is tried first; one without
has 0.5. `priority` comes before it: higher ones are tried first whatever their chance.
`scratchy check` says when a selector of the job is right less or more often than that,
by what the others find on the same pages.

```hcl
prop "title" {
  selector {
    kind   = "css"
    value  = "h1.headline"
    chance = 0.9
  }
  selector {
    kind   = "css"
    value  = "title"
    chance = 0.2
  }
}
```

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
| `unescape` | Decode entities that a site escaped twice, as in `Tom &amp;amp; Jerry`. |
| `sanitize` | Decode entities and drop tags, invisible characters and extra space. |
| `absolute_url` | Resolve a link against the page. |
| `clean_url` | The same without the fragment and tracking parameters such as `utm_source`. |
| `anchor` | The address of a place on the page, from the `id` of an element or a `#` link. |
| `replace` | `pattern`, `with` (`$1` is a group). |
| `split`, `join` | `on`; `with`. |
| `first`, `last` | One of the values. |
| `truncate` | `chars`, the most to keep. |
| `default` | `value`, when nothing was found. Make another prop `required`, or every page gives a record. |
| `number` | `decimal`, `thousands`, for numbers such as `1.234,50`. |
| `bool` | `yes`, `on` and `1` are true. |
| `date` | `format` (`%d/%m/%Y`), `timezone`. Without a format, common unambiguous ones are read, with the names of the months in some twenty languages. Years of the Iranian and Thai calendars are converted when a time of day follows. |

### Item types

`item_type` says what an extractor's items are. The types are in the database, and
`scratchy types` shows them.
A selector then names the property it fills, and the type says whether that is a
text, a number, a date or a list:

```hcl
extractor "quote" {
  item_type = "asset"
  unique    = ["symbol"]

  selector {
    prop  = "symbol"
    kind  = "css"
    value = ".ticker"
  }
  selector {
    prop  = "price"
    kind  = "css"
    value = ".price"
  }
}
```

Every job is checked against the types in the database before it is saved, whoever
saves it. A name that the type does not have is an error, and so is an extractor without a
selector for a property that the type requires. Records in which that property is
not found are dropped, so there is no need for `required` here. A `prop` block is
for what a property needs beyond its selectors, such as a `transform` for all of
them.

Files in `/etc/scratchy/types.d` are read when scratchy starts and on
`systemctl reload scratchy`, before the jobs in `jobs.d`. As with jobs, the database
has the last word: a file is read again only when it has changed. `types_dir` in the
settings names another folder.

#### Without a job file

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

A job can be written from types, for a person or an AI agent to start from:

```sh
scratchy types job article profile --url https://news.example/ > news.hcl
scratchy try news.hcl
```

It has an extractor for each type and a comment that lists the properties. The selectors
are not in it, as they are the same for every site: each type has one shared extractor
of its name, which looks for the properties where its standard or common practice has
them. The job's `extends` it, and holds only what the site does in its own way:

```hcl
extractor "recipe" {
  item_type = "recipe"
  extends   = "recipe"

  selector {
    prop  = "yield"
    kind  = "css"
    value = ".servings"
  }
}
```

The shared extractors come with scratchy and are in the database from the start. One
is made for each type you add too, and follows the type until you change it with
`scratchy shared import`. That then holds for all jobs. In a rule `extractor = "recipe"`
does without a block, and so does `"schema:Hotel"` for any type of a standard.
 `--json` writes JSON. Agents have the tool
`draft_job`, and other programs `GET /v1/draft?type=article&url=...`.

A type cannot be deleted, or lose a property, while the extractor of a saved job
names it. Neither can a type or shared selectors change in a way that a job which
uses them could not run with. `validate` and `try` work without a server and know only
the types that come with scratchy.

#### Types that come with scratchy

There are 38 to start with: `article`, `profile`, `asset` and `price`, and, by what
they are about,

| | |
| --- | --- |
| Business | `organization`, `product`, `service`, `review`, `job_posting`, `property`, `vehicle` |
| Places and time | `place`, `event`, `match`, `trip` |
| Media | `video`, `image`, `podcast_episode`, `song`, `album`, `book`, `movie`, `tv_series` |
| Knowledge | `paper`, `report`, `dataset`, `course`, `law`, `statement`, `term`, `how_to`, `recipe` |
| Talk | `question`, `discussion`, `comment` |
| Software | `software`, `repository` |
| Anything else | `page` |

All but the first four are `declared`: an item is one only when its extractor says
so with `item_type` or by its name, as many of them have much the same properties.

#### Metadata standards

Most pages say what they are about in a standard way, for search engines and social
networks. The database has the types and properties of these:

| Standard | Where in a page |
| --- | --- |
| `schema`: schema.org, 922 types | JSON-LD and microdata |
| `opengraph`, `twitter`, `facebook` | `<meta>` tags for sharing |
| `dublincore`, `scholar` | `<meta>` tags of libraries and journals |
| `html`, `news` | other `<meta>` tags, those of news tools too |
| `microformats` | names of classes |

```sh
scratchy standards                          # list them
scratchy standards --search cookTime        # types with such a property
scratchy standards schema:Recipe            # its properties
scratchy types from schema:Hotel            # as an item type, to edit
scratchy types from schema:Hotel --save     # or saved as it is
scratchy crawl -t schema:Hotel example.com  # or used without saving it
```

A type made from a standard knows it by `standard`, and each
prop has its names in `keys`. Its shared
extractor then looks just where the standard keeps each property, and finds the kinds
below the type too: `event` also takes a `MusicEvent`. Your own types
can say the same:

```hcl
type "hotel" {
  standard = "schema:Hotel"
  declared = true
  prop "name" {
    keys     = ["name"]
    required = true
    unique   = true # with the city: a run stores a hotel once
  }
  prop "city" {
    keys   = ["address.addressLocality"] # of the address within
    unique = true
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
}
```

A property can have a name in any number of standards, the best first. One in the type's
own standard is as it is there, with dots to what is within. Those of others are known by
their prefix, as `og:title`, `article:author`, `citation_doi` and `DC.creator`, or have
the standard before them: `html:description`, `schema:Product.brand.name`,
`microformats:h-recipe.p-name`. The first with a value is taken.

Rather than take the first, `merge = true` on a property reads all of them and makes
one value. Each counts 0.8 times as much as the one before it, and
times twice the `chance` of its selector, or its `weight` where a job sets one. The value
with the most behind it wins; "Lamp | The Shop" counts half for "Lamp" as well, texts
are the same when their words are, and dates when their day is. A list gets what any
of them found, each thing once. It takes a little longer, and helps where sites are
often wrong in one place but not in all:

```hcl
prop "title" {
  keys     = ["name", "og:title", "twitter:title"]
  required = true
  merge    = true
}
```

Almost every page has a title and an image for sharing. When a type requires only one
property, give that no such key, or every page will be an item of the type.

### Nested data

A prop can hold records with props of their own, found within the record it is in.
With `recurse` each of them also holds those of its kind that lie within it, as the
replies to a comment:

```hcl
prop "comments" {
  type = "list(object)"

  records {
    recurse = "replies"

    root {
      selector {
        kind  = "css"
        value = ".comment"
      }
    }

    prop "author" {
      required = true
      selector {
        kind  = "css"
        value = ".name"
      }
    }
  }
}
```

```json
{"comments": [{"author": "Ann", "replies": [{"author": "Bo"}]}, {"author": "Cy"}]}
```

The type is `list(object)` for all of them or `object` for the first. A record
without a `required` prop is left out. Records can hold records in turn, 16 deep,
and a page 10,000 in all.

For a few keys, selectors with a `field` are shorter. Those without one find the
things to read the fields from, here the rows of a table:

```hcl
prop "specs" {
  type = "list(object)"
  selector {
    kind  = "css"
    value = "table.specs tr"
  }
  selector {
    field = "name"
    kind  = "css"
    value = "th"
  }
  selector {
    field = "value"
    kind  = "css"
    value = "td"
  }
}
```

Without such a selector the first name goes with the first value, and so on. The
values of fields are text, or whatever JSON-LD has there.

`object` also takes a whole JSON-LD or microdata object, and `dict` one whose values
are all made text. Both take the named groups of a `regex`, as in
`(?P<city>\w+), (?P<country>\w+)`.

### Built-in extractors

These need no definition; `extractor = "article"` in a rule is enough:

| Extractor | Props |
|-----------|-------|
| `article` | url, type, title, description, body, published, modified, authors, image, language, section, topics. From JSON-LD, microdata and meta tags. The front page of a site is not one. |
| `person` | url, name, description, job_title, affiliation, image, same_as, published, modified. |
| `comment` | body, author, published, votes, parent, url. An item for each comment on a page, or in the feed of comments that WordPress has at `/comments/feed/`. |
| `metadata` | url, type, title, description, image, site_name, language, authors, published, modified, section, tags. For pages of any kind: each from the first of the Open Graph, Twitter, standard and other tags that has it. |
| `opengraph` | url, type, title, description, site_name, locale, images, image_alt, video, audio, published, modified, authors, section, tags, price, currency, availability. |
| `twitter` | card, site, creator, url, title, description, image, image_alt, player. |
| `facebook` | app_id, admins, pages, publisher. |
| `google` | title, description, image, published, modified, keywords, robots, site_verification. |
| `page` | Everything there is on the page. |

`extends` starts from one and changes it. A prop's own selectors are tried before
the built-in ones, so a site needs only those for what its tags lack or get wrong.
One can point at the exact place, take part of the text with a regular expression,
and clean that up:

```hcl
extractor "story" {
  extends = "metadata"

  prop "published" {
    selector {
      kind  = "css"
      value = "div.byline"
      then {
        kind  = "regex"
        value = "Published: (\\d+/\\d+/\\d+)"
      }
      transform "date" {
        format   = "%d/%m/%Y"
        timezone = "Europe/Paris"
      }
    }
  }
}
```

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
| `page_limit` | 0 | Most pages; 0 is no limit. A page and those that redirect to it count as one. When several rules take items, each has a share of the pages, so many articles leave room for their authors. Pages whose address looks like that of a story or a thing go before menus, tags and pages about the site. |
| `depth_limit` | 0 | Most links from a start URL, which is at depth 0. `1` crawls the start URLs and the pages they link to; 0 is no limit. A job's report counts its pages by depth. |
| `concurrency` | 8 | Pages in progress at once. |
| `per_host` | 2 | Of those, on one host. |
| `concurrent_domains` | 0 | Domains in progress at once, for a job with many. Another starts when one has no pages left; 0 is no limit. |
| `delay` | `"0s"` | Between two pages of a host. A longer `Crawl-delay` in robots.txt wins. It varies from half to one and a half times this. |
| `retries` | 2 | After a timeout, a 408, a 429 or a 5xx. |
| `obey_robots` | true | |
| `byte_limit` | none | Stop downloading after this much in one run, such as `"500MB"` or `"2GiB"`. Pages from the cache do not count. |
| `page_size` | none | Read at most this much of a web page, such as `"256KB"`, and then hang up. What counts is mostly in the head, so this saves traffic on sites with heavy pages; text and links after it are lost. Feeds and sitemaps are read whole. |
| `feeds` | false | Follow the RSS and Atom feeds that the start pages announce, and their links, without a rule for them. At most five, of the job's domains. |
| `cache_ttl` | `"1h"` | Serve pages fetched this recently, by any job, from the cache. `"0s"` turns it off. |
| `render` | `"auto"` | Pages to open in a browser, to run their scripts: those that are empty without, `"always"` or `"never"`. |
| `export_file` | false | Write the records to `exports/<job>.jsonl` in the file store. |

Downloads under way when `byte_limit` is reached still finish, so a run can go over
it by a few pages. The pages left are skipped with the reason `byte limit`,
and the run completes with the items it has. Sizes are of what a page holds, not of its
compressed form.

Of images, videos, PDFs and anything else that no spider reads, only the headers are
downloaded, whatever the settings.

The scheduler keeps every URL of a running job in memory. Set a `page_limit`
for sites that never end, such as calendars.

## How sites are doing

For each site and day there are the pages, bytes, response times, answers by kind of
status, throttling, failed and skipped pages, and items kept and rejected, of all
jobs together:

```sh
scratchy sites metrics                    # the busiest in their latest run
scratchy sites metrics --sort errors      # or by bytes, items, throttled, slow
scratchy sites metrics example.com
```

Agents have `site_metrics`, and other programs `GET /v1/site-metrics?sort=slow`; `GET /v1/sites/<site>`
has those of one site. A running job writes its numbers every 30 seconds, in place of
those of the run before.

## Topics

`topics` in a job says what it is for, by the names or codes of the IPTC Media Topics, to
find the job by:

```hcl
topics = ["economy, business and finance", "tennis"]
```

```sh
scratchy topics                          # the 17 at the top
scratchy topics medtop:15000000          # those under sport
scratchy topics --search tennis
scratchy sites --topic sport             # sites whose jobs are about it or anything under it
```

### Your own topics

The topics are those of IPTC and your own, which only a file can add:

```hcl
# /etc/scratchy/topics.d/local.hcl
topic "local-news" {
  name   = "local news"
  parent = "society"
  labels = { de = "Lokalnachrichten" }
}
```

The folder is read once, when scratchy starts, not on a reload. Neither the API nor the
CLI, an agent or a job can add a topic: a job that names an unknown one is not saved. A
topic stays when its file is gone. If one of the files has a mistake, none of them is
used and the log says why. `configs/topics.d/example.hcl` shows all there is to set.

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

`jobs/dev` has small jobs to develop with:
`articles` and `profiles` (ProPublica's stories and journalists), `assets` (companies,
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

## Sharing patterns and selectors

Jobs can share sets of URL patterns, sets of selectors, and whole extractors. A job
can use any number of them, and any number of jobs can use each:

```hcl
patterns "profile" {
  match = ["^/(author|authors|staff)/[^/]+/?$"]
}

selectors "byline" {
  selector {
    kind  = "css"
    value = ".byline a"
  }
  selector {
    kind  = "attr"
    value = "meta[name='byl']@content"
  }
}

extractor "story" {
  extends = "article"

  prop "authors" {
    use = ["byline"]
  }

  prop "section" {
    selector {
      kind  = "css"
      value = "nav .current"
    }
  }
}
```

The selectors of a set can name properties too, and an extractor takes them all
with a `use` of its own. One set can so describe what many sites have in common:

```hcl
selectors "newsroom" {
  selector {
    prop  = "title"
    kind  = "css"
    value = "h1.headline"
  }
  selector {
    prop  = "authors"
    kind  = "css"
    value = ".byline a"
  }
}

extractor "report" {
  item_type = "article"
  use       = ["newsroom"]
}
```

A prop or a root takes shared selectors with `use`, in any extractor, the job's own
or a shared one. They are tried after its own selectors, unless their priority is
higher.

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
shows how many jobs name it themselves, not through another extractor. What is in
use cannot be deleted. `validate` and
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
