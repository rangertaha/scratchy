Spiders
=======

Spiders are user code: where to start, how to parse a response into items
and follow-up requests, and what to do when the queue runs dry. The engine
handles concurrency, throttling, duplicate detection, depth and retries; a
spider never needs to.

.. _c-spider:

**Responsibility.** User code: where to start, how to parse a response into
items and follow-up requests, and what to do when the queue runs dry.

.. figure:: ../_static/imgs/spiders.svg
   :alt: Spider trait hooks in lifecycle order and LinkSpider's parse output
   :figclass: dgm
   :target: ../_static/imgs/spiders.svg

   **Five hooks, one of which runs concurrently.** ``parse`` is called from up
   to ``concurrent_requests`` workers at once, which is why the trait demands
   ``Send + Sync`` and why a spider keeps its own state behind a mutex or an
   atomic.

.. rst-class:: spec

:Where it lives: ``crawl/src/spider.rs`` (trait, ``Output``, ``CloseReason``),
   ``crawl/src/spiders/link.rs``, ``crawl/src/spiders/rule.rs``.
:Interface: Required: ``name``, ``start_requests``, ``parse``. Optional:
   ``allowed_domains``, ``idle``, ``opened``, ``closed``. Output helpers:
   ``Output::item(&T)``, ``From<Request>``, ``From<Item>``.
:Invariants: The engine, not the spider, sets depth (depth middleware) and
   decides duplicates (scheduler). A spider that wants a page again must say
   ``without_filter()``.
:Failure modes: ``parse`` error → ``SpiderError`` signal, page counted as
   received, nothing scheduled from it. ``idle`` error → logged, treated as "no
   more work". ``start_requests`` error → crawl never opens
   (``CloseReason::Error``).
:Bounds: None on size. A ``parse`` that returns 10,000 requests enqueues 10,000
   requests. Time: ``opened`` and ``idle`` have no limit and end at a cancel
   (the crawl closes as cancelled). ``parse`` has no limit while the crawl
   runs; once the crawl loop has ended, it gets ``engine::WORKER_DRAIN_LIMIT``
   = 5 s, then is cancelled at its next ``.await``, counted in
   ``engine/hooks_given_up``, and its request goes back to the queue.
   ``closed`` gets ``engine::PLUGIN_CALL_LIMIT`` = 60 s, then is aborted and
   logged; it cannot change the close reason either way.
:Extension point: Implement the trait; that is the whole point of the crate.
   ``Request::callback`` and ``Response::callback()`` exist so a spider can
   route to different parsers by name, but the engine never dispatches on it:
   ``parse`` must match on it itself, or the spider can be a ``RuleSpider``,
   which does.

.. _rule-based-spiders:

Rule-based spiders
------------------

A crawl usually wants different things from different links on the same page:
follow the paging, scrape the products, ignore the rest. Written by hand in
``parse``, that is an ``if`` per kind of link, and a link two of the branches
accept is requested once per branch. ``RuleSpider``, in
``crawl/src/spiders/rule.rs``, turns the branches into data. It is the
equivalent of Scrapy's `CrawlSpider
<https://docs.scrapy.org/en/latest/topics/spiders.html#crawlspider>`__ and uses
its vocabulary.

.. code:: rust

   use scratchy::prelude::*;
   use scratchy::spiders::{Rule, RuleSpider};

   let spider = RuleSpider::builder("books")
       .start_urls(["https://books.toscrape.com/"])?
       // Each book's title link: scraped by "book", not followed out of.
       .rule(
           Rule::new(LinkExtractor::new().restrict_css(["article.product_pod h3"])?)
               .callback("book"),
       )
       // The "next" button: no callback, so only walked through.
       .rule(Rule::new(LinkExtractor::new().restrict_css(["li.next"])?))
       .callback("book", |response| {
           let doc = response.html();
           // ... read the page, return items
           Ok(vec![])
       })
       .build()?;

The complete version of this example, compiled as a doc test, opens the
documentation of ``scratchy::spiders::rule``.

Rules
~~~~~

A ``Rule`` is a :doc:`link extractor <link-extractors>` plus what to do with the
links it finds. All the filtering — patterns, domains, CSS regions — is the
extractor's; the rule only adds:

============================= ================================================================
Method                        Does
============================= ================================================================
``callback(name)``            Sends the pages this rule reaches to the callback of that name.
``follow(bool)``              Whether the rules run again on those pages.
``process_link(closure)``     Rewrites a claimed link, or returns ``None`` to drop it.
============================= ================================================================

Rules are tried in the order they were added, and **the first rule whose
extractor accepts a link claims it**. The link is requested once, by that rule,
whatever the rules below would have said, so narrow rules go above broad ones.
"The same link" means the same request fingerprint, which is what the duplicate
filter compares, so two rules that spell one URL's query differently still make
one claim. A link ``process_link`` rewrites is claimed under its new URL as well.

``follow`` defaults to ``true`` for a rule with no callback and ``false`` for a
rule with one, as in Scrapy. A rule without a callback produces nothing, so the
only reason to have it is to walk through its pages; a rule with a callback
names a leaf, whose own links are mostly the site's navigation. The default is
resolved when the rule is used, so ``.callback("x").follow(true)`` and
``.follow(true).callback("x")`` mean the same.

Callbacks
~~~~~~~~~

A rule names its callback and the builder registers it:

- ``callback(name, closure)`` takes a synchronous closure, which is what parsing
  needs.
- ``handler(name, value)`` takes a type implementing the ``Callback`` trait, for
  a callback that has to ``.await`` something or keeps its state in fields.

Both have the signature of ``Spider::parse``, so a branch moves out of a
hand-written ``parse`` unchanged.

The name is written into ``Request::callback`` and read back with
``Response::callback()``, the field that already existed for routing a response
to a parser. A function cannot be used instead, because a request can be
persisted by the scheduler and picked up by a later run, and a name is what
survives being written to a database. For the same reason the rule's ``follow``
decision travels with the request rather than an index into the rule list: a
crawl resumed after the rules were edited would look up a different rule.

A name is not checked by the compiler, so ``build()`` checks it: a rule or a
start request naming a callback nothing is registered under fails with
``Error::Config``. Without that check a typo costs a whole crawl that fetches
every page, parses none of them, and reports success.

How each response is handled
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Everything is decided by the request that fetched the page:

=============================================== ============================================ =====================
The request                                     What runs on the page                        Rules run on the page
=============================================== ============================================ =====================
was built by a rule                             that rule's callback, if it named one        if the rule follows
names no callback and was not built by a rule   ``parse_start_url``, if one is registered    yes
names a callback and was not built by a rule    that callback                                no
=============================================== ============================================ =====================

The second row is the start URLs. It is also any request a callback builds
without naming a callback, which Scrapy handles the same way. The third row is a
request a callback built for one particular parser, and the rules keep out of
it, as they do in Scrapy: running them there would widen the crawl every time a
callback followed one link by hand. ``parse_start_url`` is optional; without it
a start page yields no items and is still run through the rules.

A request naming a callback nothing is registered under is refused with
``Error::Unhandled``. ``build`` cannot catch every such name, because the
persistent queue stores the name with each request: a crawl interrupted with
requests naming ``product``, and resumed after that callback was renamed, pops
requests nothing in the new build can parse. The engine counts each one in
``engine/requests_unhandled``, leaves it queued rather than acknowledging it,
and closes the crawl with an error, so putting the name back and resuming
fetches those pages. A refused response does not count against
``close_spider_page_count``. A request no build handles costs one download and
a failed run per resume, until the third such run, when the persistent queue
quarantines it; :doc:`jobs` shows how to return quarantined requests to the
queue, or forget them so a corrected request is accepted.

The rules run only on markup, and not on a page nested too deeply to parse
safely, using the same two guards as ``LinkSpider``, ``MetaSpider`` and the
meta-refresh middleware: one routine decides for all of them.

Pages are parsed with scripting disabled, as a browser without JavaScript
parses them, since the crawler runs none. The links inside ``<noscript>``,
such as the "Next page" link a listing offers clients without scripts, are
extracted and followed like any other, by the rules and by ``LinkSpider`` and
``MetaSpider``, as Scrapy's lxml extracts them. ``Response::html`` gives a
spider the same tree.

What the rules do not bypass
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A rule builds an ordinary ``GET``. It is not exempt from the duplicate filter,
it is not a seed, and its depth is whatever the depth middleware says, so the
offsite filter, ``depth_limit`` and the duplicate filter apply to it as they do
to any spider's requests. ``allowed_domains`` defaults to the hosts of the start
URLs, as it does for ``LinkSpider``; pass an empty list to allow every host.

The start URLs given to ``start_urls`` are exempt from the duplicate filter, as
in Scrapy, and that exemption is what lets the engine mark them as seeds. A
start URL that redirects to another host is followed there because it is a
seed, and its landing page is still handled as a start page. A request given to
``start_request`` is used exactly as built.

Two request metadata keys are written by a rule, and neither is cleared when a
redirect or a retry resets a request for its next hop, because a redirected
product link is still a product link:

================= ===========================================================
Key               Holds
================= ===========================================================
``rule_follow``   The rule's ``follow`` decision. Its presence also marks the
                  request as built by a rule.
``link_text``     The anchor text of the link, when it had any. The name is
                  Scrapy's.
================= ===========================================================

How it differs from Scrapy's ``CrawlSpider`` is listed in
:doc:`scrapy-differences`.
