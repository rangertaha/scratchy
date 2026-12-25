Jobs: pausing and resuming crawls
=================================

Sometimes, for big sites, it is desirable to pause crawls and resume them
later. scratchy's scheduler, ``MemoryScheduler``, keeps the pending queue and
the set of seen URLs in memory, so they last only as long as the process. A
durable queue is not part of scratchy. A program that needs to resume a crawl
supplies a ``Scheduler`` of its own that stores them (:doc:`scheduler`): the
trait's ``open``, ``ack`` and ``persistent`` are there for it. ``scratchyd``, the
service in this repository, is such a program: its queue is in SQLite.

Stopping a crawl
----------------

Cancelling the crawl's token (``Crawler::cancellation_token``), as a program
might from a Ctrl-C handler, closes the crawl in order: the engine stops
handing out requests, finishes the pages in flight, and closes the exporters
and extensions. With ``MemoryScheduler`` the requests still queued are lost
with the process.

A crawl that signs in through its start URLs
--------------------------------------------

A user name and password written in a start URL sign the crawl in to that
URL's origin for the whole crawl (the ``signin`` row of
:doc:`downloader-middleware`). Only a start URL does: credentials in a link
found on a page, or in any other request URL, are taken out and ignored. No
queue stores them or the ``Authorization`` header they are sent as, so a
crawl resumed from a queue of a program's own signs in from the start URLs it
is given.

A program resuming from the queue alone, with no start request whose URL
carries the credentials, gives them again before ``Crawler::run``: in the URL of
any start request, which signs in even when the duplicate filter rejects it, or
with ``crawler.context().sign_ins.take_from(&mut url)``.

Headers a spider sets
---------------------

A header a spider puts on a request is serialised with it,
``Authorization``, ``Proxy-Authorization`` and ``Cookie`` included, unless the
spider marks its value sensitive (``HeaderValue::set_sensitive``). That is what
lets a resumed run send the header again. **Marking a header sensitive is how
to keep it out of a stored queue**: the request read back has no such header,
and the spider or a middleware sets it again. The headers the built-in
middlewares add, the sign-in's ``Authorization`` and the cookie jar's
``Cookie``, are marked and never written.

A token in a query string is written with the URL, and nothing takes it out.
A secret does not belong there: send it in a header marked sensitive, or as
the start URL's user name and password, as above.

Requests the spider cannot handle
---------------------------------

A queued request names the callback it was built for. When the running build
has no callback under that name, because it was renamed since the request was
queued or the request was built with a misspelt one, the spider refuses the
request with ``Error::Unhandled``. The engine counts it in
``engine/requests_unhandled``, asks the scheduler what to do with it
(``Scheduler::unhandled``), and closes the crawl with an error. A refused
response is not a scraped page, so it does not count against
``close_spider_page_count``. A scheduler that persists keeps the request for a
later run, and should stop handing it out after a few runs, or a request no
build can handle closes every crawl with an error.

What is and is not preserved
----------------------------

.. figure:: ../_static/imgs/jobs.svg
   :alt: Idle decision tree and the resume path: a crawl over a scheduler that persists stops, its queue and seen set outlive the process, the next process reopens them and continues
   :figclass: dgm
   :target: ../_static/imgs/jobs.svg

   **Idle is a decision, resume is a side effect.** Nothing in the engine knows
   about resuming; it falls out of the scheduler surviving the process and
   start requests bypassing the filter.

The scheduler, its structures and its bounds are described in :doc:`scheduler`
and :doc:`data-model`.
