//! NATS: each item published as one message.
//!
//! # The problem this solves
//!
//! A file or a bucket hands over the feed when the crawl ends. Something that
//! wants items as they are scraped — an indexer, an alerting rule, the next
//! stage of a pipeline — wants a stream instead. Publishing each item on a
//! NATS subject gives it one, to as many consumers as subscribe.
//!
//! # Why this is not a `Storage`
//!
//! A storage is a byte sink for a *document*: opened once, written to, closed
//! and committed, with a format deciding what goes first and last. A message
//! transport has no document. The unit is one item; there is nothing to put a
//! header before and no root element to close. Forced through a storage,
//! CSV's header would be published as an item and XML's closing tag as
//! another, and every consumer would have to know to skip them.
//!
//! So this is an [`Exporter`] of its own, in the same fan-out as the feed
//! exporters, and it refuses any format but JSON: each message's payload is
//! one compact JSON object with no trailing newline. [`NatsExporter::new`]
//! and the URI parser both refuse CSV and XML, rather than produce messages
//! no consumer can use.
//!
//! # What core NATS tells a publisher
//!
//! Nothing by itself. Core NATS is at-most-once: the server reads a message
//! and sends nothing back. Nor is anything the client, async-nats 0.50, does
//! with a message a confirmation:
//!
//! * **Publishing only queues.** `Client::publish` returns once the message is
//!   in a channel to the client's connection task. That task moves it into
//!   the connection's write buffer, and from there into the operating
//!   system's socket.
//! * **A flush only moves bytes towards the socket.** `Client::flush` asks the
//!   connection task to write its buffer, and never waits for the server.
//!   When the socket accepts nothing at all, the task can answer while bytes
//!   are still in its buffer. The request also outlives a reconnect and is
//!   answered by the new connection, whose buffer is empty, so a flush that
//!   straddles a lost connection succeeds.
//! * **Closing does not wait for the server.** `Client::drain` queues a PING,
//!   and the connection task closes the socket on its next turn without
//!   waiting for the reply. Bytes the server has not yet read survive only if
//!   the server writes nothing more. If it does, with the reply to a PING or a
//!   PING of its own, the client's operating system answers with a reset, and
//!   whatever was still queued between the two is thrown away. async-nats
//!   sends its first PING a moment after connecting, among the first items.
//! * **A reconnect throws the write buffer away.** When the connection drops,
//!   the connection task replaces its connection with a new one and the old
//!   one is dropped, write buffer and all. Messages still in the channel
//!   survive, because the task had not taken them yet. Messages in the old
//!   buffer, or in the socket buffers at either end, are gone.
//! * **The number of connections is exact.** `Client::statistics().connects`
//!   counts every connection the client has made. The connection task adds to
//!   it as a connection is made, before it takes another message, so reading
//!   it never lags a reconnect. The event callback is no substitute: its
//!   events travel on a bounded channel that drops them when full, and arrive
//!   later, on another task.
//!
//! Before this was understood, the exporter answered `Written` as soon as
//! `publish` returned and trusted close's flush. With a server that stalled,
//! dropped the connection and accepted the reconnect, 300 items were reported
//! written, close succeeded, and the server had received 253. Waiting for a
//! flush per item was not enough either. A server that was behind when the
//! crawl closed lost items to the reset: every item reported written, a clean
//! close, and 98 of 200 received, about one run in ten. A client that handed
//! 200 items to its socket behind a PING and then closed got 24 of them to
//! nats-server 2.10.20.
//!
//! What core NATS does confirm is delivery. The server delivers a message only
//! after handling everything the same connection sent before it. So the
//! exporter subscribes to a new inbox subject, publishes an empty message on
//! it, and waits for the message to come back. That needs the account to be
//! allowed to publish and subscribe on `_INBOX.>`. Open makes one round trip,
//! so an account without that permission fails before the crawl starts, with
//! an error that says so.
//!
//! # When an item counts as written
//!
//! An export answers [`ExportFlow::Written`] only when all four hold:
//!
//! 1. the item was published;
//! 2. a round trip that began after it came back within [`FLUSH_TIMEOUT`];
//! 3. the client's count of connections read before the publish equals the
//!    count read after the round trip;
//! 4. the client's count of errors from the server read before the publish
//!    equals the count read after the round trip's echo; see "What a server
//!    error means" below.
//!
//! The round trip's message is queued behind the item, so the connection
//! task puts it on a connection no older than the item's, and the server
//! sends it back on the connection it came in on. The item then went to a
//! connection numbered at least the first count, and the echo came back on
//! one numbered at most the second. Equal counts put both on the same
//! connection, the one the exporter was counting against, where the server
//! read the item before the message. An item that fails the third test may
//! have been in a buffer a reconnect threw away, and it is answered with
//! [`ExportFlow::Stop`], never `Written`.
//!
//! Waiting also bounds what is unconfirmed at any moment to one item per
//! exporting worker, since each worker waits before exporting the next, and
//! to [`MAX_IN_FLIGHT`] however many workers there are. Without it a stalled
//! server let the client queue two thousand messages while each was reported
//! written.
//!
//! # What a server error means
//!
//! **The echo says the server read an item, not that it took it.** nats-server
//! answers a publish the account may not make with
//! `-ERR 'Permissions Violation for Publish to "<subject>"'`, drops the
//! message, keeps the connection, and goes on to echo the confirmation queued
//! behind it. An account allowed `_INBOX.>`, as the operator's documentation
//! asks, but not the feed subject had every item answered `Written`: against
//! nats-server 2.10.20, `gns crawl start` exited 0 with three items scraped, and a
//! subscriber connected throughout received none. The only trace was the
//! client's own log line.
//!
//! So an error from the server between an item's publish and its round
//! trip's echo means the item may not have been taken. Which items an error
//! concerns cannot be read from it in general, so any error but a refused
//! confirmation counts. The event callback counts them, and an export reads
//! the count before publishing and again after the echo: if it moved, the
//! item is not confirmed, the export answers [`ExportFlow::Stop`], and close
//! fails, counting the items refused that way. An error the server sends
//! about an item comes after the item, so it is never in the first count.
//!
//! **Why the second count holds every error sent before the echo.** Three
//! facts, the last two about the versions in `Cargo.lock`:
//!
//! * nats-server handles one connection's messages in order, and writes the
//!   refusal of a publish to that connection before the echo of a message
//!   published after it.
//! * async-nats 0.50's connection task reads what the server sends in that
//!   order (`ConnectionHandler::handle_server_op`). It hands an `-ERR` to the
//!   channel of client events, with `try_send`, before it hands the echo that
//!   follows to the subscription waiting for it. But the event callback runs on
//!   a task of its own, which `connect` spawns, and on a multi-threaded
//!   runtime nothing makes that task run before the waiter: a worker runs the
//!   task it woke last first, and other workers may take either. With the
//!   count read after the echo but the client on the crawl's multi-threaded
//!   runtime, and a server sending a refusal and the next echo in one write as
//!   nats-server does, 95, 130 and 134 of 400 refused items were answered
//!   `Written` in three runs.
//! * tokio 1.53's current-thread scheduler runs the tasks woken on its own
//!   thread in the order they were woken: one queue, pushed at the back and
//!   taken from the front (`scheduler/current_thread`, `push_task` and
//!   `next_local_task`).
//!
//! So the client runs on a current-thread runtime of its own, on a thread of
//! its own (`ClientRuntime`), and so does the task that waits for each echo.
//! The connection task, the event task and that waiter then share one queue.
//! The event task is queued for the refusal before the waiter is queued for
//! the echo, the callback counts the error without awaiting anything, and the
//! waiter reads the count only once it holds the echo.
//!
//! Two limits keep that true. The event channel holds 128 events and drops
//! the rest, and the event task handles at most 128 in one turn before it
//! yields to the back of the queue. At most [`MAX_IN_FLIGHT`] items are
//! unconfirmed at once, so at most that many refusals are ever waiting, well
//! under both.
//!
//! Round trips are shared, not repeated; see `Confirmations`. A round trip
//! that can never come back is noticed within `RECHECK` rather than left to
//! time out: the connection was replaced or given up on, or the server
//! refused it.
//!
//! **Confirmed means read, not delivered.** The server has read a confirmed
//! item. Core NATS delivers it only to whoever is subscribed at that moment.
//!
//! # What a lost connection means
//!
//! A reconnect can lose only what the server had not yet confirmed. An item
//! confirmed before the connection went was read on it, so exports carry on
//! over the new connection: a server restarted between items, after one item
//! or a million, costs a long-running feed nothing. An item still waiting for
//! its confirmation when the connection went is another matter:
//!
//! * **The crawl stops.** That item answers `Stop`, and so does every export
//!   that starts after it, without publishing. The engine leaves those pages
//!   claimed, so a resumed crawl fetches them again. Some of those items did
//!   reach the server — the ones still in the channel went out on the new
//!   connection — so a resumed crawl may publish them twice. Nothing can say
//!   which, and a duplicate is visible where a gap is not. Publishing them
//!   again on the new connection instead is not done.
//! * **Close fails**, and the engine turns that into a failed close reason and
//!   a non-zero exit. The message says how many items were published, how
//!   many the server confirmed and how many it did not.
//!
//! A connection that cannot be re-established within
//! [`DEFAULT_MAX_RECONNECTS`] attempts stops the crawl too: every export after
//! that answers `Stop` without publishing. Close then says items were lost,
//! counting those never published. A connection that goes for good after the
//! last item was confirmed, with no export after it, lost nothing, and close
//! succeeds.
//!
//! A server that stops reading but keeps the connection open holds up every
//! export, because no round trip comes back while it reads nothing. That is
//! back pressure, as a slow disk gives. After [`FLUSH_TIMEOUT`] the export
//! gives up waiting and answers `Stop`.
//!
//! # What the crawl can rely on
//!
//! * **Credentials are found by name.** `NATS_CREDS`, then `NATS_TOKEN`, then
//!   `NATS_USER` with `NATS_PASSWORD`, then none; see `creds.rs`. Every error
//!   the client produces, and every error the server sends, is shown through
//!   `shown`, as a kind or a condition and never with a value it quotes.
//! * **A server that cannot be reached stops the crawl before it starts.**
//!   The connection and one round trip are made at open, so an account that
//!   may not use inbox subjects stops it too.
//! * **No item is reported written before the server has read it**, or across
//!   a lost connection it may not have survived, or when the server sent an
//!   error that may have refused it, and an item not confirmed stops the
//!   crawl and fails the close, as above.
//! * **Close confirms what is left.** It waits for a round trip covering every
//!   item published, then closes the connection, so a process that exits the
//!   moment close returns leaves nothing behind that the server has not read.
//!   A round trip that does not come back within [`FLUSH_TIMEOUT`] fails the
//!   close rather than hanging it.
//!
//! What it does *not* promise is delivery. Core NATS delivers to whoever is
//! subscribed at the moment, so a message published with nobody listening is
//! gone. That is the transport's contract. A consumer that must not miss
//! items wants a `JetStream` stream bound to the subject, which needs no
//! change to the crawler.
//!
//! Items from concurrent workers are published in whatever order the workers
//! finish, which is the same as every other exporter; there is no ordering
//! between items to preserve.
//!
//! # What confirming costs
//!
//! A round trip to the server, shared by the workers waiting at that moment.
//! Measured end to end against nats-server 2.10.20 on the loopback interface
//! (a debug build of the client, tiny items, median of six runs on a busy
//! machine), one exporting worker went from about 70 µs to about 264 µs per
//! item: a round trip there costs about 0.2 ms. Sixteen workers, the default
//! concurrency, went from about 8.5 µs to about 45 µs per item, because each
//! round trip covers the items of every worker waiting for one. Over a
//! network a round trip costs one network round trip time, shared the same
//! way. A crawl produces items at the pace it fetches pages, and each page
//! costs several round trips to a web server, so this does not show.
//! Confirming every N items instead would be cheaper only by answering
//! `Written` before the server has read the item, which is exactly the
//! overclaim this avoids; under load the sharing already confirms items in
//! batches.
//!
//! # Rust notes for newcomers
//!
//! * `AtomicBool` is a boolean that several threads can read and write
//!   without a lock. The client's event callback runs on a task of its own and
//!   sets it; `export` reads it.
//! * `OnceLock` is a cell written at most once and read freely afterwards.
//! * A `MutexGuard` unlocks when it goes out of scope. The ledger is locked in
//!   a block of its own, `{ let mut ledger = self.ledger(); … }`, so the lock
//!   is released at the closing brace, before the next `.await`: a
//!   `std::sync::Mutex` held across an `.await` can block every other task on
//!   the thread.
//! * `tokio::sync::Mutex` may be held across an `.await`, unlike the standard
//!   one, because waiting for it yields to other tasks instead of blocking the
//!   thread. That is why a round trip holds one for as long as it is out.
//! * `tokio::time::timeout(limit, future)` runs the future and gives
//!   `Err(Elapsed)` if it has not finished by then, which is why its result is
//!   matched as `Ok(Ok(..))`, `Ok(Err(..))` and `Err(..)`: the outer layer is
//!   the timeout, the inner one the confirmation.
//! * `tokio::select!` runs several futures, takes whichever finishes first and
//!   drops the rest. A round trip waits for its echo and, alongside it, for a
//!   sign that the echo can never come.
//!
//! # Read next
//!
//! `mod.rs` for the fan-out this sits in, `creds.rs` for the credentials, and
//! `docs/crawler/feed-exports.rst` for the operator's view.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use async_nats::client::{PublishErrorKind, RequestErrorKind};
use async_nats::{Client, ClientError, ConnectOptions, Event, Request, ServerError};
use async_trait::async_trait;
use bytes::Bytes;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, oneshot};
use tokio::task::{JoinError, JoinHandle};
use tracing::{debug, error, info, warn};

use super::creds::{NATS_CREDS, NatsCredentials};
use super::uri::{Destination, Feed, FeedFormat, per_message_refusal};
use super::{Durability, ExportFlow, Exporter};
use crate::error::{Error, Result};
use crate::item::Item;
use crate::shown::shown;
use crate::spider::Spider;

/// How many times the client tries to reconnect before the crawl is stopped.
///
/// With the client's back-off, doubling from nothing to a cap of four
/// seconds, sixty attempts is a little under four minutes. That keeps a crawl
/// whose output has gone for good from fetching pages nobody will receive,
/// while still giving the items in flight a connection to go out on.
pub const DEFAULT_MAX_RECONNECTS: usize = 60;

/// The longest an export waits for the server to confirm its item, and close
/// for the last ones.
///
/// Named for the flush it bounded before confirmation became a round trip to
/// the server.
pub const FLUSH_TIMEOUT: Duration = Duration::from_secs(30);

/// How often a confirmation still out checks whether it can ever come back:
/// whether the connection was replaced or given up on, or the server refused
/// it.
const RECHECK: Duration = Duration::from_millis(10);

/// The most items published and not yet decided at once.
///
/// It keeps the refusals that can be waiting on the client's event channel
/// under the 128 it holds and the 128 its task handles in one turn; the module
/// documentation says why that matters. An export past it waits for another to
/// be decided, which each is within [`FLUSH_TIMEOUT`], so it slows a crawl of
/// more than 64 workers and never stops one. The default is 16.
pub const MAX_IN_FLIGHT: usize = 64;

/// How long close waits for the client to finish closing its connection
/// before stopping the runtime it runs on.
///
/// Every item was confirmed before this, so giving up loses nothing: the
/// socket is closed without the goodbye a drain sends, and the server sees
/// the connection end.
const CLOSE_WAIT: Duration = Duration::from_secs(5);

/// Server round trips that confirm published items, shared between exports.
///
/// Each export takes a ticket once its item is published. A round trip reads
/// how many tickets exist, then sends a message that only this client listens
/// for, and waits for the server to deliver it back. The echo covers every
/// ticket it read: those items were queued ahead of the message, a connection
/// carries them in the order they were queued, and the server handles one
/// connection's messages in that order.
///
/// One round trip runs at a time. Exports that arrive while one is out wait
/// for their turn and usually find their ticket covered when they get it, so
/// concurrent workers share round trips instead of each paying for one.
///
/// `Arc`, because the client's event callback records a refusal.
#[derive(Debug, Default)]
struct Confirmations {
    /// Tickets handed out; the first is 1.
    issued: AtomicU64,
    /// The highest ticket a completed round trip covers.
    confirmed: AtomicU64,
    /// Held for the length of one round trip.
    turn: tokio::sync::Mutex<()>,
    /// What the server said when it refused a confirmation, once it has.
    refused: OnceLock<String>,
    /// Errors the server has sent, other than refusing a confirmation, as the
    /// event callback counts them.
    errors: AtomicU64,
    /// The first of those errors, as the client reports it.
    first_error: OnceLock<String>,
    /// The count of errors the latest completed round trip read once it held
    /// its echo.
    echo_errors: AtomicU64,
}

/// Why a round trip did not come back.
#[derive(Debug)]
enum Unconfirmed {
    /// The connection was replaced while it was out. What that means for an
    /// item is for the ledger's counts to decide.
    Reconnected,
    /// The client gave up reconnecting, or its connection task has ended.
    Lost,
    /// The server refused the confirmation, as it does when the account may
    /// not publish or subscribe on the client's inbox subjects.
    Refused(String),
}

/// Whether a server error refuses a confirmation: a permissions violation
/// on an inbox subject, which is where confirmations travel.
fn refuses_confirmation(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("permissions violation") && message.contains("_inbox.")
}

/// What happened to the items handed to the exporter: confirmed, published
/// and not confirmed, or never published.
///
/// A plain struct behind one lock rather than several atomics, so close reads
/// every count from the same instant, and so an item not confirmed halts the
/// exporter in the same step that counts it.
///
/// A replaced connection changes no count. An item counted as written was
/// confirmed on the connection it went out on, so the server had read it, and
/// no later reconnect can take that back. What a reconnect can lose is an item
/// not yet confirmed, and `settle` counts that item as not confirmed.
///
/// `Clone` and `Copy` so close can take a snapshot and release the lock.
#[derive(Debug, Default, Clone, Copy)]
struct Ledger {
    /// The client's count of connections made, as last seen.
    connection: u64,
    /// Items published.
    published: usize,
    /// Items the server confirmed, on the connection they were published on.
    written: usize,
    /// How many times the connection was replaced.
    replaced: u64,
    /// Items published and answered with `Stop`, because a connection was
    /// lost or the server stopped taking them before they were confirmed.
    unconfirmed: usize,
    /// Of `unconfirmed`, the items the server sent an error about, or may
    /// have, between their publish and their confirmation.
    refused: usize,
    /// The client's count of errors from the server when open's round trip
    /// came back, which close compares its own against.
    errors_at_open: u64,
    /// Items answered with `Stop` without being published, because the
    /// connection had gone for good or an earlier item was not confirmed.
    unpublished: usize,
    /// Set once an item is not confirmed: from then on exports stop
    /// publishing.
    halted: bool,
}

impl Ledger {
    /// Notes the connection the client has now, counting a replacement.
    fn follow(&mut self, connection: u64) {
        if connection != self.connection {
            self.replaced += connection.saturating_sub(self.connection);
            self.connection = connection;
        }
    }

    /// Decides one item once the server has confirmed it: written, if no
    /// connection was made between `before`, read before the publish, and
    /// `after`, read after the confirmation.
    fn settle(&mut self, before: u64, after: u64) -> bool {
        self.follow(after);
        if before == after {
            self.written += 1;
            true
        } else {
            self.unconfirmed();
            false
        }
    }

    /// Records an item published and not confirmed.
    fn unconfirmed(&mut self) {
        self.unconfirmed += 1;
        self.halted = true;
    }

    /// Records an item published and not confirmed because the server sent
    /// an error that may have refused it.
    fn refused(&mut self) {
        self.refused += 1;
        self.unconfirmed();
    }

    /// Items published and neither confirmed nor answered `Stop`: those whose
    /// exports were cancelled, or have yet to finish.
    fn undecided(&self) -> usize {
        self.published
            .saturating_sub(self.written.saturating_add(self.unconfirmed))
    }

    /// Whether any item handed to the exporter may not have reached the
    /// server: published and not confirmed, or never published.
    fn at_risk(&self) -> bool {
        self.unconfirmed > 0 || self.unpublished > 0
    }

    /// The counts, in words, for close to report.
    fn account(&self) -> String {
        format!(
            "of {} items published, {} were confirmed by the server and {} were not, {} of them \
             because the server answered with an error before confirming them, and {} more were \
             not published because the connection had gone or an item before them was not \
             confirmed; a resumed crawl fetches the pages of \
             the items not confirmed or not published again, and may publish the ones not \
             confirmed twice",
            self.published, self.written, self.unconfirmed, self.refused, self.unpublished
        )
    }
}

/// The client's count of connections made, the initial one included.
fn connections(client: &Client) -> u64 {
    client.statistics().connects.load(Ordering::SeqCst)
}

/// A current-thread runtime of the client's own, on a thread of its own.
///
/// The client is connected from a task on it, so the tasks async-nats spawns,
/// the connection task and the event task, run on it, and so does the task
/// that waits for each round trip's echo. On one current-thread runtime those
/// tasks run in the order they were woken, which is what lets that waiter
/// read a count of server errors that holds every error sent before the echo.
/// The module documentation has the reasoning and the versions it rests on.
struct ClientRuntime {
    /// Where the client's tasks are spawned from outside.
    handle: Handle,
    /// Held while the runtime runs. Dropped, it ends the runtime's thread,
    /// which drops the runtime, cancelling every task on it and closing the
    /// connection.
    _stop: oneshot::Sender<()>,
}

impl ClientRuntime {
    /// Starts the runtime on a new thread.
    fn start() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        std::thread::Builder::new()
            .name("gns-nats".to_owned())
            .spawn(move || {
                // Runs the client's tasks until `stop` is dropped, which ends
                // the wait with an error that means exactly that.
                let _ = runtime.block_on(stopped);
            })?;
        Ok(Self {
            handle,
            _stop: stop,
        })
    }
}

/// A task on the client's runtime, aborted if whoever awaits it stops
/// waiting, so a round trip given up on leaves no subscription behind.
struct Aborting<T>(JoinHandle<T>);

impl<T> Future for Aborting<T> {
    type Output = std::result::Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx)
    }
}

impl<T> Drop for Aborting<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The client and the runtime it runs on, from open until close.
struct Connection {
    /// The client, a cheap handle to clone.
    client: Client,
    /// The runtime its tasks run on.
    runtime: ClientRuntime,
}

/// Publishes each item as one JSON message on a NATS subject.
pub struct NatsExporter {
    /// `nats://host:port`, never with credentials.
    server: String,
    /// The subject every item is published on.
    subject: String,
    /// Credentials chosen in code, or `None` to read the environment at open.
    credentials: Option<NatsCredentials>,
    /// Reconnection attempts before giving up.
    max_reconnects: usize,
    /// The client and its runtime, from open until close.
    ///
    /// A `std::sync::Mutex`, because it is only held long enough to clone the
    /// client and the runtime's handle out, and never across an `.await`.
    connection: Mutex<Option<Connection>>,
    /// Set once the connection is gone for good.
    lost: Arc<AtomicBool>,
    /// Set once the client has closed its connection after a drain.
    closed: Arc<AtomicBool>,
    /// Places for items published and not yet decided; see [`MAX_IN_FLIGHT`].
    in_flight: Semaphore,
    /// Which items may not have arrived; see [`Ledger`].
    ledger: Mutex<Ledger>,
    /// The round trips that confirm items; see [`Confirmations`].
    confirmations: Arc<Confirmations>,
}

impl NatsExporter {
    /// Publishes on `subject` at `server`, such as `nats://localhost:4222`.
    ///
    /// Credentials are read from the environment when the crawl opens.
    ///
    /// # Errors
    ///
    /// A format other than JSON Lines, which cannot be framed one item per
    /// message; a server address that is not `nats://`, or that carries a
    /// credential; or a subject no publisher can use.
    pub fn new(server: &str, subject: &str, format: FeedFormat) -> Result<Self> {
        if format != FeedFormat::JsonLines {
            return Err(per_message_refusal(format));
        }
        // Through the same parser as a settings file, so the same credential
        // refusal and the same subject rules apply to code.
        let feed = Feed::parse(&format!("{}/{subject}", server.trim_end_matches('/')))?;
        let Destination::Nats { server, subject } = feed.destination() else {
            return Err(Error::Config(
                "a NatsExporter needs a nats:// server address, as in nats://localhost:4222"
                    .to_owned(),
            ));
        };
        Ok(Self::from_parsed(server.clone(), subject.clone()))
    }

    /// Builds from a destination the parser has already checked.
    pub(crate) fn from_parsed(server: String, subject: String) -> Self {
        Self {
            server,
            subject,
            credentials: None,
            max_reconnects: DEFAULT_MAX_RECONNECTS,
            connection: Mutex::new(None),
            lost: Arc::new(AtomicBool::new(false)),
            closed: Arc::new(AtomicBool::new(false)),
            in_flight: Semaphore::new(MAX_IN_FLIGHT),
            ledger: Mutex::new(Ledger::default()),
            confirmations: Arc::default(),
        }
    }

    /// Waits until a round trip covers `ticket`, running one if none that
    /// will is already out; see [`Confirmations`].
    ///
    /// Returns the count of server errors read after the echo of the round
    /// trip that covered `ticket`, or of a later one, which is never lower.
    async fn confirm(
        &self,
        client: &Client,
        runtime: &Handle,
        ticket: u64,
    ) -> std::result::Result<u64, Unconfirmed> {
        let confirmations = &self.confirmations;
        loop {
            if confirmations.confirmed.load(Ordering::SeqCst) >= ticket {
                return Ok(confirmations.echo_errors.load(Ordering::SeqCst));
            }
            let _turn = confirmations.turn.lock().await;
            // A round trip that ended while this waited may have covered it.
            if confirmations.confirmed.load(Ordering::SeqCst) >= ticket {
                return Ok(confirmations.echo_errors.load(Ordering::SeqCst));
            }
            // Read before the round trip's message is queued, so every ticket
            // it covers belongs to an item queued ahead of that message. The
            // caller took `ticket` before calling, so this covers it.
            let covers = confirmations.issued.load(Ordering::SeqCst);
            let errors = self.round_trip(client, runtime).await?;
            // The count before the tickets, so an export that finds its
            // ticket covered reads a count no older than the round trip that
            // covered it.
            confirmations
                .echo_errors
                .fetch_max(errors, Ordering::SeqCst);
            confirmations.confirmed.fetch_max(covers, Ordering::SeqCst);
        }
    }

    /// Publishes an empty message on a new inbox subject this client
    /// subscribes to, waits for the server to deliver it back, and returns
    /// the client's count of server errors read once it has.
    ///
    /// The server delivers it only after handling everything the connection
    /// carried before it, which is what makes it a confirmation. The wait,
    /// and the count, happen on the client's runtime, which is what makes the
    /// count hold every error the server sent before the echo; see "What a
    /// server error means" in the module documentation. It is ended early,
    /// rather than left to the caller's timeout, when it can never come back:
    /// the message may have been in a buffer a reconnect threw away, the
    /// client has given up, or the server refused it.
    async fn round_trip(
        &self,
        client: &Client,
        runtime: &Handle,
    ) -> std::result::Result<u64, Unconfirmed> {
        let at_start = connections(client);
        let inbox = client.new_inbox();
        // No timeout of the client's own: the caller bounds the wait.
        let request = Request::new().inbox(inbox.clone()).timeout(None);
        let waiter = {
            let (client, confirmations) = (client.clone(), Arc::clone(&self.confirmations));
            Aborting(runtime.spawn(async move {
                let echoed = client.send_request(inbox, request).await;
                // Read on the client's runtime once the echo is here: every
                // error the server sent before it has been counted by now.
                (
                    echoed.map(drop),
                    confirmations.errors.load(Ordering::SeqCst),
                )
            }))
        };
        let hopeless = async {
            let mut recheck = crate::interval::every(RECHECK);
            loop {
                recheck.tick().await;
                if self.lost.load(Ordering::SeqCst) {
                    return Unconfirmed::Lost;
                }
                if let Some(refusal) = self.confirmations.refused.get() {
                    return Unconfirmed::Refused(refusal.clone());
                }
                if connections(client) != at_start {
                    return Unconfirmed::Reconnected;
                }
            }
        };
        tokio::select! {
            joined = waiter => match joined {
                Ok((Ok(()), errors)) => Ok(errors),
                // Subscribing, publishing or waiting fails this way only once
                // the client's connection task has ended.
                Ok((Err(err), _)) if err.kind() == RequestErrorKind::Other => {
                    Err(Unconfirmed::Lost)
                }
                // The server answered that nobody listens on the inbox: it did
                // not accept this client's subscription.
                Ok((Err(err), _)) => Err(Unconfirmed::Refused(shown(&err).to_string())),
                // The client's runtime has stopped, and the connection with it.
                Err(_) => Err(Unconfirmed::Lost),
            },
            why = hopeless => Err(why),
        }
    }

    /// Uses these credentials instead of reading the environment at open.
    #[must_use]
    pub fn with_credentials(mut self, credentials: NatsCredentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Gives up reconnecting after this many attempts instead of
    /// [`DEFAULT_MAX_RECONNECTS`].
    ///
    /// At least one: the client reads zero as "for ever", and a crawl that can
    /// never learn its output is gone would fetch pages for nobody
    /// indefinitely.
    #[must_use]
    pub fn max_reconnects(mut self, attempts: usize) -> Self {
        self.max_reconnects = attempts.max(1);
        self
    }

    /// The client and its runtime's handle, if the exporter is open.
    fn connected(&self) -> Option<(Client, Handle)> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|connection| (connection.client.clone(), connection.runtime.handle.clone()))
    }

    /// The client, if the exporter is open.
    #[cfg(test)]
    fn client(&self) -> Option<Client> {
        self.connected().map(|(client, _)| client)
    }

    /// The first error the server sent, other than refusing a confirmation.
    fn first_error(&self) -> &str {
        self.confirmations
            .first_error
            .get()
            .map_or("the client reported none", String::as_str)
    }

    /// Waits, for at most [`CLOSE_WAIT`], until the client has closed its
    /// connection after a drain, or has given up on it.
    async fn closing(&self) {
        let closed = async {
            while !(self.closed.load(Ordering::SeqCst) || self.lost.load(Ordering::SeqCst)) {
                tokio::time::sleep(RECHECK).await;
            }
        };
        let _ = tokio::time::timeout(CLOSE_WAIT, closed).await;
    }

    /// The ledger, locked. Never hold the guard across an `.await`.
    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The verdict once the connection is gone for good.
    fn stop(&self) -> ExportFlow {
        ExportFlow::Stop {
            reason: format!(
                "the connection to the NATS server at {} was lost and could not be re-established",
                self.server
            ),
        }
    }

    /// The verdict once an item published has not been confirmed.
    fn at_risk(&self) -> ExportFlow {
        ExportFlow::Stop {
            reason: format!(
                "an item published to the NATS server at {} was not confirmed, and core NATS \
                 cannot say whether the server read it, so the crawl stops and the pages still \
                 being exported stay queued",
                self.server
            ),
        }
    }

    /// The connection options without credentials: the reconnect budget and
    /// the event callback that records what the exporter learns from events.
    fn connect_options(&self) -> ConnectOptions {
        let lost = Arc::clone(&self.lost);
        let closed = Arc::clone(&self.closed);
        let confirmations = Arc::clone(&self.confirmations);
        let server = self.server.clone();
        ConnectOptions::new()
            .max_reconnects(self.max_reconnects)
            .event_callback(move |event| {
                let lost = Arc::clone(&lost);
                let closed = Arc::clone(&closed);
                let confirmations = Arc::clone(&confirmations);
                let server = server.clone();
                // Nothing in here may await: a round trip's count of errors
                // is right only if the callback has finished with every error
                // queued before its echo by the time the waiter runs; see
                // "What a server error means" in the module documentation.
                async move {
                    match event {
                        // Only so a refused confirmation fails at once rather
                        // than when it times out. That it never came back is
                        // what stops the export, so an event dropped or late
                        // costs time, not correctness.
                        Event::ServerError(refusal)
                            if matches!(&refusal, ServerError::Other(message)
                                if refuses_confirmation(message)) =>
                        {
                            let refusal = shown(&refusal).to_string();
                            error!(
                                server = %server,
                                error = %refusal,
                                "the NATS server refused the message the nats: feed confirms items \
                                 with; the crawl will stop"
                            );
                            let _ = confirmations.refused.set(refusal);
                        }
                        // Any other error the server sends may be an item's
                        // refusal: nats-server refuses a publish the account
                        // may not make with an error and keeps the connection.
                        // Only counted here; which items it may concern is for
                        // `export` to judge from the count. The text first, so
                        // a count above zero always has one to show.
                        Event::ServerError(server_error) => {
                            let text = shown(&server_error).to_string();
                            let first = confirmations.first_error.set(text.clone()).is_ok();
                            confirmations.errors.fetch_add(1, Ordering::SeqCst);
                            if first {
                                error!(
                                    server = %server,
                                    error = %text,
                                    "the NATS server answered the nats: feed with an error; no \
                                     item it had not confirmed by then counts as written, and \
                                     the crawl will stop"
                                );
                            }
                        }
                        // What close waits for after its drain.
                        Event::Closed => {
                            closed.store(true, Ordering::SeqCst);
                            debug!(server = %server, "the NATS client closed its connection");
                        }
                        // Only for the log. What the exporter decides rests
                        // on the client's count of connections, which cannot
                        // arrive late or be dropped the way an event can.
                        Event::Disconnected => warn!(
                            server = %server,
                            "lost the connection to the NATS server; reconnecting. Messages it \
                             had not yet read are gone, so the crawl stops if an item was still \
                             waiting for the server to confirm it"
                        ),
                        // Only giving up counts as lost. `Closed` is also what
                        // our own close produces, and must not turn a clean
                        // finish into a failure.
                        Event::ClientError(ClientError::MaxReconnects) => {
                            lost.store(true, Ordering::SeqCst);
                            error!(
                                server = %server,
                                "could not reconnect to the NATS server; the crawl will stop"
                            );
                        }
                        other => debug!(server = %server, event = %other, "NATS client event"),
                    }
                }
            })
    }

    /// Applies the credentials to the connection options.
    async fn authenticate(
        options: ConnectOptions,
        credentials: &NatsCredentials,
    ) -> Result<ConnectOptions> {
        Ok(match credentials {
            NatsCredentials::CredentialsFile(path) => {
                // Only the kind of the error is reported, not its text: the
                // client parses the file's contents, and a parser's message
                // may quote what it could not parse.
                options.credentials_file(path).await.map_err(|err| {
                    Error::Config(format!(
                        "could not use the NATS credentials file {} named by {NATS_CREDS}: {}",
                        path.display(),
                        err.kind()
                    ))
                })?
            }
            NatsCredentials::Token(token) => options.token(token.expose().to_owned()),
            NatsCredentials::UserPassword { user, password } => {
                options.user_and_password(user.clone(), password.expose().to_owned())
            }
            NatsCredentials::Anonymous => options,
        })
    }
}

#[async_trait]
impl Exporter for NatsExporter {
    fn name(&self) -> &str {
        "jsonlines->nats"
    }

    /// Connects, so a server that cannot be reached, or that refuses the
    /// credentials, stops the crawl before a page is fetched.
    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        let credentials = match &self.credentials {
            Some(credentials) => credentials.clone(),
            None => NatsCredentials::from_process_env()?,
        };
        info!(
            server = %self.server,
            subject = %self.subject,
            credentials = %credentials.describe(),
            "connecting a nats: feed"
        );
        // In a test build, a server off this machine is refused before the
        // client resolves its name, which `reqwest`'s resolver cannot see.
        let host = url::Url::parse(&self.server)
            .ok()
            .and_then(|server| server.host_str().map(str::to_owned))
            .unwrap_or_default();
        crate::hermetic::refuse_off_machine(&host)?;
        let options = Self::authenticate(self.connect_options(), &credentials).await?;
        let runtime = ClientRuntime::start()?;
        let address = self.server.clone();
        // Connected from a task on the client's runtime, so the tasks the
        // client spawns run there; see `ClientRuntime`.
        let connecting = runtime
            .handle
            .spawn(async move { options.connect(address.as_str()).await });
        let client = match connecting.await {
            Ok(Ok(client)) => client,
            Ok(Err(err)) => {
                return Err(Error::other(format!(
                    "could not connect the nats: feed to {}: {}",
                    self.server,
                    shown(&err)
                )));
            }
            Err(stopped) => {
                return Err(Error::other(format!(
                    "could not connect the nats: feed to {}: the runtime the NATS client runs on \
                     stopped first: {}",
                    self.server,
                    shown(&stopped)
                )));
            }
        };
        // One round trip before any page is fetched, so an account that may
        // not use the inbox subjects confirmations travel on stops the crawl
        // here, saying so, rather than at its first item.
        let opened =
            match tokio::time::timeout(FLUSH_TIMEOUT, self.round_trip(&client, &runtime.handle))
                .await
            {
                Ok(Ok(errors)) => Ok(errors),
                Ok(Err(Unconfirmed::Refused(refusal))) => {
                    Err(format!("the server refused it: {refusal}"))
                }
                Ok(Err(Unconfirmed::Lost | Unconfirmed::Reconnected)) => {
                    Err("the connection was lost first".to_owned())
                }
                Err(_) => Err(format!(
                    "it did not come back within {} seconds",
                    FLUSH_TIMEOUT.as_secs()
                )),
            };
        let errors_at_open = match opened {
            Ok(errors) => errors,
            Err(why) => {
                if let Err(err) = client.drain().await {
                    debug!(error = %shown(&err), "closing the NATS connection reported an error");
                }
                return Err(Error::other(format!(
                    "the nats: feed to {} confirms each item by sending the server a message on \
                     an inbox subject and waiting for it to come back, and the first such message \
                     did not: {why}. The account needs permission to publish and subscribe on \
                     _INBOX.>",
                    self.server
                )));
            }
        };
        {
            let mut ledger = self.ledger();
            // The first connection is where counting starts. Without it the
            // ledger would see the move from no connection to this one as a
            // replacement.
            ledger.connection = connections(&client);
            ledger.errors_at_open = errors_at_open;
        }
        *self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Connection { client, runtime });
        Ok(())
    }

    /// Answers `Durable` without doing anything, because there is nothing
    /// left to do: `export` answers `Written` only once the server has
    /// confirmed the item on the connection it went out on, with no error
    /// from the server in between, so everything this exporter has accepted
    /// has already left the process. An item that was not confirmed was
    /// answered `Stop`, never `Written`, and the engine keeps its page for
    /// that reason.
    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        Ok(Durability::Durable)
    }

    /// Publishes the item as one message, and answers `Written` only once the
    /// server has confirmed it, on the connection it was published on.
    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        if self.lost.load(Ordering::SeqCst) {
            self.ledger().unpublished += 1;
            return Ok(self.stop());
        }
        // Not open, or already closed: nothing to publish to, and not this
        // item's fault. The same answer a feed exporter gives, and never
        // `Written` for an item that went nowhere.
        let Some((client, runtime)) = self.connected() else {
            return Ok(ExportFlow::Stop {
                reason: super::feed::NOT_OPEN.to_owned(),
            });
        };
        // An item that cannot be serialised is about this item alone.
        let payload = Bytes::from(item.to_json()?);
        let size = payload.len();
        // Held until this item is decided; see `MAX_IN_FLIGHT`. Acquiring
        // fails only on a closed semaphore, and this one is never closed.
        let Ok(_place) = self.in_flight.acquire().await else {
            return Ok(self.at_risk());
        };
        // Both read before publishing: the connection the item goes to cannot
        // be older than the first count, and an error the server sends about
        // the item is reported after it, so it is not in the second.
        let (before, errors_before) = {
            let mut ledger = self.ledger();
            ledger.follow(connections(&client));
            if ledger.halted {
                // Answered `Stop` without being published, as an item after
                // a lost connection is, so close counts it among the items
                // not delivered.
                ledger.unpublished += 1;
                return Ok(self.at_risk());
            }
            (
                ledger.connection,
                self.confirmations.errors.load(Ordering::SeqCst),
            )
        };
        if let Err(err) = client.publish(self.subject.clone(), payload).await {
            return match err.kind() {
                // Too big is this item's problem; the next may fit.
                PublishErrorKind::MaxPayloadExceeded => Err(Error::other(format!(
                    "an item of {size} bytes is larger than the NATS server at {} accepts in one \
                     message, so it was not published",
                    self.server
                ))),
                // A subject the client refuses would refuse every item.
                PublishErrorKind::InvalidSubject => Ok(ExportFlow::Stop {
                    reason: format!(
                        "the NATS client refused the subject {:?}, so no item can be published",
                        self.subject
                    ),
                }),
                // The client's connection handler has gone, which is what
                // giving up on reconnecting looks like from here.
                PublishErrorKind::Send => {
                    self.lost.store(true, Ordering::SeqCst);
                    self.ledger().unpublished += 1;
                    Ok(self.stop())
                }
            };
        }
        self.ledger().published += 1;
        // Taken once the item is queued, so a round trip that reads the count
        // of tickets after this covers the item.
        let ticket = self.confirmations.issued.fetch_add(1, Ordering::SeqCst) + 1;
        let errors_after = match tokio::time::timeout(
            FLUSH_TIMEOUT,
            self.confirm(&client, &runtime, ticket),
        )
        .await
        {
            Ok(Ok(errors)) => Some(errors),
            // A reconnect is for the counts below to judge: this item's round
            // trip began after its publish, so the count has moved past the
            // one read before it, and the item is not counted as written.
            Ok(Err(Unconfirmed::Reconnected)) => None,
            Ok(Err(Unconfirmed::Lost)) => {
                self.lost.store(true, Ordering::SeqCst);
                self.ledger().unconfirmed();
                return Ok(self.stop());
            }
            Ok(Err(Unconfirmed::Refused(refusal))) => {
                self.ledger().unconfirmed();
                return Ok(ExportFlow::Stop {
                    reason: format!(
                        "the NATS server at {} refused the message the nats: feed confirms items \
                         with, so no item can be confirmed: {refusal}",
                        self.server
                    ),
                });
            }
            Err(_) => {
                self.ledger().unconfirmed();
                return Ok(ExportFlow::Stop {
                    reason: format!(
                        "the NATS server at {} did not take a published item within {} seconds",
                        self.server,
                        FLUSH_TIMEOUT.as_secs()
                    ),
                });
            }
        };
        // An error the server sent between the publish and the echo may be
        // this item's refusal, which the echo does not rule out. The count
        // after the echo holds every error sent before it; see "What a server
        // error means" in the module documentation.
        if errors_after.is_some_and(|errors| errors > errors_before) {
            self.ledger().refused();
            return Ok(ExportFlow::Stop {
                reason: format!(
                    "the NATS server at {} answered with an error after an item was published and \
                     before confirming it, so it may not have taken the item, and the crawl stops; \
                     the first error it sent was: {}",
                    self.server,
                    self.first_error()
                ),
            });
        }
        // Read after the confirmation, and compared under the same lock that
        // moves the counts to a new connection; see `Ledger`.
        let written = self.ledger().settle(before, connections(&client));
        Ok(if written {
            ExportFlow::Written
        } else {
            self.at_risk()
        })
    }

    /// Waits for the server to confirm everything published, then closes the
    /// connection, and fails if any item may not have arrived.
    ///
    /// An item may not have arrived if it was published and not confirmed, or
    /// refused unpublished because the connection had gone for good. A
    /// connection replaced, or lost for good, after every item was confirmed
    /// is not a failure: the server had read them all.
    ///
    /// The confirmation must come first. Closing hands nothing more to the
    /// server: bytes the server has not yet read are lost if it writes to the
    /// connection after the client has closed it, as it does to answer a PING.
    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        // Taken in its own statement so the lock is released before any
        // `.await`.
        let taken = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(Connection { client, runtime }) = taken else {
            return Ok(());
        };
        // Every ticket issued, so items whose exports stopped waiting, or were
        // cancelled, are confirmed as well before the connection closes.
        let ticket = self.confirmations.issued.load(Ordering::SeqCst);
        let flushed = match tokio::time::timeout(
            FLUSH_TIMEOUT,
            self.confirm(&client, &runtime.handle, ticket),
        )
        .await
        {
            Ok(Ok(errors)) => Ok(errors),
            // Only a round trip that still had items to cover can see a
            // reconnect, and those items may have been in the buffer it threw
            // away.
            Ok(Err(Unconfirmed::Reconnected)) => {
                Err("the connection was replaced before the server confirmed them".to_owned())
            }
            Ok(Err(Unconfirmed::Lost)) => {
                self.lost.store(true, Ordering::SeqCst);
                Err("the connection had ended before the server confirmed them".to_owned())
            }
            Ok(Err(Unconfirmed::Refused(refusal))) => Err(format!(
                "the server refused the message that confirms them: {refusal}"
            )),
            Err(_) => Err(format!(
                "the server did not confirm them within {} seconds",
                FLUSH_TIMEOUT.as_secs()
            )),
        };
        // Read before closing the connection, so the answer cannot depend on
        // how quickly the client reports its own close.
        let lost = self.lost.load(Ordering::SeqCst);
        let ledger = {
            let mut ledger = self.ledger();
            // Only to count a reconnect after the last export. It cannot lose
            // an item already confirmed, and one it could lose was not, which
            // the confirmation above has already decided.
            ledger.follow(connections(&client));
            *ledger
        };
        // Drained, then given a moment to close, then its runtime stopped,
        // which closes whatever is left; `CLOSE_WAIT` says why that is safe.
        match client.drain().await {
            Ok(()) => self.closing().await,
            Err(err) => {
                debug!(error = %shown(&err), "closing the NATS connection reported an error");
            }
        }
        drop(runtime);
        // A connection gone for good after every item was confirmed lost
        // nothing, because the server had read each of them. Only an item not
        // confirmed, or never published, fails the close.
        if lost && (ledger.at_risk() || flushed.is_err()) {
            return Err(Error::other(format!(
                "items were lost: the connection to the NATS server at {} was lost and could not \
                 be re-established; {}",
                self.server,
                ledger.account()
            )));
        }
        // Items the server may not have taken: those answered `Stop` for an
        // error, and those only close's round trip confirmed, if the server
        // has sent an error since open. Their exports read no count before
        // publishing that is left to compare, so close compares with open's.
        let errors_since_open = flushed
            .as_ref()
            .is_ok_and(|errors| *errors > ledger.errors_at_open);
        if ledger.refused > 0 || (ledger.undecided() > 0 && errors_since_open) {
            return Err(Error::other(format!(
                "items may not have been accepted: the NATS server at {} answered with {} \
                 error(s) while items were being published, and no item it had not confirmed \
                 when it did is counted as written; the first error it sent was: {}; {}",
                self.server,
                self.confirmations.errors.load(Ordering::SeqCst),
                self.first_error(),
                ledger.account()
            )));
        }
        if ledger.at_risk() {
            return Err(Error::other(format!(
                "items may have been lost: not every item published to the NATS server at {} was \
                 confirmed, and the connection was replaced {} time(s) during the crawl; {}",
                self.server,
                ledger.replaced,
                ledger.account()
            )));
        }
        flushed.map(drop).map_err(|reason| {
            Error::other(format!(
                "items may have been lost: the last messages published to the NATS server at {} \
                 were not written to the connection ({reason})",
                self.server
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::net::SocketAddr;

    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::watch;
    use tokio::task::JoinHandle;

    use super::super::creds::{Secret, generated_secret};
    use super::*;
    use crate::spiders::LinkSpider;

    /// A shared record a fake server appends to.
    type Log<T> = Arc<Mutex<Vec<T>>>;

    /// What the fake server does with a login.
    #[derive(Clone, Copy)]
    enum Mode {
        /// Accepts any client.
        Accept,
        /// Refuses every login, as a server refuses wrong credentials.
        RefuseLogin,
        /// Refuses every item, as nats-server refuses a publish the account
        /// may not make, while still echoing the confirmations.
        RefuseItems,
        /// Refuses the items holding [`MARK`] and takes the rest.
        RefuseMarked,
    }

    /// What an item the fake server refuses in `Mode::RefuseMarked` holds.
    const MARK: &[u8] = b"\"refuse\":true";

    /// Whether the fake server refuses a publish of `payload` in `mode`.
    fn refuses(mode: Mode, payload: &[u8]) -> bool {
        match mode {
            Mode::RefuseItems => true,
            Mode::RefuseMarked => payload.windows(MARK.len()).any(|window| window == MARK),
            Mode::Accept | Mode::RefuseLogin => false,
        }
    }

    /// Switches a test flips to misbehave the connection being served.
    ///
    /// `watch` channels, because a connection needs both the current value
    /// and a way to wait for it to change: `borrow` reads it, `changed`
    /// waits.
    struct Control {
        /// While true, the connection reads nothing more, as a server too
        /// busy to keep up does; the client's socket fills behind it.
        stalled: watch::Sender<bool>,
        /// Bumped to drop the connection being served, as a server that
        /// restarts does. A connection accepted afterwards is served normally.
        drops: watch::Sender<u64>,
        /// Bumped to send the client a `PING` from a stalled connection, as
        /// nats-server does every two minutes whether or not it is keeping up.
        pings: watch::Sender<u64>,
        /// Connections that have ended, so a test can wait until the server
        /// has read everything a client sent before it closed.
        ended: watch::Sender<usize>,
    }

    /// A NATS server small enough to read: the text protocol, one client at a
    /// time, on the loopback interface.
    ///
    /// A real server is not needed to prove what this exporter decides —
    /// what it sends, when it waits, what it does when the server goes — and
    /// a test that needed one would not run on a laptop without it.
    struct FakeServer {
        /// Where it listens.
        address: SocketAddr,
        /// Each `PUB` received: subject and payload.
        published: Log<(String, Vec<u8>)>,
        /// Each `CONNECT` received, parsed.
        connects: Log<serde_json::Value>,
        /// The stall and drop switches.
        control: Arc<Control>,
        /// The accept loop. Aborting it closes the listener and the connection
        /// together, which is what a server going away looks like.
        task: JoinHandle<()>,
    }

    impl FakeServer {
        /// Starts listening.
        async fn start(mode: Mode) -> Result<Self> {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let address = listener.local_addr()?;
            let published: Log<(String, Vec<u8>)> = Arc::default();
            let connects: Log<serde_json::Value> = Arc::default();
            let control = Arc::new(Control {
                stalled: watch::Sender::new(false),
                drops: watch::Sender::new(0),
                pings: watch::Sender::new(0),
                ended: watch::Sender::new(0),
            });
            let (to_publish, to_connect, controls) = (
                Arc::clone(&published),
                Arc::clone(&connects),
                Arc::clone(&control),
            );
            let task = tokio::spawn(async move {
                // Served inline, one client at a time, so aborting this task
                // drops every socket it holds.
                while let Ok((socket, _)) = listener.accept().await {
                    let _ = serve(socket, mode, &to_publish, &to_connect, &controls).await;
                    controls.ended.send_modify(|ended| *ended += 1);
                }
            });
            Ok(Self {
                address,
                published,
                connects,
                control,
                task,
            })
        }

        /// The server's URI.
        fn uri(&self) -> String {
            format!("nats://{}", self.address)
        }

        /// A copy of what has been published so far.
        fn published(&self) -> Vec<(String, Vec<u8>)> {
            self.published
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        /// The distinct `n` fields of the items received so far.
        fn received(&self) -> HashSet<u64> {
            self.published
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter_map(|(_, payload)| {
                    serde_json::from_slice::<serde_json::Value>(payload)
                        .ok()?
                        .get("n")?
                        .as_u64()
                })
                .collect()
        }

        /// A copy of the logins received so far.
        fn connects(&self) -> Vec<serde_json::Value> {
            self.connects
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        /// Stops reading from the connection being served.
        fn stall(&self) {
            self.control.stalled.send_replace(true);
        }

        /// Reads again from the connection being served.
        fn resume(&self) {
            self.control.stalled.send_replace(false);
        }

        /// Sends the client a `PING` from the stalled connection being served,
        /// before it reads anything more.
        fn ping(&self) {
            self.control.pings.send_modify(|pings| *pings += 1);
        }

        /// Drops the connection being served and serves the next one
        /// normally.
        fn drop_connection(&self) {
            // The drop first: a stalled connection that saw the stall lifted
            // before the drop would read on, and record items on a connection
            // the test means to have lost.
            self.control.drops.send_modify(|drops| *drops += 1);
            self.control.stalled.send_replace(false);
        }

        /// Waits until `count` connections have ended.
        async fn ended(&self, count: usize) -> Result<()> {
            let mut ended = self.control.ended.subscribe();
            crate::wait::within(
                &format!("{count} connections to end"),
                ended.wait_for(|n| *n >= count),
            )
            .await?
            .map_err(|err| Error::other(err.to_string()))?;
            Ok(())
        }

        /// Stops the server and waits until it has gone.
        async fn stop(self) {
            self.task.abort();
            let _ = self.task.await;
        }
    }

    /// Speaks just enough of the protocol to one client.
    async fn serve(
        socket: TcpStream,
        mode: Mode,
        published: &Log<(String, Vec<u8>)>,
        connects: &Log<serde_json::Value>,
        control: &Control,
    ) -> std::io::Result<()> {
        let mut stalled = control.stalled.subscribe();
        let mut drops = control.drops.subscribe();
        let mut pings = control.pings.subscribe();
        // A drop or a ping asked for before this connection was accepted was
        // meant for an earlier one.
        drops.mark_unchanged();
        pings.mark_unchanged();
        // The client's own subscriptions, subject to subscription id.
        let mut subscriptions = std::collections::HashMap::<String, String>::new();
        let (read, write) = socket.into_split();
        let mut reader = BufReader::new(read);
        // Buffered, and flushed only once everything read so far has been
        // handled, as nats-server writes: a refusal and the echo handled
        // after it then reach the client in one write, and the client reads
        // them in one go. Written one at a time, the event task had time to
        // run between them, and a test could not tell a client that orders
        // them from one that does not.
        let mut write = tokio::io::BufWriter::new(write);
        write
            .write_all(
                b"INFO {\"server_id\":\"fake\",\"version\":\"2.10.0\",\"proto\":1,\"headers\":true,\"max_payload\":1048576}\r\n",
            )
            .await?;
        let mut line = String::new();
        loop {
            if reader.buffer().is_empty() {
                write.flush().await?;
            }
            line.clear();
            // `select!` runs both and takes whichever finishes first. Losing
            // a half-read line to the drop does not matter: the connection
            // is being thrown away.
            let read = tokio::select! {
                read = reader.read_line(&mut line) => read?,
                _ = drops.changed() => return Ok(()),
            };
            if read == 0 {
                return Ok(());
            }
            // Checked after reading, so a line read once the stall is on is
            // held, not acted on: nothing is recorded on a stalled connection.
            // What was handled before it is sent, as a server that stops
            // reading has already written its answers.
            while *stalled.borrow_and_update() {
                write.flush().await?;
                tokio::select! {
                    // `biased` polls in order, so a drop wins over the stall
                    // being lifted at the same moment, and a ping asked for
                    // before the stall was lifted goes out before reading on.
                    biased;
                    _ = drops.changed() => return Ok(()),
                    _ = pings.changed() => write.write_all(b"PING\r\n").await?,
                    _ = stalled.changed() => {}
                }
            }
            if drops.has_changed().unwrap_or(true) {
                return Ok(());
            }
            let op = line.trim_end();
            if let Some(json) = op.strip_prefix("CONNECT ") {
                connects
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(serde_json::from_str(json).unwrap_or(serde_json::Value::Null));
                if matches!(mode, Mode::RefuseLogin) {
                    write
                        .write_all(b"-ERR 'Authorization Violation'\r\n")
                        .await?;
                    write.flush().await?;
                    return Ok(());
                }
            } else if op == "PING" {
                write.write_all(b"PONG\r\n").await?;
            } else if let Some(rest) = op.strip_prefix("SUB ") {
                // `SUB <subject> [queue] <sid>`.
                let words: Vec<&str> = rest.split_whitespace().collect();
                if let (Some(subject), Some(sid)) = (words.first(), words.last()) {
                    subscriptions.insert((*subject).to_owned(), (*sid).to_owned());
                }
            } else if let Some(rest) = op.strip_prefix("UNSUB ") {
                // `UNSUB <sid> [max]`.
                let sid = rest.split_whitespace().next().unwrap_or_default();
                subscriptions.retain(|_, subscribed| subscribed != sid);
            } else if let Some(rest) = op.strip_prefix("PUB ") {
                // `PUB <subject> [reply] <size>`, then the payload and CRLF.
                let words: Vec<&str> = rest.split_whitespace().collect();
                let subject = words.first().copied().unwrap_or_default().to_owned();
                let reply = if words.len() == 3 {
                    words.get(1).copied()
                } else {
                    None
                };
                let size: usize = words.last().and_then(|word| word.parse().ok()).unwrap_or(0);
                let mut payload = vec![0; size + 2];
                reader.read_exact(&mut payload).await?;
                payload.truncate(size);
                if let Some(sid) = subscriptions.get(&subject) {
                    // On a subject the client subscribes to, which is how the
                    // exporter confirms items: delivered back, in order, as a
                    // server does, and not an item.
                    let reply = reply.map(|reply| format!("{reply} ")).unwrap_or_default();
                    write
                        .write_all(format!("MSG {subject} {sid} {reply}{size}\r\n").as_bytes())
                        .await?;
                    write.write_all(&payload).await?;
                    write.write_all(b"\r\n").await?;
                } else if refuses(mode, &payload) {
                    // As nats-server answers a publish the account may not
                    // make: the message is dropped and the connection kept,
                    // and what follows is handled as usual.
                    write
                        .write_all(
                            format!(
                                "-ERR 'Permissions Violation for Publish to \"{subject}\"'\r\n"
                            )
                            .as_bytes(),
                        )
                        .await?;
                } else {
                    published
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((subject, payload));
                }
            }
        }
    }

    /// A spider to hand the exporter; it is never run.
    fn spider() -> Result<LinkSpider> {
        LinkSpider::new(&["https://example.com/"])
    }

    /// An exporter connected to `server`, shareable between export tasks.
    async fn open_exporter(server: &FakeServer, spider: &dyn Spider) -> Result<Arc<NatsExporter>> {
        let exporter = NatsExporter::new(&server.uri(), "crawl.items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::Anonymous);
        exporter.open(spider).await?;
        Ok(Arc::new(exporter))
    }

    /// Exports items `0..count`, each padded to `padding` bytes, all at once,
    /// as many crawl workers would. Returns the tasks, in item order.
    fn export_concurrently(
        exporter: &Arc<NatsExporter>,
        spider: &Arc<dyn Spider>,
        count: u64,
        padding: usize,
    ) -> Vec<JoinHandle<Result<ExportFlow>>> {
        let body = "x".repeat(padding);
        (0..count)
            .map(|n| {
                let (exporter, spider) = (Arc::clone(exporter), Arc::clone(spider));
                let item = Item::from_value(serde_json::json!({ "n": n, "body": body }));
                tokio::spawn(async move { exporter.export(&item, spider.as_ref()).await })
            })
            .collect()
    }

    /// How many exports answered `Written` and how many `Stop`.
    async fn verdicts(exports: Vec<JoinHandle<Result<ExportFlow>>>) -> Result<(usize, usize)> {
        let (mut written, mut stopped) = (0, 0);
        for export in exports {
            match export
                .await
                .map_err(|err| Error::other(err.to_string()))??
            {
                ExportFlow::Written => written += 1,
                ExportFlow::Stop { .. } => stopped += 1,
            }
        }
        Ok((written, stopped))
    }

    /// Proves a format that needs a document is refused rather than published
    /// as messages no consumer can use.
    #[test]
    fn a_format_that_needs_a_document_is_refused() {
        for format in [FeedFormat::Csv, FeedFormat::Xml] {
            let Err(err) = NatsExporter::new("nats://127.0.0.1:4222", "items", format) else {
                panic!("{format:?} cannot be framed one item per message and must be refused");
            };
            assert!(
                err.to_string().contains("one message"),
                "the refusal must say why: {err}"
            );
        }
        assert!(
            NatsExporter::new("nats://127.0.0.1:4222", "items", FeedFormat::JsonLines).is_ok(),
            "one JSON object per message is what this exporter publishes"
        );
    }

    /// Proves each item is one message holding one JSON object, and that close
    /// hands every published message to the connection before returning.
    ///
    /// Publishing only queues a message for the client's connection task. A
    /// process that exits as soon as close returns — which is what `gns crawl start`
    /// does — takes that queue with it unless close waited for it to be
    /// written. So the exporter runs on a runtime of its own, dropped the
    /// moment close returns, to be exactly that process. The client's own
    /// runtime, where its connection task runs, is stopped by close as it
    /// returns, which is what the end of the process does to it.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_item_is_one_message_and_none_is_left_behind_at_close() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let uri = server.uri();
        let items: Vec<serde_json::Value> = (0..3)
            .map(|n| serde_json::json!({ "n": n, "title": format!("page {n}") }))
            .collect();
        let to_export = items.clone();
        let process = std::thread::spawn(move || -> Result<()> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let exporter = NatsExporter::new(&uri, "crawl.items", FeedFormat::JsonLines)?
                    .with_credentials(NatsCredentials::Anonymous);
                let spider = spider()?;
                exporter.open(&spider).await?;
                for value in to_export {
                    let flow = exporter.export(&Item::from_value(value), &spider).await?;
                    assert!(matches!(flow, ExportFlow::Written), "{flow:?}");
                }
                exporter.close(&spider).await
            })?;
            // Dropping the runtime cancels every task on it, the client's
            // connection task included, as the end of a process would.
            drop(runtime);
            Ok(())
        });
        tokio::task::spawn_blocking(move || process.join())
            .await
            .map_err(|err| Error::other(err.to_string()))?
            .map_err(|_| Error::other("the exporting thread panicked"))??;

        let published = crate::wait::until("the server to receive three messages", async || {
            let published = server.published();
            (published.len() >= 3).then_some(published)
        })
        .await?;
        assert_eq!(
            published.len(),
            3,
            "every message published before close must reach the server: {published:?}"
        );
        for ((subject, payload), value) in published.iter().zip(&items) {
            assert_eq!(subject, "crawl.items");
            assert!(
                !payload.ends_with(b"\n"),
                "a message is one object, not a line of a file"
            );
            let decoded: serde_json::Value = serde_json::from_slice(payload)?;
            assert_eq!(&decoded, value, "the payload is the item, in order");
        }
        server.stop().await;
        Ok(())
    }

    /// Proves a crawl whose connection holds closes cleanly, with every item
    /// written and received, when many workers export at once.
    ///
    /// Counting what a lost connection puts at risk must not make an ordinary
    /// run fail. Watching the client's `Connected` event for reconnects would:
    /// the first connection raises that event too, and it arrives on another
    /// task after open has returned, in the middle of the exports.
    #[tokio::test(flavor = "multi_thread")]
    async fn concurrent_exports_over_a_connection_that_holds_close_cleanly() -> Result<()> {
        const ITEMS: u64 = 200;
        let server = FakeServer::start(Mode::Accept).await?;
        let spider: Arc<dyn Spider> = Arc::new(spider()?);
        let exporter = open_exporter(&server, spider.as_ref()).await?;

        let exports = export_concurrently(&exporter, &spider, ITEMS, 4_000);
        let (written, stopped) = verdicts(exports).await?;
        let closing = exporter.close(spider.as_ref()).await;
        server.ended(1).await?;

        assert_eq!(
            (written, stopped),
            (200, 0),
            "over a connection that holds, every item is written"
        );
        if let Err(err) = closing {
            panic!("a run that lost nothing must close cleanly, but close said: {err}");
        }
        assert_eq!(
            server.received().len(),
            200,
            "and every item reaches the server"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves an item reported written reaches a server that was behind when
    /// the crawl closed, even when the server then writes to the connection.
    ///
    /// Before confirmation was a round trip, an export trusted the client's
    /// flush, which only moves bytes towards the socket, and close did not wait
    /// for the server to read them. If the server wrote anything after the
    /// client had closed, the client's operating system answered with a reset
    /// and the bytes still queued between them were thrown away. The write can
    /// be the reply to the PING async-nats sends a moment after connecting, or
    /// a PING of the server's own. That made the test above fail about one run
    /// in ten, with every item reported written, a clean close, and 98 of 200
    /// received.
    ///
    /// Here the server stalls before the exports, so it is behind by all of
    /// them, and sends its PING while still stalled. An exporter that does not
    /// wait for the server reports every item written and closes during the
    /// stall, and the PING loses what the server had not read. One that waits
    /// cannot finish before the stall is lifted.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_behind_at_close_still_receives_every_item_written() -> Result<()> {
        const ITEMS: u64 = 200;
        let server = FakeServer::start(Mode::Accept).await?;
        let spider: Arc<dyn Spider> = Arc::new(spider()?);
        let exporter = open_exporter(&server, spider.as_ref()).await?;
        server.stall();

        let exports = export_concurrently(&exporter, &spider, ITEMS, 4_000);
        let mut crawl = {
            let (exporter, spider) = (Arc::clone(&exporter), Arc::clone(&spider));
            tokio::spawn(async move {
                let verdicts = verdicts(exports).await;
                (verdicts, exporter.close(spider.as_ref()).await)
            })
        };
        // Every item the bound on items in flight lets out published, then
        // time for an exporter that does not wait for the server to finish and
        // close while the server is stalled.
        crate::wait::until(
            "every item the bound lets out to be published",
            async || (exporter.ledger().published >= MAX_IN_FLIGHT).then_some(()),
        )
        .await?;
        let during_stall = tokio::time::timeout(Duration::from_millis(500), &mut crawl)
            .await
            .ok();
        server.ping();
        server.resume();
        let (verdicts, closing) = match during_stall {
            Some(finished) => finished,
            None => crawl.await,
        }
        .map_err(|err| Error::other(err.to_string()))?;
        let (written, stopped) = verdicts?;
        server.ended(1).await?;

        assert_eq!(
            (written, stopped),
            (200, 0),
            "a server that is behind but still reading is back pressure, not a failure"
        );
        if let Err(err) = closing {
            panic!("nothing was lost, so close must succeed, but it said: {err}");
        }
        assert_eq!(
            server.received().len(),
            200,
            "every item reported written, with a clean close, must have reached the server"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves a connection lost with items in flight, then re-established,
    /// neither counts the items it may have lost as written nor closes as a
    /// success.
    ///
    /// The server stalls, so the client's socket and buffer fill; then it
    /// drops the connection and accepts the reconnect. The client throws away
    /// the old connection's buffer, and a flush straddling the reconnect
    /// succeeds on the new one. Before the fix, all these items were reported
    /// written and close succeeded while the server had read only some.
    ///
    /// The stall starts before the first item, so the server confirms nothing
    /// on the first connection: every item lost on the wire must have been
    /// answered `Stop`, never `Written`, and close must count the items not
    /// confirmed. 64 items, as many as may wait for confirmation at once, of
    /// 300 KB are 19 MB, several times what the loopback socket buffers hold,
    /// so some items are certainly still in the client when the connection
    /// goes.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_lost_with_items_in_flight_is_not_a_clean_close() -> Result<()> {
        const ITEMS: u64 = 64;
        assert_eq!(
            usize::try_from(ITEMS).ok(),
            Some(MAX_IN_FLIGHT),
            "every item must be allowed in flight at once, or some are never published"
        );
        let server = FakeServer::start(Mode::Accept).await?;
        let spider: Arc<dyn Spider> = Arc::new(spider()?);
        let exporter = open_exporter(&server, spider.as_ref()).await?;
        server.stall();

        let exports = export_concurrently(&exporter, &spider, ITEMS, 300_000);
        // Drop only once every item is in the client, so each is on one side
        // of the loss or the other, not yet to be published.
        crate::wait::until("every item to be published", async || {
            (exporter.ledger().published >= MAX_IN_FLIGHT).then_some(())
        })
        .await?;
        assert_eq!(
            exporter.ledger().published,
            MAX_IN_FLIGHT,
            "every item must be published before the connection is dropped"
        );
        server.drop_connection();

        // Each verdict against its item, so an item answered written can be
        // looked for among those the server received.
        let (mut written, mut stopped) = (HashSet::new(), 0);
        for (n, export) in (0..ITEMS).zip(exports) {
            match export
                .await
                .map_err(|err| Error::other(err.to_string()))??
            {
                ExportFlow::Written => {
                    written.insert(n);
                }
                ExportFlow::Stop { .. } => stopped += 1,
            }
        }
        let closing = exporter.close(spider.as_ref()).await;
        server.ended(2).await?;
        let received = server.received();
        let lost = MAX_IN_FLIGHT - received.len();
        let ledger = *exporter.ledger();

        let Err(err) = closing else {
            panic!(
                "close reported a clean success, but {lost} of {MAX_IN_FLIGHT} items never \
                 reached the server and {} were reported written",
                written.len()
            );
        };
        let message = err.to_string();
        assert!(
            message.contains("may have been lost"),
            "close must say items may have been lost: {message}"
        );
        let mut missing: Vec<u64> = written.difference(&received).copied().collect();
        missing.sort_unstable();
        assert!(
            missing.is_empty(),
            "every item lost on the wire must have been answered Stop, never Written, but items \
             {missing:?} were answered Written and never reached the server: {message}"
        );
        assert_eq!(
            ledger.unconfirmed, stopped,
            "every item here was published before the connection went, so each one answered \
             Stop was not confirmed, and close must count them all: {message}"
        );
        assert!(
            message.contains(&format!("{stopped} were not")),
            "close must name the items not confirmed: {message}"
        );
        assert!(
            stopped > 0,
            "items still in the client when the connection went must not be counted as written, \
             but all {} were",
            written.len()
        );
        server.stop().await;
        Ok(())
    }

    /// Proves an item the server refuses is never answered `Written`: its
    /// export stops the crawl, and close fails, counting the items published,
    /// confirmed and refused, and quoting the server's refusal.
    ///
    /// nats-server answers a publish the account may not make with
    /// `-ERR 'Permissions Violation for Publish to "<subject>"'`, keeps the
    /// connection, and still echoes the confirmation published after it, which
    /// was all an export waited for. With an account allowed `_INBOX.>` but not
    /// the feed subject, every item was answered written and close succeeded:
    /// `gns crawl start` exited 0 with three items scraped, and a subscriber
    /// received none.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_item_the_server_refuses_is_never_written() -> Result<()> {
        let server = FakeServer::start(Mode::RefuseItems).await?;
        let spider = spider()?;
        let exporter = open_exporter(&server, &spider).await?;
        for n in 0..3 {
            let item = Item::from_value(serde_json::json!({ "n": n }));
            let flow = exporter.export(&item, &spider).await?;
            assert!(
                matches!(flow, ExportFlow::Stop { .. }),
                "the server refused item {n}, so it must not be answered written: {flow:?}"
            );
        }
        let Err(err) = exporter.close(&spider).await else {
            panic!("the server refused the item published, so close must not succeed");
        };
        let message = err.to_string();
        assert!(
            message.contains(
                "of 1 items published, 0 were confirmed by the server and 1 were not, 1 of them \
                 because the server answered with an error"
            ),
            "close must count the item published, none confirmed and one refused, and the two \
             exports after it must not have published: {message}"
        );
        assert!(
            message.contains("Permissions Violation for Publish to \"crawl.items\""),
            "close must quote the server's refusal: {message}"
        );
        assert!(server.received().is_empty());
        server.stop().await;
        Ok(())
    }

    /// Proves the NATS exporter answers an item it has nowhere to publish,
    /// before open and after close, with something other than `Written`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_nats_exporter_that_is_not_open_publishes_nothing() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let exporter = NatsExporter::new(&server.uri(), "crawl.items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::Anonymous);
        super::super::conformance::an_item_with_nowhere_to_go_is_never_written(
            &exporter,
            "a NATS exporter",
        )
        .await?;
        assert!(server.received().is_empty());
        server.stop().await;
        Ok(())
    }

    /// Proves the NATS exporter never reports an item delivered that the
    /// server refused, and that a crawl over a persistent queue keeps the
    /// item's page; see `export::conformance`. A server of its own for each
    /// check, because the fake serves one client at a time.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_item_is_never_reported_delivered_over_nats() -> Result<()> {
        let what = "a NATS server that refuses every item";
        let refusing = |server: &FakeServer| {
            NatsExporter::new(&server.uri(), "crawl.items", FeedFormat::JsonLines)
                .map(|exporter| exporter.with_credentials(NatsCredentials::Anonymous))
        };

        let server = FakeServer::start(Mode::RefuseItems).await?;
        super::super::conformance::a_refused_item_is_never_delivered(&refusing(&server)?, what)
            .await?;
        assert!(server.received().is_empty());
        server.stop().await;

        let server = FakeServer::start(Mode::RefuseItems).await?;
        super::super::conformance::a_refused_items_page_is_never_acknowledged(
            Arc::new(refusing(&server)?),
            what,
        )
        .await?;
        assert!(server.received().is_empty());
        server.stop().await;
        Ok(())
    }

    /// Proves the items the server took are written and the one it refused
    /// is not, and that the crawl stops at the refusal.
    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_items_the_server_took_are_written() -> Result<()> {
        let server = FakeServer::start(Mode::RefuseMarked).await?;
        let spider = spider()?;
        let exporter = open_exporter(&server, &spider).await?;
        let mut flows = Vec::new();
        for (n, refuse) in [(0, false), (1, false), (2, true), (3, false)] {
            let item = Item::from_value(serde_json::json!({ "n": n, "refuse": refuse }));
            flows.push(matches!(
                exporter.export(&item, &spider).await?,
                ExportFlow::Written
            ));
        }
        assert_eq!(
            flows,
            [true, true, false, false],
            "items 0 and 1 were taken and written, item 2 was refused, and the crawl stops there"
        );
        let Err(err) = exporter.close(&spider).await else {
            panic!("the server refused an item, so close must not succeed");
        };
        let message = err.to_string();
        assert!(
            message.contains(
                "of 3 items published, 2 were confirmed by the server and 1 were not, 1 of them \
                 because the server answered with an error"
            ),
            "close must count what was published, confirmed and refused: {message}"
        );
        assert_eq!(server.received(), HashSet::from([0, 1]));
        server.stop().await;
        Ok(())
    }

    /// Proves no item the server refused is answered `Written` when many
    /// workers export at once and share round trips, and that every item
    /// answered `Written` reached the server.
    ///
    /// The refusal reaches the exporter through the client's event callback,
    /// on another task than the echo; `a_refusal_sent_with_its_echo_is_never_missed`
    /// is the test for the order the two are seen in.
    #[tokio::test(flavor = "multi_thread")]
    async fn concurrent_exports_never_write_an_item_the_server_refused() -> Result<()> {
        const ITEMS: u64 = 60;
        let refused = |n: u64| n % 7 == 3;
        let server = FakeServer::start(Mode::RefuseMarked).await?;
        let spider: Arc<dyn Spider> = Arc::new(spider()?);
        let exporter = open_exporter(&server, spider.as_ref()).await?;
        let exports: Vec<_> = (0..ITEMS)
            .map(|n| {
                let (exporter, spider) = (Arc::clone(&exporter), Arc::clone(&spider));
                let item = Item::from_value(serde_json::json!({ "n": n, "refuse": refused(n) }));
                tokio::spawn(async move { exporter.export(&item, spider.as_ref()).await })
            })
            .collect();
        let mut written = HashSet::new();
        for (n, export) in (0..ITEMS).zip(exports) {
            if let ExportFlow::Written = export
                .await
                .map_err(|err| Error::other(err.to_string()))??
            {
                written.insert(n);
            }
        }
        let closing = exporter.close(spider.as_ref()).await;
        let received = server.received();
        let ledger = *exporter.ledger();

        let mut wrongly: Vec<u64> = written.iter().copied().filter(|n| refused(*n)).collect();
        wrongly.sort_unstable();
        assert!(
            wrongly.is_empty(),
            "the server refused items {wrongly:?}, and they were answered written"
        );
        let mut missing: Vec<u64> = written.difference(&received).copied().collect();
        missing.sort_unstable();
        assert!(
            missing.is_empty(),
            "items {missing:?} were answered written and never reached the server"
        );
        assert!(
            ledger.refused > 0,
            "at least one item was refused before the crawl stopped"
        );
        assert!(
            closing.is_err(),
            "the server refused items, so close must not succeed"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves a refusal the server sends in the same write as the echo after
    /// it is always counted before the echo is seen, over many connections.
    ///
    /// async-nats hands the refusal to its event task and the echo to the
    /// task waiting for it, in that order, and nothing on a multi-threaded
    /// runtime makes the first run first. With the count read after the echo
    /// but the client on this test's multi-threaded runtime, 95, 130 and 134
    /// of 400 refused items were answered written in three runs. On the
    /// client's own current-thread runtime the event task runs first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refusal_sent_with_its_echo_is_never_missed() -> Result<()> {
        const RUNS: usize = 200;
        let server = FakeServer::start(Mode::RefuseItems).await?;
        let spider = spider()?;
        let mut written = 0;
        for _ in 0..RUNS {
            let exporter = open_exporter(&server, &spider).await?;
            let item = Item::from_value(serde_json::json!({ "n": 1 }));
            if matches!(exporter.export(&item, &spider).await?, ExportFlow::Written) {
                written += 1;
            }
            let _ = exporter.close(&spider).await;
        }
        assert_eq!(
            written, 0,
            "the server refused every item, and {written} of {RUNS} were answered written"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves a lost connection that carried nothing is survived: the export
    /// after the reconnect is written and close succeeds.
    ///
    /// Stopping the crawl for every reconnect would turn a server restarted
    /// between items into a failed crawl with nothing lost.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_lost_with_nothing_at_risk_is_survived() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let spider = spider()?;
        let exporter = open_exporter(&server, &spider).await?;
        let client = exporter
            .client()
            .ok_or_else(|| Error::other("the exporter is open"))?;

        server.drop_connection();
        // Wait for the client to have reconnected, so the export below is
        // plainly after the loss rather than straddling it.
        reconnected(&client, 2).await?;
        assert_eq!(connections(&client), 2, "the client must have reconnected");

        let item = Item::from_value(serde_json::json!({ "n": 1 }));
        let flow = exporter.export(&item, &spider).await?;
        assert!(
            matches!(flow, ExportFlow::Written),
            "nothing was at risk when the connection went, so the export must be written: \
             {flow:?}"
        );
        if let Err(err) = exporter.close(&spider).await {
            panic!("nothing was at risk, so close must succeed, but it said: {err}");
        }
        server.ended(2).await?;
        assert_eq!(
            server.received(),
            HashSet::from([1]),
            "and the item arrives"
        );
        server.stop().await;
        Ok(())
    }

    /// Waits until the client has made `count` connections, the first
    /// included.
    async fn reconnected(client: &Client, count: u64) -> Result<()> {
        crate::wait::until(
            &format!("the client to make {count} connections"),
            async || (connections(client) >= count).then_some(()),
        )
        .await
    }

    /// Proves a reconnect after items were confirmed does not end the crawl:
    /// the exports after it are written, close succeeds, and every item
    /// reported written reached the server.
    ///
    /// A confirmed item was read by the server on the connection it went out
    /// on, so no later reconnect can take it back. Before this was fixed, the
    /// exporter still counted confirmed items as at risk once their connection
    /// was replaced: every export after a server restart answered `Stop`, and
    /// close failed saying items may have been lost, so one routine reconnect
    /// ended a `--forever` feed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reconnect_after_confirmed_items_is_survived() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let spider = spider()?;
        let exporter = open_exporter(&server, &spider).await?;
        let client = exporter
            .client()
            .ok_or_else(|| Error::other("the exporter is open"))?;

        for n in 0..3 {
            let item = Item::from_value(serde_json::json!({ "n": n }));
            let flow = exporter.export(&item, &spider).await?;
            assert!(
                matches!(flow, ExportFlow::Written),
                "item {n}, before the reconnect: {flow:?}"
            );
        }
        assert_eq!(
            server.received(),
            HashSet::from([0, 1, 2]),
            "an item answered written has been read by the server"
        );

        server.drop_connection();
        // Plainly after the loss, so no item below straddles it.
        reconnected(&client, 2).await?;

        for n in 3..6 {
            let item = Item::from_value(serde_json::json!({ "n": n }));
            let flow = exporter.export(&item, &spider).await?;
            assert!(
                matches!(flow, ExportFlow::Written),
                "the items confirmed before the reconnect were read by the server, so the \
                 reconnect put nothing at risk and item {n} after it must be written: {flow:?}"
            );
        }
        if let Err(err) = exporter.close(&spider).await {
            panic!("every item was confirmed, so close must succeed, but it said: {err}");
        }
        server.ended(2).await?;
        assert_eq!(
            server.received(),
            (0..6).collect::<HashSet<u64>>(),
            "every item answered written reached the server"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves an item in flight when the connection is replaced is still
    /// answered `Stop`, stops the exports after it, and fails the close, which
    /// counts it as not confirmed and the item confirmed before it as
    /// confirmed.
    ///
    /// A reconnect throws away what the client had not yet handed to the
    /// server, so an item whose confirmation straddles one may be gone.
    /// Surviving a reconnect after confirmed items must not extend to it.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_item_in_flight_during_a_reconnect_stops_the_crawl_and_fails_the_close() -> Result<()>
    {
        let server = FakeServer::start(Mode::Accept).await?;
        let spider: Arc<dyn Spider> = Arc::new(spider()?);
        let exporter = open_exporter(&server, spider.as_ref()).await?;
        let client = exporter
            .client()
            .ok_or_else(|| Error::other("the exporter is open"))?;

        let item = Item::from_value(serde_json::json!({ "n": 0 }));
        let flow = exporter.export(&item, spider.as_ref()).await?;
        assert!(
            matches!(flow, ExportFlow::Written),
            "item 0, before the stall: {flow:?}"
        );

        server.stall();
        let in_flight = {
            let (exporter, spider) = (Arc::clone(&exporter), Arc::clone(&spider));
            let item = Item::from_value(serde_json::json!({ "n": 1 }));
            tokio::spawn(async move { exporter.export(&item, spider.as_ref()).await })
        };
        // Drop only once item 1 is published, so it is in the client waiting
        // for its confirmation when the connection goes.
        crate::wait::until("item 1 to be published", async || {
            (exporter.ledger().published >= 2).then_some(())
        })
        .await?;
        assert_eq!(
            exporter.ledger().published,
            2,
            "item 1 must be published before the connection is dropped"
        );
        server.drop_connection();

        let flow = in_flight
            .await
            .map_err(|err| Error::other(err.to_string()))??;
        assert!(
            matches!(flow, ExportFlow::Stop { .. }),
            "item 1 was not confirmed on the connection it went out on, so it must not be \
             answered written: {flow:?}"
        );
        reconnected(&client, 2).await?;
        let item = Item::from_value(serde_json::json!({ "n": 2 }));
        let flow = exporter.export(&item, spider.as_ref()).await?;
        assert!(
            matches!(flow, ExportFlow::Stop { .. }),
            "once an item is not confirmed the crawl stops, so item 2 is not published: {flow:?}"
        );

        let Err(err) = exporter.close(spider.as_ref()).await else {
            panic!("item 1 was not confirmed, so close must not succeed");
        };
        let message = err.to_string();
        assert!(
            message.contains("may have been lost"),
            "close must say items may have been lost: {message}"
        );
        assert!(
            message.contains("of 2 items published, 1 were confirmed by the server and 1 were not"),
            "close must count item 0 as confirmed and item 1 as not: {message}"
        );
        server.ended(2).await?;
        let received = server.received();
        assert!(
            received.contains(&0) && !received.contains(&2),
            "item 0, answered written, reached the server, and item 2 was never published: \
             {received:?}"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves a connection lost for good after every item was confirmed
    /// closes cleanly.
    ///
    /// The server read each item before the connection went, so nothing was
    /// lost, and failing the close would fail a crawl that delivered all it
    /// scraped. An export after the loss is another matter; see
    /// `a_lost_connection_stops_the_crawl_and_fails_the_close`.
    #[tokio::test]
    async fn a_connection_lost_for_good_after_every_item_was_confirmed_closes_cleanly() -> Result<()>
    {
        let server = FakeServer::start(Mode::Accept).await?;
        let exporter = NatsExporter::new(&server.uri(), "crawl.items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::Anonymous)
            .max_reconnects(1);
        let spider = spider()?;
        exporter.open(&spider).await?;
        let item = Item::from_value(serde_json::json!({ "n": 1 }));
        let flow = exporter.export(&item, &spider).await?;
        assert!(matches!(flow, ExportFlow::Written), "{flow:?}");
        assert_eq!(
            server.received(),
            HashSet::from([1]),
            "an item answered written has been read by the server"
        );

        server.stop().await;
        crate::wait::until("the client to give up reconnecting", async || {
            exporter.lost.load(Ordering::SeqCst).then_some(())
        })
        .await?;
        if let Err(err) = exporter.close(&spider).await {
            panic!("the server had read every item, so close must succeed, but it said: {err}");
        }
        Ok(())
    }

    /// Proves a connection lost for good stops the crawl and fails the close.
    ///
    /// Otherwise the crawl keeps fetching pages whose items go nowhere, and
    /// exits zero at the end over a stream that stopped half way.
    #[tokio::test]
    async fn a_lost_connection_stops_the_crawl_and_fails_the_close() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let exporter = NatsExporter::new(&server.uri(), "crawl.items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::Anonymous)
            .max_reconnects(1);
        let spider = spider()?;
        exporter.open(&spider).await?;
        let item = Item::from_value(serde_json::json!({ "n": 1 }));
        let flow = exporter.export(&item, &spider).await?;
        assert!(matches!(flow, ExportFlow::Written), "{flow:?}");

        server.stop().await;

        let stopped = crate::wait::until("an export to ask for the crawl to stop", async || {
            matches!(
                exporter.export(&item, &spider).await,
                Ok(ExportFlow::Stop { .. })
            )
            .then_some(())
        })
        .await;
        assert!(
            stopped.is_ok(),
            "once reconnecting has given up, an export must ask for the crawl to stop"
        );
        let Err(err) = exporter.close(&spider).await else {
            panic!("a crawl whose stream was cut must not close as a success");
        };
        assert!(
            err.to_string().contains("items were lost"),
            "the close must say items were lost: {err}"
        );
        Ok(())
    }

    /// Proves the credentials the environment names are the ones the server is
    /// given, for a token and for a user and password.
    #[tokio::test]
    async fn the_chosen_credentials_reach_the_server() -> Result<()> {
        let spider = spider()?;

        let token = generated_secret();
        let with_token = FakeServer::start(Mode::Accept).await?;
        let exporter = NatsExporter::new(&with_token.uri(), "items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::Token(Secret::new(token.clone())));
        exporter.open(&spider).await?;
        exporter.close(&spider).await?;
        let logins = with_token.connects();
        assert_eq!(
            logins.first().map(|login| login["auth_token"].clone()),
            Some(serde_json::Value::String(token)),
            "the token must be what the server was given"
        );

        let password = generated_secret();
        let with_password = FakeServer::start(Mode::Accept).await?;
        let exporter = NatsExporter::new(&with_password.uri(), "items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::UserPassword {
                user: "crawler".to_owned(),
                password: Secret::new(password.clone()),
            });
        exporter.open(&spider).await?;
        exporter.close(&spider).await?;
        let logins = with_password.connects();
        let login = logins.first().cloned().unwrap_or_default();
        assert_eq!(login["user"], "crawler");
        assert_eq!(login["pass"], serde_json::Value::String(password));

        with_token.stop().await;
        with_password.stop().await;
        Ok(())
    }

    /// Proves a refused login fails the open, before any page is fetched, with
    /// a message that names the server and not the password.
    #[tokio::test]
    async fn a_refused_login_is_reported_without_the_secret() -> Result<()> {
        let server = FakeServer::start(Mode::RefuseLogin).await?;
        let password = generated_secret();
        let exporter = NatsExporter::new(&server.uri(), "items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::UserPassword {
                user: "crawler".to_owned(),
                password: Secret::new(password.clone()),
            });
        let Err(err) = exporter.open(&spider()?).await else {
            panic!("a refused login must fail the open");
        };
        let message = err.to_string();
        assert!(
            !message.contains(&password),
            "the password must not appear in the error: {message}"
        );
        assert!(
            message.contains(&server.address.to_string()),
            "but the server must, or the failure cannot be diagnosed: {message}"
        );
        server.stop().await;
        Ok(())
    }

    /// Proves a credentials file that cannot be read stops the crawl, naming
    /// the file and the variable, instead of connecting without it.
    ///
    /// The server here accepts anyone, so falling back to an anonymous login
    /// would succeed — which is exactly the silent failure this refuses.
    #[tokio::test]
    async fn a_credentials_file_that_cannot_be_read_is_named() -> Result<()> {
        let server = FakeServer::start(Mode::Accept).await?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("crawler.creds");
        let exporter = NatsExporter::new(&server.uri(), "items", FeedFormat::JsonLines)?
            .with_credentials(NatsCredentials::CredentialsFile(path.clone()));
        let Err(err) = exporter.open(&spider()?).await else {
            panic!("an unreadable credentials file must not fall back to connecting anonymously");
        };
        let message = err.to_string();
        assert!(
            message.contains(&path.display().to_string()) && message.contains(NATS_CREDS),
            "the file and the variable naming it must be in the message: {message}"
        );
        server.stop().await;
        Ok(())
    }
}
