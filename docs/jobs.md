# Job files

A job says where to crawl, which pages to read and what to take from them.

```mermaid
flowchart TB
  start["start_urls, domains<br/>where to crawl"] --> rule["rule<br/>which pages"]
  settings["settings<br/>limits and politeness"] --> rule
  rule -- names --> extractor["extractor<br/>what a record is"]
  extractor --> prop["prop<br/>one value of it"] --> selector["selector<br/>where it is on the page"] --> items(["items"])
  type[("item type<br/>types, required props")] -. item_type .-> extractor
  shared[("shared patterns,<br/>selectors, extractors")] -. "@name" .-> rule
  shared -. "use, extends" .-> extractor
```

- [Rules](#rules): which pages
- [Extractors](#extractors): what to take, [nested data](#nested-data), and those [built in](#built-in-extractors)
- [Sharing patterns and selectors](#sharing-patterns-and-selectors) between jobs
- [Settings](#settings): limits and politeness

[types.md](types.md) has the item types and topics, and [running.md](running.md) how to run a
job, check it and make it better.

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

```mermaid
flowchart LR
  page([page]) --> fit{"allow, deny, hosts and<br/>content_types fit?"}
  fit -- no rule --> skip([skipped])
  fit -- "every rule that does" --> ex["its extractors"] --> rec([records])
  fit --> follow{follow?} -- yes --> link{"could a rule<br/>apply to the link?"} -- yes --> queue(["queued,<br/>best chance first"])
```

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
as the number does, and more from then on. `scratchy saved check` says when
another number would fit better. A rule with an `allow` goes before one for all pages. Where no rule has
a chance the address decides: a title of four words, a long number or a date is 0.9, a
menu, tag or page about the site 0.1, and the rest 0.5. These are rules too, in
`internal/model/builtin.hcl`.

Without rules every page of the domains is crawled, by each extractor the job
defines. Without those either, the built-in `page` extractor takes everything:
title, description, language, text, headings, metadata, images, links, JSON-LD
and microdata; of a feed or sitemap, its entries. A rule can name it too:
`extractor = "page"`.

## Extractors

```mermaid
flowchart TB
  page([page]) --> root["root<br/>one part for each record"] --> s1
  subgraph prop["prop: the first selector with a usable value"]
    direction LR
    s1["selector<br/>chance 0.9"] -- nothing --> s2["selector<br/>chance 0.2"]
  end
  prop --> then["then<br/>narrow it"] --> tr["transform<br/>clean it"] --> typed["type<br/>text, number, date"] --> req{"required<br/>and missing?"}
  req -- no --> record([record])
  req -- yes --> drop([dropped])
```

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
`scratchy saved check` says when a selector of the job is right less or more often than that,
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

## Sharing patterns and selectors

```mermaid
flowchart LR
  p[("patterns<br/>profile")] -- "allow, deny: @profile" --> r1["rule"]
  s[("selectors<br/>byline")] -- "use" --> e1["prop, root or extractor"]
  x[("extractor<br/>article")] -- "extends" --> e2["extractor"]
  x -- "extractor = article" --> r1
  r1 & e1 & e2 --> jobs(["any number of jobs"])
```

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

## Settings

| Setting | Default | |
|---------|---------|---|
| `page_limit` | 0 | Most pages; 0 is no limit. A page and those that redirect to it count as one. When several rules take items, each has a share of the pages, so many articles leave room for their authors. The pages with the best [`chance`](#rules) go first. |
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
