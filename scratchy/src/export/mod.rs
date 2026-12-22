//! Exporters: the stage that writes finished items out, after the pipelines.
//!
//! # Why this is a stage of its own and not more item pipelines
//!
//! An item pipeline is a link in a chain. It runs in order, it may change the
//! item or drop it, and the next link sees whatever it decided. That is
//! exactly right for validation, enrichment and de-duplication, and exactly
//! wrong for writing the item somewhere: two destinations are not a sequence,
//! neither transforms anything, and neither should be able to hide an item
//! from the other.
//!
//! Modelling export as a pipeline made that mismatch real. Writing to a file
//! *and* to standard output meant two links in a chain, running one after the
//! other, each able to drop the item before the next one saw it, and each
//! blocking the worker while it wrote. Scrapy splits the two for the same
//! reason: pipelines transform, feed exports emit.
//!
//! So exporters are a separate stage. The item pipelines run first and
//! sequentially; only when the whole chain accepts an item does the engine
//! hand it to every exporter, **concurrently**, and wait for all of them.
//!
//! ```text
//!                                         ┌─▶ jsonlines → stdout ─┐
//!   item ─▶ pipeline ─▶ pipeline ─▶ Continue ─▶ csv → file ───────┼─▶ await all ─▶ verdict
//!              (in order, may drop)      └─▶ nats (per message) ─┘      (fan-out)
//! ```
//!
//! The verdict, once every exporter has answered: the item counts as scraped
//! (`ItemScraped`) if at least one exporter accepted it, or if none is
//! registered. Accepted is all an exporter can say at that point; whether
//! everything it accepted reached the destination is decided at `close`. A
//! crawl over a persistent queue does not forget the page an item came from
//! on that word alone: it asks every exporter to [`Exporter::flush`] first, so
//! no page's row is deleted while its items are only in a buffer, and holds
//! the row until a clean close when an exporter publishes only then. If every
//! exporter failed or panicked, it is `ItemDropped` and
//! counted in `item_undelivered_count`, and its page is still acknowledged,
//! because fetching it again would fail the same way. If any exporter answered
//! [`ExportFlow::Stop`], the item is undelivered too, and the page is left
//! claimed so a resumed crawl fetches it again once the destination is back.
//! That is why a destination that is *gone* — a NATS connection that could not
//! be re-established, a bucket upload that failed — answers `Stop`, while an
//! item one destination cannot take — too large for a message, a scalar for a
//! CSV row — is an ordinary error.
//!
//! Waiting matters. Spawning the writes and moving on would let a slow sink
//! accumulate items without bound while the crawl kept fetching, which is an
//! unbounded queue with no back pressure and no way to see it filling.
//! Awaiting them all makes the slowest destination slow the worker, which is
//! the honest behaviour and the one that self-limits.
//!
//! # The split this module is built around
//!
//! An exporter is usually a **format** (a serialiser: JSON Lines, CSV, XML)
//! plus a **storage** (a sink: standard output, a local file, a Google Cloud
//! Storage object). They are independent traits in [`mod@format`] and
//! [`storage`], glued by [`FeedExporter`], so a new format works over every
//! existing sink and a new sink works with every existing format. Without the
//! split, adding CSV, XML and a bucket would have meant writing the file
//! handling over and over.
//!
//! A message transport is the exception, and deliberately so. NATS takes one
//! item per message: there is no document, so no header to put first, no root
//! element to close and nothing to commit at the end. Forced into a storage
//! it would publish a CSV header as an item and an XML trailer as another.
//! It is therefore an [`Exporter`] of its own, beside the feed exporters in
//! the same fan-out, and it refuses any format that needs a document.
//!
//! # Destinations as configuration
//!
//! Every destination can be named by a URI — `stdout:`, `file:///items.csv`,
//! `gs://bucket/items.jsonl`, `nats://host/subject` — which `uri.rs` parses
//! into a [`Feed`] and builds into the right exporter. That is what lets the
//! `feeds` setting and a command-line crawler's output flag name any of them. The
//! bucket and the subject need credentials, which are only ever read from the
//! environment by name (`creds.rs`); a URI that carries one is refused.
//!
//! # What the stage guarantees
//!
//! * **One failure does not silence the others.** Each exporter runs in its
//!   own task, so an error is reported against that exporter and every other
//!   one still receives the item — the rule extensions already live under
//!   (see `deliver` in `engine.rs`).
//! * **A panic takes down only its own exporter.** Same mechanism, and for
//!   the same reason: a panic that unwound the shared task would leave the
//!   whole stage dead and the crawl reporting success over nothing written.
//! * **A destination that is gone can end the crawl.** [`ExportFlow::Stop`]
//!   is the exporter's form of `PipelineFlow::Stop`, and the engine handles
//!   the two the same way: cancel, so in-flight work lands and everything
//!   closes in order. A crawl whose output has gone is doing no useful work.
//! * **Everything is closed and flushed.** The engine closes every exporter
//!   even if one fails, and a close failure downgrades the crawl's close
//!   reason, because a buffer that never reached the disk means items the
//!   spider produced were lost.
//! * **A crawl that never started publishes nothing.** When the engine
//!   cannot finish opening the crawl, it abandons every exporter whose open
//!   began before closing it ([`Exporter::abandon`]). A bucket object and a
//!   file that would have been replaced keep what they held, instead of
//!   being replaced by the empty output of a crawl that fetched no page.
//! * **No ordering between exporters, strict ordering within one.** The
//!   fan-out says nothing about which sink gets an item first; a single
//!   exporter's own lock says its items never interleave.
//!
//! # Files in this directory
//!
//! * This file: the [`Exporter`] trait, the [`ExportFlow`] verdict, and the
//!   [`ExporterSet`] that fans an item out.
//! * `format.rs`: [`ItemFormat`] and the three built-in formats.
//! * `storage.rs`: [`Storage`], [`ByteSink`] and the two local sinks.
//! * `feed.rs`: [`FeedExporter`], one format written to one storage.
//! * `uri.rs`: [`Feed`], a destination parsed from a URI.
//! * `creds.rs`: credentials, located by name and never written down.
//! * `gcs.rs` (feature `gcs`): `GcsStorage`, a feed uploaded as one object.
//! * `nats.rs` (feature `nats`): `NatsExporter`, one message per item.
//!
//! # Read next
//!
//! `pipeline/mod.rs` for the stage that runs before this one, and
//! `engine.rs` (`export_item`) for the call site.

pub mod creds;
pub mod feed;
pub mod format;
#[cfg(feature = "gcs")]
pub mod gcs;
#[cfg(test)]
mod message_scan;
#[cfg(feature = "nats")]
pub mod nats;
pub mod storage;
pub mod uri;

use std::sync::Arc;

use async_trait::async_trait;

pub use feed::FeedExporter;
pub use format::{CsvFormat, ItemFormat, JsonLinesFormat, XmlFormat};
#[cfg(feature = "gcs")]
pub use gcs::GcsStorage;
#[cfg(feature = "nats")]
pub use nats::NatsExporter;
pub use storage::{ByteSink, ExistingDocument, FileStorage, Opened, Sink, StdoutStorage, Storage};
pub use uri::{Destination, Feed, FeedFormat};

use crate::error::Result;
use crate::item::Item;
use crate::shown::{Ended, shown};
use crate::spider::Spider;

/// What one exporter decided about one item.
///
/// Unlike `PipelineFlow` this does not carry the item: every exporter in the
/// fan-out shares one item by reference, so there is nothing to hand back and
/// no exporter may modify it. There is deliberately no `Drop` either — an
/// exporter does not get an opinion on whether an item was worth having; that
/// is the pipelines' job, and it has already been settled by the time the
/// item reaches here.
#[derive(Debug)]
pub enum ExportFlow {
    /// The exporter accepted the item.
    ///
    /// Accepted, not delivered, because most exporters cannot promise more
    /// when they answer. A file exporter has handed the bytes to a buffer that
    /// `close` flushes. A bucket holds them in an upload not yet committed.
    /// The NATS exporter goes further: it answers only once the server has
    /// echoed a message sent after the item without sending an error in
    /// between, so the server has read the item and did not refuse it, though
    /// core NATS still delivers it only to whoever is subscribed.
    /// Whether everything an exporter accepted reached its destination is
    /// [`Exporter::close`]'s verdict, and a close that cannot confirm it
    /// fails the crawl.
    ///
    /// A crawl over a persistent queue does not wait for close to forget the
    /// page an item came from: it asks [`Exporter::flush`] first, so a file's
    /// buffered items reach the file before their page's row is deleted.
    Written,
    /// The destination is finished; the crawl should stop.
    ///
    /// The same meaning as `PipelineFlow::Stop` and handled by the same
    /// engine code: the crawl is cancelled, which lets in-flight work finish
    /// and every component close in order, so whatever was already gathered
    /// is still flushed. Use it when the destination cannot take any more
    /// items, never for one item this exporter could not encode — that is an
    /// ordinary `Err`.
    Stop {
        /// Why the crawl should stop.
        reason: String,
    },
}

/// A destination for finished items.
///
/// Implement this directly only for something that is not a format over a
/// sink — a database that takes items rather than bytes, say. Anything that
/// serialises and writes should be a [`FeedExporter`] over an [`ItemFormat`]
/// and a [`Storage`], which is cheaper and inherits the ordering, latching
/// and flushing rules for free.
///
/// `open`, `close` and `abandon` have default no-op bodies. `name`, `export`
/// and `flush` have none, so the smallest exporter implements those three.
///
/// # Why `flush` has no default
///
/// Only the exporter knows whether what it accepted has left the process.
/// `flush` used to have a default that answered [`Durability::Durable`]
/// without doing anything, and the trait's documentation named `name` and
/// `export` as all an exporter needed. An exporter that buffered its items
/// and implemented only those had its pages forgotten by a persistent crawl
/// while their items were still in its buffer, and a killed crawl lost them
/// for good. Nothing but a sentence here asked for the override. Now an
/// exporter without `flush` does not compile:
///
/// ```compile_fail,E0046
/// use scratchy::prelude::*;
///
/// /// Keeps every item until it closes.
/// struct Buffers;
///
/// #[async_trait]
/// impl Exporter for Buffers {
///     fn name(&self) -> &str {
///         "buffers"
///     }
///
///     async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
///         Ok(ExportFlow::Written)
///     }
/// }
/// ```
///
/// It compiles once it says how far its items have got:
///
/// ```
/// use scratchy::export::Durability;
/// use scratchy::prelude::*;
///
/// /// Keeps every item until it closes.
/// struct Buffers;
///
/// #[async_trait]
/// impl Exporter for Buffers {
///     fn name(&self) -> &str {
///         "buffers"
///     }
///
///     async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
///         Ok(ExportFlow::Written)
///     }
///
///     async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
///         Ok(Durability::AtClose)
///     }
/// }
/// ```
#[async_trait]
pub trait Exporter: Send + Sync {
    /// Name used in logs and in `ExporterSet::names`.
    fn name(&self) -> &str;

    /// Called once before the crawl starts.
    ///
    /// An error here stops the crawl before a single page is fetched, which
    /// is the point: an output that cannot be opened should not cost a site
    /// its bandwidth first.
    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        Ok(())
    }

    /// Called once after the crawl stops.
    ///
    /// This is where a buffer is flushed, and it is the final verdict on
    /// every item this exporter accepted, so an error here is not cosmetic:
    /// it means items did not reach the destination. The engine downgrades
    /// the crawl's close reason accordingly and the process exits non-zero.
    ///
    /// It is called even for an exporter whose `open` was never called,
    /// because an earlier exporter failed to open, and must then do nothing.
    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        Ok(())
    }

    /// Makes everything this exporter has accepted so far durable, as far as
    /// it can before `close`, and says how far that is.
    ///
    /// # Why the engine asks
    ///
    /// A persistent queue deletes a page's row when the engine acknowledges
    /// the page, and the row is the only record that the page still owes
    /// output. The engine used to acknowledge as soon as every exporter had
    /// accepted the page's items, but a file exporter only buffers what it
    /// accepts until `close`. A crawl killed in between (`kill -9`, the OOM
    /// killer, a second Ctrl-C) lost those items with their rows already
    /// gone, and a resumed crawl never fetched the pages again and finished
    /// without them.
    ///
    /// So on a crawl whose scheduler persists, the engine calls this after a
    /// page's items were accepted and before it acknowledges the page:
    ///
    /// * [`Durability::Durable`]: everything accepted, that page's items
    ///   among them, has left the process, so the row is acknowledged now.
    /// * [`Durability::AtClose`]: what was accepted reaches the destination
    ///   only when the exporter closes, like an upload committed at the end.
    ///   The row is acknowledged once every exporter has closed successfully,
    ///   and left for a resumed crawl to fetch again if one did not.
    /// * [`Durability::Pending`]: what was accepted is in a batch still to be
    ///   written. The page is settled now and its row acknowledged when the
    ///   batch lands, with the other pages it covers; a batch that fails holds
    ///   the row as for `AtClose`.
    /// * `Err`: nothing is promised. The row is held as for `AtClose`.
    ///
    /// A crawl that runs for ever (`Settings::run_forever`) never closes on
    /// its own, so it holds no row: the first `AtClose` or `Err` stops it,
    /// with an error, and its close decides as above.
    ///
    /// # What durable means here
    ///
    /// Handed to the operating system, or confirmed by the server: a process
    /// that is killed afterwards loses nothing. Surviving a power cut would
    /// also need the operating system to write its cache to disk, which this
    /// does not ask for.
    ///
    /// # What to answer
    ///
    /// An exporter that does not buffer, whose `export` answers `Written`
    /// only once the destination has the item (a database insert that has
    /// committed; the NATS exporter, which waits for the server), answers
    /// `Durable` without doing anything. One that buffers hands its buffer
    /// on and answers `Durable` once that has succeeded, or answers
    /// `AtClose` when nothing is durable before close. There is no default;
    /// see the trait's documentation for why.
    ///
    /// It is called only between `open` and `close`, never concurrently with
    /// `close`, and may be called concurrently with `export`.
    async fn flush(&self, spider: &dyn Spider) -> Result<Durability>;

    /// Told, just before `close`, that the crawl never started.
    ///
    /// # Why close alone could not decide
    ///
    /// The engine opens every component before fetching a page, and
    /// something opened after this exporter can still fail: another
    /// exporter, the spider's `opened` hook, its start requests. `close` then
    /// runs as usual, and an exporter that publishes at close could not tell
    /// that crawl from one that ran and found nothing. Both closed with
    /// nothing written, so both were committed, and a bucket feed replaced
    /// yesterday's object with an empty one on a crawl that fetched no page.
    /// An empty crawl that ran must still publish its empty feed, so the
    /// exporter has to be told which case it is in.
    ///
    /// # Why it is this call and not an argument to `close`
    ///
    /// It is the exporter's form of [`ByteSink::abandon`], which already
    /// means "what you hold is not a finished document; do not publish it
    /// if you still can avoid it", and it has the same shape: a mark, set
    /// before the one `close` that still runs. Adding the crawl's outcome to
    /// `close` would have changed the signature of every exporter ever
    /// written for a distinction only exporters that publish at close need.
    ///
    /// # What the engine does
    ///
    /// When opening the crawl fails, every exporter whose `open` began is
    /// abandoned and then closed: the ones that opened and the one that
    /// failed. The ones never opened because an earlier one failed have
    /// nothing to publish either way, and are only closed: no hook but its
    /// close reaches a plug-in whose open never began. A crawl that opened
    /// and then failed, or was cancelled with Ctrl-C, is *not* abandoned. It
    /// ran, and what it
    /// gathered was accepted from pages it really fetched, so it is flushed
    /// and published like any other output.
    ///
    /// The default does nothing, so an exporter that does not implement it
    /// is closed exactly as before. It takes `&self` and is not `async`
    /// because it only records a fact; the work stays in `close`.
    fn abandon(&self) {}

    /// Writes one item.
    ///
    /// Takes `&Item` because every exporter in the stage is given the same
    /// item at the same time; nothing here may modify or consume it.
    ///
    /// Returning `Err` concerns this item alone and the crawl continues.
    /// Return [`ExportFlow::Stop`] when it is the destination rather than the
    /// item that is finished.
    async fn export(&self, item: &Item, spider: &dyn Spider) -> Result<ExportFlow>;
}

/// How far what an exporter has accepted has got, as [`Exporter::flush`]
/// answers.
///
/// `#[non_exhaustive]` so a later version can tell more cases apart, such as
/// written to the disk itself; match with a wildcard arm.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Durability {
    /// Everything accepted has left the process: handed to the operating
    /// system, or confirmed by the server. The process being killed now
    /// loses none of it.
    Durable,
    /// What was accepted reaches the destination only when the exporter
    /// closes, and a process killed before then loses all of it: an upload
    /// committed at close, say.
    AtClose,
    /// What was accepted is in a batch the exporter has not written yet, and
    /// leaves the process when the [`Landing`] lands: a store that writes
    /// what many pages gave in one transaction, say.
    ///
    /// The engine does not wait for it. It settles the page at once, so the
    /// page's place in the crawl goes to the next one, and acknowledges the
    /// page's row when the landing lands, together with every other page
    /// that landing covers ([`Scheduler::ack_many`]). A landing that fails
    /// holds the row for the exporters' close, as a failed flush does. An
    /// exporter that answers this lands, or drops, every landing it handed
    /// out by the end of its `close`.
    ///
    /// # Why
    ///
    /// Answering `Durable` meant writing the batch before the page was
    /// acknowledged, so a batch held what the pages settling at that moment
    /// gave: a store that pays for each statement paid for a write and an
    /// acknowledgement every page or two.
    ///
    /// [`Scheduler::ack_many`]: crate::scheduler::Scheduler::ack_many
    Pending(Landing),
}

/// When a batch of accepted items leaves the process: what
/// [`Durability::Pending`] carries. A clone waits for the same batches.
///
/// It lands when every batch it covers was written, and fails when one
/// failed, or when the exporter dropped the batch's [`Lander`] without a
/// word, so a landing an exporter lost is never waited for in vain.
#[derive(Debug, Clone)]
pub struct Landing {
    /// One receiver for each batch, answering `Some(true)` once it was
    /// written and `Some(false)` once it failed.
    batches: Vec<tokio::sync::watch::Receiver<Option<bool>>>,
}

/// The exporter's end of a [`Landing`]: says once whether its batch was
/// written. Dropped without a word, its landings fail.
#[derive(Debug)]
pub struct Lander(tokio::sync::watch::Sender<Option<bool>>);

impl Lander {
    /// A new batch's lander, its landing not landed yet.
    #[must_use]
    pub fn new() -> Self {
        Self(tokio::sync::watch::Sender::new(None))
    }

    /// A landing of this batch.
    #[must_use]
    pub fn landing(&self) -> Landing {
        Landing {
            batches: vec![self.0.subscribe()],
        }
    }

    /// Says whether the batch was written: `true`, its landings land;
    /// `false`, they fail.
    pub fn land(self, written: bool) {
        self.0.send_replace(Some(written));
    }
}

impl Default for Lander {
    fn default() -> Self {
        Self::new()
    }
}

impl Landing {
    /// A landing of every batch `landings` cover: it lands when all of them
    /// have, and fails when one fails.
    #[must_use]
    pub fn all(landings: impl IntoIterator<Item = Self>) -> Self {
        Self {
            batches: landings
                .into_iter()
                .flat_map(|landing| landing.batches)
                .collect(),
        }
    }

    /// Waits until every batch is written, answering `true`, or one fails,
    /// answering `false`.
    pub async fn landed(&self) -> bool {
        for batch in &self.batches {
            let mut batch = batch.clone();
            match batch.wait_for(Option::is_some).await {
                Ok(written) if *written == Some(true) => {}
                // Failed, or its lander dropped without a word.
                _ => return false,
            }
        }
        true
    }

    /// Whether it has landed, without waiting: `Some(true)` when every batch
    /// was written, `Some(false)` when one failed or its lander was dropped,
    /// `None` while one is still being written.
    #[must_use]
    pub fn now(&self) -> Option<bool> {
        let mut landed = Some(true);
        for batch in &self.batches {
            match *batch.borrow() {
                Some(true) => {}
                Some(false) => return Some(false),
                None if batch.has_changed().is_err() => return Some(false),
                None => landed = None,
            }
        }
        landed
    }

    /// Whether `other` waits for the same batches, so the pages of both are
    /// acknowledged together.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        self.batches.len() == other.batches.len()
            && self
                .batches
                .iter()
                .zip(&other.batches)
                .all(|(one, two)| one.same_channel(two))
    }
}

/// What one exporter did with one item, as the stage observed it.
///
/// The stage reports rather than acts because logging and counting belong
/// where the crawl's statistics live, which is the engine; see `export_item`
/// there. Keeping the decision out of here also means a test can drive the
/// stage and inspect every outcome directly.
#[derive(Debug)]
pub enum ExportOutcome {
    /// The exporter accepted the item; see [`ExportFlow::Written`] for why
    /// that is not yet delivery.
    Written,
    /// The exporter's destination is finished and the crawl should stop.
    Stop(String),
    /// The exporter failed on this item; its destination is still healthy.
    /// What the crate shows of the error.
    Failed(crate::error::ShownText),
    /// The exporter panicked. Only this exporter is affected. What the crate's
    /// rule for panics shows of the panic.
    Panicked(crate::error::ShownText),
}

/// One exporter's verdict, with the name to report it against.
#[derive(Debug)]
pub struct ExportReport {
    /// Which exporter this is about.
    pub exporter: String,
    /// What it did.
    pub outcome: ExportOutcome,
}

/// The exporters of one crawl, run as a fan-out.
///
/// `#[derive(Clone)]` works because the only field is a `Vec` of `Arc`s;
/// cloning bumps reference counts rather than copying exporters, so the
/// builder and the context can each hold a handle cheaply.
#[derive(Default, Clone)]
pub struct ExporterSet {
    /// The exporters. The order is registration order and is used only for
    /// `open`, `close` and `names`; export itself is unordered.
    exporters: Vec<Arc<dyn Exporter>>,
}

impl ExporterSet {
    /// Creates an empty set. A crawl with no exporters is legal; its items
    /// still reach extensions through the `ItemScraped` signal.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an exporter.
    pub fn push(&mut self, exporter: Arc<dyn Exporter>) {
        self.exporters.push(exporter);
    }

    /// Names of the exporters, in registration order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.exporters.iter().map(|one| one.name()).collect()
    }

    /// Number of exporters.
    #[must_use]
    pub fn len(&self) -> usize {
        self.exporters.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.exporters.is_empty()
    }

    /// Opens every exporter, stopping at the first failure.
    ///
    /// Unlike `export` this is sequential and does stop early: a crawl whose
    /// output cannot be opened should not start at all, and there is nothing
    /// to gain from opening the rest first.
    pub async fn open(&self, spider: &dyn Spider) -> Result<()> {
        self.open_each(|_, exporter| async move { exporter.open(spider).await })
            .await
    }

    /// Opens every exporter in order through `open`, which is given each
    /// exporter's position and decides how it is opened, stopping at the
    /// first failure.
    ///
    /// The engine opens through this so it can record which exporters it
    /// began to open, and abandon those alone, keeping the order and the
    /// stopping rule [`ExporterSet::open`] has, which live here once.
    pub(crate) async fn open_each<F, Fut>(&self, mut open: F) -> Result<()>
    where
        F: FnMut(usize, Arc<dyn Exporter>) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        for (index, exporter) in self.exporters.iter().enumerate() {
            open(index, Arc::clone(exporter)).await?;
        }
        Ok(())
    }

    /// Every exporter, in the order they were added, for the engine to call
    /// one at a time: it tells each one that the crawl never started through
    /// the routine that contains a plug-in's panic, so one that panics does
    /// not keep the others from being told.
    pub(crate) fn members(&self) -> &[Arc<dyn Exporter>] {
        &self.exporters
    }

    /// Closes every exporter in reverse order, returning the first error
    /// after attempting all of them.
    ///
    /// Every exporter gets its chance to flush even if an earlier one failed,
    /// because a skipped flush is lost items. The first error is returned so
    /// the engine can downgrade the crawl's close reason.
    pub async fn close(&self, spider: &dyn Spider) -> Result<()> {
        self.close_each(|exporter| async move { exporter.close(spider).await })
            .await
    }

    /// Closes every exporter in reverse order through `close`, which decides
    /// how each one is closed, and returns the first error, named, after
    /// attempting all of them.
    ///
    /// The engine closes through this so it can wait for each exporter no
    /// longer than a limit, and still keep the order and the error rule
    /// [`ExporterSet::close`] has, which lives here once.
    pub(crate) async fn close_each<F, Fut>(&self, mut close: F) -> Result<()>
    where
        F: FnMut(Arc<dyn Exporter>) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let mut first_error = None;
        for exporter in self.exporters.iter().rev() {
            if let Err(err) = close(Arc::clone(exporter)).await {
                // `get_or_insert` only stores while the option is `None`, so
                // the first error wins.
                first_error.get_or_insert(crate::Error::other(format!(
                    "{}: {}",
                    exporter.name(),
                    shown(&err)
                )));
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Asks every exporter to make what it has accepted durable, and sums up
    /// the answers: `Durable` when every exporter is, `AtClose` when any of
    /// them persists only at close, otherwise `Pending` of every exporter's
    /// landing when any answered `Pending`, and the first error, after
    /// asking every exporter, when any failed. See [`Exporter::flush`].
    ///
    /// Each exporter runs in its own task, as in [`ExporterSet::export`], so
    /// a panic in one is that exporter's failed flush, reported as an error,
    /// rather than an unwinding of the engine's coordinator, which calls this.
    pub async fn flush(&self, spider: &Arc<dyn Spider>) -> Result<Durability> {
        self.flush_counted(spider).await.0
    }

    /// [`ExporterSet::flush`], and how many exporters panicked in it, which
    /// the engine counts in `exporter/panics`, as it counts a panic in
    /// [`ExporterSet::export`].
    pub(crate) async fn flush_counted(
        &self,
        spider: &Arc<dyn Spider>,
    ) -> (Result<Durability>, u32) {
        let mut panicked = 0;
        let mut running = Vec::with_capacity(self.exporters.len());
        for exporter in &self.exporters {
            let name = exporter.name().to_owned();
            let exporter = Arc::clone(exporter);
            let spider = Arc::clone(spider);
            running.push((
                name,
                tokio::spawn(async move { exporter.flush(spider.as_ref()).await }),
            ));
        }
        let mut at_close = false;
        let mut pending = Vec::new();
        let mut first_error = None;
        for (name, task) in running {
            match task.await {
                Ok(Ok(Durability::Durable)) => {}
                Ok(Ok(Durability::AtClose)) => at_close = true,
                Ok(Ok(Durability::Pending(landing))) => pending.push(landing),
                Ok(Err(err)) => {
                    first_error
                        .get_or_insert(crate::Error::other(format!("{name}: {}", shown(&err))));
                }
                // A `JoinError` here is a panic: nothing aborts the task. Shown
                // by the rule for a panic's payload, never its message as the
                // exporter wrote it.
                Err(err) => {
                    let err = Ended::from(err);
                    panicked += 1;
                    first_error.get_or_insert(crate::Error::other(format!(
                        "{name} panicked while flushing: {}",
                        shown(&err)
                    )));
                }
            }
        }
        // An exporter persisting only at close decides for the page; else
        // the page waits for every batch an exporter has still to write.
        let durability = if at_close {
            Durability::AtClose
        } else if pending.is_empty() {
            Durability::Durable
        } else {
            Durability::Pending(Landing::all(pending))
        };
        (first_error.map_or(Ok(durability), Err), panicked)
    }

    /// Hands one item to every exporter at once and waits for all of them.
    ///
    /// # How the isolation works
    ///
    /// Each exporter is driven by its own `tokio::spawn`ed task. That is what
    /// buys two things at once: the tasks make progress concurrently rather
    /// than one after another, and a panic inside one unwinds only that task,
    /// arriving here as a `JoinError` instead of tearing down the caller.
    /// Without the spawn a single bad `unwrap` in one exporter would take the
    /// worker with it, and the crawl would lose the item in every
    /// destination, not one.
    ///
    /// Every handle is awaited before returning, so nothing is left running
    /// behind the crawl's back and a slow sink applies back pressure instead
    /// of buffering without bound.
    ///
    /// The one exception is a caller that stops waiting, as the engine does
    /// once a crawl has ended and `engine::WORKER_DRAIN_LIMIT` has passed. The
    /// future is then dropped, and the exporters still running are left to
    /// finish, not aborted: an exporter stopped in the middle of an item could
    /// leave half a record, which its close would then complete into a
    /// document that looks whole.
    ///
    /// The item and the spider arrive as `Arc`s because a spawned task must
    /// own what it uses; cloning an `Arc` is a counter bump, not a copy of
    /// the item.
    pub async fn export(&self, item: &Arc<Item>, spider: &Arc<dyn Spider>) -> Vec<ExportReport> {
        // The name is taken here, before the spawn, because a task that
        // panics cannot tell us afterwards which exporter it was.
        let mut running = Vec::with_capacity(self.exporters.len());
        for exporter in &self.exporters {
            let name = exporter.name().to_owned();
            let exporter = Arc::clone(exporter);
            let item = Arc::clone(item);
            let spider = Arc::clone(spider);
            running.push((
                name,
                tokio::spawn(async move { exporter.export(&item, spider.as_ref()).await }),
            ));
        }
        let mut reports = Vec::with_capacity(running.len());
        for (exporter, task) in running {
            let outcome = match task.await {
                Ok(Ok(ExportFlow::Written)) => ExportOutcome::Written,
                Ok(Ok(ExportFlow::Stop { reason })) => ExportOutcome::Stop(reason),
                Ok(Err(err)) => ExportOutcome::Failed(shown(&err).to_text()),
                // A `JoinError` here is a panic: the task had no other way to
                // fail, and nothing aborts it. Shown by the rule for a panic's
                // payload, never its message as the exporter wrote it.
                Err(err) => ExportOutcome::Panicked(shown(&Ended::from(err)).to_text()),
            };
            reports.push(ExportReport { exporter, outcome });
        }
        reports
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spiders::LinkSpider;

    /// An exporter that records what it was given, or misbehaves on demand.
    struct Probe {
        /// Its name, so a report can be matched to it.
        name: &'static str,
        /// What `export` does.
        behaviour: Behaviour,
        /// Items this exporter actually received.
        seen: Arc<std::sync::Mutex<Vec<Item>>>,
    }

    /// The ways an exporter can behave, for the isolation tests.
    enum Behaviour {
        /// Writes the item.
        Write,
        /// Returns an error about the item.
        Fail,
        /// Panics.
        Panic,
        /// Asks for the crawl to stop.
        Stop,
    }

    #[async_trait]
    impl Exporter for Probe {
        fn name(&self) -> &str {
            self.name
        }

        async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
            match self.behaviour {
                Behaviour::Write => {
                    // `unwrap_or_else(PoisonError::into_inner)` rather than
                    // `unwrap`: a poisoned lock here means another test
                    // thread panicked, and the data is still readable.
                    self.seen
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(item.clone());
                    Ok(ExportFlow::Written)
                }
                Behaviour::Fail => Err(crate::Error::other("this destination refused the item")),
                Behaviour::Panic => panic!("this exporter is broken"),
                Behaviour::Stop => Ok(ExportFlow::Stop {
                    reason: "the destination is gone".to_owned(),
                }),
            }
        }

        /// What it wrote is in `seen` as `export` answers, so nothing waits.
        async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
            Ok(Durability::Durable)
        }
    }

    /// A set holding the given behaviours, plus a handle on what the last
    /// (well-behaved) exporter received.
    fn set_with(
        behaviours: Vec<(&'static str, Behaviour)>,
    ) -> (ExporterSet, Arc<std::sync::Mutex<Vec<Item>>>) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut set = ExporterSet::new();
        for (name, behaviour) in behaviours {
            set.push(Arc::new(Probe {
                name,
                behaviour,
                seen: Arc::clone(&seen),
            }));
        }
        (set, seen)
    }

    /// Proves an exporter that fails and one that panics each cost only
    /// themselves: the third exporter still receives the item, and the stage
    /// reports each misbehaviour against the exporter that caused it.
    ///
    /// Without the per-exporter task a panic unwound the caller, so one bad
    /// `unwrap` in one destination lost the item in every destination and
    /// took the worker with it.
    #[tokio::test]
    async fn a_failing_or_panicking_exporter_does_not_stop_the_others() -> Result<()> {
        let (set, seen) = set_with(vec![
            ("fails", Behaviour::Fail),
            ("panics", Behaviour::Panic),
            ("writes", Behaviour::Write),
        ]);
        let spider: Arc<dyn Spider> = Arc::new(LinkSpider::new(&["https://example.com/"])?);
        let item = Arc::new(Item::from_value(serde_json::json!({ "n": 1 })));

        let reports = set.export(&item, &spider).await;

        assert_eq!(
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1,
            "the well-behaved exporter must still have been given the item"
        );
        let named = |name: &str| -> String {
            reports
                .iter()
                .find(|report| report.exporter == name)
                .map_or_else(
                    || "missing".to_owned(),
                    |report| format!("{:?}", report.outcome),
                )
        };
        assert!(
            named("fails").starts_with("Failed"),
            "the error must be reported against its own exporter: {}",
            named("fails")
        );
        assert!(
            named("panics").starts_with("Panicked"),
            "the panic must be caught and reported, not unwind the stage: {}",
            named("panics")
        );
        assert!(
            named("writes").starts_with("Written"),
            "and the third exporter must be unaffected: {}",
            named("writes")
        );
        Ok(())
    }

    /// Proves a destination that is finished is reported as `Stop`, which is
    /// what the engine turns into a cancelled crawl, while the other
    /// exporters still get the item.
    #[tokio::test]
    async fn a_finished_destination_asks_for_the_crawl_to_stop() -> Result<()> {
        let (set, seen) = set_with(vec![
            ("gone", Behaviour::Stop),
            ("writes", Behaviour::Write),
        ]);
        let spider: Arc<dyn Spider> = Arc::new(LinkSpider::new(&["https://example.com/"])?);
        let item = Arc::new(Item::from_value(serde_json::json!({ "n": 1 })));

        let reports = set.export(&item, &spider).await;

        assert!(
            reports
                .iter()
                .any(|report| matches!(report.outcome, ExportOutcome::Stop(_))),
            "a finished destination must ask for the crawl to stop: {reports:?}"
        );
        assert_eq!(
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1,
            "the other destination is still working and still gets the item"
        );
        Ok(())
    }

    /// Proves every exporter is closed even when an earlier one fails, and
    /// that the failure is still reported.
    ///
    /// Skipping the rest would leave their buffers unflushed, which is lost
    /// items; swallowing the error would let the crawl report success over
    /// them.
    #[tokio::test]
    async fn close_attempts_every_exporter_and_reports_the_first_failure() -> Result<()> {
        /// Records that it was closed, and optionally fails while doing so.
        struct Closer {
            name: &'static str,
            fails: bool,
            closed: Arc<std::sync::Mutex<Vec<&'static str>>>,
        }

        #[async_trait]
        impl Exporter for Closer {
            fn name(&self) -> &str {
                self.name
            }

            async fn export(&self, _item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
                Ok(ExportFlow::Written)
            }

            /// It keeps nothing it is given.
            async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
                Ok(Durability::Durable)
            }

            async fn close(&self, _spider: &dyn Spider) -> Result<()> {
                self.closed
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(self.name);
                if self.fails {
                    return Err(crate::Error::other("the buffer never reached the disk"));
                }
                Ok(())
            }
        }

        let closed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut set = ExporterSet::new();
        set.push(Arc::new(Closer {
            name: "first",
            fails: false,
            closed: Arc::clone(&closed),
        }));
        set.push(Arc::new(Closer {
            name: "second",
            fails: true,
            closed: Arc::clone(&closed),
        }));
        set.push(Arc::new(Closer {
            name: "third",
            fails: false,
            closed: Arc::clone(&closed),
        }));
        let spider = LinkSpider::new(&["https://example.com/"])?;

        let closing = set.close(&spider).await;

        assert_eq!(
            closed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            ["third", "second", "first"],
            "every exporter must be closed, in reverse of open, even past a failure"
        );
        let Err(err) = closing else {
            panic!("the close failure must be reported, or lost items look like success");
        };
        assert!(
            err.to_string().contains("second"),
            "and must name the exporter that failed: {err}"
        );
        Ok(())
    }
}

/// The rule every exporter is held to when its destination refuses what it
/// is given, as two checks any exporter can be run through.
///
/// # Why this exists
///
/// Three times a crawl reported an item delivered, and a persistent queue
/// deleted the page it came from, on evidence that stood in for delivery
/// instead of proving it: a file feed that had only buffered the item, a NATS
/// server that echoed a message sent after an item it had refused, and the
/// default [`Exporter::flush`], which answered `Durable` for any exporter that
/// did not say otherwise. Each was fixed where it was found, and each fix was
/// tested against one exporter. It is one rule, so it is one body, and
/// **every built-in exporter runs both checks from its own tests** with a
/// destination that refuses: `feed.rs` over every format, into a full disk, a
/// closed pipe and `/dev/full`; `gcs.rs` with an upload whose part or commit
/// fails; `nats.rs` against a server that refuses every item. A new exporter
/// runs them too.
///
/// # What delivered means here
///
/// An item is reported delivered when its export answers `Written` and a
/// flush after it answers `Durable`, which lets a persistent crawl forget its
/// page, or when the exporter's `close` succeeds, which reports the crawl
/// finished. A refused item may be answered `Written`, because accepted is all
/// an exporter can say at first, but it must never be reported delivered.
#[cfg(test)]
pub(crate) mod conformance {
    use std::sync::{Arc, Mutex, PoisonError};

    use async_trait::async_trait;

    use super::{Durability, ExportFlow, Exporter};
    use crate::crawler::Crawler;
    use crate::downloader::Downloader;
    use crate::error::Result;
    use crate::item::Item;
    use crate::request::Request;
    use crate::response::Response;
    use crate::scheduler::{MemoryScheduler, Scheduler};
    use crate::settings::Settings;
    use crate::spider::{CloseReason, Output, Spider};

    /// The one page the crawl check fetches.
    const PAGE: &str = "https://conformance.test/page";

    /// What the crawl check saw, in order: the exporter's answers and the
    /// queue's acknowledgements.
    type Log = Arc<Mutex<Vec<String>>>;

    /// An item every built-in format can encode: flat, so CSV takes it.
    fn item(n: u64) -> Item {
        Item::from_value(serde_json::json!({ "n": n, "title": "refused" }))
    }

    /// Appends `event` to `log`.
    fn record(log: &Log, event: String) {
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }

    /// Opens `exporter`, exports three items its destination refuses with a
    /// flush after each, and closes it. Fails the test if a refused item was
    /// reported delivered. `what` names the destination in the message.
    pub(crate) async fn a_refused_item_is_never_delivered(
        exporter: &dyn Exporter,
        what: &str,
    ) -> Result<()> {
        let spider = OnePage;
        exporter.open(&spider).await?;
        let mut accepted = false;
        for n in 0..3 {
            let verdict = exporter.export(&item(n), &spider).await;
            accepted |= matches!(verdict, Ok(ExportFlow::Written));
            let flushed = exporter.flush(&spider).await;
            assert!(
                !(accepted && matches!(flushed, Ok(Durability::Durable))),
                "{what}: an item the destination refused was answered Written and then flushed \
                 as Durable, so a persistent crawl would forget its page (export {n}: \
                 {verdict:?}, flush: {flushed:?})"
            );
        }
        assert!(
            exporter.close(&spider).await.is_err(),
            "{what}: the destination refused every item, so close must not succeed"
        );
        Ok(())
    }

    /// Crawls one page, whose one item `exporter`'s destination refuses,
    /// over a queue that persists. Fails the test if the page is
    /// acknowledged, or if the crawl finishes cleanly.
    ///
    /// The acknowledgement deletes a persistent queue's row, the only record
    /// that the page still owes its item, so an acknowledged page is an item
    /// that a resumed crawl never delivers.
    pub(crate) async fn a_refused_items_page_is_never_acknowledged(
        exporter: Arc<dyn Exporter>,
        what: &str,
    ) -> Result<()> {
        let log = Log::default();
        let report = Crawler::builder(OnePage)
            .settings(Settings {
                concurrent_requests: 1,
                robotstxt_obey: false,
                ..Settings::default()
            })
            .without_defaults()
            .downloader(Arc::new(Canned))
            .scheduler(Arc::new(Persistent {
                inner: MemoryScheduler::new(),
                log: Arc::clone(&log),
            }))
            .exporter(Watched {
                inner: exporter,
                log: Arc::clone(&log),
            })
            .build()?
            .run()
            .await?;
        let log = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert!(
            log.iter().any(|event| event.starts_with("export ")),
            "{what}: the page's item never reached the exporter, so this proves nothing: {log:?}"
        );
        assert!(
            !log.iter().any(|event| event.starts_with("ack ")),
            "{what}: the page whose item the destination refused was acknowledged, so a \
             persistent queue deleted its row and a resumed crawl never delivers the item: \
             {log:?}"
        );
        assert!(
            matches!(report.reason, CloseReason::Error(_)),
            "{what}: a crawl whose destination refused its item must not finish cleanly: {} \
             ({log:?})",
            report.reason
        );
        Ok(())
    }

    /// Exports an item into `exporter` before it is opened and again after
    /// it is closed. Fails the test if either is answered `Written`: the item
    /// went nowhere, and `Written` let the engine count it delivered.
    pub(crate) async fn an_item_with_nowhere_to_go_is_never_written(
        exporter: &dyn Exporter,
        what: &str,
    ) -> Result<()> {
        let spider = OnePage;
        let before = exporter.export(&item(0), &spider).await;
        assert!(
            !matches!(before, Ok(ExportFlow::Written)),
            "{what}: an item exported before open was answered Written"
        );
        exporter.open(&spider).await?;
        exporter.close(&spider).await?;
        let after = exporter.export(&item(1), &spider).await;
        assert!(
            !matches!(after, Ok(ExportFlow::Written)),
            "{what}: an item exported after close was answered Written"
        );
        Ok(())
    }

    /// A spider of one page, which yields one item.
    struct OnePage;

    #[async_trait]
    impl Spider for OnePage {
        fn name(&self) -> &str {
            "conformance"
        }

        fn start_requests(&self) -> Result<Vec<Request>> {
            Ok(vec![Request::get(PAGE)?])
        }

        async fn parse(&self, _response: Response) -> Result<Vec<Output>> {
            Ok(vec![Output::Item(item(0))])
        }
    }

    /// A downloader that answers every request at once, with no network.
    struct Canned;

    #[async_trait]
    impl Downloader for Canned {
        async fn fetch(&self, request: &Request) -> Result<Response> {
            Ok(Response::new(
                request.clone(),
                request.url.clone(),
                http::StatusCode::OK,
                http::HeaderMap::new(),
                bytes::Bytes::from_static(b"<html><title>page</title></html>"),
            ))
        }
    }

    /// A queue that says it persists, so the engine treats an
    /// acknowledgement as the deletion of the page's row, and records each
    /// acknowledgement.
    struct Persistent {
        /// Where the requests are really kept.
        inner: MemoryScheduler,
        /// Where acknowledgements are recorded.
        log: Log,
    }

    #[async_trait]
    impl Scheduler for Persistent {
        async fn enqueue(&self, request: Request) -> Result<bool> {
            self.inner.enqueue(request).await
        }

        async fn next(&self) -> Result<Option<Request>> {
            self.inner.next().await
        }

        async fn ack(&self, request: &Request) -> Result<()> {
            record(&self.log, format!("ack {}", request.url));
            Ok(())
        }

        async fn len(&self) -> usize {
            self.inner.len().await
        }

        fn persistent(&self) -> bool {
            true
        }
    }

    /// The exporter under test, recording each answer it gives the engine.
    struct Watched {
        /// The exporter under test.
        inner: Arc<dyn Exporter>,
        /// Where its answers are recorded.
        log: Log,
    }

    #[async_trait]
    impl Exporter for Watched {
        fn name(&self) -> &str {
            self.inner.name()
        }

        async fn open(&self, spider: &dyn Spider) -> Result<()> {
            self.inner.open(spider).await
        }

        fn abandon(&self) {
            self.inner.abandon();
        }

        async fn export(&self, item: &Item, spider: &dyn Spider) -> Result<ExportFlow> {
            let exported = self.inner.export(item, spider).await;
            record(&self.log, format!("export {exported:?}"));
            exported
        }

        async fn flush(&self, spider: &dyn Spider) -> Result<Durability> {
            let flushed = self.inner.flush(spider).await;
            record(&self.log, format!("flush {flushed:?}"));
            flushed
        }

        async fn close(&self, spider: &dyn Spider) -> Result<()> {
            let closed = self.inner.close(spider).await;
            record(&self.log, format!("close {closed:?}"));
            closed
        }
    }
}
