Structured metadata
===================

.. figure:: ../_static/imgs/metadata.svg
   :alt: Four vendor names map onto four syntaxes, each read by one extractor walking the same parsed document into one field of the Metadata value
   :figclass: dgm
   :target: ../_static/imgs/metadata.svg

   **Four syntaxes, four readers, one value.** Vendor names on the left are what
   requests arrive as; each syntax has one reader, a walk over the same parsed
   document with its own budget, filling one field of ``Metadata``.

Pages describe themselves for machines: a title and picture for a link
preview, an author and date for a search result, a price and stock level for
a shopping comparison. ``scratchy::metadata`` reads that description, and
``MetaSpider`` crawls a site collecting it. Both live in ``crawl/src``:
the extractors in ``metadata/``, the spider in ``spiders/meta.rs``.

Four syntaxes, not four vendors
-------------------------------

Requests for this arrive named after vendors (Facebook, Google, schema.org,
Twitter), but those are not four formats:

========================== ==================================================== ===================
What people ask for        What it actually is                                  Read by
========================== ==================================================== ===================
Facebook (Open Graph)      Prefixed ``<meta>`` tags: ``og:title``               ``meta_tags.rs``
Twitter Cards              Prefixed ``<meta>`` tags: ``twitter:card``           ``meta_tags.rs``
Dublin Core                Prefixed ``<meta>`` tags: ``DC.creator``             ``meta_tags.rs``
schema.org                 A *vocabulary*, carried by the next three            (all three below)
Google structured data     schema.org in JSON-LD, microdata or RDFa             (all three below)
JSON-LD                    JSON in ``<script type="application/ld+json">``      ``json_ld.rs``
Microdata                  ``itemscope`` / ``itemprop`` attributes              ``microdata.rs``
RDFa Lite                  ``vocab`` / ``typeof`` / ``property``                ``rdfa.rs``
========================== ==================================================== ===================

Using the extractor in your own spider
--------------------------------------

.. code:: rust

   use scratchy::metadata::Metadata;

   async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
       let doc = response.html();                          // parse once
       let metadata = Metadata::extract_in(&response, &doc);
       for node in &metadata.json_ld {
           if node["@type"] == "NewsArticle" {
               // node["headline"], node["author"][0]["name"], ...
           }
       }
       // ... and use `doc` for whatever else the spider scrapes
   }

``Metadata::extract(&response)`` parses the body itself. Parsing is the
expensive part of handling a page, so a spider that also scrapes the page
should parse once and call ``extract_in``, the same split as
``LinkExtractor::extract`` and ``extract_in``.

Crawling with ``MetaSpider``
----------------------------

.. figure:: ../_static/imgs/metadata-spider.svg
   :alt: MetaSpider reads each response through the guarded parse, extracts metadata and links from one tree, emits an item only when the page published something, and requests every kept link either way
   :figclass: dgm
   :target: ../_static/imgs/metadata-spider.svg

   **One guarded parse, two readers, an item only when there is one.** A body
   that is not markup, or nests too deep, yields nothing; any other page is
   followed whether or not it published metadata.

.. code:: rust

   use scratchy::prelude::*;
   use scratchy::spiders::MetaSpider;

   let spider = MetaSpider::new(&["https://news.example.com/"])?
       .with_link_extractor(
           LinkExtractor::new()
               .allow([r"/20\d\d/\d\d/", r"/(environment|politics|science)$"])?
               .deny([r"/login", r"\?page="])?,
       );
   Crawler::builder(spider)
       .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
       .build()?
       .run()
       .await?;

======================================== ==========================================================
Method                                   Does
======================================== ==========================================================
``MetaSpider::new(urls)``                Seeds the crawl; allowed domains are the seeds' hosts.
``with_link_extractor(extractor)``       Follows only the links the :doc:`link-extractors` keeps.
``with_follow(false)``                   Fetches the start URLs only.
``with_allowed_domains(domains)``        Replaces the allowed domains; empty allows every host.
======================================== ==========================================================

For every page it emits **one item if the page published any metadata, and
none if it did not**, and follows the page's links either way. A broad crawl
mostly meets pages that say nothing about themselves, and an empty record for
each would be most of the output; ``LinkSpider`` is the spider that records
every page. A page whose metadata was all malformed is *not* empty: its
``skipped`` entries are reported.

A program uses it through the library like any spider. gns, one user of
the library, does not offer it from ``gns crawl start``, which always runs
``LinkSpider``.

The item
--------

.. figure:: ../_static/imgs/metadata-item.svg
   :alt: The Metadata item: url and one list per syntax, meta tags as MetaTag, JSON-LD as parsed JSON nodes, microdata and RDFa as one shared Entity shape, and skipped counts keyed by syntax and reason
   :figclass: dgm
   :target: ../_static/imgs/metadata-item.svg

   **The item's shape.** Each syntax has its own key; ``microdata`` and ``rdfa``
   share ``Entity``, whose values are text or nested entities; ``skipped``
   counts refusals by syntax and reason.

The item is an outward contract, so its JSON is fixed: every key always
present, empty lists as ``[]``, the ``structured`` and ``properties`` maps
sorted by key. A JSON-LD node keeps the key order the page wrote, with a
``@context`` copied from a ``@graph`` wrapper first.

.. code:: json

   {
     "url": "https://news.example.com/2026/09/rivers-running-dry",
     "meta": [
       {"vocabulary": "opengraph", "property": "og:image",
        "content": "https://cdn.news.example.com/images/rivers-1200.jpg",
        "structured": {"height": ["630"], "width": ["1200"]}},
       {"vocabulary": "twitter", "property": "twitter:card",
        "content": "summary_large_image", "structured": {}}
     ],
     "json_ld": [
       {"@context": "https://schema.org", "@type": "NewsArticle",
        "headline": "Rivers are running dry"}
     ],
     "microdata": [
       {"type": ["https://schema.org/Product"], "id": null,
        "properties": {"name": ["Trailhead 40L Hiking Backpack"],
                       "offers": [{"type": ["https://schema.org/Offer"], "id": null,
                                   "properties": {"price": ["89.00"]}}]}}
     ],
     "rdfa": [],
     "skipped": [
       {"syntax": "json_ld", "reason": "malformed", "count": 1,
        "detail": "block 1: trailing comma at line 9 column 5"}
     ]
   }

=============== ===========================================================================
Key             Holds
=============== ===========================================================================
``url``         The page's URL after redirects, without a user name or password.
``meta``        Prefixed ``<meta>`` tags in page order. ``vocabulary`` is one of
                ``opengraph``, ``facebook``, ``twitter``, ``dublin_core``; ``property`` is
                as the page wrote it; ``structured`` holds sub-properties such as
                ``og:image:width``, keyed ``width``, each a list of every value
                written for it in page order, even when there is one.
``json_ld``     One JSON-LD node object per entry, as parsed.
``microdata``   Top-level microdata items.
``rdfa``        Top-level RDFa Lite resources.
``skipped``     What was found and not kept: one entry per ``syntax`` and ``reason``
                (``malformed``, ``too_many``, ``too_large``, ``too_deep``, ``cycle``)
                with a ``count`` and the first occurrence's ``detail``.
=============== ===========================================================================

The syntax is the key a value sits under, so an ``og:title`` and a schema.org
``name`` can never be confused. ``microdata`` and ``rdfa`` share one shape, the
JSON the WHATWG microdata specification defines, so a consumer looking for a
``Product`` reads both the same way. ``detail`` quotes parser messages and is
not stable; match on ``syntax`` and ``reason``.

How each syntax is read
-----------------------

.. figure:: ../_static/imgs/metadata-reading.svg
   :alt: How each of the four readers walks the page: meta tags by prefix with sub-properties attached, JSON-LD block by block, microdata by the WHATWG algorithm, RDFa Lite from typeof to typeof
   :figclass: dgm
   :target: ../_static/imgs/metadata-reading.svg

   **Each reader, top to bottom.** The steps each walk takes; the text below
   gives the attributes and edge cases in full.

Prefixed meta tags
   Both ``property`` and ``name`` are read for every prefix, because templates
   put Twitter tags in ``property`` and Open Graph tags in ``name`` all the
   time. Prefixes match in any case (``DC.``, ``dc.``, ``dcterms.``). A repeated
   property such as ``og:image`` is a new entry, never an overwrite. A
   structured property such as ``og:image:width`` attaches to the most recent
   ``og:image``; with nothing to attach to, it is kept as its own entry.
   Every structured field is a list: three ``og:locale:alternate`` tags after
   one ``og:locale`` are ``"alternate": ["fr_FR", "es_ES", "de_DE"]`` on it,
   and a width is ``["1200"]``. A string for one value and a list for several
   would give one key two JSON types, and splitting repeats off into entries of
   their own left a consumer reading either shape missing some of them. A
   repeat appends only to the latest value, so the width after a second
   ``og:image`` still describes the second image.

JSON-LD
   Every block is parsed on its own, so one malformed block is recorded and the
   others are still read. A block that is an array, or an object wrapping only
   a ``@graph``, is unwrapped one level, with the wrapper's ``@context`` copied
   into each node. Three common mistakes are forgiven: an HTML comment around
   the block (``<!-- … -->`` or ``<!-- … //-->``), a CDATA wrapper
   (``//<![CDATA[ … //]]>``, ``/* <![CDATA[ */ … /* ]]> */`` or a bare
   ``<![CDATA[ … ]]>``, and Drupal's ``<!--//--><![CDATA[//><!-- …
   //--><!]]>``, spaced or not), and raw line breaks inside strings. Anything
   else, such as a trailing comma, is malformed. The JSON-LD expansion
   algorithm is not run, because it needs the ``@context`` document, which
   would be a network fetch per page.

Microdata
   The WHATWG algorithm: an item's properties are its descendants and the
   elements its ``itemref`` names, stopping at nested items, which keep their
   properties to themselves. Each value comes from the attribute the element
   type names: ``content`` for ``meta``; ``src`` for ``img``, ``audio``,
   ``video``, ``iframe``, ``embed``, ``source`` and ``track``; ``href`` for
   ``a``, ``area`` and ``link``; ``data`` for ``object``; ``value`` for
   ``data`` and ``meter``; ``datetime`` for ``time``; the text otherwise. URLs
   resolve against ``<base href>``. An item that becomes a property of itself
   through ``itemref`` is cut off and recorded as a ``cycle``.

RDFa Lite
   ``typeof`` starts a resource, and with ``property`` on the same element it
   nests as that property's value. Its ``id`` is the element's ``resource``,
   else its ``href``, else its ``src``, resolved against the page, so a
   breadcrumb written ``<a property="item" typeof="WebPage" href="…">`` names
   the page it links to. A ``property`` takes its value from ``content``, then
   ``resource``, ``href`` or ``src``, then a ``time``'s ``datetime``, then the
   text. Both orders are RDFa Core 1.1, section 7.5 (steps 5 and 11), and the
   URL attributes count on any element that carries them, where microdata
   reads ``href`` only on ``a``, ``area`` and ``link``. Types are expanded against ``vocab``, declared
   ``prefix`` entries and the RDFa initial context (``schema:``, ``og:``,
   ``dc:``, …) so they compare equal to microdata's ``itemtype``. This is RDFa
   Lite, not RDFa 1.1: only ``typeof`` starts a new resource, and properties
   outside every ``typeof`` describe the page, which the meta tags already
   report, so they are not repeated.

Bounds against hostile pages
----------------------------

.. figure:: ../_static/imgs/metadata-bounds.svg
   :alt: Each syntax gets its own Budget of entries, bytes and work plus a nesting limit; a charge that does not fit is refused before anything is copied and recorded in skipped under that syntax and reason
   :figclass: dgm
   :target: ../_static/imgs/metadata-bounds.svg

   **A budget per syntax.** Each row is one syntax's ``Budget``: at most that
   many entries, bytes of text and units of work, and that depth of nesting.
   The column says which ``skipped`` reason a charge beyond it records.

The default body cap is a gigabyte, so what one page can make the extractors
allocate is capped per page and per syntax. A syntax that hits a cap records it
in ``skipped`` and the other syntaxes are unaffected. Every refusal is
recorded, whatever it refused: a whole block, a value, or one part of an
entity such as its type, its id, a property's name, or an RDFa ``vocab`` or
``prefix`` declaration. An entity with no ``type`` and no ``too_large`` entry
beside it had none on the page. A refused ``vocab`` leaves the one around it in
force, so the terms inside still expand as they would had it not been written.

Sizes are checked before anything is copied, so a five-megabyte JSON-LD block
is refused without being read into a string, and ten thousand blocks cost a
hundred parses and one ``skipped`` entry.

The depth limits also keep the item readable. ``serde_json`` refuses JSON more
than 128 levels deep, and a block accepted just under that would sit deeper
still inside the item, making the exported line unreadable to the next program.
Sixty-four levels of JSON-LD, or sixteen nested entities, keep the item well
inside the limit.

``MetaSpider`` also shares ``LinkSpider``'s guards: a body whose
``Content-Type`` is not markup is neither read nor followed, and a document
nested deeply enough to make parsing take minutes is not parsed.
``Metadata::extract`` and ``Response::html`` have no such guard; they parse
whatever they are given, so a spider facing arbitrary pages parses with
``Response::document().await`` instead, the same guarded parse off the async
worker, and reads its tree with ``Metadata::extract_in``.

Pages are parsed with scripting disabled, by ``MetaSpider`` and by
``Response::html`` alike, since the crawler runs no JavaScript. Metadata inside
``<noscript>``, such as a product described for clients without scripts, is
extracted like any other. Markup inside a ``<template>`` is not: a browser
keeps a template's contents out of the document until a script copies them
in, so a JSON-LD block, a ``<meta>`` tag, an item or an ``RDFa`` resource
there, an element ``itemref`` names by id there, and the text a template adds
to a property's value are all left out.

Read next
---------

:doc:`link-extractors` for choosing what the spider follows, :doc:`items` for how
an item travels through pipelines, and :doc:`scrapy-differences` for how this
compares with Scrapy, which leaves it to a separate library.
