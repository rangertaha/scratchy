Link extractors
===============

.. figure:: ../_static/imgs/link-extractors.svg
   :alt: A LinkExtractor built from chained rules turns a response into Link values carrying url, text, fragment and nofollow; the spider turns the ones it wants into requests, while Response::links returns every anchor with no rules
   :figclass: dgm
   :target: ../_static/imgs/link-extractors.svg

   **Rules in, links out, requests left to the spider.** A ``LinkExtractor``
   is built once from chained rules and hands back ``Link`` values; the spider
   decides which become requests. ``Response::links`` is the rule-free
   alternative.

A link extractor pulls the links a crawl cares about out of a page.
``Response::links()`` answers a different question — every ``<a href>`` on the
page — and a real crawl almost never wants all of them. ``LinkExtractor``, in
``scratchy/src/linkextractor.rs``, is where the rules that narrow that list
live, so that every spider does not write its own copy of them in ``parse``.

It is modelled on `Scrapy's link extractor
<https://docs.scrapy.org/en/latest/topics/link-extractors.html>`__ and uses the
same vocabulary.

Building one
------------

.. code:: rust

   use scratchy::prelude::*;

   let extractor = LinkExtractor::new()
       .allow([r"/product/\d+"])?          // regular expressions, on the absolute URL
       .deny([r"/product/\d+/reviews"])?
       .restrict_css(["div#catalogue"])?   // only look in these regions
       .canonicalize(true);                // sort the query, drop an empty one

The methods take ``self`` and return it, so they chain. The ones that compile
something — a regular expression, a CSS selector, a tag name — return
``Result``, so a typo fails once where the extractor is built rather than
silently matching nothing on every page of the crawl.

An extractor built with ``LinkExtractor::new()`` and nothing else reads ``href``
from ``<a>`` and ``<area>``, filters nothing, and drops duplicates. Those are
Scrapy's defaults.

Extracting
----------

.. code:: rust

   for link in extractor.extract(&response) {
       println!("{} -> {} (nofollow: {})", link.text, link.url, link.nofollow);
   }

   let doc = response.html();              // already parsed? do not pay twice
   let links = extractor.extract_in(&response, &doc);

``extract`` parses the body; ``extract_in`` takes a document you already have.
This is the same split as ``Response::links()`` and ``Response::links_in(&doc)``,
and parsing is the expensive part of handling a page, so a spider that is also
scraping the page should use the second.

Both see a page as a browser without JavaScript sees it: the body is parsed
with scripting disabled, so an ``<a href>`` inside ``<noscript>`` is extracted
like any other, as it is by Scrapy. A parser that runs scripts keeps a
``<noscript>``'s contents as text, and its links would never be found.

Each ``Link`` carries more than an address, because a rule-based crawl decides
what to do with a link from more than its address:

=============== ===========================================================
Field           Holds
=============== ===========================================================
``url``         The absolute ``http(s)`` URL, fragment removed.
``text``        The element's text, trimmed, and cut at ``linkextractor::MAX_LINK_TEXT_BYTES`` (1 KiB) on a character boundary. Empty for ``<area>``.
``fragment``    The fragment that was stripped from ``url``, without its ``#``.
``nofollow``    Whether the element carried ``rel="nofollow"``.
=============== ===========================================================

``nofollow`` is recorded, not acted on: whether to honour it is a crawl policy,
and the extractor is not the place that decides policy.

The settings
------------

====================== =============== ==========================================================
Method                 Default         Does
====================== =============== ==========================================================
``allow(patterns)``    none            Keep only URLs matching one of these regular expressions.
``deny(patterns)``     none            Drop URLs matching any of them. Beats ``allow``.
``restrict_css(sels)`` none            Look only inside the regions matching these selectors.
``tags(names)``        ``a``, ``area`` Elements that may carry a link.
``attrs(names)``       ``href``        Attributes read from those elements.
``canonicalize(bool)`` ``false``       Sort the query and drop an empty one before comparing.
``unique(bool)``       ``true``        Drop repeats, keeping the first occurrence.
====================== =============== ==========================================================

An empty list means "no restriction", not "match nothing". An extractor that
was never given an ``allow`` pattern must not drop every link, because the
no-argument extractor is the useful default; ``deny`` is how you exclude.

Patterns are matched anywhere in the absolute URL, not anchored to it, so
``r"/product/\d+"`` matches ``https://example.com/shop/product/12``. Anchor with
``^`` and ``$`` when that matters.

The order the rules apply in
----------------------------

.. figure:: ../_static/imgs/link-extractors-order.svg
   :alt: The six steps a link extractor applies to each candidate, in order: find candidates, resolve and drop the fragment, drop unfetchable schemes, canonicalise, apply the pattern rules, drop repeats
   :figclass: dgm
   :target: ../_static/imgs/link-extractors-order.svg

   **Six steps, in this order, for every candidate.** A URL any step rejects is
   dropped without a trace; what survives comes back in document order.

Order matters, because a filter that runs too early sees a different URL from
the one the crawl will fetch.

#. Candidate elements are found (``tags`` × ``attrs``), in document order,
   narrowed to the ``restrict_css`` regions if there are any. Names are
   matched the way the markup matches them: without regard to ASCII case on an
   HTML element, so ``attrs(["HREF"])`` reads ``href``, and exactly on SVG and
   MathML inside the page, whose names keep their case (MathML's
   ``definitionURL``). Two spellings of one attribute read it once. A region's own
   element counts as inside it, so ``restrict_css(["a.next"])`` selects that
   anchor.
#. Each attribute value is resolved against the document's base — the response
   URL, or a declared ``<base href>`` — and its fragment is removed, because
   ``page#a`` and ``page#b`` are one download. The resolution is
   ``host::join``, which drops a link whose URL would be longer than
   ``host::MAX_URL_BYTES`` (8 KiB), so a long ``<base href>`` cannot make each
   link cost its length again.
#. Schemes the downloader cannot speak are dropped, so an everyday
   ``href="javascript:void(0)"`` on a control that is not really a link costs
   nothing.
#. The URL is canonicalised, if ``canonicalize`` is on.
#. ``allow`` and ``deny`` are applied. They see the final URL, the one a
   request would be made for, so a pattern written against what the crawl
   logs actually matches. Which hosts a crawl goes to is not the extractor's
   to say: the spider's allowed domains decide that for every link alike, in
   the offsite middleware (``scratchy::host``).
#. Duplicates are dropped, if ``unique`` is on, keeping the first.

The result is in document order whatever order the ``restrict_css`` selectors
were given in. Collecting each region's links in turn would report the second
region's before the first's, and a spider that takes the first link as "next
page" would then walk the site backwards.

Canonicalisation
----------------

.. figure:: ../_static/imgs/link-extractors-canonical.svg
   :alt: One canonicalize routine sorts the query, removes empty parameters and upper-cases escapes, drops credentials and the fragment, and keeps every other byte; the link extractor and the request fingerprint both call it
   :figclass: dgm
   :target: ../_static/imgs/link-extractors-canonical.svg

   **What canonicalising changes, and what it keeps.** Three numbered changes,
   plus the credentials and fragment it drops; every other byte stays. The
   request fingerprint runs the same routine.

``canonicalize(true)`` sorts the query parameters and removes a query that ends
up empty, so ``?b=2&a=1`` and ``?a=1&b=2`` become one URL and are fetched once,
and ``page?`` and ``page`` are one URL. The fragment is removed either way.

It is off by default because it rests on one assumption: that the query is a
list of parameters separated by ``&`` whose order does not matter. A server is
free to disagree and treat a re-ordered query as a different resource.

Beyond that assumption nothing is rewritten, because the canonical URL is the
one the crawl requests, not just a key for the duplicate set. A user name and
password in the URL are dropped along with the fragment, and exactly three
things change:

- Parameters are sorted by the text before the first ``=``, then the text after
  it, then the whole parameter, so ``?flag&flag=`` and ``?flag=&flag`` are one
  URL too.
- Empty parameters, the nothing in ``a=1&&b=2`` or after a trailing ``&``, are
  removed. A query left with none is removed, so ``page?&`` is ``page``.
- Percent-escapes are upper-cased, ``%fc`` to ``%FC``. Both spell the same byte,
  and RFC 3986 section 6.2.2.1 calls them equivalent.

Everything else is kept byte for byte. Nothing is decoded, so ``M%FCnchen``, a
Latin-1 escape that is not valid UTF-8, stays ``M%FCnchen`` rather than becoming
the escape for U+FFFD. ``%20`` is not turned into ``+``, a parameter written
without ``=`` does not gain one, and ``%61`` is not rewritten as ``a``: each of
those is a different request to some server. The price is that two spellings a
form decoder reads as one, ``?q=a+b`` and ``?q=a%20b``, are downloaded twice. A
duplicate download is the cheaper mistake. Running it twice gives the same URL
as running it once.

The request fingerprint, which the duplicate filter compares, uses this same
canonical form whether or not an extractor canonicalises, because both call one
routine. So a pair of URLs an extractor hands back as different is never
filtered as one download, and a ``RuleSpider`` claims a link under the same
answer the duplicate filter gives.

Compared with Scrapy
~~~~~~~~~~~~~~~~~~~~

Scrapy's link extractor canonicalises with ``w3lib.url.canonicalize_url``. The
two agree on sorting by key and then value, on dropping empty parameters, on
upper-case escapes, on removing the fragment, and on keeping bytes that are not
UTF-8: w3lib parses the query to bytes precisely so that ``M%FCnchen``
survives; both upper-case the path's escapes too. w3lib goes further in four
places, and crawl deliberately does not:

- It re-encodes the query as a form, so ``%20`` becomes ``+`` and ``/`` and
  ``:`` in a value become ``%2F`` and ``%3A``; ``%61`` is decoded to ``a``.
- It gives a parameter with no value an ``=``, so ``flag`` becomes ``flag=``.
- It treats ``;`` as a separator as well as ``&``, so ``a=1;b=2`` becomes
  ``a=1&b=2``.
- It decodes the path's escapes of unreserved characters, ``%7e`` to ``~``.

Each merges spellings a form decoder treats as one, and each changes the request
made to a server that reads the raw URL.

What it does not do
-------------------

It extracts and filters; it does not schedule. Turning a ``Link`` into a request
is the caller's job:

.. code:: rust

   let requests: Vec<Request> = extractor
       .extract_in(&response, &doc)
       .into_iter()
       .filter(|link| !link.nofollow)
       .map(|link| Request::from_url(link.url))
       .collect();

The offsite and depth middlewares still apply their own policy afterwards. That
separation is what makes an extractor testable on a string of HTML with no
crawl attached.

Feed autodiscovery
------------------

A site that publishes a feed says so in its ``<head>``, with
``<link rel="alternate" type="application/rss+xml" href="...">``.
``scratchy::discover::feeds(html, &page)`` returns those addresses, resolved
against the page's base (its ``<base href>`` when it declares one, else
``page``, its URL, as a browser resolves them): the links whose ``rel`` includes ``alternate`` and
whose ``type`` is RSS, Atom or JSON Feed (``application/feed+json``, or
``application/json`` when the ``href`` names a feed). They come in page
order, each once, and only ``http`` and ``https`` addresses.

The page is untrusted, so the function is bounded: it reads the first
1 MiB of the text (``discover::MAX_BYTES``), parses it with the crate's
guarded parse, and returns at most 50 URLs (``discover::MAX_FEEDS``). A
page that is not HTML, is cut off or is a flood of ``<link>`` tags gives
what it holds, and never panics. It parses the text itself, so a caller on
an async worker runs it off the worker.

Read next
---------

:doc:`selectors` for the CSS layer underneath, :doc:`request-response` for
``Response::links``, ``follow`` and ``base_in``, and :doc:`spiders` for where a
spider puts the extractor it built.
