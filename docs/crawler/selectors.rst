Selectors
=========

.. figure:: ../_static/imgs/selectors.svg
   :alt: A response body is decoded by charset, parsed with scripting off into an Html tree, and CSS selectors pick elements whose text and attributes become values; XPath, JSON and links read the response directly
   :figclass: dgm
   :target: ../_static/imgs/selectors.svg

   **From bytes to values.** The body is decoded by the first charset source
   that applies, parsed once with scripting off, and CSS selectors pick
   elements whose text and attributes are the values; XPath, JSON and links
   are methods on the response itself.

The crawl library parses HTML with the `scraper <https://docs.rs/scraper>`__ crate
(html5ever underneath) and exposes a thin layer over it in
``crawl/src/selector.rs``.

Pages are parsed with scripting disabled, as a browser without JavaScript
parses them, since the crawler runs none: the contents of ``<noscript>`` are
elements to select from, not text, as they are to Scrapy's lxml.

Compiling a selector
--------------------

.. code:: rust

   use scratchy::prelude::*;

   let headlines = css("article h2 a")?;      // Result<scraper::Selector>

``css()`` converts a selector parse error into the crate's ``Error::Selector``,
so a typo fails the ``parse`` call with a readable message instead of a panic.

A page title is not a selector away. ``title`` also matches the ``<title>`` of
an inline SVG icon, and ``head > title`` misses a real title whenever the
parser has moved it into ``<body>``, which it does when a ``<div>``, an
``<img>`` or stray text comes before it in the head. A browser's title is the
first ``<title>`` in the HTML namespace, wherever it sits; that is the rule
``LinkSpider`` records its ``title`` by.

Selecting from a response
-------------------------

.. code:: rust

   let doc = response.html();                  // scraper::Html, decoded by charset
   for a in doc.select(&css("article h2 a")?) {
       let text = a.inner_text();              // all descendant text, trimmed
       let href = a.attr_string("href");       // Option<String>
   }

``ElementExt`` adds ``inner_text()`` and ``attr_string()`` to ``scraper::ElementRef``;
everything else on the element is ``scraper``'s own API (``value()``, ``text()``,
``children()``, nested ``select()``).

Links
-----

``Response::links()`` returns every absolute ``http(s)`` URL from ``<a href>`` in
document order, de-duplicated, with fragments removed, resolved against the
document's ``<base href>`` where it declares one.

``Response::follow(href)`` resolves one ``href`` and returns a ``GET`` request. It
fails for a scheme the downloader cannot fetch, so an everyday
``href="javascript:void(0)"`` is an error rather than a wasted request;
``follow_all`` does the same for an iterator and drops those silently, which is
usually what a spider wants.

``follow`` resolves against the response URL, because it cannot see a
``<base href>`` without parsing the body. When the parsed document is already
in hand, ``Response::follow_in(&doc, href)`` honours the base, and
``Response::base_in(&doc)`` returns whichever base applies: the first
``<base href>`` in the document. One inside a ``<template>`` does not count,
because a browser keeps a template's contents out of the document; Scrapy,
which reads the markup without that distinction, would honour it.

``links()`` gives every anchor and nothing else. To narrow the list — by
pattern, by domain, by region of the page — or to get the anchor text with each
URL, use :doc:`link-extractors`.

Decoding
--------

``Response::text()`` decodes the body with the charset declared in
``Content-Type``. When the header names none, the first kilobyte of the body is
scanned for a ``<meta charset>`` declaration, as a browser does; a byte-order
mark beats both, and UTF-8 with replacement characters is the last resort.
That order matters for more than the text: a link whose path holds non-ASCII
characters decoded wrongly becomes a request for a URL that never existed.

The body is decoded once: ``text()`` returns an ``Arc<str>`` shared by every
later call and every clone of the response, and the crate's own readers (the
meta-refresh middleware, ``Response::document`` and
``Response::read_document``) read that one text. ``read_document`` keeps the
tree it parsed with the response too, so the spider after the meta-refresh
middleware reads the tree the middleware built rather than parsing the page
again. A response whose ``body`` or ``Content-Type`` is replaced is decoded
and parsed afresh.

XPath
-----

With the ``xpath`` feature, on the same libxml2 engine Scrapy reaches through
lxml:

.. code:: rust

   for heading in response.xpath("//article//h2/text()")? {
       println!("{heading}");
   }
   let hrefs = response.xpath_attr("//a", "href")?;

``xpath()`` returns the text of each matched node and ``xpath_attr()`` one
attribute of each, skipping matches that do not carry it. The parser is the
HTML one, so tag soup is handled the way a browser handles it rather than
rejected the way an XML parser would.

The feature is off by default because libxml2 is a C library: it has to be
installed to build against, and on Windows it comes through vcpkg. Nothing
else changes when it is off, and the cross-platform CI matrix stays free of
it; a dedicated Linux job covers the feature.

JSON
----

``Response::json::<T>()`` deserialises a whole body into a type you name.
``Response::json_path()`` is the other half, for pulling pieces out of a
document whose shape you do not want to describe:

.. code:: rust

   for title in response.json_path("$.articles[*].title")? {
       println!("{title}");
   }

Expressions follow RFC 9535, so ``$`` is the document, ``.name`` a field,
``[*]`` every element and ``[?@.n > 2]`` a filter. An expression matching
nothing returns an empty vector; a malformed one is an error.

What is not here
----------------

There is no ``re()`` helper: use the ``regex`` crate on ``inner_text()`` or
on ``text()`` when a selector is not enough.
