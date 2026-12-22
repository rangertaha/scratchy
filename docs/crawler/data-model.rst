Data model
==========

The library needs no database and has no migrations. Durable state exists
only when a program installs ``SqliteScheduler`` (the opt-in ``sqlite``
feature): the tables of an SQLite database in a directory, or in a database
the program opened itself. Everything else is in memory or a plain file. The
scheduler is the only part that writes to a database today; an item
pipeline, duplicate filter and state extensions that keep their state there
are planned, not built.

.. _data:

The queue's tables are SeaORM entities (``crawl/src/scheduler/sqlite/table.rs``),
made, each one that is not there, by ``SqliteScheduler::define`` at every open,
with their indexes. A table's columns are typed, so a row that does not fit
its table is one nobody wrote. The ER diagram shows all of the library's
state, durable and not, so the boundary is visible.

Any number of crawls share one database. Every row but a ``queue_crawl`` row
carries the key of the crawl it is of in a ``crawl`` column, every index leads
with it, and every query is scoped by it, so one crawl never sees another's
queue, duplicate set, claims, holders or offers. ``SqliteScheduler::with_db``
takes the crawl key; ``open`` and ``memory`` use ``DEFAULT_CRAWL``
(``default``), so ``gns crawl start --db`` started again on a directory opens
the same crawl and resumes it. The gns service, one user of the library, keys
its runs' queues by run and keeps these tables in its store's database beside
its own (:doc:`../service/crawl-tables`). The tables' names are the library's
and fixed, all prefixed ``queue_``, so a program sharing a database with them
keeps its own tables named otherwise.

.. figure:: ../_static/imgs/data-model.svg
   :alt: Entity diagram: the durable SQLite tables of the opt-in SqliteScheduler, queue_crawl, queue_request, queue_seen, queue_holder and queue_offer, and the default in-memory heap and map
   :figclass: dgm
   :target: ../_static/imgs/data-model.svg

   **Two lifetimes.** Only the tables survive a restart, and only when a
   program installs ``SqliteScheduler`` (``gns crawl start --db`` does). The
   heap and the map on the right are what a crawl uses by default.

.. _d-crawl:

Table ``queue_crawl``
---------------------

One row per crawl with rows in the database, keyed by ``crawl``: written by
every open, and deleted by a purge's last batch, so the crawls a database
holds are listed without walking a table (``SqliteScheduler::crawls``). Every
other table's ``crawl`` column references it, so a crawl's rows are written
only once its open has recorded it.

.. _d-requests:

Table ``queue_request``
-----------------------

The queue: one row per request stored. ``id`` is the row's key and its place
among equal priorities (``INTEGER`` ``AUTOINCREMENT``: rows are numbered as
they are stored, and a number is never reused); ``crawl`` the crawl it is
queued for; ``priority`` the request's (higher is handed out first); ``url``
the URL without its user name and password, for people reading the table;
``payload`` the whole ``Request`` as JSON, its headers marked sensitive left
out; ``fingerprint`` the hex fingerprint it was recorded under in
``queue_seen``. ``pending`` says whether it can be handed out now;
``claimed``, ``claim`` and ``holder`` are set by a claim (when, the claim's
token an acknowledgement matches, and the holder whose lease the claim lives
by); ``poisoned`` marks a quarantined row, kept and never handed out again;
``unhandled`` counts the runs the spider could not handle it in.

The index ``queue_request_next`` (``crawl``, ``pending``, ``priority``
descending, ``id``) serves the claim, which takes the first pending row of a
crawl in the queue's order and so reads one entry however deep the queue;
``queue_request_holder`` (``crawl``, ``holder``) finds the claims of one
holder, which a reap releases; ``queue_request_fingerprint`` (``crawl``,
``fingerprint``) finds the rows of the URLs an enqueue lowers the depth of.

A claim is one ``UPDATE ... RETURNING`` on the writer; an acknowledgement
deletes the row only while that claim and holder are still the ones on it,
and a batch of them is one ``DELETE``.

.. _d-seen:

Table ``queue_seen``
--------------------

The duplicate set, keyed by ``crawl`` and ``fingerprint``: the URL (for
people reading the table) and ``depth``, the smallest depth it was offered
at. An offer at a smaller depth than the one recorded is accepted and lowers
it, so a page is crawled at the depth of its shortest path whichever path
reaches it first (``Sighting::of``, the rule both duplicate sets apply).

.. _d-holder:

Table ``queue_holder``
----------------------

One row per scheduler that has claimed, keyed by its holder token
(``holder``), with the crawl it claims for (``crawl``) and when its lease runs
out unless renewed (``expires``, microseconds since the epoch). The index
``queue_holder_crawl`` (``crawl``, ``expires``) finds a crawl's holders whose
lease ran out, whose claims a heartbeat or an open puts back in the queue.

.. _d-offer:

Table ``queue_offer``
---------------------

The offer ids of the exempt (``dont_filter``) requests stored, keyed by
``crawl`` and ``offer``, so the same offer made again, as the engine makes a
call it gave up on, stores nothing.

.. _d-memory:


In-memory structures
--------------------

The defaults, drawn on the right of the ER diagram. ``MemoryScheduler`` keeps a
``BinaryHeap`` of ``Entry { priority, sequence, fingerprint, request }``
ordered by priority then FIFO, and beside it, for each fingerprint in the heap,
how many entries it has and the smallest depth it was offered at while it
waited, which ``next()`` hands the entry out at, and the offer of each exempt
request it pushed, for which a second offer pushes nothing (``memory.rs``);
``MemoryDupeFilter`` keeps a ``HashMap<blake3::Hash, u32>`` of each
fingerprint's smallest depth and its arrival order (``dupefilter.rs``). Both
are behind a ``std::sync::Mutex``, which is fine because the only caller is the
engine loop task. The heap has no size limit. The filter has none either,
except under ``run_forever``, where the builder caps it at
``dupefilter_max_fingerprints`` and it forgets the oldest fingerprint past
that. Neither persists; a crash loses the queue and a restart refetches
everything.

