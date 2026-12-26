# Item types and topics

An item type says what an item has, such as the title and author of an article. A topic says what a job is for.

```mermaid
flowchart LR
  std[("standards<br/>schema.org, Open Graph, ...")] -- "types from" --> type
  file["/etc/scratchy/types.d"] --> type
  own["types that come<br/>with scratchy"] --> type
  type[("item type<br/>props, required, unique")] --> shared["shared extractor<br/>of the same name"]
  type -- "checks it when it is saved" --> job["job"]
  shared -- extends --> job
  job --> item([item]) -- "gets its type and problems" --> type
```

- [Using a type](#using-a-type) in a job, and [a job from types](#a-job-from-types)
- [Types that come with scratchy](#types-that-come-with-scratchy)
- [Metadata standards](#metadata-standards), and types made from them
- [Topics](#topics)

## Using a type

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

## A job from types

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

## Types that come with scratchy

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
| Anything else | `web_page` |

All but the first four are `declared`: an item is one only when its extractor says
so with `item_type` or by its name, as many of them have much the same properties.

## Metadata standards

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

## Topics

```mermaid
flowchart LR
  iptc["IPTC Media Topics"] --> topic[("topics")]
  local["/etc/scratchy/topics.d"] --> topic
  topic -- "topics = [...]" --> job["job"] --> sites(["scratchy sites --topic sport"])
```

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
