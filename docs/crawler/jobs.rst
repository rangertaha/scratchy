Jobs: pausing and resuming crawls
=================================

Sometimes, for big sites, it is desirable to pause crawls and resume them
later. The library supports this through a scheduler that survives the
process, which a program opts into: with the ``sqlite`` feature,
``SqliteScheduler`` keeps the pending queue and the set of seen URLs in an
SQLite database in a directory. Without it a crawl needs no database, and its
queue lives only as long as the process.

From the command line
---------------------

.. code:: sh

   gns crawl start https://example.com --depth 3 --db ./crawl.db --output pages.jsonl
   # interrupt with Ctrl-C, then run the same command again
   gns crawl start https://example.com --depth 3 --db ./crawl.db --output pages.jsonl

.. checked-by: the_stated_resume_order_is_the_order_the_queue_hands_out

The second run queues its start URLs again (they bypass the duplicate filter)
and takes requests from the queue by priority, highest first, then oldest
first. A start URL is the newest request of its priority, so it is fetched
after the requests of its own priority the first run left behind, not before
them. Links it discovers that were already seen are skipped. ``--forever``
keeps the process polling the queue when it drains instead of exiting.

A crawl that signs in through its start URLs
--------------------------------------------

A user name and password written in a start URL sign the crawl in to that
URL's origin for the whole crawl (the ``signin`` row of
:doc:`downloader-middleware`). Only a start URL does: credentials in a link
found on a page, or in any other request URL, are taken out and ignored. The
database stores neither them nor the
``Authorization`` header they are sent as, so a resumed run signs in from the
start URLs it is given. The same command, credentials included, resumes signed
in:

.. code:: sh

   gns crawl start https://reader:PASSWORD@example.com/ --db ./crawl.db --output pages.jsonl
   # interrupt with Ctrl-C, then run the same command again

The start URLs are taken before the first queued request is handed out, so
every page the first run left queued is fetched signed in. A resumed run given
the URL without the credentials sends those pages without them, and a site that
asks for them refuses the pages. A password on a command line is visible to
other users of the machine in its process list, and is kept in shell history.

A program resuming from the queue alone, with no start request whose URL
carries the credentials, gives them again before ``Crawler::run``: in the URL of
any start request, which signs in even when the duplicate filter rejects it, or
with ``crawler.context().sign_ins.take_from(&mut url)``.

A directory written by a release from before this still holds the credentials
in the URLs of the requests it queued with them, start URLs in practice. Each
such request loses them when it is handed out, and signs nothing in: a queued
row is not a start request. Given the same start URLs, credentials included,
the resumed run signs their origins in again, and those rows are sent with
that sign-in; without them, the rows are sent signed out, and a site that asks
for the sign-in refuses them. Their credentials count in
``signin/url_credentials_ignored`` unless they are the start URL's own. A
row leaves the directory once its page is acknowledged, but the ``seen`` table
keeps the URL of every request it recorded as that release wrote it, and
nothing rewrites or deletes those rows: the password stays on disk until the
directory is deleted.

Headers a spider sets
---------------------

A header a spider puts on a request is written to the database with it,
``Authorization``, ``Proxy-Authorization`` and ``Cookie`` included, unless the
spider marks its value sensitive (``HeaderValue::set_sensitive``). That is what
lets a resumed run send the header again. **Marking a header sensitive is how
to keep it off disk**: the request read back has no such header, and the
spider or a middleware sets it again. The headers the built-in middlewares add,
the sign-in's ``Authorization`` and the cookie jar's ``Cookie``, are marked and
never written.

A token in a query string is written with the URL, in the queue and the
``seen`` table alike, and nothing takes it out. A secret does not belong
there: send it in a header marked sensitive, or as the start URL's user name
and password, as above.

What a crawl that is killed keeps
---------------------------------

A crawl stopped with Ctrl-C or SIGTERM closes in order and loses nothing. One
that is killed does not close: ``kill -9``, the OOM killer, a service manager's
SIGKILL after its stop timeout, or the second Ctrl-C, which exits at once.
Resuming it delivers every item **at least once**:

- Every item of every page the killed run acknowledged is already in the
  output. The engine deletes a page's row only after the exporters have made
  that page's items durable, which for a file means handed to the operating
  system; see :doc:`feed-exports`.
- A page the killed run had not acknowledged is still queued, and the resumed
  run fetches it again. If its items reached the output before the kill, they
  appear twice. De-duplicate on a field such as ``url`` where that matters.
- A power cut can still lose what the operating system had not yet written to
  the disk.

From the library
----------------

.. code:: rust

   use scratchy::scheduler::SqliteScheduler;

   let scheduler = SqliteScheduler::open("./crawl.db").await?;
   Crawler::builder(spider)
       .scheduler(Arc::new(scheduler))
       .build()?
       .run()
       .await?;

``SqliteScheduler::open(dir)`` keeps ``queue.db`` in the directory ``dir``,
locked against a second process (``.gns-lock``, ``scratchy::lock``);
``SqliteScheduler::memory()`` gives the same behaviour in memory for tests;
``SqliteScheduler::with_db(db, crawl)`` takes a ``db::Db`` another part of
the program opened, as the service hands it its own store's. Every write
goes through the database's one writer connection, and reads through a
pool of readers.

One database holds any number of crawls: every row carries its crawl's key in
a ``crawl`` column, and a scheduler reads and writes only its own crawl's
rows. ``with_db`` takes the key; ``open`` and ``memory`` use
``DEFAULT_CRAWL``, ``default``, so the next ``open`` of a directory, and the
next ``gns crawl start --db`` on it, is the same crawl and resumes it.
``SqliteScheduler::purge(db, crawl, batch)`` deletes one crawl's rows,
``batch`` from each table a call, answering ``true`` once none is left;
``SqliteScheduler::crawls(db)`` lists the crawls a database holds rows of.

Crawls sharing one queue are handed each request once. Each claim names its
scheduler's row in the ``queue_holder`` table, which holds that scheduler's
lease, and each scheduler renews its lease at open, with a claim a third of
the lease after the last renewal, and, while a crawl has it open, every third
of the lease. Once a lease runs out, whichever scheduler over the database
beats or opens next puts that holder's claims back in the queue, so a process
that died loses nothing and nothing about who holds what is kept outside the
database. The lease is ``DEFAULT_CLAIM_LEASE``, ten minutes, for every
constructor; ``SqliteScheduler::with_claim_lease`` changes it, and a lease
shorter than three seconds (``MIN_CLAIM_LEASE``) is raised to that. Opening a
directory first forgets every holder recorded in it, since its lock proves no
other process is using it, so the first open after a crash hands the dead
run's requests out again at once rather than after a lease.

Two crawls in one process share a directory through
``SqliteScheduler::share``, which gives a second scheduler, with a holder of
its own, over the same database, or by sharing one ``Arc`` of its scheduler; a
second ``SqliteScheduler::open`` of the directory is refused. A request a
crawl leaves claimed for a later run, as it does one the spider could not
handle, goes back to the queue when the last crawl open on that scheduler
closes, or when the scheduler is dropped without closing, or, if the process
dies, once its lease runs out.
That count of open crawls rests on each ``Scheduler::close`` following an
``open`` of the same crawl, which the engine keeps: a crawl whose opening stops
before it reaches the scheduler, because an extension fails to open or the
crawl is cancelled, does not close it. A program that calls ``open`` and
``close`` itself must pair them the same way. A close with no open of its own
counts another crawl's open down, and when that makes the last close, what the
other crawl holds goes back to the queue and is handed out again.

.. _j-sqlite:

One writer
~~~~~~~~~~

- No conflicts. A claim, a lease or a batch is one statement or one
  ``BEGIN IMMEDIATE`` transaction on the writer, and no other write runs
  between its read and its write, so two schedulers are never handed one
  request and nothing is retried.
- Few statements. A claim is one ``UPDATE ... RETURNING`` (two, in one
  transaction, when it renews its holder's lease); a batch of
  acknowledgements one ``DELETE``; a chunk of offered links three (the
  ``queue_seen`` depths read, the ``queue_seen`` rows written, the requests
  queued).
- Typed columns. A row that does not fit its table is one nobody wrote; a
  payload that no longer reads as a ``Request`` is quarantined.

Its tables are SeaORM entities (``crawl/src/scheduler/sqlite/table.rs``),
made, each one that is not there, by ``SqliteScheduler::define`` in one
transaction; :doc:`data-model` describes each.

Opening a large directory
-------------------------

Opening a directory forgets the holders recorded in it and releases their
claims in one statement over the index of claims by holder
(``queue_request_holder``), so its cost follows the claims to release, not the
length of the queue.

Requests the spider cannot handle
---------------------------------

A queued request names the callback it was built for. When the running build
has no callback under that name, because it was renamed since the request was
queued or the request was built with a misspelt one, the spider refuses the
request with ``Error::Unhandled``. The engine counts it in
``engine/requests_unhandled``, keeps its row for a later run instead of
deleting it, and closes the crawl with an error. Put the callback back and
resume, and the request is fetched and parsed. A refused response is not a
scraped page, so it does not count against ``close_spider_page_count``.

A row is not kept for ever. When the third run cannot handle it
(``scratchy::scheduler::sqlite::UNHANDLED_LIMIT``), ``SqliteScheduler``
quarantines it: the row stays in the database but is no longer handed out, its
URL is logged once at ``warn``, and it is counted in
``engine/requests_quarantined``. The run that quarantines it still closes with an
error. Later runs never meet it, so they close for their own reason.

A quarantined row has ``poisoned`` set, like a row whose stored request can no
longer be read; only a row quarantined this way has an ``unhandled`` count of
the limit. Run the statements below with ``sqlite3`` on ``queue.db`` while no
crawl has the directory open. A directory holds the one crawl ``default``; in
a database several crawls share, add ``AND crawl = '<key>'`` to each
``WHERE`` to touch one crawl's rows.

List them:

.. code:: text

   SELECT url, unhandled FROM queue_request
   WHERE poisoned AND unhandled > 0;

Return them to the queue, once the build handles their callback again:

.. code:: text

   UPDATE queue_request SET poisoned = 0, unhandled = 0, pending = 1,
     claimed = NULL, claim = NULL, holder = NULL
   WHERE poisoned AND unhandled > 0;

A request whose stored callback name is wrong is never handled, and a corrected
request for the same page shares its fingerprint, so the duplicate filter drops
it. Delete the rows and forget their fingerprints, and the corrected requests
are accepted the next time the crawl builds them:

.. code:: text

   DELETE FROM queue_seen WHERE (crawl, fingerprint) IN
     (SELECT crawl, fingerprint FROM queue_request
      WHERE poisoned AND unhandled > 0);
   DELETE FROM queue_request WHERE poisoned AND unhandled > 0;

What is and is not preserved
----------------------------

.. _f-distributed:

.. figure:: ../_static/imgs/jobs.svg
   :alt: Idle decision tree and the resume path: a crawl with --db stops, the queue and seen tables persist, the next process reopens them and continues
   :figclass: dgm
   :target: ../_static/imgs/jobs.svg

   **Idle is a decision, resume is a side effect.** Nothing in the engine knows
   about resuming; it falls out of the scheduler surviving the process and
   start requests bypassing the filter.

The two scheduler implementations, their tables and their bounds are described in :doc:`scheduler` and :doc:`data-model`.
