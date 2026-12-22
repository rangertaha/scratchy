Scheduler
=========

The scheduler decides which request is downloaded next and refuses ones
already seen. It is a trait with three required methods, so a queue can live
outside the process. The default, ``MemoryScheduler``, keeps a priority heap
in memory and needs nothing else. A program that wants a queue that survives
restarts gives the builder another; the library's own is
``SqliteScheduler``, behind the ``sqlite`` feature, which is off by
default:

.. code:: rust

   Crawler::builder(spider)
       .scheduler(Arc::new(SqliteScheduler::open("crawl.db").await?))

.. _c-scheduler:

**Responsibility.** Decide which request is fetched next and refuse ones
already seen. Two implementations: a process-local heap, the default, and an
opt-in SQLite scheduler that survives restarts.

.. figure:: ../_static/imgs/scheduler.svg
   :alt: The Scheduler trait and its two implementations, the default memory heap and the opt-in SQLite tables of the sqlite feature, with enqueue and next paths
   :figclass: dgm
   :target: ../_static/imgs/scheduler.svg

   **Same contract, different lifetimes.** Both record a fingerprint on every
   enqueue and reject only when the request is not marked ``dont_filter``. The
   SQLite variant pays a transaction per chunk of requests for the ability to stop the
   process and pick the queue up later.

.. rst-class:: spec

:Where it lives: ``crawl/src/scheduler/{mod,memory,dupefilter}.rs`` and
   ``crawl/src/scheduler/sqlite/``, the last only with feature ``sqlite``.
:Interface: The trait above.
   ``MemoryScheduler::with_filter(Arc<dyn DupeFilter>)`` swaps the filter.
   ``SqliteScheduler::{open, memory, with_db, share, with_claim_lease, clear, seen_len, db, crawl}``,
   and over a database rather than a scheduler
   ``SqliteScheduler::{define, crawls, purge}``.
:Crawls: One database holds any number of crawls. Every row carries the key
   of its crawl in a ``crawl`` column, every index leads with it, and every
   query is scoped by it, so the schedulers of one crawl share a queue and a
   duplicate set and those of two never see each other's rows.
   ``with_db(db, crawl)`` names the crawl; ``open`` and ``memory`` use
   ``DEFAULT_CRAWL``, so a crawl started again on a directory, as
   ``gns crawl start --db`` does, resumes. ``SqliteScheduler::purge`` deletes
   one crawl's rows a bounded batch at a time, and ``crawls`` lists the crawls
   a database holds rows of (the ``queue_crawl`` table, a row per crawl). A
   program running many crawls can keep every crawl's queue in one database
   this way, keyed by the crawl, and purge its rows at its end, as the gns
   service does with its runs.
:Inputs and outputs: In: ``Request``\ s from the engine's ``schedule()``. Out:
   one request per ``next()``. Persists: the SQLite variant writes its
   tables on every call; the memory variant persists nothing.
:Invariants it owns: No URL is fetched twice unless a request asks
   (``dont_filter``), or it is offered again at a strictly smaller depth than
   it was recorded at. The duplicate record keeps the smallest depth a URL was
   offered at (``Sighting`` in ``dupefilter.rs``): a sighting at the same or a
   greater depth is a duplicate, and one at a smaller depth lowers the record
   and is accepted. While the URL still waits in the queue, that lowers the
   depth the waiting request is handed out at and queues no second copy; once
   it has been handed out, it is queued again at the new depth. So a page is
   crawled at the depth of its shortest path, whichever path reached it first:
   when the record kept no depth, a page reached first through a longer path,
   because its shorter parent was slow or answered 500 and its retry was queued
   behind deeper work, kept the longer depth, and under ``depth_limit`` the
   links the shortest path reaches were cut. The depth only goes down, so a URL
   is accepted again at most once per level it improves by, and never past the
   limit. In SQLite the record is the ``queue_seen`` row's ``depth``,
   lowered by one conditional write in the enqueue, never a read and then a
   write; the claim hands a request out at it. An offer is stored once: the
   engine writes an offer id on each request it enqueues
   (``request::OFFER_KEY``) and keeps it when it offers a call it gave up on
   again, and a scheduler stores nothing for an exempt request whose offer it
   stored before (the ``queue_offer`` table in SQLite, a set beside the heap
   in memory), where the duplicate set refuses an ordinary one. A
   ``SqliteScheduler`` call is a transaction a chunk of requests, not one for
   the call, so a call that fails part way leaves the chunks before it
   stored, and the offer again stores none of them twice. Higher priority
   pops first; equal priority is FIFO. In SQLite, a fingerprint is never
   recorded without its request (one transaction), and insertion order is the
   ``queue_request`` row's ``id`` (``AUTOINCREMENT``, never reused), so it
   carries across restarts and across schedulers sharing one database. A
   request is handed to one holder at a time: every write goes through the
   database's one writer, so a claim's read and its write are never split by
   another. Every claim names its scheduler's row in the ``queue_holder``
   table, which holds that scheduler's lease; each scheduler renews its own at
   open, with a claim a third of the lease after the last renewal, and, while
   a crawl has it open, every third of the lease from a heartbeat task. On the
   same heartbeat, and at open, any scheduler over the database reaps the
   holders whose lease has run out: their claims go back to the queue and
   their rows are deleted. A scheduler lets go of its own claims when the
   last crawl open on it closes, or when it is dropped without closing.
   Whether a claim is held is therefore always the database's answer, never a
   list one process keeps, so schedulers in one process and in several are
   treated alike, and a second crawl sharing a scheduler is never handed the
   page the first is downloading. Opening a directory forgets every holder
   before anything else, since its lock proves no other process is using it,
   so the first open after a crash puts back every claim the dead run left at
   once rather than after a lease.
:Failure modes: Memory: infallible. SQLite: one writer takes no write
   conflict, so nothing is retried; an error of the database becomes
   ``Error::Scheduler`` and ends the crawl once in-flight workers drain: the
   part of finding :finding-closed:`F5` its resolution left in place.
   ``len()`` swallows errors and reports 0. Opening a directory another
   process holds is refused with ``Error::Scheduler`` ("already in use by
   another process"), because ``open`` takes an advisory lock on the
   directory first (finding :finding-closed:`F7`, resolved): the lock is
   ``scratchy::lock::lock_directory``, shared by any program that keeps an
   embedded database of its own.
:Bounds: Both queues are unbounded, and so is the SQLite ``queue_seen`` table. The
   in-memory seen set is unbounded too, except under ``run_forever``, where the
   builder caps it at ``dupefilter_max_fingerprints``. ``next()`` on SQLite
   reads the first pending row of its crawl in the ``queue_request_next``
   index, which holds each crawl's rows in pop order, so a pop costs the same
   at any depth and beside any number of crawls. Before, a pop of the first
   queue sorted every pending row: 1.06 s a pop at 16,000 rows, which closed
   finding :finding-closed:`F8` once an index served it.
:Extension point: Implement ``Scheduler`` (three required methods: ``enqueue``,
   ``next``, ``len``) and pass it with ``CrawlerBuilder::scheduler``. Keep
   ``Request`` JSON as the stored form so retries and depth survive. See
   :ref:`section 10 <extending>`.

Writing your own
----------------

.. code:: rust

   use scratchy::scheduler::Scheduler;

   #[async_trait]
   impl Scheduler for BrokerQueue {
       async fn enqueue(&self, request: Request) -> Result<bool> {
           // record the fingerprint at request.depth() even when
           // dont_filter; reject only when the sighting is a repeat
           // (Sighting::of: recorded at this depth or shallower) and
           // !request.dont_filter
           todo!()
       }
       async fn next(&self) -> Result<Option<Request>> { /* pop */ }
       async fn ack(&self, request: &Request) -> Result<()> { /* forget it; optional */ }
       // The spider could not handle it: count the attempt; optional.
       async fn unhandled(&self, request: &Request) -> Result<Disposition> { /* ... */ }
       async fn len(&self) -> usize { /* count */ }
       // The queue lives in a broker that outlives the process.
       fn persistent(&self) -> bool { true }
   }

Store the request as JSON (:doc:`request-response` documents the wire
format) so retries and depth survive. The engine calls the scheduler only
from its own loop task, never from workers, so a single-caller
implementation is safe. Implementations must be cancellation-safe: a pending
``next()`` may be dropped. The engine drops one that outlasts
``PLUGIN_CALL_LIMIT`` and asks again, each call with the whole limit, until
the scheduler has answered no call for ``scheduler_silence_limit_secs`` (five
minutes by default), counted from the first call given up on since its last
answer; then the crawl ends with an error. An ``enqueue_many()`` given up on
is made again the same way, with the same requests: one given up on may have
stored them all the same, so a request already stored must be refused, an
ordinary one by the duplicate set and a ``dont_filter`` one by its offer id
(``request::OFFER_KEY``), and the retried call reports those as filtered. Nothing is
queued twice, and no link is lost. Once the crawl is stopping, a
scheduler with a call given up on since its last answer is waited for no
more. It checks for a cancel before it asks, not while it waits. Any other
caller may drop one too, under a timeout. A dropped call must not take a
request out of the queue with nobody to hand it to. A ``None`` from ``next()``
while a request is in flight may mean "nothing to hand out now": the engine
asks again each time a request it handed out is settled, and finishes a
crawl only when nothing is in flight and ``next()`` answers ``None``, so a
scheduler may hold a request back until one it handed out is settled (the
service's per-host budget does, while its own crawl holds a host's
permits). A request the engine is done with but does not acknowledge now,
because its acknowledgement waits for the exporters to close, or for the
batch holding its items to land, or its row is left claimed, is reported
through ``ack_deferred`` (a no-op by default), so what a scheduler holds for
it is given up when it is settled, not at a close that may be far off. The
pages of one batch, and those held for the close, are acknowledged in one
``ack_many`` (by default ``ack_outcome`` for each), which
``SqliteScheduler`` answers with one statement. With nothing in flight, a ``None`` is a drained
queue only when ``len()`` answers 0: while ``len()`` is above 0 the engine
waits ``idle_poll_interval_ms`` and asks ``next()`` again, so a scheduler
whose ``len()`` stays above 0 and that never hands anything out keeps its
crawl waiting until it is stopped. ``SqliteScheduler`` claims in a task
of its own, which hands a request back to the queue when the call that asked
for it is gone, releasing only the claim it was given; before, the claim
committed all the same and the request stayed claimed by nobody until a later
open.

Requests the spider could not handle
------------------------------------

When the spider returns ``Error::Unhandled`` for a request, the engine calls
``unhandled`` with it instead of ``ack``. The default does nothing and answers
``Disposition::Kept``, which is right for a queue that forgets a request when
it hands it out. A queue that keeps the request for a later run should count
the runs that could not handle it, and after a few stop handing it out and
answer ``Disposition::Quarantined``; otherwise a request no build handles fails
every resume for ever. The engine counts that answer in
``engine/requests_quarantined`` and logs the URL. ``SqliteScheduler``
quarantines on the third run (:doc:`jobs`).

Say whether the queue persists
------------------------------

``persistent`` has a default body that returns ``false``, so a scheduler
written without it compiles and is taken for one whose queue goes with the
process. Override it to return ``true`` when the queued requests and the seen
set survive the process, so a later crawl over the same store resumes.

The builder reads the answer, before the scheduler is opened, to decide how
every feed is opened (:doc:`feed-exports`). A persistent scheduler has its
file feeds appended to and a ``gs:`` feed refused, because an object cannot be
appended to and a resumed crawl would replace what the earlier run uploaded.
Any other scheduler has its files emptied at open. Answering ``false`` for a
store that does persist is the costly mistake: the resumed crawl empties the
file, and the pages whose items it held are not fetched again.
``MemoryScheduler`` answers ``false``; ``SqliteScheduler`` answers ``true``,
except for ``SqliteScheduler::memory``.
