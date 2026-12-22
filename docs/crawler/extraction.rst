Extraction: typed props, stages and transforms
==============================================

``scratchy::extract`` finds named, typed values on a page from a declaration
rather than code: a set of props, each with a **type expression** and the
**stages** that find its value, each stage refining what it found through
nested stages and **transforms**. It is compiled once, before the first page,
and run on every page. The service's extractors are this pipeline
(:ref:`s-extractor`): each extractor converts into a ``Schema``.

.. code-block:: text

   page ──▶ stage ──▶ then[0] ──▶ then[1] ──▶ transforms ──▶ type ──▶ value
              │          │            │             │            │
              └──────────┴────────────┴─────────────┴────────────┴──▶ dropped

The parts
---------

.. list-table::
   :header-rows: 1

   * - Type
     - What it is
   * - ``Schema``
     - A name, its ``root`` (where its records are; none: the page is one
       record) and its props: what is extracted together into records.
   * - ``Root``
     - The stages a record's root is a match of (``selectors``), and
       whether every match is a record (``many``) or the first alone.
   * - ``PropSpec``
     - One prop: its ``name``, its type expression ``kind`` (``string`` when
       not written), its ``selectors``, the stages that find it, whether it
       reads the whole page (``page``), and the child ``records`` it holds.
   * - ``Records``
     - A prop's child records: their ``root`` stages, read within the record
       the prop is in, their ``props``, and the key they ``recurse`` under.
   * - ``Stage``
     - One step of finding a value: a ``kind`` (``StageKind``), a ``value``
       (the selector, attribute, pattern or path), a ``priority``, a
       ``field``, the stages nested in it (``then``) and its ``transforms``.
   * - ``TransformSpec``
     - A transform as a schema names it: its ``name`` in the catalogue and its
       ``params``.
   * - ``Extractor``
     - A schema compiled: ``Extractor::new`` compiles every selector, pattern
       and path and builds every transform once; ``Extractor::check`` answers
       every ``Problem`` compiling it found, each at a path.
   * - ``Page``
     - One fetched page as extraction reads it, ``Page::html`` or
       ``Page::json``, with its metadata and text read lazily, at most once,
       and the ``Budget`` every extractor read from it shares.
   * - ``Extracted``
     - What one schema found on one page: its ``records`` in document order,
       each a ``Record`` with its ``value`` (each prop that got one) and its
       ``fill`` (how many of its props did, ``Fill``); and ``dropped``, every
       value refused on the way (``Drop``).

.. code-block:: rust

   use scratchy::extract::{Extractor, Page, PropSpec, Schema, Stage, StageKind, TransformSpec};

   let mut time = Stage::new(StageKind::Css, "time");
   time.then.push(Stage::new(StageKind::Attr, "datetime"));
   time.transforms.push(TransformSpec::new("date").with("format", "%Y-%m-%dT%H:%M:%S%z"));
   let schema = Schema {
       name: "article".to_owned(),
       root: None,
       props: vec![PropSpec::new("published", "date", vec![time])],
   };
   let extractor = Extractor::new(&schema);
   // For each page, parsed once for everything that reads it:
   let found = extractor.apply(&Page::html(&response, &doc));
   // found.records[0].value["published"] == "2026-10-28T10:00:00Z"

The same schema is JSON (``Schema``, ``PropSpec``, ``Stage`` and
``TransformSpec`` are ``serde`` types), the shape an extractor is written in:

.. code-block:: json

   {"name": "article", "props": [
     {"name": "published", "kind": "date", "selectors": [{
       "kind": "css", "value": "time",
       "then": [{"kind": "attr", "value": "datetime"}],
       "transforms": [{"name": "date", "params": {"format": "%Y-%m-%dT%H:%M:%S%z"}}]
     }]}
   ]}

Type expressions
----------------

``PropType::parse`` reads a prop's ``kind``:

.. code-block:: text

   type   = scalar | "list" "(" type ")"
   scalar = "string" | "number" | "bool" | "date" | "object" | "dict"

Spaces are allowed around each part, and lists nest at most
``MAX_TYPE_DEPTH`` (four) deep. What a value found must be, and what it is
read as, by type:

.. list-table::
   :header-rows: 1

   * - Type
     - Holds
     - Read from
   * - ``string``
     - text, trimmed
     - text; a number or bool as its JSON text
   * - ``number``
     - a JSON number
     - a number, or text holding one: the first number in the text, a
       ``,`` between its digits left out (``$1,234.50`` is 1234.5); a ``-``
       is its sign only at the start of the text or after a currency
       symbol (``Item-42`` is 42), and white space ends it (``2 3`` is 2)
   * - ``bool``
     - ``true`` or ``false``
     - a bool, or the words ``true`` and ``false``
   * - ``date``
     - an RFC 3339 instant in UTC, ``2026-10-28T10:00:00Z``
     - text in RFC 3339, RFC 2822 or one of the forms the ``date`` transform
       tries without a format
   * - ``object``
     - an object
     - a JSON object (a JSON-LD node), or the fields its field stages fill
   * - ``dict``
     - a map of names to text
     - a regular expression's named groups, or an object of scalars
   * - ``list(<type>)``
     - every value found, each of the inner type
     - each value; a list value (a regular expression's unnamed groups) in a
       list of scalars is taken element by element

In the service, seven prop names fill an item's fixed fields rather than its
``props``, and each has one type an extractor may declare it with: ``image``,
``title`` and ``description`` a ``string``, ``body`` and
``keywords`` a ``list(string)``, ``published`` and ``modified`` a ``date``.
An extractor declaring one of them with another type is refused when it is written
(:ref:`s-item`).

A prop that is not a list takes the first value that fits, from the first
stage, by priority, that yields one. Empty text, an empty object and ``null``
are no value; any other value its type cannot hold is dropped and counted.

Stages
------

.. list-table::
   :header-rows: 1

   * - ``kind``
     - On the page
     - Nested in a stage
   * - ``css``
     - each element a CSS selector matches, its text once read
     - each element matched within an element the parent found
   * - ``attr``
     - ``css@attribute``: the attribute of each element matched
       (``a.author@href``)
     - an attribute of each element the parent found, by name alone
       (``datetime``), or ``css@attribute`` for an element within it
   * - ``regex``
     - matches over the page's text
     - matches over the text the parent found, or an element's text
   * - ``jsonld``
     - a ``JSONPath`` over the page's JSON-LD blocks as one array, or over a
       JSON page's whole body
     - a ``JSONPath`` over the object the parent found (``$.name``)
   * - ``microdata``
     - a ``JSONPath`` over the page's microdata and ``RDFa`` entities as one
       array
     - a ``JSONPath`` over the object the parent found
   * - ``xpath``
     - nothing: extraction has no ``XPath`` engine (a warning)
     - nothing

A page is read once for what several stages share. Its ``<meta>`` elements
are indexed in one walk, by the ``name``, ``property``, ``itemprop`` or
``http-equiv`` attribute that names each: an ``attr`` stage on the page
written ``meta[property='og:title']@content`` (quoted or not, with no flag
or operator) looks its elements up there, in document order and without a
template's, rather than walking the document as the CSS selector would;
any other selector is CSS. And an extractor whose stages on the page read only
``<meta>`` elements, JSON-LD and microdata is not run on a page with none
of those it reads, where it could find nothing (``Extractor::apply``),
unless one of them has a ``default``, which makes its value on any page.

``Page::main_text`` is the page's main text as paragraphs: the paragraph
blocks of the block Mozilla's Readability (``dom_smoothie``) keeps as the
article, not its headings, captions or the page around it, a template's
contents left out. Readability works in a DOM of its own (``dom_query``),
which is given a copy of the page's tree rather than the page to parse again
(``crawl/src/extract/readable.rs``), and the paragraphs are read from the
document Readability leaves the article in. It is computed once, when first
asked; the service's generic ``article`` extractor reads it for its ``body``
when the page's JSON-LD states none.

A stage's value is its matches, each run through its ``then`` stages in
order, each value one finds feeding the next; then its ``transforms`` run, in
order, on what is left; then the prop's type holds each value. A ``css`` stage
keeps the elements it matched until its chain ends, so a nested ``css`` or
``attr`` reads them; the text is read only once a value is kept.

What a nested stage runs on follows what its parent yielded:

* **A list** (several matches, or a regular expression's unnamed groups): the
  nested stage runs on each element, and the results are collected back in
  order. An element the nested stage finds nothing in is dropped and counted.
* **A dict or an object**: a nested ``jsonld`` or ``microdata`` stage queries
  it with its ``JSONPath``; any other stage runs on each of its values, key by
  key, and writes each result back under its key. ``field`` on a nested stage
  narrows it to that one key; the other keys pass through unchanged.
* **Text or an element**: the nested stage reads it, as the table says. A
  nested stage that cannot read what its parent yields (``css`` under a
  ``regex``, a ``JSONPath`` under text) is a problem compiling finds.

A regular expression's shape follows its pattern:

.. list-table::
   :header-rows: 1

   * - Pattern
     - Each match yields
     - Fits
   * - no group: ``\d+ min``
     - the whole match
     - ``string``, ``number``, ``date``, ``list(...)`` of one
   * - one unnamed group: ``(\d+) min``
     - the group's text
     - the same
   * - several unnamed groups: ``(\w+) (\d+)``
     - a list of the groups' texts
     - ``list(string)``, ``list(list(string))``
   * - named groups: ``(?P<city>\w+) (?P<zip>\d+)``
     - a dict of them, by name
     - ``dict``, ``object``, ``list(dict)``

A group that took no part in a match is left out of it, and a match whose
groups all took none yields nothing.

Object props
~~~~~~~~~~~~

An ``object`` or ``list(object)`` prop's stages with a ``field`` fill that key.
Its stages without one find whole objects (a JSON-LD node, an element), and
each field stage then runs within each of them: a ``JSONPath`` field within a
JSON object, a ``css`` field within an element; one value found is the
field's value and several a list. With no stage of its own, each field is
found across the page and the fields are paired up by position.

Records
-------

A schema extracts **records**. Without a ``root`` the page is one record,
every prop read from the whole page. With one, each match of the root's
stages is a record's root and the props are read within it, each stage
nested in the root as a ``then`` stage is in its parent (a ``css`` stage
selects within the root element, an ``attr`` reads one of its attributes or
an element's within it, a ``jsonld`` queries the JSON-LD node it is):

* ``many`` off (the default): the first match alone, one record scoped to
  it, so a heading in the page's header is not the article's;
* ``many`` on: every match, a record each, in document order: a listing's
  cards.

The root's stages are tried highest ``priority`` first, and the first that
matches anything gives the roots. A record is kept when a prop of its own
got a value: a card that is an advert is none.

**Page props.** A prop with ``page`` set is read from the whole page once,
however many records there are, and every record gets it: the site's name,
the publisher. Its stages read the page whatever the root holds, so a
``meta`` tag or a JSON-LD path is a page prop's under a ``css`` root.

**Child records.** A prop with ``records`` holds records of its own, found by
the ``records.root`` stages within the record it is in, each with its
``props`` read within its own root: an ``object`` prop holds the first, a
``list(object)`` every one. A prop holding records has no ``selectors``.
Child records nest at most ``MAX_RECORD_DEPTH`` (16) deep.

**Recursion.** ``records.recurse`` names a key under which each child record
holds the records the same root finds within it, and each of those its own,
to ``MAX_RECORD_DEPTH`` (16) levels: a comment and its replies. What lies
deeper is not read, and is dropped and counted at ``records.recurse``. A
``css`` root's match within another match is not a record of its own but
part of the one containing it, so ``li.comment`` read within an article
finds its top-level comments, and read within a comment that comment's
replies; a scalar prop takes its first match, which is the record's own
before its replies'.

A listing page of article cards, each a record, the site's name from the
page:

.. code-block:: json

   {"name": "article",
    "root": {"many": true, "selectors": [{"kind": "css", "value": "article.card"}]},
    "props": [
      {"name": "title", "selectors": [{"kind": "css", "value": "h2"}]},
      {"name": "url", "selectors": [{"kind": "attr", "value": "a@href",
        "transforms": [{"name": "absolute_url"}]}]},
      {"name": "published", "kind": "date",
       "selectors": [{"kind": "attr", "value": "time@datetime"}]},
      {"name": "site", "page": true, "selectors": [
        {"kind": "attr", "value": "meta[property='og:site_name']@content"}]}
    ]}

A single article, read within ``main article`` and nowhere else:

.. code-block:: json

   {"name": "article",
    "root": {"selectors": [{"kind": "css", "value": "main article"}]},
    "props": [
      {"name": "title", "selectors": [{"kind": "css", "value": "h1"}]},
      {"name": "body", "kind": "list(string)",
       "selectors": [{"kind": "css", "value": "p"}]}
    ]}

A comment thread, each comment a record holding its replies:

.. code-block:: json

   {"name": "article", "props": [
     {"name": "comments", "kind": "list(object)", "records": {
       "root": [{"kind": "css", "value": "li.comment"}],
       "props": [
         {"name": "author", "selectors": [{"kind": "css", "value": ".author"}]},
         {"name": "text", "selectors": [{"kind": "css", "value": ".text"}]}
       ],
       "recurse": "replies"}}
   ]}

which reads ``{"comments": [{"author": "Ann", "text": "Terrible.", "replies":
[{"author": "Bo", "text": "Agreed."}]}, ...]}``. JSON-LD recurses the same
way: a root of ``$[?(@['@type']=='NewsArticle')]``, records rooted at
``$.comment`` within it, each comment's replies its own ``$.comment``.

Transforms
----------

A transform is a ``Transform`` impl, built from its parameters by a factory
the ``catalogue`` registers by name: a stage's transforms are looked up there
once, when the extractor is compiled, and nothing else names one.

.. list-table::
   :header-rows: 1

   * - Transform
     - Parameters
     - Does
   * - ``date``
     - ``format``?, ``timezone``?
     - text to an RFC 3339 instant in UTC (``2026-10-28T10:00:00.5Z``, its
       fraction as short as it can be written). Given a ``format``
       (``jiff``'s ``strftime``, ``%Y-%m-%dT%H:%M:%S%z``; one a day can be
       read in) a value must be in it; a format without an
       offset is read in ``timezone`` (``+02:00`` or ``Z``; UTC when not
       given), and a date alone as midnight there. Without one, the whole
       text must be RFC 3339 or RFC 2822, a date and time with or without
       an offset (``2026-10-28 10:00``), a date in numbers, year first
       (``2026-10-28``, ``2026/10/28``, ``2026.10.28``), or one with its
       month in words (``28 October 2026``, ``October 28, 2026``, ``Oct.
       28 2026``, ``Sept 28, 2026``, ``Wednesday, 28th October 2026``:
       any case, a weekday's name, an ordinal's suffix, commas and dots
       left out). Numbers in an order two conventions read two ways
       (``09/10/2026``) and text around a date are no date. It is the one
       date reader (``scratchy::extract::date``) the service's training and
       checks compare a stated date with.
   * - ``number``
     - ``decimal``?, ``thousands``?
     - text to its first number: the ``thousands`` separator (``,``) left
       out between groups of three digits after a first of one to three
       (``1,234,567``; ``4,5``, ``3,99`` and ``1,2,3`` are refused, no
       number), the ``decimal`` mark (``.``) before a digit
       read as the point (``.5`` and ``$.99`` start at the mark: 0.5,
       0.99, but not after a letter: ``No.5`` is 5, ``v.2.1`` 2.1), a ``-`` a sign only at the start of the text or next to a
       currency symbol (``-.5`` is -0.5, ``Item-.5`` 0.5).
   * - ``bool``
     -
     - ``true``, ``yes``, ``on``, ``1`` to true; ``false``, ``no``, ``off``,
       ``0`` to false.
   * - ``trim``, ``lower``, ``upper``
     -
     - the text's ends trimmed; the text in lower or upper case.
   * - ``strip_html``
     -
     - every tag taken out of text, every HTML entity read (``&rsquo;``,
       ``&#8217;``), runs of white space one space. A ``<`` opens a tag only
       before a letter, ``/``, ``!`` or ``?``, as HTML reads it; any other
       is text (``5 < 10``, ``<3``). A feed entry's title and summary are
       read the same way (``scratchy::text::markup_to_text``).
   * - ``absolute_url``
     -
     - a URL resolved against the page's base; a fragment alone
       (``#top``) names the page itself and is dropped and counted.
   * - ``replace``
     - ``pattern``, ``with``
     - each match of a regular expression replaced; ``$1`` and ``$name`` in
       ``with`` name its groups. A value longer than ``MAX_VALUE_BYTES``
       once replaced is dropped and counted.
   * - ``split``
     - ``on``
     - text into its parts, trimmed, each a value.
   * - ``join``
     - ``with``
     - every value into one text, a blank one left out.
   * - ``first``, ``last``
     -
     - one value of them all (under a list or dict parent, of each
       element's or value's own, see below).
   * - ``truncate``
     - ``chars``
     - text cut to so many characters (1 to 1000000).
   * - ``default``
     - ``value``
     - its value, when the stage found none.

Most transforms take one value at a time (``Each``, adapted by ``PerValue``):
a value one refuses is dropped and counted, a list value is taken element by
element and a dict value key by key. ``split``, ``join``, ``first``, ``last``
and ``default`` take the stage's values all at once; a prop that is not a
list reads a stage's matches one at a time until one fits, unless one of its
transforms needs them all (``join``, ``last``, ``default``). ``default``
also supplies its value to a nested stage that matched nothing in a value,
which is then no drop.

A blank value (empty or white space text) stays blank: ``PerValue`` hands it
on untouched rather than to its transform, and ``join`` leaves it out, so no
transform makes a value of nothing (``absolute_url`` would make the page's
own URL of ``content=""``) and a prop that is not a list goes on to its next
stage. ``default`` alone makes a value of none.

"All at once" is per input. A nested stage under a list or a dict parent
runs on each element or each value on its own, its transforms included, so
its ``join``, ``first`` and ``last`` see what it found in that one element or
value, not the collected list; the transforms of the prop's own stage run on
the collected value. To join a regular expression's groups, put the ``join``
on the stage that found them.

Dropped and counted
-------------------

A value is dropped, and a ``Drop`` names its ``prop``, the ``stage`` that
refused it, the ``value`` as found (cut to ``SAMPLE_BYTES``) and the
``reason``, when:

* a nested stage finds nothing in it: ``selectors[0].then[0]``, ``matched
  nothing``;
* a transform refuses it: ``selectors[0].transforms[0]``, ``is not a date in
  the format given``;
* the prop's type cannot hold it: ``kind``, ``is not a number``;
* within a child record, at its path from the prop holding it:
  ``records.props[author].kind``;
* records nested past ``MAX_RECORD_DEPTH``: ``records.recurse``.

A drop of the schema's root's own stages has no prop, its stage
``root.selectors[0]``.

A prop no stage finds anything for is not a drop: the page does not have it.
The service's probe and run report count the drops per prop of each extractor, with
the first three as samples, which is what to read to fix a selector
(:ref:`s-run-report`).

Checked before a crawl
----------------------

Compiling is validating. ``Extractor::check`` answers each ``Problem``, an
error or a warning (``Level``), at a path rooted at the schema:

.. list-table::
   :header-rows: 1

   * - Path
     - Found when
   * - ``props[published].kind``
     - the type expression does not parse
   * - ``props[published].selectors[0]``
     - the stage does not compile (CSS, ``css@attribute``, a regular
       expression, a ``JSONPath``); an ``xpath`` stage (a warning); or what
       the stage yields its type cannot hold (named groups into a
       ``number``)
   * - ``props[published].selectors[0].then[0]``
     - a nested stage does not compile, cannot read what its parent yields,
       or nests deeper than ``MAX_THEN_DEPTH``; an object prop's field stage
       cannot read what the prop's own stage yields (a ``css`` field over
       JSON-LD nodes, at the field's ``selectors[N]``)
   * - ``props[published].selectors[0].transforms[0]``
     - the transform is not in the catalogue, a parameter is unknown,
       missing or wrong, it cannot take what it is given, or what it makes the
       type cannot hold (a ``date`` into a ``number``)
   * - ``root.selectors[0]``
     - a root stage does not compile; a prop's stage that cannot read what
       the root yields (a ``css`` prop under a ``jsonld`` root) is a problem
       at the prop's own path
   * - ``props[comments].records``
     - a prop holding records is no ``object`` or ``list(object)``, or
       records nest past ``MAX_RECORD_DEPTH``
   * - ``props[comments].selectors``
     - a prop holding records has selectors of its own
   * - ``props[comments].records.root``
     - child records name no root stage
   * - ``props[comments].records.recurse``
     - the key recursing records go under is empty or one of their props
   * - ``props[comments].records.props[author].selectors[0]``
     - a child record's prop, as a prop's own above

A stage that does not compile never matches, rather than failing a crawl
over one bad value someone wrote; an extractor's write refuses it first.
``crawl/src/extract/compile.rs`` is the one file of ``scratchy::extract`` that
compiles a pattern, which ``crawl/tests/it/spider_source.rs`` holds.

What a page may cost
--------------------

Everything read is the page's to decide, so every read is charged to the
page's one ``Budget``, shared by every schema extracted from it.

.. checked-by: stated_bounds_match_the_code

A nested stage runs on every value the stage it is nested in found, so
nesting multiplies: three ``css div`` stages nested in each other over 511
nested ``<div>``\s make some twenty million nodes. So every node a stage
makes, nested or not, is charged to one allowance for the page,
``MAX_NODES`` (10000); once it is spent no stage makes more, and what was not
read is dropped and counted once, at the stage ``budget``. And ``then``
stages nest at most ``MAX_THEN_DEPTH`` (4) deep: a deeper extractor is refused at
the path of the stage past it. Records nest at most ``MAX_RECORD_DEPTH`` (16)
deep, a recursing record's replies included, and every record's stages
charge the same allowance.

Besides, at most
``MAX_MATCHES`` matches per stage, ``MAX_VALUES`` values and
``MAX_TEXT_BYTES`` bytes of text for the page, ``MAX_VALUE_BYTES`` for one
value, ``MAX_PAGE_TEXT_BYTES`` of the page's text for a ``regex`` on the page,
and ``MAX_NODE_VISITS`` nodes walked to read text. What a ``<template>`` holds
is not read: a browser keeps it out of the document until a script copies it
in, and extraction reads the page a browser shows
(``crawl/tests/it/inert_templates.rs``).

In a spider of your own
-----------------------

``LinkSpider::with_schemas`` extracts each schema it is given from every page
into the page's item, under ``props`` and the schema's name (its one
record, or the list of them for a root taking every match), over the one
parse the spider makes of the page. A program builds the schemas in code and
hands them to the spider; nothing else is needed. gns, one user of the
library, runs it from the command line with ``gns crawl start --extractor
<FILE>``, reading extractor files in HCL or JSON as its service's
``gns crawl extractor apply`` reads them, each validated before anything is
fetched:

.. code-block:: sh

   gns crawl start https://news.example/ --extractor article.hcl -o items.jsonl

One stage on its own
--------------------

``Trial`` compiles one stage, and ``Page::trial`` runs it over a page as a
crawl would, answering the first values it finds as text: what gns's
``gns crawl train`` checks a proposed selector with, so what it proposes
behaves the same once a crawl runs it.
