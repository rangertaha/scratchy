Feed exports
============

.. figure:: ../_static/imgs/feed-exports.svg
   :alt: An item the pipeline chain accepts goes to every exporter at once: a FeedExporter pairs a format with a storage, NatsExporter publishes messages, and the answers decide whether the item counts as scraped
   :figclass: dgm
   :target: ../_static/imgs/feed-exports.svg

   **Pipelines in order, then every exporter at once.** An item the chain
   passes goes to each exporter in its own task; the answers below decide what
   the engine does with it. A ``Stop`` from any exporter wins: the item is not
   counted as scraped even if another exporter wrote it.

Exporting is a stage of its own, after the :doc:`item-pipeline` chain. The
pipelines run in order and may transform or drop an item; once the chain
accepts one, the engine hands it to **every** exporter at once and waits for
all of them before the item counts as scraped.

An exporter is usually two independent things, the way Scrapy's feed exports
are: a **format**, a serialiser, and a **storage**, a sink (``GcsStorage`` is
a Google Cloud Storage bucket). ``FeedExporter`` pairs one of each, so a new
format works over every sink and a new sink works with every format. That split is why adding CSV and XML cost
a serialiser apiece rather than another copy of the file handling.

Everything here is the library's and needs nothing beyond it. Where this page
runs ``gns crawl start``, it is gns, one user of the library: its ``--output``
is one feed string and its ``--db`` a ``SqliteScheduler``, so what it shows
holds for any program that builds its crawl the same way.

.. code:: rust

   .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
   .exporter(FeedExporter::file(CsvFormat::new(), "items.csv"))
   .exporter(FeedExporter::append(JsonLinesFormat::new(), "items.jsonl"))
   // Anything not covered by a shorthand:
   .exporter(FeedExporter::new(XmlFormat::new(), FileStorage::truncate("items.xml")))

Both of those exporters receive every item. Registering two is not a chain:
there is no order between them, and neither can hide an item from the other.

A message transport is the exception. ``NatsExporter`` publishes each item as
one message, so it has no document to format and is an exporter of its own in
the same fan-out rather than a storage; see `NATS`_.

Destinations as URIs
--------------------

.. figure:: ../_static/imgs/feed-exports-uris.svg
   :alt: A feed URI from --output, the feeds setting or the builder is parsed into a Feed: its scheme picks the Destination and the cargo feature it needs, the format comes from ?format= or the file extension, and the builder checks every feed before it becomes an exporter
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-uris.svg

   **One string names a destination.** Every route into a crawl goes through
   the one parser; the scheme picks the destination and the cargo feature it
   needs, the format comes from ``?format=``, else the extension, else JSON
   lines, and the builder checks every feed before it becomes an exporter.

Every destination can be named by one string, which is what lets a settings
file configure exports. The ``feeds`` setting is a list of them, the shape of
Scrapy's ``FEEDS``, and gns's ``gns crawl start --output`` takes one:

.. code:: toml

   feeds = [
     "file:///var/crawl/items.csv",
     "gs://news-crawl/2026-09-11/items.jsonl",
     "nats://nats.internal:4222/crawl.items",
   ]

.. list-table::
   :header-rows: 1

   * - Scheme
     - Destination
     - Options
     - Needs
   * - ``stdout:``
     - standard output, flushed per item
     - ``format``
     -
   * - ``file:///absolute/path``
     - a local file, emptied at open
     - ``format``, ``append=true``
     -
   * - ``gs://bucket/object``
     - one object, committed when the crawl closes
     - ``format``
     - the ``gcs`` cargo feature
   * - ``nats://host[:port]/subject``
     - one JSON message per item; the port defaults to 4222
     - ``format=jsonlines`` only
     - the ``nats`` cargo feature

The extension of the file or object picks the format, in any letter case:
``.csv``, ``.xml``, and ``.jsonl``, ``.jsonlines`` or ``.ndjson`` for JSON
lines, the names ``?format=`` takes; any other extension, or none, is JSON
lines. It is read from the decoded name, the file or object that is written,
so ``file:///tmp/a%2Ecsv`` writes CSV into ``/tmp/a.csv``. ``?format=``
overrides it. The parser is strict, because each of these otherwise fails
silently or only once a site has been crawled:

* an unknown format is refused ("unknown feed format in ?format=; expected
  jsonlines, csv or xml"), and so is an unknown scheme ("unknown feed scheme;
  expected stdout:, file://, gs:// or nats://"), so ``?format=csvv`` cannot
  write a file of JSON. Both lists come from the one table of formats and the
  one table of schemes the parser reads;

* an unknown or repeated option is refused, so ``?formatt=csv`` cannot leave a
  ``.csv`` file full of JSON;
* a ``file:`` URI must be written ``file:///absolute/path``: the URL standard
  reads ``file:items.jsonl`` as ``/items.jsonl`` at the root of the disk,
  which is never what was meant, so that form is refused (give a relative
  path as a path, not a URI);
* ``?append=`` is refused by a bucket (an object is replaced whole) and by NATS
  (there is no file to add to);
* a bucket name Google Cloud Storage would reject, a port on a bucket, an
  object name with an empty segment, and a NATS subject with a slash, an empty
  token, whitespace or a wildcard are refused;
* a scheme whose cargo feature the build lacks is refused, naming the feature,
  by ``CrawlerBuilder::check`` and when the crawl is built, for every feed the
  crawl uses, whichever route it came by: ``--output``, ``feeds`` or
  ``CrawlerBuilder::feed``. So ``gns crawl start --db`` refuses it before the
  database directory is created. It is never dropped from the crawl. A
  ``feeds`` entry the crawl does not use, because ``--output`` replaced it, is
  not asked about: ``Settings::validate`` (and so reading a settings file) only
  requires an entry to parse. A program that wants to ask before it builds a
  crawl calls ``CrawlerBuilder::check``.

No error repeats any part of the destination: not the URI, the scheme, the
host, the bucket, the object name, the subject or an option's name. Each names
the component and the rule it broke, and an unknown option is answered with
the options the scheme does take. A value pasted into the wrong place may be a
secret, and an error is text that ends up in a log.

Credentials
-----------

.. figure:: ../_static/imgs/feed-exports-credentials.svg
   :alt: A destination URI that carries a credential is refused; the credentials come from environment variables read when the exporters open, first match wins, for Google Cloud Storage and for NATS
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-credentials.svg

   **Nothing secret in the URI.** The shapes on the left are refused; the
   variables on the right are read when the crawl opens its exporters, the first
   one set winning.

A destination never carries a credential. Settings files end up in version
control, command lines in shell history, and errors in CI logs, so a URI is
**refused**, with an error saying a credential was found and must move to the
environment, when it has:

* ``user:password@`` or ``token@`` before the host;
* any ``%`` in the host, the bucket or the port. No valid host name, IP
  address, bucket name or port needs a percent-escape, and one is how
  ``user%3Apassword%40host`` hides its ``@`` from a check for it, while
  anything that decodes the host later turns it back into a password;
* a ``:`` in the host that is not followed by a port number: the
  ``user:password`` shape with the ``@host`` left off. The colons inside a
  bracketed IPv6 address, as in ``nats://[::1]:4222/items``, are part of the
  address;
* a query option whose name marks it as a credential (``?token=``,
  ``?password=``, ``?key=``, ``?access_token=`` and the like), or a
  ``#fragment``;
* a ``%``-escaped ``?`` or ``#`` in the path, which would hide such an option
  or fragment inside an object name, subject or file name.

The path is otherwise left alone, because it is the destination's name and
``@`` and ``:`` are ordinary in a name (``crawler@example.com/items.jsonl``,
``2026-09-11T10:00/items.jsonl``). The error never repeats the URI.

Credentials are read from the environment, by name, when the crawl opens its
exporters:

.. list-table::
   :header-rows: 1

   * - Destination
     - Variables, in order of precedence
   * - Google Cloud Storage
     - ``GOOGLE_APPLICATION_CREDENTIALS``, naming a service account key or a
       ``gcloud`` user credentials file; otherwise application default
       credentials (the file ``gcloud auth application-default login``
       writes, or the metadata server on a Google-managed instance)
   * - NATS
     - ``NATS_CREDS``, naming a ``.creds`` file; then ``NATS_TOKEN``; then
       ``NATS_USER`` with ``NATS_PASSWORD``; otherwise no credentials

A blank variable counts as unset. Half a user/password pair is an error naming
the missing variable, not a quiet fall back to an anonymous login. Logs name
the mechanism, the host and the bucket or subject, never a secret, and every
error from the NATS client is scrubbed of the token or password before it is
shown.

Google Cloud Storage
--------------------

.. figure:: ../_static/imgs/feed-exports-gcs.svg
   :alt: A gs: feed starts a multipart upload at open, sends a part per 8 MiB of items, and commits at close, so the object appears only then; a failure, or a crawl that never started, aborts the upload and the old object stays
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-gcs.svg

   **The object appears once, at close, or not at all.** The main path is one
   multipart upload; every failure path aborts it, so the object keeps what it
   held before.

A bucket is not a disk, and each difference is a decision:

* **The object appears when the crawl closes.** A multipart upload is started
  when the crawl opens, which proves the credentials, the bucket and the
  permission to write before a page is fetched. Items are sent in parts of
  8 MiB as they accumulate, and the upload is committed at close. Until then
  nothing is visible, and an object already at that name keeps its old
  contents. A feed smaller than one part, including an empty one, is sent in a
  single request at close instead; a crawl with no items leaves an empty
  object.
* **A crawl that never started commits nothing.** If anything opened after
  the feed fails (another exporter that cannot connect, the spider's start
  requests), no page is fetched, the upload is aborted, and the object keeps
  its old contents. This used to commit an empty object over it. A crawl that
  opened and ran, and found nothing, still commits an empty object.
* **Nothing incomplete is committed.** If a part fails to upload, the crawl is
  stopped and the upload aborted; if the format's trailer cannot be written,
  the upload is aborted too. Either way close fails and the process exits
  non-zero. A file behaves differently on purpose — it keeps what reached the
  disk, because its bytes were visible all along — but an object's appearance
  is what readers and finalize notifications take to mean *finished*.
* **A crawl that is killed leaves no object.** Nothing commits the upload, and
  the parts already sent stay in the bucket, billed, as an incomplete
  multipart upload. Give the bucket a lifecycle rule that aborts incomplete
  multipart uploads after a day.
* **There is no append.** ``?append=true`` on a ``gs:`` URI is refused, and so
  is a ``gs:`` feed on any crawl that can resume — ``gns crawl start --db`` with the
  bucket in ``--output`` or in ``feeds``, or a program that gives the builder
  a persistent scheduler — because a resumed crawl would replace the object
  the earlier run uploaded. Give each run its own object name.

NATS
----

.. figure:: ../_static/imgs/feed-exports-nats.svg
   :alt: NatsExporter publishes an item, then an empty message on its own inbox, and answers Written only when the server echoes it back on the same connection with no error in between; otherwise it answers Stop
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-nats.svg

   **Written means the server echoed it.** Each item is followed by an empty
   message on the exporter's own inbox; the echo, on the same connection with no
   error in between, is the confirmation. The boxes on the right are every answer
   ``export`` gives.

``NatsExporter`` publishes each item on the subject as one message holding one
compact JSON object, with no trailing newline.

* **Only JSON.** CSV and XML are refused, by the URI parser and by
  ``NatsExporter::new``: a CSV header would be published as an item and an
  XML trailer as another.
* **The connection is made at open**, so an unreachable server or rejected
  credentials stop the crawl before it starts.

Core NATS is at-most-once
~~~~~~~~~~~~~~~~~~~~~~~~~

The server sends nothing back for a published message. Core NATS also
delivers only to whoever is subscribed at that moment, so a message published
with nobody listening is gone.

A flush on the client is not a confirmation. The client, async-nats, flushes by
moving bytes towards the socket, and can answer with them still in its own
buffer. Closing the connection does not wait for the server to read them. If
the server is behind when the client closes and then writes to the connection,
the client's operating system answers with a reset, and the bytes still queued
between the two are thrown away. That write can be the reply to the PING
async-nats sends a moment after connecting, or a PING of the server's own. A
client that handed 200 items to its socket behind a PING and then closed got 24
of them to nats-server 2.10.20. While the exporter trusted the flush, a crawl whose
server was behind reported every item written, closed cleanly, and the test
server had received 98 of 200.

A lost connection loses messages too, and silently. The client, async-nats,
keeps a write buffer in front of the socket. When the connection drops, it
reconnects on its own and throws that buffer away, along with whatever the
operating system's socket buffers held. A flush that was waiting then
succeeds on the new connection. Before this was accounted for, a server that
stalled, dropped the connection and accepted the reconnect received 253 of
300 items. The crawl had reported all 300 written and closed as a success.

What the exporter does about it
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

It has the server confirm each item, never counts an item it cannot vouch for,
and never finishes cleanly when an item may be missing.

* **An item counts as written only once the server has confirmed it.** After
  publishing an item, the exporter publishes an empty message on a new inbox
  subject that only this client subscribes to, and waits for the server to
  deliver it back. The server handles a connection's messages in the order
  they arrive, so the echo means it has read the item. Exports that finish at
  the same moment share one round trip. The export also checks the client's
  count of connections made, and answers ``Written`` only if that count did
  not change between the publish and the echo, so both went over one
  connection. Waiting bounds what is unconfirmed at any moment to one item per
  worker. Against a local nats-server, confirming added about 0.2 ms per item
  with one worker and about 0.04 ms at the default sixteen workers. A crawl
  fetching pages does not notice that. A server that stops reading holds the
  crawl up, as a slow disk would. After thirty seconds the export answers
  ``ExportFlow::Stop``.
* **The account must be allowed to publish and subscribe on ``_INBOX.>``**,
  where confirmations travel. The exporter makes one round trip when it
  opens, so an account without that permission stops the crawl before a page
  is fetched, with an error that names the permission. It also needs
  permission to publish on the feed subject, which open cannot check without
  publishing a message consumers would receive; the first item tells.
* **An item the server answers with an error is not written.** The echo only
  says the server read the item. nats-server refuses a publish the account
  may not make with ``-ERR 'Permissions Violation for Publish to
  "<subject>"'``, drops the message, keeps the connection and still echoes the
  confirmation behind it. Before this was accounted for, an account allowed
  ``_INBOX.>`` but not the feed subject had every item counted as written:
  ``gns crawl start`` exited 0 with three items scraped and a subscriber received
  none. Now any error from the server, other than a refused confirmation,
  between an item's publish and its echo means the item is not confirmed: the
  export answers ``ExportFlow::Stop``, the crawl stops, and close fails
  counting the items published, confirmed and refused, with the server's first
  error. To see every such error in order with the echoes, the client runs on
  a single-threaded runtime of its own, on a thread named ``gns-nats``, and at
  most 64 items are published and waiting for their confirmation at once; the
  module documentation of ``export/nats.rs`` has the reasons.
* **A reconnect loses only what was not yet confirmed.** An item the server
  confirmed was read on the connection it went out on, so a reconnect after
  it changes nothing: exports carry on over the new connection and close
  succeeds. A server restarted between items does not end a ``gns crawl start
  --forever`` feed.
* **An item in flight when the connection is lost stops the crawl.** It
  answers ``ExportFlow::Stop``, and so does every export that starts after
  it. That is counted as ``exporter/stopped``, and the engine leaves those
  pages claimed, so ``gns crawl start --db`` run again fetches them. Some of those
  items did reach the server on the new connection, so the resumed crawl may
  publish them a second time. A duplicate is visible; a gap is not.
* **Close then fails, and the process exits non-zero.** The error says how
  many items were published, how many the server confirmed and how many it
  did not.
* **A connection that cannot be re-established ends the crawl the same way.**
  The client tries up to 60 times, with a back-off growing to four seconds, a
  few minutes in all. ``NatsExporter::max_reconnects`` changes the budget.
  Every export after that answers ``ExportFlow::Stop`` without publishing, and
  close reports that items were lost, counting those never published. A
  connection that goes for good after the last item was confirmed, with no
  export after it, loses nothing, and close succeeds.
* **Close confirms what is left.** It waits, for up to thirty seconds, for the
  server to confirm every item published, and only then closes the
  connection, because closing first loses whatever the server has not read.
  A close that gets no confirmation fails.

The confirmation says the server read an item, not that anyone received it. A
consumer that must not miss items should read from a JetStream stream bound to
the subject. That needs no change to the crawler.

Cargo features
--------------

Both backends are optional, because each is a client a local crawl has no use
for: ``gcs`` adds ``object_store`` with its Google Cloud Storage backend, and
``nats`` adds ``async-nats``. They reuse the TLS stack and the ``aws-lc-rs``
cryptography the HTTP client already builds, so neither needs a new C
toolchain. gns, one user of the library, forwards both from its ``gns``
crate (``cargo build -p gns --features gcs,nats``), and its release binaries
are built with them.

What the stage guarantees
-------------------------

.. figure:: ../_static/imgs/feed-exports-guarantees.svg
   :alt: Each exporter is opened, given items, flushed before a persistent crawl acknowledges a page, and closed with a time limit; a flush answering Durable lets the page go at once, Pending lets it go when its batch lands, AtClose or a failure keeps it until every exporter has closed
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-guarantees.svg

   **An exporter's life, and when a page may be forgotten.** The top row is
   what the engine calls on each exporter; the bottom is how a persistent crawl
   decides, from the flush answers, when to acknowledge a page.

* **One failure does not silence the others.** Each exporter runs in its own
  task. An error is counted as ``exporter/errors`` against that exporter and
  every other one still receives the item.
* **A panic takes down only its own exporter**, counted as
  ``exporter/panics`` — the same containment extensions get from the signal
  dispatcher.
* **A destination that is gone can end the crawl.** An exporter returns
  ``ExportFlow::Stop``, the engine counts ``exporter/stopped`` and cancels, so
  in-flight work lands and everything closes in order. This is what stops
  ``gns crawl start … | head -1`` from downloading the whole site with nobody left
  to read it, and it is the same mechanism as ``PipelineFlow::Stop``. The
  item is not counted as scraped, even if another exporter wrote it, and the page it came from is left claimed
  in a persistent queue (``--db``) rather than acknowledged, so a crawl
  resumed once the destination is back fetches that page again instead of
  finishing without its items.
* **An item no exporter accepted is not scraped.** If every exporter failed
  or panicked on an item, it is an ``ItemDropped`` counted in
  ``item_undelivered_count``, not in ``item_scraped_count``. One exporter
  accepting it is enough for it to count as scraped. Its page is still
  acknowledged: a failure about the item would happen again on a refetch.
* **Accepted is not delivered; close is the verdict.** ``ExportFlow::Written``
  means the exporter took the item: a file exporter has buffered it, a bucket
  holds it in an upload not yet committed, and the NATS server has confirmed
  reading it, though not that any subscriber received it. Whether
  everything an exporter accepted reached its destination is decided when it
  closes, and a close that cannot confirm it fails the crawl.
* **A persistent crawl forgets a page only once its items are durable.** With
  a persistent queue (``--db``), acknowledging a page deletes its row, the
  only record that the page still owes output. So before it acknowledges a
  page whose items an exporter accepted, the engine calls ``Exporter::flush``
  on every exporter. A file or a stream hands what it has buffered to the
  operating system; the NATS exporter has the server's confirmation already;
  a bucket, which publishes only at close, answers ``Durability::AtClose``.
  The page is acknowledged at once when every exporter has its items durable.
  When one answers ``Durability::Pending``, its items are in a batch it has
  still to write, as the service's store gathers what many pages gave into
  one transaction: the page is settled at once, its place going to the next
  page, and acknowledged when the batch lands, together with the batch's
  other pages in one ``Scheduler::ack_many``; a batch that fails holds its
  pages as ``AtClose`` does.
  When one answers ``AtClose``, or its flush fails, the page is acknowledged
  only after every exporter has closed successfully, and is left for a
  resumed crawl to fetch again otherwise, a flush that failed at close on a
  full disk among them. A crawl that runs for ever (``--forever``) never
  reaches that close on its own, so it keeps no page for it: the first such
  page stops the crawl with an error, and the close decides at once. A
  crawl whose queue does not persist flushes nothing
  extra and acknowledges as before. An ``Exporter`` of your own implements
  ``flush``, which has no default: it answers ``Durable`` once everything it
  accepted has left the process, which is at once for one that writes each
  item through before answering ``Written``, ``Pending`` of a ``Landing``
  (made from a ``Lander`` it lands once the batch is written) for one that
  writes in batches, and ``AtClose`` when nothing does before close.
* **Delivery to a crawl that is killed and resumed is at least once.** A
  crawl killed at any moment (``kill -9``, the OOM killer, the second Ctrl-C)
  loses no item of any page it acknowledged: those are in the file. A page it
  had not acknowledged, one in flight or one flushed a moment before the
  kill, is fetched again on resume, so its items can appear twice. Nothing is
  lost and nothing is reported as delivered that was not. A power cut is not
  covered: a flush hands the bytes to the operating system, which may not
  have written them to the disk yet.
  Only exporters take part: an item pipeline has no ``flush``, so what a
  pipeline writes on its own is not made durable before the page is
  acknowledged. Output that must survive a kill goes through an exporter.
* **A destination that has failed is latched, not retried per item**, so one
  message is logged rather than one per item.
* **An exporter that is not open answers** ``ExportFlow::Stop``. An item given
  to a ``FeedExporter`` before ``open`` or after ``close`` has nowhere to go:
  it is never answered ``Written``, which would count an item written nowhere
  as delivered, and the crawl stops as for any other ``Stop``.
* **Everything is closed and flushed**, every exporter attempted even if one
  fails, and a close failure downgrades the crawl's close reason — a buffer
  that never reached the disk is lost items, and the process exits non-zero.
* **No exporter can keep the crawl from ending.** Each exporter's ``close``
  gets ``exporter_close_limit_secs``, ``engine::PLUGIN_CALL_LIMIT`` (sixty
  seconds) unless set, whether or not the crawl was cancelled; one that
  outlasts it is aborted and is a failed close, and the next exporter is
  still closed. Sixty seconds is longer than any wait the built-in exporters
  make on their own, so it only catches an exporter with no timeout; a
  crawl whose exporter waits on longer bounds of its own is given their sum
  (the service gives its sink two writes of two model requests each,
  ``[models] request_secs``, and the store's call). Each ``flush`` round gets the same, and one that outlasts it
  holds the page until close, as a failed flush does. ``open`` has no limit
  and ends at a cancel; that crawl never started, so every exporter is
  abandoned. ``export`` has no limit while the crawl runs; once the crawl
  loop has ended, the item in hand gets ``engine::WORKER_DRAIN_LIMIT``, five
  seconds, and the engine then stops waiting and hands the page back to the
  queue. An exporter still writing is left to finish rather than aborted, so
  no document is closed over half a record; a resumed crawl may write that
  page's items a second time. Every limit that passes is counted in
  ``engine/hooks_given_up``.
* **A crawl that never started publishes nothing.** When opening the crawl
  fails, the engine calls ``Exporter::abandon`` on every exporter whose open
  began before closing it: the ones that opened and the one that failed. One
  never opened, because an earlier one failed, has nothing to withhold and is
  only closed. A bucket upload is aborted, a file that would have been
  replaced is left as it was, and nothing a format writes first (an XML
  prologue) is written. A crawl that opened and then failed, or was cancelled
  with Ctrl-C, is not abandoned: it ran, and what it gathered is flushed and
  published.
* **No ordering between exporters, strict ordering within one.** A single
  exporter holds one lock across encode-and-write, so its items never
  interleave.

Files: open, truncate, append
-----------------------------

.. figure:: ../_static/imgs/feed-exports-files.svg
   :alt: FileStorage opens the path at crawl open and lets the opened handle decide: a regular file is emptied when the first item arrives or appended to after reading its head and last byte, and anything else is written as a stream and flushed per item
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-files.svg

   **The handle decides, not the path.** The file is opened when the crawl
   opens; a regular file is then emptied or appended to, and anything else is
   written as a stream.

``FeedExporter::file`` creates the file **at open**, which proves it can be
written before a page is fetched, and empties an existing file **when the new
document begins**: just before the first item, or at close for a crawl that
ran and produced nothing, which leaves an empty file rather than the previous
run's contents. A crawl that never started leaves the file exactly as it was;
emptying it at open used to destroy the previous run's output when a later
exporter then failed to open. ``FeedExporter::append`` keeps what is there.
Pair append with ``--db`` and a persistent scheduler: a resumed crawl that
truncated would destroy exactly the work the persistent queue exists to save.

A path that is not a regular file
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

``/dev/stdout``, ``/dev/null``, a FIFO made with ``mkfifo`` and a terminal are
paths, so ``--output`` and ``FileStorage`` accept them, but they are streams:
they cannot be emptied, have no start to read and no end to seek to. Such a
destination is written as a stream in both modes. Nothing is emptied, nothing
is read, and there is no existing document, so CSV writes its header and XML
its prologue, as on standard output. ``gns crawl start URL --output /dev/stdout | jq``
and ``--output /dev/null`` work with or without ``--db``; both used to fail,
without ``--db`` on the first item and with it at open.

Such a destination is also flushed after every item, as ``stdout:`` is, so a
``jq`` reading ``--output /dev/stdout`` or a FIFO sees each item as it is
scraped. Only the opened handle can tell ``/dev/stdout`` from a file, so the
storage reports it when it opens (``Opened::stream``). The exporter used to
decide when it was built, before anything was open, so a path naming a stream
got its items in 8 KiB blocks, or only when the crawl closed.

A stream is opened for writing only, even to append. A FIFO or pipe that the
crawler also held open for reading would count the crawler as a reader, so
once the real reader left (``| head -1``), writes would fill the pipe's buffer
and wait for ever instead of failing with a broken pipe.

What the destination is comes from the opened handle, not from the path. The
path is looked at first only to decide whether to ask for read access, which
has to be decided before opening; if the handle then disagrees, because the
path was replaced in between, the open is refused and nothing is written.

Appending after a crash
~~~~~~~~~~~~~~~~~~~~~~~

A crawl killed mid-write can leave a file whose last line has no line break
after it. Appended to directly, the first new record would join that line,
giving one corrupt line holding two records. So when a line-framed format
(JSON lines or CSV) is appended to a file whose last byte is not a line feed,
a line feed is written before the first new record, and a warning is logged.

The alternatives were worse. Refusing to append would block the very resume a
crash calls for. Cutting the partial line off would destroy what it holds,
which may be a complete record that only lacked its line break. With the line
feed, a complete record is valid again, and a real fragment stays one line of
its own that a reader can skip. A file that already ends with a line break,
``\r\n`` included, gets nothing extra, and an empty file gets nothing at all.
Only the last byte is consulted, found by seeking, however large the file.

The formats
-----------

.. figure:: ../_static/imgs/feed-exports-formats.svg
   :alt: The three formats through the ItemFormat calls: begin before the first item, encode per item, finish at close; JSON lines and CSV are line framed and appendable, XML wraps one root element and cannot be appended to
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-formats.svg

   **Three formats, three calls.** Each row is one ``ItemFormat`` call and what
   each format answers; the last rows say whether a feed in that format may be
   appended to and shares the line feed written after a partial last line.

**JSON lines** (``.jsonl``) is one compact JSON object per line. It streams,
so a reader can act on line one before the crawl ends; a crash loses only the
tail; and a resumed run can append to it. It is what ``gns crawl start`` writes,
and what its command-line contract promises on standard output.

**An item's keys are written in the order the item holds them**, in every
format and every build: a struct's fields in the order they are declared,
``Item::insert`` in the order of insertion, and a value parsed from JSON as it
was written. ``crawl`` enables ``serde_json``'s ``preserve_order`` feature
itself for this. Before it did, only a build that also compiled a database
dependency got it, through that crate's own dependencies, so the released
``gns`` binary kept the order while a program using the library without it had
its keys sorted, and its inferred CSV header with them.

**XML** wraps the items in one root element, each item an element and each
field an element inside it; an object nests elements, and a list is its
field's element holding one ``<value>`` per element, as Scrapy's XML exporter
writes one: ``<tags><value>a</value><value>b</value></tags>``. So an empty
list keeps its field, a list of lists reads back as one, and a one-element
list is not taken for a scalar. The document therefore *cannot* be
appended to — a second run would have to reopen a closed root — and
``FeedExporter::append`` over it fails at open rather than producing a file no
parser will accept. A crawl that can resume refuses an XML file feed when it
is checked, before its first run fetches a page, rather than when a resumed
run reopens the file. The closing ``</items>`` is written at close, so a crawl
killed outright leaves an incomplete document.

**A trailer that cannot be written does not cost the items.** If a format's
``finish`` fails, the exporter still flushes what was written and shuts the
storage down, then reports the trailer's error, so the crawl exits non-zero. A
file keeps its items without the trailer; a bucket upload is aborted rather
than committed incomplete.

**CSV** needs a header, and that is the one place a format and a storage are
not independent.

With gns: the command line
~~~~~~~~~~~~~~~~~~~~~~~~~~

``gns crawl start --output`` takes a bare path or a URI. A value is a URI only when
it is exactly ``stdout:`` or begins with ``file://``, ``gs://`` or ``nats://``,
in any letter case, and it may then choose any format and destination. Every
other value is a path and means exactly what it always has — a local file of
JSON lines, whatever its extension — so scripts are unaffected. That includes
``out/a://b.jsonl``, ``stdout:items.jsonl``, ``-`` and
``s3://bucket/items.jsonl``. Standard output in another format is a ``feeds``
entry such as ``stdout:?format=csv``: the same text given to ``--output``
names a file, as it always did. ``--output`` replaces the ``feeds`` setting;
with neither, items go to standard output as JSON lines.

Resuming
~~~~~~~~

A crawl that can resume opens every feed so that it keeps what an earlier run
wrote: a file is appended to, and a ``gs:`` object, which cannot be, is
refused. The format is asked as well as the destination: an XML document
cannot be added to, so an XML feed to a regular file is refused too, while
XML on standard output, or to a path that names a stream such as
``/dev/null``, has nothing to add to and is accepted. JSON lines and CSV are
accepted everywhere a file is. ``CrawlerBuilder`` decides this for every feed, whether it came from
``--output``, from ``feeds`` or from code, so no route can miss it; with
``gns crawl start --db``, a file in ``feeds`` is appended to exactly as ``--output``
is.

A crawl can resume when its scheduler is persistent: its queue and seen set
outlive the process, which is what ``--db`` gives it. The builder asks the
scheduler, through ``Scheduler::persistent``, rather than guessing from the
fact that one was supplied. ``SqliteScheduler`` answers yes for a directory
or a handle given to ``with_db``, and no for ``SqliteScheduler::memory``; a
program that passes an in-memory scheduler explicitly has its files emptied at
open, like any fresh crawl, and may export to a bucket.

``CrawlerBuilder::check`` makes the same decision without building, for a
program that wants to refuse before it opens a database. Such a program has
not made its scheduler yet, so it passes the answer the scheduler will give;
``gns crawl start`` passes whether ``--db`` was given. A scheduler already supplied
is asked too, so ``check`` never passes a feed ``build`` would refuse. The
decision covers the cargo feature a destination needs as well as appending,
for every feed from every route, and is made in one place that both ``check``
and ``build`` go through.

One destination per feed
~~~~~~~~~~~~~~~~~~~~~~~~

Every feed is its own exporter over its own handle. Two feeds on one file
each empty it and write it from its start, so one feed's items overwrite the
other's; two on one object are two uploads, the later replacing the earlier;
two ``stdout:`` feeds interleave their documents in one stream. So a crawl is
refused, by ``CrawlerBuilder::check`` and ``build``, when two of its feeds, from ``feeds``, ``--output`` or code, write to one
destination. The refusal names both by position, ``feeds[1] writes to the
same file as feeds[0]``, or by their index among the feeds added with
``CrawlerBuilder::feed``, and quotes neither.

Two feeds share a destination when:

* both are standard output;
* both are files whose paths are equal once made absolute against the working
  directory, with their directory resolved through the file system: ``x``,
  ``./x``, ``out/../x`` and the ``file://`` URI of the same place are one
  file, whatever their formats and ``?append=``;
* both name one bucket and object name;
* both name one NATS server, its host in any letter case and its port with
  the default filled in, and one subject. Nothing is lost there, but every
  consumer receives each item twice, and a ``nats:`` feed takes no format or
  option that could make the second publish anything the first does not, so
  the pair is taken for a mistake. A fan-out is two subjects.

The comparison is of names, so two names for one destination pass: a file
under another name through a symbolic link or a hard link, a name differing
only in letter case on a case-insensitive file system, ``file:///dev/stdout``
beside ``stdout:``, two host names of one NATS server, and an exporter added
in code with ``CrawlerBuilder::exporter``, which has no destination to
compare.

The CSV header
~~~~~~~~~~~~~~

.. figure:: ../_static/imgs/feed-exports-csv.svg
   :alt: How CsvFormat settles its columns: on a fresh file from with_columns or the first item, on an appended file from the file's header, which declared columns must equal; then each item is fitted to those columns
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-csv.svg

   **Columns are chosen once.** A fresh file takes declared columns or the
   first item's keys; an appended file's header wins. Every item is then fitted
   to those columns, never the other way round.

Items are loosely typed JSON objects that need not all carry the same fields,
but a CSV file has one header and every row must match it. There are two ways
to settle the columns:

* ``CsvFormat::new()`` **infers** them from the first item, in the order its
  keys are held. Right when a spider yields one item type.
* ``CsvFormat::with_columns(["url", "title"])`` **declares** them up front.
  Use this when the first item may be missing an optional field, or when the
  column order matters to whatever reads the file.

Once chosen, the columns are the file's contract for the whole run:

* a field the header does **not** have is dropped, logged once per field name
  and never once per item. The first 64 names are logged; past them one
  warning says more are being dropped, and at close a last one says how many
  values went under names not logged, so items whose keys differ record by
  record cannot grow the format's memory for the life of the feed;
* a field the item does not have is written as an empty cell;
* an item with no field under any column fails, and nothing is written for
  it. Its row would hold nothing but empty cells, and was once written and
  counted as delivered. It is counted under ``exporter/errors``, and when no
  other exporter took it, as undelivered; the crawl goes on.

Widening the header mid-file would produce rows of two different widths,
which no reader will parse — the loss would be the whole file rather than one
field. If neither loss is acceptable, use JSON lines: it has no fixed schema.

Appending CSV
~~~~~~~~~~~~~

When ``FeedExporter::append`` (or ``--db`` with a ``.csv`` output) adds to a
file that already has a header, **the file's header wins**: every row already
in the file was written under it.

The storage reports, at open, the start of the document already at the
destination (``Opened::existing``, an ``ExistingDocument``); only the storage
can read it and only the format can understand it. CSV parses the file's first
record out of it with the same ``csv`` crate it writes with, so a quoted
column name holding a comma or a line break is read correctly. Then:

* **No declared columns:** the file's header is adopted, in the file's order.
  A field the header does not have is dropped and logged once per field name,
  for the first 64 names, exactly as for a header the run chose itself.
* **Declared columns:** they must equal the file's header, name for name and
  in the same order, or the append is refused before a byte is written. The
  error says how many columns each side has and the first position where they
  differ. They are never reordered to fit: declaring
  ``["url", "title"]`` over a file headed ``title,url`` is precisely how rows
  used to land under the wrong headings.

**No refusal quotes the file.** A refusal says where the problem is (a column
position, how many columns each side has) and never what the file holds. The
file may not be a CSV at all, and its first line may be a secret pasted into
the wrong file; three refusals used to quote it, into the error ``gns crawl start``
prints and the log. A test reads every file of the exporter for a message
that interpolates anything not listed as safe to show.

The edge cases:

* A file that is empty or holds only whitespace has no header yet, and is
  treated as a fresh file: the header is written before the first row. What
  the file holds is kept, and nothing is added before the header when the
  file already ends a line. So a file holding only a line break, as
  ``echo > items.csv`` leaves it, keeps that blank first line above the
  header, with no second one added; a byte-order mark before it is kept too,
  and not repeated. Appending never rewrites what a file already holds.
  Remove the blank line, or start a fresh file, for a reader that takes the
  first line as the header, such as Python's ``csv.DictReader``.
* Only the first 64 KiB (``ExistingDocument::HEAD_LIMIT``) of the file are
  read, however large it is. A first record that does not end within them is
  refused; no CSV header is that long, and reading on could mean reading a
  multi-gigabyte file with no line breaks in it.
* A first record that is not a plausible CSV header is refused: one whose
  bytes are not exactly what a CSV writer would write for the names read from
  it, quoting only where needed or everywhere, or that is not UTF-8. A JSON
  lines file fails at once, because a CSV writer would have doubled every
  quote in it.
* A header that names the same column twice is refused, because a row's cells
  could not be matched to their headings.
* A UTF-8 byte-order mark, and blank lines, before the header are skipped, so
  a file Excel saved is appended to under its real header. A file holding
  nothing but the mark gets the header straight after it, with no blank line
  between, and no second mark.
* A header that reads as one column holding a tab or a semicolon is refused
  when the columns are not declared: the file is most likely separated by one
  of those, and adopting it would give a single column no field is named
  like. Declaring that one column accepts the file.
* A file whose last row or header has no line break after it gets one before
  the first new row, so the row does not join the last cell. That is the rule
  in `Appending after a crash`_, shared with JSON lines.

XML uses the same report to refuse outright.

Writing your own
----------------

.. figure:: ../_static/imgs/feed-exports-traits.svg
   :alt: The traits to implement: ItemFormat turns items into bytes, Storage opens a destination and returns an Opened with a ByteSink, FeedExporter joins one of each into an Exporter, and an Exporter of your own takes items directly
   :figclass: dgm
   :target: ../_static/imgs/feed-exports-traits.svg

   **Four traits, one seam each.** A format never touches I/O and a storage
   never sees an item, so ``FeedExporter`` can pair any of one with any of the
   other; ``Exporter`` is the interface the engine calls.

Add a **format** by implementing ``ItemFormat`` (``name`` and ``encode``, and
optionally ``begin``, ``finish`` and ``line_framed``). It gets no I/O, so it
works over every sink at once; ``begin`` is handed the start of any document
already at the destination, and refuses there if it cannot be added to. What
``begin`` returns is written before the first item, not at open. A format
whose records are lines returns ``true`` from ``line_framed`` to share the
line feed written after a partial last line; the default is ``false``, since a
byte added to a document is only harmless when its records are lines. Add a **storage** by
implementing ``Storage`` (``name`` and ``open``). It gets no knowledge of
items, so every format works over it. ``open`` reports in ``Opened::stream``
whether what it opened is a stream, read as it is written, which the exporter
flushes after every item; this was ``Storage::flush_per_item``, asked before
anything was open, when a path could not yet say it named one. A storage that
adds to an existing document reports its start in
``Opened::existing``, read with ``ExistingDocument::read`` so the 64 KiB cap is
the same everywhere and the last byte is found by seeking; one that replaces
its destination reports ``None``. Its sink implements ``ByteSink``, whose two methods both have defaults.
``abandon`` is called before shutdown when the document is incomplete or the
crawl never started, and ``durable_on_flush`` says whether a successful flush
leaves what was written durable, which ``FeedExporter`` reads to answer
``Exporter::flush``. A sink whose bytes are visible as written keeps both defaults
(``impl ByteSink for MyWriter {}``); one that publishes atomically discards
instead of committing on ``abandon`` and answers ``false``, and one that
replaces its destination must not replace it if nothing was written. Implement ``Exporter`` directly only for
something that is not a format over a sink — a database that takes items
rather than bytes. If such an exporter publishes at close, implement
``Exporter::abandon`` too, so a crawl that never started publishes nothing.

What ``LinkSpider`` writes
--------------------------

.. _d-pageitem:

What ``LinkSpider`` writes, one JSON object per line, from
``spiders/link.rs``; gns's ``gns crawl start`` runs it. A custom spider writes whatever its own item type
serialises to.

.. list-table::
   :header-rows: 1
   :class: tbl

   * - Field
     - Type
     - Meaning
     - Written by
   * - ``url``
     - string
     - Final URL after redirects, without a user name or password
     - ``link.rs`` from ``response.url``
   * - ``status``
     - u16
     - HTTP status; always 2xx unless ``httperror_allow_all``
     - ``LinkSpider::parse``
   * - ``title``
     - string or null
     - First non-empty ``<title>`` text
     - ``markup::title``
   * - ``content_type``
     - string or null
     - Raw ``Content-Type`` header
     - ``LinkSpider::parse``
   * - ``depth``
     - u32
     - Link depth of the request that fetched it; 0 for seeds
     - ``LinkSpider::parse`` from meta
   * - ``links``
     - usize
     - Distinct outgoing http(s) links found (0 with ``--no-follow``)
     - ``LinkSpider::parse``
