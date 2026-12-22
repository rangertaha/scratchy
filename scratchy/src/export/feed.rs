//! [`FeedExporter`]: one format written to one storage.
//!
//! # Why this type exists at all
//!
//! [`ItemFormat`] turns an item into bytes and [`Storage`] takes bytes. This
//! is the small amount of glue between them, and the only place in the crate
//! that has to be careful: it owns the ordering guarantee, the flushing, and
//! the latch that stops a dead destination being retried once per item.
//!
//! Because the glue lives here and not in each format, every combination
//! already works: three formats times two storages is six exporters from four
//! files, and each future storage multiplies rather than adds.
//!
//! # The one lock, and what it guarantees
//!
//! The format, the writer and the failure latch live together behind a single
//! `tokio::sync::Mutex`. That is a deliberate trade: the earlier exporter
//! serialised outside its lock so a slow encode would not block other
//! workers, but a stateful format makes that unsafe. CSV chooses its columns
//! on the first item and XML tracks whether its root is open, so two workers
//! encoding concurrently could emit the header after the row it describes, or
//! two headers. Holding one lock across encode-and-write makes an item's
//! bytes atomic: **within one exporter items are ordered and never
//! interleave**. The cost is that a large item's encoding is serialised with
//! the writes, which on any real crawl is dwarfed by the network.
//!
//! `tokio::sync::Mutex` rather than `std::sync::Mutex` because the lock is
//! held across `.await`s while bytes are written; a blocking mutex held
//! across an await would park a runtime thread.
//!
//! # The document begins with the first item, not at open
//!
//! What a format writes first (an XML prologue, or the line feed that starts
//! an append on a line of its own) is prepared at open and written only just
//! before the first item, or at close when a crawl that ran produced none.
//! Opening is too early: something opened after this exporter can still fail,
//! and a crawl that never started must leave its destination as it found it.
//! A byte written at open would have emptied a file that was to be replaced,
//! or added a stray line feed to one being appended to, on behalf of a crawl
//! that fetched nothing.
//!
//! # Rust notes for newcomers
//!
//! `let State { format, writer, .. } = &mut *guard;` is a destructuring
//! borrow: it splits one `&mut State` into a separate mutable borrow of each
//! field, which is what lets the format and the writer be used in the same
//! expression. Borrowing `guard.format` and `guard.writer` one at a time
//! would not compile.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use super::format::{ItemFormat, UTF8_BOM};
use super::storage::{ExistingDocument, FileStorage, Sink, StdoutStorage, Storage};
use super::{Durability, ExportFlow, Exporter};
use crate::error::{Error, Result};
use crate::item::Item;
use crate::shown::shown;
use crate::spider::Spider;

/// Everything the exporter mutates while a crawl runs, under one lock.
struct State {
    /// The serialiser. Present from construction; stateful, hence `Box<dyn>`
    /// rather than a shared reference.
    format: Box<dyn ItemFormat>,
    /// The open destination, `None` until `open` and again after `close`.
    ///
    /// Taking it at `close` rather than leaving a closed handle means an
    /// export racing with close finds nothing to write to instead of a file
    /// that has already been shut down.
    writer: Option<Sink>,
    /// The bytes the document starts with, prepared at open and not yet
    /// written: `Some` from a successful `open` until the first byte goes to
    /// the writer, `None` before open and once the document has begun.
    ///
    /// Held rather than written at open so that a crawl that never starts
    /// writes nothing at all; see "The document begins with the first item"
    /// above. Its being `Some` at close is also how close knows that nothing
    /// was written.
    opening: Option<Vec<u8>>,
    /// Whether to flush after each item: `Opened::stream`, copied at open.
    ///
    /// Kept beside the writer because it is a fact about the destination the
    /// writer writes to, and read under the same lock, so no item can be
    /// written before it is known.
    flush_per_item: bool,
    /// The first write failure, once one has happened.
    ///
    /// A failing destination does not recover: a closed pipe stays closed and
    /// a full disk stays full. Without remembering the first failure the
    /// exporter retried for every remaining item, producing one warning per
    /// item, and the crawl still reported success because a per-item error is
    /// by contract about the item rather than the run. Latched, it turns the
    /// run's verdict instead: `close` reports it, and a failed close is
    /// already treated as a failed crawl because it means the items never
    /// reached the destination.
    broken: Option<String>,
}

/// What `export` answers an item it has nowhere to write, before `open` or
/// after `close`.
pub(crate) const NOT_OPEN: &str = "the exporter is not open, so the item has nowhere to go";

/// Writes every item through one [`ItemFormat`] to one [`Storage`].
///
/// Register several on a crawl and they run concurrently, each with its own
/// format and destination; see [`super::ExporterSet`].
///
/// ```no_run
/// use scratchy::export::{CsvFormat, FeedExporter, JsonLinesFormat};
///
/// // One line of JSON per item, on standard output.
/// let streaming = FeedExporter::stdout(JsonLinesFormat::new());
/// // The same items as a spreadsheet, at the same time.
/// let sheet = FeedExporter::file(CsvFormat::new(), "items.csv");
/// ```
pub struct FeedExporter {
    /// `format->storage`, built once so `name` can return a `&str`.
    name: String,
    /// Where the bytes go. Not behind the lock: a storage is immutable
    /// configuration and is only asked to open, once.
    storage: Box<dyn Storage>,
    /// Set by `abandon`: the crawl never started.
    ///
    /// Outside the lock because `abandon` is not `async` and so cannot wait
    /// for a tokio mutex. An `AtomicBool` is a `bool` that can be set through
    /// a shared reference, from any thread, without a lock.
    abandoned: AtomicBool,
    /// Everything that changes while the crawl runs.
    state: Mutex<State>,
}

impl FeedExporter {
    /// Pairs any format with any storage.
    ///
    /// The other constructors are shorthands for this one; reach for it when
    /// adding a storage that has no shorthand.
    pub fn new(format: impl ItemFormat + 'static, storage: impl Storage + 'static) -> Self {
        Self::from_boxed(Box::new(format), Box::new(storage))
    }

    /// Pairs a format and a storage that were chosen at run time.
    ///
    /// [`FeedExporter::new`] takes concrete types, which is what code naming
    /// its format wants. A destination read from a settings file is only
    /// known once the file has been parsed, so its format and storage arrive
    /// already boxed — `Box<dyn Trait>` being a value of *some* type
    /// implementing the trait, with the concrete type forgotten. See
    /// `uri.rs`, which is the caller this exists for.
    #[must_use]
    pub fn from_boxed(format: Box<dyn ItemFormat>, storage: Box<dyn Storage>) -> Self {
        let name = format!("{}->{}", format.name(), storage.name());
        Self {
            name,
            storage,
            abandoned: AtomicBool::new(false),
            state: Mutex::new(State {
                format,
                writer: None,
                opening: None,
                flush_per_item: false,
                broken: None,
            }),
        }
    }

    /// Writes to standard output, flushed after every item.
    ///
    /// So is every destination that turns out, when opened, to be a stream,
    /// such as a file path naming `/dev/stdout` or a FIFO; see
    /// [`Opened::stream`](crate::export::Opened::stream).
    #[must_use]
    pub fn stdout(format: impl ItemFormat + 'static) -> Self {
        Self::new(format, StdoutStorage::new())
    }

    /// Writes to a file, creating it when the crawl opens and emptying it
    /// when the crawl's document begins.
    ///
    /// A crawl that fails to start leaves an existing file as it was; one
    /// that ran and produced nothing leaves it empty. See
    /// [`FileStorage::truncate`].
    #[must_use]
    pub fn file(format: impl ItemFormat + 'static, path: impl Into<PathBuf>) -> Self {
        Self::new(format, FileStorage::truncate(path))
    }

    /// Writes to a file, adding to it rather than emptying it.
    ///
    /// Use this with a persistent scheduler so a resumed crawl keeps the
    /// items an earlier run already wrote.
    #[must_use]
    pub fn append(format: impl ItemFormat + 'static, path: impl Into<PathBuf>) -> Self {
        Self::new(format, FileStorage::append(path))
    }

    /// Records the first failure and says so once.
    ///
    /// Called with the lock held, so there is no window in which two workers
    /// both think they are the first.
    fn latch(state: &mut State, err: &std::io::Error) {
        if state.broken.is_none() {
            error!(error = %shown(&err), "the output destination failed; no further items can be written");
            state.broken = Some(shown(&err).to_string());
        }
    }
}

/// Whether a record appended after `document` would join its last line: the
/// document ends with something other than a line feed, and it is more than
/// a byte-order mark.
///
/// A document that is only a UTF-8 byte-order mark, the whole of an empty
/// file as Excel saves it, ends with the mark's last byte but has no line to
/// end. A line feed there used to put a blank line between the mark and the
/// first record, the header for CSV, which a spreadsheet shows as an empty
/// first row, and log a warning about an incomplete line that did not exist.
fn ends_partway_through_a_line(document: &ExistingDocument) -> bool {
    document.last_byte != b'\n' && !(document.whole && document.head == UTF8_BOM)
}

#[async_trait]
impl Exporter for FeedExporter {
    fn name(&self) -> &str {
        &self.name
    }

    /// Records that the crawl never started, so `close` publishes nothing;
    /// see "An abandoned exporter" on `close`.
    fn abandon(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
    }

    /// Opens the destination and writes whatever the format needs first.
    ///
    /// Both halves can refuse: the storage when the file cannot be created,
    /// the format when it cannot be added to what is already there (XML
    /// always; CSV when the file's header is unreadable or differs from the
    /// declared columns). Refusing here means the crawl never starts, rather
    /// than a site being crawled for an output that was never going to be
    /// usable, and nothing has been written: a refused append leaves the file
    /// exactly as it was.
    ///
    /// Nothing is written on success either. What the document starts with
    /// is kept until the first item; see "The document begins with the first
    /// item" in the module documentation.
    ///
    /// # Appending after a line with no line feed
    ///
    /// A resumed crawl appends to what an interrupted one left, and a crash
    /// can leave a last line with no line feed after it. Written straight
    /// after it, the first new record would share that line, and a JSON Lines
    /// or CSV reader would see one corrupt line holding two records. So a
    /// line-framed format ([`ItemFormat::line_framed`]) appended to a document
    /// whose last byte is not a line feed starts with one.
    ///
    /// The alternatives lose more. Refusing to append would block exactly the
    /// resume a crash calls for. Cutting the partial line off would destroy
    /// what it holds, which may be a complete record that only lacked its
    /// line feed. The line feed keeps both: a complete record becomes valid
    /// again, and a real fragment stays a line of its own that a reader can
    /// skip, instead of taking the first new record down with it.
    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        let opened = self.storage.open().await?;
        let mut state = self.state.lock().await;
        // `as_ref` turns the `&Option<T>` into the `Option<&T>` the format
        // takes, lending the document rather than giving it away.
        let existing = opened.existing.as_ref();
        let prologue = state.format.begin(existing)?;
        let mut opening = Vec::new();
        // `is_some_and` is `false` for `None` and otherwise asks the closure,
        // so this reads: there is a document, and it does not end a line.
        if state.format.line_framed() && existing.is_some_and(ends_partway_through_a_line) {
            warn!(
                exporter = self.name.as_str(),
                "the output being appended to does not end with a line break, so its last line may \
                 be incomplete; a line break is written before the first new record so that record \
                 is not joined to it"
            );
            opening.push(b'\n');
        }
        opening.extend(prologue);
        // Known only now: `--output /dev/stdout` is a path until it is
        // opened. See `Opened::stream`.
        state.flush_per_item = opened.stream;
        // Stored under the same lock as the writer, so no item can reach the
        // sink ahead of what the document starts with.
        state.opening = Some(opening);
        state.writer = Some(opened.sink);
        Ok(())
    }

    /// Encodes the item and writes it, as one indivisible step.
    async fn export(&self, item: &Item, _spider: &dyn Spider) -> Result<ExportFlow> {
        let mut guard = self.state.lock().await;
        // Once the destination has failed, stop trying: `gns crawl start | head -1`
        // closes the pipe after one line, and without this the exporter
        // attempted a write for every remaining item and logged a warning
        // for each.
        if let Some(reason) = &guard.broken {
            return Ok(ExportFlow::Stop {
                reason: format!("output destination failed: {reason}"),
            });
        }
        // Split the one mutable borrow of the state into one per field, so
        // the format and the writer can be used in the same expression.
        let State {
            format,
            writer,
            opening,
            flush_per_item,
            ..
        } = &mut *guard;
        let flush_per_item = *flush_per_item;
        // `open` was never called, or `close` already took the writer: the
        // item has nowhere to go. Not this item's fault, so not an error about
        // it, but never `Written`, which let an item written nowhere count as
        // delivered.
        let Some(writer) = writer.as_mut() else {
            return Ok(ExportFlow::Stop {
                reason: NOT_OPEN.to_owned(),
            });
        };
        // An encoding failure is about this item alone, so it leaves the
        // destination healthy and propagates as an ordinary error. It also
        // leaves the document unbegun: nothing is written for an item that
        // could not be encoded.
        let bytes = format.encode(item)?;
        // `async { ... }.await` groups the writes so one `?`-style match can
        // see any failure; `Ok::<(), _>` names the type the block returns,
        // which the compiler cannot infer from a block that only ever
        // succeeds implicitly.
        let written = async {
            // `take` leaves `None` behind, so what the document starts with
            // is written once, ahead of the first item and only that one.
            if let Some(opening) = opening.take() {
                writer.write_all(&opening).await?;
            }
            writer.write_all(&bytes).await?;
            if flush_per_item {
                writer.flush().await?;
            }
            Ok::<(), std::io::Error>(())
        }
        .await;
        if let Err(err) = written {
            Self::latch(&mut guard, &err);
            // Not an error about this item: the destination is gone, so there
            // is no point fetching anything else either.
            return Ok(ExportFlow::Stop {
                reason: format!("writing an item failed: {}", shown(&err)),
            });
        }
        Ok(ExportFlow::Written)
    }

    /// Flushes what has been written so far to the destination, under the
    /// same lock as `export`, so every item accepted before the call is in
    /// what is flushed.
    ///
    /// A regular file is left to its buffer while the crawl runs (see
    /// [`Opened::stream`](super::Opened::stream)); this is how a persistent
    /// crawl makes a page's items reach the file before it forgets the page.
    /// A sink that publishes only when shut down (an upload) is not flushed,
    /// and the answer is [`Durability::AtClose`]. A flush that fails is
    /// latched like a failed write: every later item answers `Stop` and
    /// `close` reports it.
    async fn flush(&self, _spider: &dyn Spider) -> Result<Durability> {
        let mut guard = self.state.lock().await;
        if let Some(reason) = &guard.broken {
            return Err(Error::other(format!("output destination failed: {reason}")));
        }
        // Not open, or already closed: nothing accepted is waiting here.
        let Some(writer) = guard.writer.as_mut() else {
            return Ok(Durability::Durable);
        };
        if !writer.durable_on_flush() {
            return Ok(Durability::AtClose);
        }
        // The result is taken out of the borrow of the writer before the
        // latch, which needs the whole state.
        let flushed = writer.flush().await;
        if let Err(err) = flushed {
            Self::latch(&mut guard, &err);
            return Err(Error::other(format!(
                "flushing the output failed: {}",
                shown(&err)
            )));
        }
        Ok(Durability::Durable)
    }

    /// Writes the format's trailer, flushes, and reports a destination that
    /// failed earlier so the crawl is not recorded as successful.
    ///
    /// # Whatever the trailer does, the items are flushed
    ///
    /// The trailer used to be produced with `?` before the writer was taken,
    /// so a format whose `finish` failed returned early and dropped the
    /// writer unflushed. Every item already reported as written was still in
    /// the buffer and went with it: three items exported, each `Written`,
    /// then a zero-byte file behind a crawl that counted three scraped items.
    /// No built-in format fails there, but the trait allows it and a custom
    /// format may.
    ///
    /// So a failed trailer is held rather than returned, the writer is
    /// flushed and shut down regardless, and the failure is reported after.
    /// The sink is told first that its document is incomplete
    /// ([`super::storage::ByteSink::abandon`]): a file keeps its items without
    /// the trailer, because its bytes were visible all along, while an object
    /// store aborts the upload rather than commit an object that looks
    /// finished and is not. The same happens when a write failed earlier.
    ///
    /// Shutting down is attempted even when the flush before it failed,
    /// because for an upload shutting down is what aborts it.
    ///
    /// When more than one thing fails, the earliest is reported and the later
    /// ones are appended to its message, so none is lost.
    ///
    /// # A document nothing was written to
    ///
    /// What the document starts with was kept back at open, so a document
    /// with no item in it has had no byte written. At an ordinary close it is
    /// written now, followed by the trailer: a crawl that ran and found
    /// nothing leaves an empty feed, or an empty XML document. When the
    /// document is incomplete it is not written at all, so the sink, told to
    /// abandon, can still leave the destination as it was.
    ///
    /// # An abandoned exporter
    ///
    /// When the crawl never started ([`Exporter::abandon`]), nothing has been
    /// written, so there is nothing to finish: no prologue and no trailer.
    /// The sink is abandoned, flushed and shut down, which aborts an upload
    /// and leaves a file that was to be emptied as it was. Whatever shutting
    /// down says is logged rather than returned. It accepted no item, so it
    /// cannot have lost one, and the crawl already reports the failure that
    /// stopped it from starting. An object store's sink always says something
    /// here, because refusing to commit is reported as a failure, and
    /// returning that would read as lost items.
    ///
    /// Abandoned after items were written, which the engine never does, the
    /// document is incomplete: no trailer is written and close fails, as for
    /// a trailer that could not be written.
    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        // An atomic is read with an `Ordering`, which matters when several
        // atomics must agree. For one flag every ordering reads the same
        // value; `SeqCst`, the strictest, is the one that needs no argument.
        let abandoned = self.abandoned.load(Ordering::SeqCst);
        let mut guard = self.state.lock().await;
        let State {
            format,
            writer,
            opening,
            broken,
            ..
        } = &mut *guard;
        // Opened, and at least one byte written: `opening` is `None` once the
        // document has begun. An exporter never opened has no writer and so
        // has not begun either.
        let begun = writer.is_some() && opening.is_none();
        if abandoned && !begun {
            if let Some(mut writer) = writer.take() {
                writer.abandon();
                let flushed = writer.flush().await;
                let shut = writer.shutdown().await;
                if let Err(err) = flushed.and(shut) {
                    info!(
                        exporter = self.name.as_str(),
                        outcome = %shown(&err),
                        "the crawl never started, so this output was not published"
                    );
                }
            }
            *opening = None;
            return Ok(());
        }
        // A trailer on a destination that has already failed would be one
        // more failing write and one more message about the same thing.
        let (epilogue, trailer_failed) = if broken.is_some() {
            (Vec::new(), None)
        } else if abandoned {
            (
                Vec::new(),
                Some(
                    "the crawl abandoned it after items had been written, so no trailer was \
                     written"
                        .to_owned(),
                ),
            )
        } else {
            match format.finish() {
                Ok(bytes) => (bytes, None),
                Err(err) => (
                    Vec::new(),
                    Some(format!(
                        "writing the {} trailer failed: {}",
                        format.name(),
                        shown(&err)
                    )),
                ),
            }
        };
        let incomplete = broken.is_some() || trailer_failed.is_some();
        // What the document starts with, if nothing has been written yet and
        // the document is complete; see "A document nothing was written to".
        let opening = opening.take().filter(|_| !incomplete).unwrap_or_default();
        // `take()` moves the writer out, leaving `None`, so an export racing
        // with close finds nothing rather than a shut-down handle.
        let closed = if let Some(mut writer) = writer.take() {
            if incomplete {
                writer.abandon();
            }
            // Push buffered bytes to the OS, then say no more data is coming;
            // for a file `shutdown` is what makes sure the buffer was really
            // handed over before the handle is dropped. The two results are
            // kept apart so a failed flush cannot skip the shutdown.
            let flushed = async {
                writer.write_all(&opening).await?;
                writer.write_all(&epilogue).await?;
                writer.flush().await
            }
            .await;
            let shut = writer.shutdown().await;
            // `and` keeps the first error: the flush's if it failed, else the
            // shutdown's.
            flushed.and(shut)
        } else {
            Ok(())
        };
        if let Some(trailer) = trailer_failed {
            // Reported before anything else: it is the first thing that went
            // wrong, and what closing then said is appended, not dropped.
            let message = match closed {
                Ok(()) => format!("the output document is incomplete: {trailer}"),
                Err(err) => format!(
                    "the output document is incomplete: {trailer}; closing the destination then \
                     reported: {}",
                    shown(&err)
                ),
            };
            return Err(Error::other(message));
        }
        if let Err(err) = closed {
            match guard.broken.as_mut() {
                // The destination had already failed; keep that as the reason
                // and add what closing it said.
                Some(reason) => {
                    reason.push_str("; closing it then reported: ");
                    reason.push_str(&shown(&err).to_string());
                }
                None => Self::latch(&mut guard, &err),
            }
        }
        // A write that failed mid-crawl means items the spider produced never
        // reached the destination, which is exactly what a failed close
        // means, so it is reported the same way: the engine downgrades the
        // crawl's close reason and the process exits non-zero instead of
        // claiming success over a truncated file or a dead pipe.
        if let Some(reason) = guard.broken.take() {
            return Err(Error::other(format!(
                "items were lost: the output destination failed ({reason})"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::creds::generated_secret;
    use super::super::format::{AppendRefusal, CsvFormat, JsonLinesFormat, NotAHeader, XmlFormat};
    use super::super::storage::ExistingDocument;
    use super::*;
    use crate::spiders::LinkSpider;

    /// An item from a JSON literal.
    fn item(value: serde_json::Value) -> Item {
        Item::from_value(value)
    }

    /// Runs `exporter` over `items` from open to close and returns what the
    /// file at `path` ended up holding.
    async fn crawl_into(
        exporter: &FeedExporter,
        items: &[serde_json::Value],
        path: &std::path::Path,
    ) -> Result<String> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        exporter.open(&spider).await?;
        for value in items {
            exporter.export(&item(value.clone()), &spider).await?;
        }
        exporter.close(&spider).await?;
        Ok(std::fs::read_to_string(path)?)
    }

    /// Proves the basic contract: open, three items, close, and the file
    /// holds exactly three JSON lines.
    ///
    /// Reading with `std::fs` after `close` also proves the `BufWriter` was
    /// really flushed; an unflushed buffer leaves the file empty.
    #[tokio::test]
    async fn writes_one_line_per_item() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        let exporter = FeedExporter::file(JsonLinesFormat::new(), &path);
        let contents = crawl_into(
            &exporter,
            &[
                serde_json::json!({ "n": 0 }),
                serde_json::json!({ "n": 1 }),
                serde_json::json!({ "n": 2 }),
            ],
            &path,
        )
        .await?;
        assert_eq!(contents.lines().count(), 3);
        assert_eq!(contents.lines().next(), Some(r#"{"n":0}"#));
        Ok(())
    }

    /// Proves the difference between `file` and `append`, which is what
    /// `gns crawl start --db … --output FILE` depends on: the first exporter
    /// creates the file with one line, the second adds a second line rather
    /// than wiping the first. Then a fresh `file` exporter that writes
    /// nothing leaves the file empty: the file is emptied when the new
    /// document begins, at the first write or, for a crawl that wrote
    /// nothing, at close.
    #[tokio::test]
    async fn append_keeps_earlier_lines_and_file_truncates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        let one = serde_json::json!({ "n": 1 });
        crawl_into(
            &FeedExporter::file(JsonLinesFormat::new(), &path),
            std::slice::from_ref(&one),
            &path,
        )
        .await?;
        let both = crawl_into(
            &FeedExporter::append(JsonLinesFormat::new(), &path),
            std::slice::from_ref(&one),
            &path,
        )
        .await?;
        assert_eq!(
            both.lines().count(),
            2,
            "appending must keep the first line"
        );
        let emptied = crawl_into(
            &FeedExporter::file(JsonLinesFormat::new(), &path),
            &[],
            &path,
        )
        .await?;
        assert_eq!(
            emptied.lines().count(),
            0,
            "a crawl that wrote nothing still empties the file"
        );
        Ok(())
    }

    /// Proves the format's trailer is written at close, so the XML document
    /// a crawl leaves behind actually parses.
    ///
    /// Forget it and the file has an open root element: every byte is there
    /// and no XML reader will accept any of it.
    #[tokio::test]
    async fn close_writes_the_format_trailer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.xml");
        let exporter = FeedExporter::file(XmlFormat::new(), &path);
        let contents = crawl_into(&exporter, &[serde_json::json!({ "n": 1 })], &path).await?;
        assert!(
            contents.starts_with("<?xml"),
            "the prologue belongs at open: {contents}"
        );
        assert!(
            contents.trim_end().ends_with("</items>"),
            "the root must be closed at close: {contents}"
        );
        Ok(())
    }

    /// Proves a format that refuses the destination fails the crawl at open,
    /// before a single page is fetched, rather than producing a file no
    /// reader will accept.
    #[tokio::test]
    async fn a_format_that_cannot_resume_refuses_to_open() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.xml");
        std::fs::write(&path, "<?xml version=\"1.0\"?>\n<items>\n</items>\n")?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::append(XmlFormat::new(), &path);
        let Err(err) = exporter.open(&spider).await else {
            panic!("appending XML to an existing document must be refused");
        };
        assert!(
            err.to_string().contains("one root element"),
            "the message must say why: {err}"
        );
        Ok(())
    }

    /// Proves CSV writes its header exactly once even across an append, so a
    /// resumed crawl does not put a second header row in the middle of the
    /// file.
    #[tokio::test]
    async fn csv_appends_rows_without_a_second_header() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let columns = ["url", "title"];
        crawl_into(
            &FeedExporter::file(CsvFormat::with_columns(columns), &path),
            &[serde_json::json!({ "url": "/a", "title": "A" })],
            &path,
        )
        .await?;
        let contents = crawl_into(
            &FeedExporter::append(CsvFormat::with_columns(columns), &path),
            &[serde_json::json!({ "url": "/b", "title": "B" })],
            &path,
        )
        .await?;
        assert_eq!(
            contents, "url,title\n/a,A\n/b,B\n",
            "one header, then every row from both runs"
        );
        Ok(())
    }

    /// Opens `exporter`, which must refuse, and returns what it said.
    ///
    /// `why` is the failure message for when it does not refuse, so each test
    /// says in its own words what accepting would have cost.
    async fn refusal(exporter: &FeedExporter, why: &str) -> Result<String> {
        let spider = LinkSpider::new(&["https://example.com/"])?;
        match exporter.open(&spider).await {
            Ok(()) => panic!("{why}"),
            Err(err) => Ok(err.to_string()),
        }
    }

    /// Proves the resumed run that used to corrupt the file is refused, with
    /// where the columns differ in the message and not what they are, before
    /// a byte is appended.
    ///
    /// The defect, exactly as it was found: a first run that infers its
    /// columns writes the header `title,url`, because a JSON object's keys
    /// came out sorted. A resumed run declaring the spider's own order,
    /// `url,title`, was trusted without the header being read, and wrote
    /// `/b,B` under `title,url`: every URL under the title heading, in a file
    /// that parses. Refused, rather than reordered to fit, because declared
    /// columns are a statement about the file and this one is false.
    ///
    /// Keys came out sorted in a build without `serde_json`'s `preserve_order`
    /// feature, which `crawl` now enables itself. The item is written
    /// `title` first, so the inferred header is `title,url` either way and the
    /// test reproduces the defect whatever the key order.
    #[tokio::test]
    async fn csv_append_declaring_another_order_than_the_file_is_refused() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let first = crawl_into(
            &FeedExporter::append(CsvFormat::new(), &path),
            &[serde_json::json!({ "title": "A", "url": "/a" })],
            &path,
        )
        .await?;
        assert_eq!(
            first, "title,url\nA,/a\n",
            "the first run infers its header from the item's keys"
        );
        let before = std::fs::read(&path)?;

        let message = refusal(
            &FeedExporter::append(CsvFormat::with_columns(["url", "title"]), &path),
            "declaring url,title over a file headed title,url must be refused: every new \
             row would go under the wrong heading",
        )
        .await?;
        assert!(
            message.contains("2 declared, 2 in the header, first differing at column 1"),
            "the refusal must say how many columns each side has and where they differ: {message}"
        );
        assert!(
            !message.contains("url") && !message.contains("title"),
            "the refusal must not quote the file's header: {message}"
        );
        assert!(
            message.contains("must equal the file's header"),
            "and must say the file's header is what the columns have to match: {message}"
        );
        assert_eq!(
            std::fs::read(&path)?,
            before,
            "a refused append must leave the file byte for byte as it was"
        );
        Ok(())
    }

    /// Proves an append with no declared columns adopts the file's header,
    /// so its rows line up under the headings already there.
    ///
    /// The file is headed `url,title`, and the item is written `title` first,
    /// so inference picks `title` before `url` whether or not its keys come
    /// out sorted; a run that inferred its own columns instead would put `B`
    /// under `url`. The item's extra field is not a column of the file and is
    /// dropped, as for any header.
    #[tokio::test]
    async fn csv_append_without_declared_columns_adopts_the_file_header() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        crawl_into(
            &FeedExporter::file(CsvFormat::with_columns(["url", "title"]), &path),
            &[serde_json::json!({ "url": "/a", "title": "A" })],
            &path,
        )
        .await?;
        let contents = match crawl_into(
            &FeedExporter::append(CsvFormat::new(), &path),
            &[serde_json::json!({ "title": "B", "url": "/b", "extra": 1 })],
            &path,
        )
        .await
        {
            Ok(contents) => contents,
            Err(err) => panic!("an append without declared columns must adopt the header: {err}"),
        };
        assert_eq!(
            contents, "url,title\n/a,A\n/b,B\n",
            "the new row must follow the file's column order, not the order inference would pick"
        );

        // A header that is the whole file, with no line break after it: the
        // row must start a line of its own rather than join the header.
        std::fs::write(&path, "url,title")?;
        let contents = crawl_into(
            &FeedExporter::append(CsvFormat::new(), &path),
            &[serde_json::json!({ "title": "B", "url": "/b" })],
            &path,
        )
        .await?;
        assert_eq!(
            contents, "url,title\n/b,B\n",
            "a header with no line break after it must get one before the first row"
        );
        Ok(())
    }

    /// Proves declared columns that differ from the file's header in
    /// membership are refused before a single byte is appended.
    ///
    /// Byte for byte, because a refusal that had already written a row, a
    /// header, or even a line break would still have damaged the file it was
    /// protecting.
    #[tokio::test]
    async fn csv_append_with_other_columns_is_refused_and_leaves_the_file_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        crawl_into(
            &FeedExporter::file(CsvFormat::with_columns(["url", "title"]), &path),
            &[serde_json::json!({ "url": "/a", "title": "A" })],
            &path,
        )
        .await?;
        let before = std::fs::read(&path)?;

        let message = refusal(
            &FeedExporter::append(CsvFormat::with_columns(["url", "title", "depth"]), &path),
            "a third declared column the file's header lacks must be refused: its cells \
             would sit under no heading",
        )
        .await?;
        assert!(
            message.contains("must equal the file's header"),
            "the refusal must say what the columns have to match: {message}"
        );
        assert_eq!(
            std::fs::read(&path)?,
            before,
            "a refused append must leave the file byte for byte as it was"
        );
        Ok(())
    }

    /// Proves a file whose first record does not end within the cap is
    /// refused, rather than read on until it ends.
    ///
    /// The file is sixteen times the cap with no line break at all, standing
    /// in for a multi-gigabyte file that is not CSV. Were it read whole and
    /// taken as a header, it would be adopted as one enormous column.
    #[tokio::test]
    async fn csv_append_refuses_a_header_longer_than_the_read_cap() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        std::fs::write(&path, vec![b'a'; ExistingDocument::HEAD_LIMIT * 16])?;
        let before = std::fs::read(&path)?;

        let message = refusal(
            &FeedExporter::append(CsvFormat::new(), &path),
            "a first record that does not end within the cap must be refused, not read on",
        )
        .await?;
        assert!(
            message.contains("does not end within the first 65536 bytes"),
            "the refusal must say the header did not fit in what is read: {message}"
        );
        assert_eq!(
            std::fs::read(&path)?,
            before,
            "a refused append must leave the file byte for byte as it was"
        );
        Ok(())
    }

    /// Proves a header whose names hold a comma, a quote and a line break is
    /// read as a CSV record, both when adopted and when compared with
    /// declared columns.
    ///
    /// Splitting the first line on commas would read `"url, canonical"` as
    /// two columns and stop at the line break inside the third name, and
    /// every row after would be misread or refused.
    #[tokio::test]
    async fn csv_append_reads_a_quoted_header_as_a_record() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let columns = ["url, canonical", "say \"hi\"", "two\nlines"];
        // One item with a value under each of the awkward names.
        let row = |url: &str, said: &str, lines: &str| {
            serde_json::json!({
                columns[0]: url,
                columns[1]: said,
                columns[2]: lines,
            })
        };
        crawl_into(
            &FeedExporter::file(CsvFormat::with_columns(columns), &path),
            &[row("/a", "A", "1")],
            &path,
        )
        .await?;
        // Adopted first, then declared, each adding one row.
        for (exporter, value) in [
            (
                FeedExporter::append(CsvFormat::new(), &path),
                row("/b", "B", "2"),
            ),
            (
                FeedExporter::append(CsvFormat::with_columns(columns), &path),
                row("/c", "C", "3"),
            ),
        ] {
            if let Err(err) = crawl_into(&exporter, &[value], &path).await {
                panic!(
                    "a quoted header must be read as one CSV record, so {} is accepted: {err}",
                    exporter.name()
                );
            }
        }

        let bytes = std::fs::read(&path)?;
        let mut reader = csv::Reader::from_reader(bytes.as_slice());
        let header: Vec<String> = reader
            .headers()
            .map_err(|err| Error::other(err.to_string()))?
            .iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(header, columns, "one header, with the names as written");
        let mut rows = Vec::new();
        for record in reader.records() {
            let record = record.map_err(|err| Error::other(err.to_string()))?;
            rows.push(record.iter().map(str::to_owned).collect::<Vec<_>>());
        }
        assert_eq!(
            rows,
            [["/a", "A", "1"], ["/b", "B", "2"], ["/c", "C", "3"]],
            "every row, from all three runs, under the heading it belongs to:\n{}",
            String::from_utf8_lossy(&bytes)
        );
        Ok(())
    }

    /// Proves a file that is empty, or holds only whitespace, is a fresh
    /// document: the header is written before the first row.
    ///
    /// Whitespace-only is the case that matters. It is not an empty file, so
    /// the storage reports a document, but it has no header; skipping the
    /// header there leaves rows no reader can name. Whitespace that does not
    /// end a line gets a line break first, or the header would join it. A
    /// later append then finds the header past the blank lines.
    #[tokio::test]
    async fn csv_append_onto_an_empty_or_blank_file_writes_the_header() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let item = [serde_json::json!({ "url": "/a" })];
        for (existing, expected) in [
            ("", "url\n/a\n"),
            (" \n\t\n", " \n\t\nurl\n/a\n"),
            ("  ", "  \nurl\n/a\n"),
        ] {
            let path = dir.path().join("items.csv");
            std::fs::write(&path, existing)?;
            let contents =
                crawl_into(&FeedExporter::append(CsvFormat::new(), &path), &item, &path).await?;
            assert_eq!(
                contents, expected,
                "a file holding {existing:?} has no header, so one must be written"
            );
        }

        let path = dir.path().join("items.csv");
        let resumed = crawl_into(
            &FeedExporter::append(CsvFormat::with_columns(["url"]), &path),
            &[serde_json::json!({ "url": "/b" })],
            &path,
        )
        .await?;
        assert_eq!(
            resumed, "  \nurl\n/a\n/b\n",
            "the header after the blank line is the one a later append must find"
        );
        Ok(())
    }

    /// Runs an appending exporter over `items` onto a file that already holds
    /// exactly `before`, and returns the file's bytes afterwards.
    async fn append_onto(
        format: impl ItemFormat + 'static,
        before: &[u8],
        items: &[serde_json::Value],
    ) -> Result<Vec<u8>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items");
        std::fs::write(&path, before)?;
        crawl_into(&FeedExporter::append(format, &path), items, &path).await?;
        Ok(std::fs::read(&path)?)
    }

    /// Proves a JSON Lines file whose last line has no line feed, as a crash
    /// can leave it, gets one before the first new record, whatever its size.
    ///
    /// Without it a resumed crawl wrote `{"n":2}{"n":3}` on one line: one
    /// corrupt line in place of two records, which no JSON Lines reader
    /// accepts. The second file is larger than the head read at open, so its
    /// ending can only be known by seeking to it.
    #[tokio::test]
    async fn json_lines_append_after_a_line_without_a_line_feed_starts_a_new_line() -> Result<()> {
        let appended = append_onto(
            JsonLinesFormat::new(),
            b"{\"n\":1}\n{\"n\":2}",
            &[serde_json::json!({ "n": 3 })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&appended),
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n",
            "the first new record must start a line of its own, not join the last line the file had"
        );

        let mut large = b"{\"pad\":\"".to_vec();
        large.extend(vec![b'a'; ExistingDocument::HEAD_LIMIT * 2]);
        large.extend(b"\"}\n{\"cut");
        let appended = append_onto(
            JsonLinesFormat::new(),
            &large,
            &[serde_json::json!({ "n": 3 })],
        )
        .await?;
        let mut expected = large.clone();
        expected.extend(b"\n{\"n\":3}\n");
        // Compared whole, but only the end is printed: the rest is 128 KiB of
        // padding that says nothing about what went wrong.
        let tail = |bytes: &[u8]| {
            let (_, end) = bytes.split_at(bytes.len().saturating_sub(24));
            String::from_utf8_lossy(end).into_owned()
        };
        assert!(
            appended == expected,
            "a file larger than the head read at open must also get a line feed before the \
             first new record, so it must end {:?}, but it ends {:?}",
            tail(&expected),
            tail(&appended)
        );
        Ok(())
    }

    /// Proves the same for CSV: a row with no line feed after it gets one
    /// before the next row.
    ///
    /// Without it the new row joined the last cell of the old one, giving
    /// `/a,A/b,B`: a row of three cells under a header of two.
    #[tokio::test]
    async fn csv_append_after_a_row_without_a_line_feed_starts_a_new_line() -> Result<()> {
        let appended = append_onto(
            CsvFormat::new(),
            b"url,title\n/a,A",
            &[serde_json::json!({ "url": "/b", "title": "B" })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&appended),
            "url,title\n/a,A\n/b,B\n",
            "the new row must start a line of its own, not join the last row the file had"
        );
        Ok(())
    }

    /// Proves a file that already ends with a line feed gets no second one,
    /// in either line-framed format, and a CR LF ending counts as ended.
    ///
    /// A separator written regardless would put a blank line in the middle of
    /// every resumed file.
    #[tokio::test]
    async fn append_onto_a_file_that_ends_a_line_adds_no_blank_line() -> Result<()> {
        let json = append_onto(
            JsonLinesFormat::new(),
            b"{\"n\":1}\n",
            &[serde_json::json!({ "n": 2 })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&json),
            "{\"n\":1}\n{\"n\":2}\n",
            "a JSON Lines file that ends its last line must not get a blank line"
        );
        for (before, expected) in [
            ("url\n/a\n", "url\n/a\n/b\n"),
            ("url\r\n/a\r\n", "url\r\n/a\r\n/b\n"),
        ] {
            let csv = append_onto(
                CsvFormat::new(),
                before.as_bytes(),
                &[serde_json::json!({ "url": "/b" })],
            )
            .await?;
            assert_eq!(
                String::from_utf8_lossy(&csv),
                expected,
                "a CSV file holding {before:?} ends its last line and must not get a blank line"
            );
        }
        Ok(())
    }

    /// Proves an empty file gets no line feed before its first record: it
    /// has no last line to end.
    #[tokio::test]
    async fn append_onto_an_empty_file_adds_no_line_feed() -> Result<()> {
        let json = append_onto(
            JsonLinesFormat::new(),
            b"",
            &[serde_json::json!({ "n": 1 })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&json),
            "{\"n\":1}\n",
            "an empty JSON Lines file must start with the first record, not a blank line"
        );
        let csv = append_onto(CsvFormat::new(), b"", &[serde_json::json!({ "url": "/a" })]).await?;
        assert_eq!(
            String::from_utf8_lossy(&csv),
            "url\n/a\n",
            "an empty CSV file must start with the header, not a blank line"
        );
        Ok(())
    }

    /// Proves a JSON lines file appended to as CSV is refused, with declared
    /// columns or without, and left as it was.
    ///
    /// Adopting its first line as a header would make columns of fragments
    /// of JSON and write CSV rows into a JSON lines file, ruining it for the
    /// reader it was written for.
    #[tokio::test]
    async fn csv_append_onto_a_json_lines_file_is_refused() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        crawl_into(
            &FeedExporter::file(JsonLinesFormat::new(), &path),
            &[
                serde_json::json!({ "url": "/a", "title": "A" }),
                serde_json::json!({ "url": "/b", "title": "B" }),
            ],
            &path,
        )
        .await?;
        let before = std::fs::read(&path)?;

        for exporter in [
            FeedExporter::append(CsvFormat::new(), &path),
            FeedExporter::append(CsvFormat::with_columns(["title", "url"]), &path),
        ] {
            let message = refusal(
                &exporter,
                "a JSON lines file must not be taken for a CSV file with a header",
            )
            .await?;
            assert!(
                message.contains("is not a CSV header"),
                "the refusal must say the first record is not a CSV header: {message}"
            );
        }
        assert_eq!(
            std::fs::read(&path)?,
            before,
            "a refused append must leave the file byte for byte as it was"
        );
        Ok(())
    }

    /// Proves a header naming a column twice is refused: a cell under a
    /// repeated heading cannot be matched to one field.
    #[tokio::test]
    async fn csv_append_refuses_a_header_with_a_repeated_column() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        std::fs::write(&path, "url,title,url\n/a,A,/a\n")?;
        let before = std::fs::read(&path)?;

        let message = refusal(
            &FeedExporter::append(CsvFormat::new(), &path),
            "a header naming url twice must be refused",
        )
        .await?;
        assert!(
            message.contains("the same column at positions 1 and 3"),
            "the refusal must say where the repeated column is: {message}"
        );
        assert!(
            !message.contains("url"),
            "the refusal must not quote the file's header: {message}"
        );
        assert_eq!(
            std::fs::read(&path)?,
            before,
            "a refused append must leave the file byte for byte as it was"
        );
        Ok(())
    }

    /// Proves a CSV file that starts with a UTF-8 byte-order mark, as Excel
    /// writes it, is appended to under its real header, and that a file
    /// holding nothing but the mark gets its header straight after the mark.
    ///
    /// A file of only the mark used to get a line feed first, because its
    /// last byte is the mark's and not a line feed, which put a blank line
    /// between the mark and the header: an empty first row in Excel, under a
    /// warning that the file's last line was incomplete when the file has no
    /// line at all. Nothing writes a second mark.
    #[tokio::test]
    async fn csv_append_onto_a_file_with_a_byte_order_mark() -> Result<()> {
        let bom_only = append_onto(
            CsvFormat::new(),
            b"\xEF\xBB\xBF",
            &[serde_json::json!({ "url": "/a" })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&bom_only),
            "\u{feff}url\n/a\n",
            "a file holding only a byte-order mark has no header and no line to end: the header \
             follows the mark directly, and no second mark is written"
        );

        let excel = "\u{feff}url,title\r\n/a,A\r\n";
        for format in [CsvFormat::new(), CsvFormat::with_columns(["url", "title"])] {
            let appended = append_onto(
                format,
                excel.as_bytes(),
                &[serde_json::json!({ "title": "B", "url": "/b" })],
            )
            .await?;
            assert_eq!(
                String::from_utf8_lossy(&appended),
                format!("{excel}/b,B\n"),
                "the mark is not part of the first column's name, so the row goes under url,title"
            );
        }
        Ok(())
    }

    /// Proves a file holding only line breaks, after a byte-order mark or
    /// not, gets the header straight after them: its own bytes are kept, and
    /// no second line break and no second mark are added. JSON lines likewise.
    ///
    /// `echo > items.csv` leaves a file holding one line feed, and a
    /// spreadsheet shows it as an empty first row. Removing it would mean
    /// rewriting a file that is being appended to, which an append never
    /// does, so the line is kept. What must not happen is a second blank line
    /// on top of it, which a line feed written before the header, as for a
    /// document that stops partway through a line, would add. A later append
    /// must then still find the header past the blank line.
    #[tokio::test]
    async fn append_onto_a_file_of_only_line_breaks_adds_no_blank_line() -> Result<()> {
        for before in ["\n", "\r\n", "\u{feff}\n"] {
            let appended = append_onto(
                CsvFormat::new(),
                before.as_bytes(),
                &[serde_json::json!({ "url": "/a" })],
            )
            .await?;
            assert_eq!(
                String::from_utf8_lossy(&appended),
                format!("{before}url\n/a\n"),
                "a CSV file holding {before:?} keeps its bytes, and the header follows them with \
                 no blank line and no second mark added"
            );
        }
        let json = append_onto(
            JsonLinesFormat::new(),
            b"\n",
            &[serde_json::json!({ "n": 1 })],
        )
        .await?;
        assert_eq!(
            String::from_utf8_lossy(&json),
            "\n{\"n\":1}\n",
            "a JSON lines file holding a line break keeps it, with no second one added"
        );

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        std::fs::write(&path, "\n")?;
        crawl_into(
            &FeedExporter::append(CsvFormat::new(), &path),
            &[serde_json::json!({ "url": "/a" })],
            &path,
        )
        .await?;
        let resumed = crawl_into(
            &FeedExporter::append(CsvFormat::with_columns(["url"]), &path),
            &[serde_json::json!({ "url": "/b" })],
            &path,
        )
        .await?;
        assert_eq!(
            resumed, "\nurl\n/a\n/b\n",
            "the header after the blank line is the one a later append must find"
        );
        Ok(())
    }

    /// Proves a file whose header reads as one column holding a tab or a
    /// semicolon is refused rather than adopted, without the refusal quoting
    /// the file.
    ///
    /// Such a file is separated by tabs or semicolons, not commas. Adopted, its
    /// whole header became one column that no item field is named, so every
    /// field was dropped and a row holding one empty cell was written for each
    /// item, each counted as written.
    #[tokio::test]
    async fn csv_append_onto_a_tab_or_semicolon_separated_file_is_refused() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        for before in ["url\ttitle\n/a\tA\n", "url;title\n/a;A\n"] {
            std::fs::write(&path, before)?;
            let message = refusal(
                &FeedExporter::append(CsvFormat::new(), &path),
                "a header that is one column holding a separator must not be adopted",
            )
            .await?;
            assert!(
                message.contains("reads as a single column"),
                "the refusal must say the header is one column: {message}"
            );
            assert!(
                !message.contains("url") && !message.contains("title"),
                "the refusal must not quote the file: {message}"
            );
            assert_eq!(
                std::fs::read_to_string(&path)?,
                before,
                "a refused append must leave the file as it was"
            );
        }
        Ok(())
    }

    /// Proves an item with no field under any CSV column fails that item,
    /// instead of being written as an empty row and counted as written.
    ///
    /// Declaring the one column a semicolon-separated header reads as is
    /// accepted, because declared columns equal to the header are a statement
    /// that the file is meant. An item of that crawl then has no field under
    /// the column, and used to become the row `""`.
    #[tokio::test]
    async fn a_csv_row_that_maps_no_field_fails_the_item() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        std::fs::write(&path, "url;title\n")?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::append(CsvFormat::with_columns(["url;title"]), &path);
        exporter.open(&spider).await?;
        let outcome = exporter
            .export(
                &item(serde_json::json!({ "url": "/a", "title": "A" })),
                &spider,
            )
            .await;
        let Err(err) = outcome else {
            panic!("an item with no field under any column must fail, not be written: {outcome:?}");
        };
        assert!(
            err.to_string().contains("none of its 2 fields is a column"),
            "the error must say no field has a column: {err}"
        );
        exporter.close(&spider).await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "url;title\n",
            "nothing may be written for an item that failed"
        );
        Ok(())
    }

    /// Proves an item the format cannot represent fails that item alone: the
    /// destination stays healthy, the crawl is not asked to stop, and the
    /// next item is still written.
    #[tokio::test]
    async fn an_unrepresentable_item_does_not_end_the_crawl() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::file(CsvFormat::new(), &path);
        exporter.open(&spider).await?;
        let refused = exporter.export(&item(serde_json::json!(7)), &spider).await;
        assert!(
            refused.is_err(),
            "a scalar item has no CSV row: {refused:?}"
        );
        let accepted = exporter
            .export(&item(serde_json::json!({ "a": 1 })), &spider)
            .await?;
        assert!(
            matches!(accepted, ExportFlow::Written),
            "the destination is still healthy: {accepted:?}"
        );
        exporter.close(&spider).await?;
        assert_eq!(std::fs::read_to_string(&path)?, "a\n1\n");
        Ok(())
    }

    /// Proves a destination that fails is reported once and turns the crawl's
    /// verdict, rather than being warned about per item and then forgotten.
    ///
    /// `gns crawl start | head -1` closes the pipe after one line. Every later write
    /// then failed, each one only a warning, and the crawl still ended
    /// reporting success with every remaining item lost. The engine already
    /// treats a failed close as a failed crawl, precisely because it means
    /// items never reached the destination, so the failure is remembered and
    /// reported there.
    ///
    /// Driving the latch directly is deliberate: the alternatives (a closed
    /// pipe, a read-only file) are platform-specific to arrange, and what is
    /// under test is what the exporter does once a write has failed.
    #[tokio::test]
    async fn a_failed_destination_is_reported_at_close() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let exporter = FeedExporter::file(JsonLinesFormat::new(), dir.path().join("items.jsonl"));
        let spider = LinkSpider::new(&["https://example.com/"])?;
        exporter.open(&spider).await?;

        // What a failing write records.
        exporter.state.lock().await.broken = Some("broken pipe".to_owned());

        // Every later item asks for the crawl to stop rather than being
        // reported as one more failed item: the destination is finished, not
        // the item, and a crawl whose output has gone is doing no useful
        // work. It also costs one message rather than one per item.
        let refused = exporter
            .export(&item(serde_json::json!({ "n": 1 })), &spider)
            .await?;
        assert!(
            matches!(refused, ExportFlow::Stop { .. }),
            "a broken destination must ask for the crawl to stop: {refused:?}"
        );

        let Err(err) = exporter.close(&spider).await else {
            panic!("close must report the failure, or the crawl exits reporting success");
        };
        assert!(
            err.to_string().contains("items were lost"),
            "and must say what went wrong: {err}"
        );
        Ok(())
    }

    /// A format whose trailer cannot be written, standing in for any custom
    /// format whose `finish` fails.
    pub(crate) struct FailingTrailer;

    impl ItemFormat for FailingTrailer {
        fn name(&self) -> &str {
            "failing-trailer"
        }

        fn encode(&mut self, item: &Item) -> Result<Vec<u8>> {
            JsonLinesFormat::new().encode(item)
        }

        fn finish(&mut self) -> Result<Vec<u8>> {
            Err(Error::other("cannot write trailer"))
        }
    }

    /// Proves the items already written reach the file when the trailer
    /// fails, and that the failure is still reported.
    ///
    /// `close` used to produce the trailer with `?` before flushing, so a
    /// failing `finish` returned early and dropped the writer with every item
    /// still in its buffer: three items reported written, a zero-byte file,
    /// and a crawl counting three scraped items.
    #[tokio::test]
    async fn a_failing_trailer_still_flushes_the_items_and_is_reported() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::file(FailingTrailer, &path);
        exporter.open(&spider).await?;
        for n in 0..3 {
            let flow = exporter
                .export(&item(serde_json::json!({ "n": n })), &spider)
                .await?;
            assert!(
                matches!(flow, ExportFlow::Written),
                "each item is written: {flow:?}"
            );
        }

        let Err(err) = exporter.close(&spider).await else {
            panic!("a trailer that could not be written must be reported, not swallowed");
        };
        assert!(
            err.to_string().contains("cannot write trailer"),
            "the report must carry the trailer's own error: {err}"
        );
        assert_eq!(
            std::fs::read_to_string(&path)?.lines().count(),
            3,
            "every item reported as written must be in the file despite the trailer"
        );
        Ok(())
    }

    /// Every [`AppendRefusal`], by number.
    ///
    /// There is deliberately no `_` arm. Adding a variant stops this from
    /// compiling until it is numbered, and the leak test fails until the new
    /// number has a witness, which is how the test is known to reach every
    /// refusal.
    fn number(refusal: AppendRefusal) -> usize {
        match refusal {
            AppendRefusal::Xml => 0,
            AppendRefusal::BlankHead => 1,
            AppendRefusal::RecordTooLong => 2,
            AppendRefusal::NotAHeader(NotAHeader::NoRecord) => 3,
            AppendRefusal::NotAHeader(NotAHeader::NotUtf8) => 4,
            AppendRefusal::NotAHeader(NotAHeader::NotAsWritten) => 5,
            AppendRefusal::RepeatedColumn { .. } => 6,
            AppendRefusal::SeparatedOtherwise => 7,
            AppendRefusal::ColumnsDiffer { .. } => 8,
        }
    }

    /// How many numbers [`number`] hands out.
    const APPEND_REFUSALS: usize = 9;

    /// One witness for `no_append_refusal_repeats_the_file`: a format, what
    /// the file being appended to holds, and the refusal that must follow, or
    /// `None` for an append that is accepted.
    type AppendWitness = (Box<dyn ItemFormat>, Vec<u8>, Option<AppendRefusal>);

    /// The witnesses for `no_append_refusal_repeats_the_file`, each file with
    /// the marker `s` in it.
    fn append_witnesses(s: &str) -> Vec<AppendWitness> {
        let csv = || -> Box<dyn ItemFormat> { Box::new(CsvFormat::new()) };
        let declared =
            || -> Box<dyn ItemFormat> { Box::new(CsvFormat::with_columns(["url", "title"])) };
        let line = |text: String| text.into_bytes();
        let mut blank = vec![b' '; ExistingDocument::HEAD_LIMIT + 1];
        blank.extend(line(format!("api_key={s}\n")));
        let mut long = line(format!("api_key={s}"));
        long.extend(vec![b'a'; ExistingDocument::HEAD_LIMIT * 2]);
        let mut not_utf8 = vec![0xFF];
        not_utf8.extend(line(format!("api_key={s}\n")));
        vec![
            (
                Box::new(XmlFormat::new()),
                line(format!("<items><item>{s}</item></items>\n")),
                Some(AppendRefusal::Xml),
            ),
            (csv(), blank, Some(AppendRefusal::BlankHead)),
            (csv(), long.clone(), Some(AppendRefusal::RecordTooLong)),
            (declared(), long, Some(AppendRefusal::RecordTooLong)),
            (
                csv(),
                not_utf8,
                Some(AppendRefusal::NotAHeader(NotAHeader::NotUtf8)),
            ),
            (
                csv(),
                line(format!("{{\"api_key\":\"{s}\"}}\n")),
                Some(AppendRefusal::NotAHeader(NotAHeader::NotAsWritten)),
            ),
            (
                declared(),
                line(format!("{{\"api_key\":\"{s}\"}}\n")),
                Some(AppendRefusal::NotAHeader(NotAHeader::NotAsWritten)),
            ),
            (
                csv(),
                line(format!("api_key={s},url,api_key={s}\n")),
                Some(AppendRefusal::RepeatedColumn { first: 1, again: 3 }),
            ),
            (
                csv(),
                line(format!("api_key;{s}\n")),
                Some(AppendRefusal::SeparatedOtherwise),
            ),
            (
                declared(),
                line(format!("api_key={s}\n")),
                Some(AppendRefusal::ColumnsDiffer {
                    declared: 2,
                    found: 1,
                    at: 1,
                }),
            ),
            (
                declared(),
                line(format!("url,{s},title\n")),
                Some(AppendRefusal::ColumnsDiffer {
                    declared: 2,
                    found: 3,
                    at: 2,
                }),
            ),
            // Accepted: the file's one column is adopted, the item has no
            // field under it and fails, and both of its fields are logged as
            // dropped. The missing line break is logged too.
            (csv(), line(format!("api_key={s}")), None),
            (
                Box::new(JsonLinesFormat::new()),
                line(format!("{{\"api_key\":\"{s}\"}}")),
                None,
            ),
        ]
    }

    /// Proves no refusal to append, and nothing logged or returned by an
    /// append, repeats what the file already holds.
    ///
    /// # What it guards
    ///
    /// Appending CSV reads the existing file's header, and three refusals
    /// quoted it: the header's names beside the declared columns, a preview
    /// of a first record that was not a header, and a column named twice. A
    /// file whose first line was `api_key=…` put the key in the error
    /// `gns crawl start` prints and in the engine's log. The marker here stands in
    /// for such a key.
    ///
    /// # How it reaches every refusal
    ///
    /// Each witness is a real file, appended to through [`FileStorage`] and
    /// [`FeedExporter`], the path `gns crawl start --db` takes. A refused one must
    /// produce exactly the refusal it names; an accepted one exports an item
    /// and closes. The marker must then be absent from every error's
    /// `Display` and `Debug` and from everything logged meanwhile, which the
    /// line-break warning proves was being captured. [`number`] has no
    /// wildcard arm, and the test fails if a number has no witness.
    /// `NotAHeader::NoRecord` cannot be reached through a file, so it is
    /// checked by constructing it, which is all a variant holding no text
    /// needs.
    #[tokio::test]
    async fn no_append_refusal_repeats_the_file() -> Result<()> {
        let s = generated_secret();
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let mut reached = [false; APPEND_REFUSALS];
        let unreachable = AppendRefusal::NotAHeader(NotAHeader::NoRecord);
        assert!(!Error::from(unreachable).to_string().contains(&s));
        reached[number(unreachable)] = true;

        // Everything logged in this test's runtime while the witnesses run.
        let capture = crate::logs::capture();
        for (index, (format, before, expected)) in append_witnesses(&s).into_iter().enumerate() {
            std::fs::write(&path, &before)?;
            let exporter = FeedExporter::from_boxed(format, Box::new(FileStorage::append(&path)));
            // Everything the exporter says while the witness runs, as the
            // engine would see it: opened, then abandoned and closed when
            // the open was refused, or given an item and closed when not.
            let said = async {
                let mut said = Vec::new();
                if let Err(err) = exporter.open(&spider).await {
                    said.push((format!("{err}"), format!("{err:?}")));
                    exporter.abandon();
                } else {
                    let outcome = exporter
                        .export(
                            &item(serde_json::json!({ "url": "/a", "title": "A" })),
                            &spider,
                        )
                        .await;
                    said.push((format!("{outcome:?}"), format!("{outcome:?}")));
                }
                if let Err(err) = exporter.close(&spider).await {
                    said.push((format!("{err}"), format!("{err:?}")));
                }
                said
            }
            .await;
            // The leak is checked first: a message that differs from the
            // expected one because it quotes the file is a leak above all.
            for (shown, debugged) in &said {
                assert!(
                    !shown.contains(&s) && !debugged.contains(&s),
                    "witness {index} repeats the file it was appending to: {shown}"
                );
            }
            match expected {
                Some(refusal) => {
                    assert_eq!(
                        said.first().map(|(shown, _)| shown.as_str()),
                        Some(Error::from(refusal).to_string().as_str()),
                        "witness {index} must be refused as refusal {}",
                        number(refusal)
                    );
                    reached[number(refusal)] = true;
                }
                None => assert!(
                    !said
                        .iter()
                        .any(|(shown, _)| shown.starts_with("cannot append")),
                    "witness {index} must be accepted: {said:?}"
                ),
            }
        }

        capture
            .expect(
                "the warning about a file that ends partway through a line",
                |event| {
                    event
                        .message()
                        .starts_with("the output being appended to does not end with a line break")
                },
            )
            .never_contains("the marker in the file being appended to", &s);
        let missed: Vec<usize> = (0..APPEND_REFUSALS)
            .filter(|index| !reached[*index])
            .collect();
        assert!(
            missed.is_empty(),
            "these refusals have no witness, so nothing proves they do not leak: {missed:?}"
        );
        Ok(())
    }

    /// Proves a path naming a stream receives each item when it is exported,
    /// not when the crawl closes, in both modes.
    ///
    /// `gns crawl start --forever … --output /dev/stdout | jq` is a news poller.
    /// The exporter decided whether to flush per item when it was built, by
    /// asking the storage, and a file storage cannot know before opening
    /// that its path is a stream. So each item waited in an eight-kilobyte
    /// buffer, and a poller finding a few items an hour showed nothing until
    /// the crawl ended. A FIFO stands in for `/dev/stdout` because it is a
    /// stream a test can read. The wait is bounded: a buffered item fails
    /// the test after [`crate::wait::DEADLINE`] rather than hanging it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_path_naming_a_stream_gets_each_item_as_it_is_exported() -> Result<()> {
        use std::io::BufRead as _;

        let dir = tempfile::tempdir()?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        for append in [false, true] {
            let fifo = dir.path().join(format!("fifo-{append}"));
            let status = std::process::Command::new("mkfifo").arg(&fifo).status()?;
            assert!(status.success(), "mkfifo could not make a FIFO");
            let reading = fifo.clone();
            let (send, lines) = std::sync::mpsc::channel();
            // Hands each line over as it arrives, until every writer has
            // closed the FIFO.
            let reader = std::thread::spawn(move || -> std::io::Result<()> {
                for line in std::io::BufReader::new(std::fs::File::open(reading)?).lines() {
                    if send.send(line?).is_err() {
                        break;
                    }
                }
                Ok(())
            });
            let exporter = if append {
                FeedExporter::append(JsonLinesFormat::new(), &fifo)
            } else {
                FeedExporter::file(JsonLinesFormat::new(), &fifo)
            };
            crate::wait::within("a FIFO to open", exporter.open(&spider)).await??;
            for n in 0..2 {
                exporter
                    .export(&item(serde_json::json!({ "n": n })), &spider)
                    .await?;
                // Blocking the runtime's thread is harmless here: the
                // exporter has nothing to do until the next item, and the
                // reader is a thread of its own.
                let received = lines.recv_timeout(crate::wait::DEADLINE);
                assert_eq!(
                    received.ok(),
                    Some(format!("{{\"n\":{n}}}")),
                    "item {n} must reach a FIFO (append: {append}) when it is exported, not wait \
                     in a buffer until close"
                );
            }
            exporter.close(&spider).await?;
            let Ok(read) = reader.join() else {
                panic!("the FIFO's reader panicked");
            };
            read?;
        }
        Ok(())
    }

    /// Proves a regular file is not flushed per item, in either mode: an
    /// exported item waits in the buffer, and reaches the file at close.
    ///
    /// The other half of the decision above. A flush per item costs a system
    /// call per item, which nobody reading a file after the crawl needs.
    #[tokio::test]
    async fn a_regular_file_is_not_flushed_per_item() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        for append in [false, true] {
            let path = dir.path().join(format!("items-{append}.jsonl"));
            let exporter = if append {
                FeedExporter::append(JsonLinesFormat::new(), &path)
            } else {
                FeedExporter::file(JsonLinesFormat::new(), &path)
            };
            exporter.open(&spider).await?;
            exporter
                .export(&item(serde_json::json!({ "n": 1 })), &spider)
                .await?;
            assert_eq!(
                std::fs::read_to_string(&path)?,
                "",
                "an item exported to a regular file (append: {append}) must wait in the buffer"
            );
            exporter.close(&spider).await?;
            assert_eq!(std::fs::read_to_string(&path)?, "{\"n\":1}\n");
        }
        Ok(())
    }

    /// Proves `flush` puts what a regular file's buffer holds into the file
    /// and says so, in either mode.
    ///
    /// This is what a persistent crawl waits on before it forgets a page. The
    /// file used to receive its items only at close, so a process killed
    /// after the page was acknowledged left the file empty and the page gone.
    #[tokio::test]
    async fn flush_puts_a_regular_files_buffered_items_into_the_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let spider = LinkSpider::new(&["https://example.com/"])?;
        for append in [false, true] {
            let path = dir.path().join(format!("flushed-{append}.jsonl"));
            let exporter = if append {
                FeedExporter::append(JsonLinesFormat::new(), &path)
            } else {
                FeedExporter::file(JsonLinesFormat::new(), &path)
            };
            exporter.open(&spider).await?;
            exporter
                .export(&item(serde_json::json!({ "n": 1 })), &spider)
                .await?;
            assert!(
                matches!(exporter.flush(&spider).await?, Durability::Durable),
                "a file is durable once flushed (append: {append})"
            );
            assert_eq!(
                std::fs::read_to_string(&path)?,
                "{\"n\":1}\n",
                "a flushed item must be in the file before close (append: {append})"
            );
            exporter.close(&spider).await?;
            assert_eq!(std::fs::read_to_string(&path)?, "{\"n\":1}\n");
        }
        Ok(())
    }

    /// A sink that takes every write and fails every flush and the shutdown,
    /// like a full disk, reporting `durable_on_flush` as it is built with.
    struct Refusing {
        /// What `durable_on_flush` answers.
        durable_on_flush: bool,
    }

    impl tokio::io::AsyncWrite for Refusing {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::Error::other("no space left on device")))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::Error::other("no space left on device")))
        }
    }

    impl super::super::storage::ByteSink for Refusing {
        fn durable_on_flush(&self) -> bool {
            self.durable_on_flush
        }
    }

    /// Opens a `Refusing` sink as a regular file.
    struct RefusingStorage {
        /// Passed to the sink.
        durable_on_flush: bool,
    }

    #[async_trait]
    impl Storage for RefusingStorage {
        fn name(&self) -> &str {
            "refusing"
        }

        async fn open(&self) -> Result<super::super::storage::Opened> {
            Ok(super::super::storage::Opened {
                sink: Box::new(Refusing {
                    durable_on_flush: self.durable_on_flush,
                }),
                existing: None,
                stream: false,
            })
        }
    }

    /// Proves a sink that persists only at close is answered `AtClose`
    /// without being flushed, and a flush that fails is an error that latches
    /// like a failed write: the next item answers `Stop` and close fails.
    ///
    /// Answered `Durable`, the first would let a persistent crawl forget a
    /// page whose items a killed process then never published; unlatched, the
    /// second would let the crawl carry on writing into a destination that
    /// had already refused what it held.
    #[tokio::test]
    async fn flush_reports_a_sink_durable_only_at_close_and_latches_a_failure() -> Result<()> {
        let spider = LinkSpider::new(&["https://example.com/"])?;

        let at_close = FeedExporter::new(
            JsonLinesFormat::new(),
            RefusingStorage {
                durable_on_flush: false,
            },
        );
        at_close.open(&spider).await?;
        at_close
            .export(&item(serde_json::json!({ "n": 1 })), &spider)
            .await?;
        assert!(
            matches!(at_close.flush(&spider).await?, Durability::AtClose),
            "a sink that publishes only at close cannot be made durable by a flush"
        );

        let full = FeedExporter::new(
            JsonLinesFormat::new(),
            RefusingStorage {
                durable_on_flush: true,
            },
        );
        full.open(&spider).await?;
        full.export(&item(serde_json::json!({ "n": 1 })), &spider)
            .await?;
        assert!(
            full.flush(&spider).await.is_err(),
            "a flush the disk refused must be an error, never Durable"
        );
        assert!(
            matches!(
                full.export(&item(serde_json::json!({ "n": 2 })), &spider)
                    .await?,
                ExportFlow::Stop { .. }
            ),
            "a failed flush is latched: the next item must be answered Stop"
        );
        assert!(
            full.close(&spider).await.is_err(),
            "and close must report the items that never reached the disk"
        );
        Ok(())
    }

    /// A sink whose reader has gone, like a pipe `head -1` closed: every
    /// write, flush and shutdown fails.
    struct ClosedPipe;

    impl tokio::io::AsyncWrite for ClosedPipe {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            _buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }
    }

    impl super::super::storage::ByteSink for ClosedPipe {}

    /// Opens a `ClosedPipe` as a stream, as standard output is opened.
    struct ClosedPipeStorage;

    #[async_trait]
    impl Storage for ClosedPipeStorage {
        fn name(&self) -> &str {
            "closed-pipe"
        }

        async fn open(&self) -> Result<super::super::storage::Opened> {
            Ok(super::super::storage::Opened {
                sink: Box::new(ClosedPipe),
                existing: None,
                stream: true,
            })
        }
    }

    /// A feed in each built-in format over the storage `storage` makes.
    fn every_format<S: Storage + 'static>(
        storage: impl Fn() -> S,
    ) -> [(&'static str, std::sync::Arc<dyn Exporter>); 3] {
        let json: std::sync::Arc<dyn Exporter> =
            std::sync::Arc::new(FeedExporter::new(JsonLinesFormat::new(), storage()));
        let csv: std::sync::Arc<dyn Exporter> =
            std::sync::Arc::new(FeedExporter::new(CsvFormat::new(), storage()));
        let xml: std::sync::Arc<dyn Exporter> =
            std::sync::Arc::new(FeedExporter::new(XmlFormat::new(), storage()));
        [("JSON Lines", json), ("CSV", csv), ("XML", xml)]
    }

    /// Runs both conformance checks against a feed in each format into the
    /// destination `storage` opens, which `destination` names.
    async fn refused_in_every_format<S: Storage + 'static>(
        destination: &str,
        storage: impl Fn() -> S,
    ) -> Result<()> {
        let checked = every_format(&storage);
        let crawled = every_format(&storage);
        for ((format, checked), (_, crawled)) in checked.into_iter().zip(crawled) {
            let what = format!("a {format} feed into {destination}");
            super::super::conformance::a_refused_item_is_never_delivered(checked.as_ref(), &what)
                .await?;
            super::super::conformance::a_refused_items_page_is_never_acknowledged(crawled, &what)
                .await?;
        }
        Ok(())
    }

    /// Proves a feed answers an item it has nowhere to write, before open and
    /// after close, with something other than `Written`, in every format.
    #[tokio::test]
    async fn a_feed_that_is_not_open_writes_nothing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items");
        for (format, exporter) in every_format(|| FileStorage::truncate(&path)) {
            super::super::conformance::an_item_with_nowhere_to_go_is_never_written(
                exporter.as_ref(),
                &format!("a {format} feed into a file"),
            )
            .await?;
        }
        Ok(())
    }

    /// Proves a feed never reports an item delivered that its destination
    /// refused, in every format, into a full disk, a closed pipe, and
    /// `/dev/full` opened by path as `--output` opens it, and that a crawl
    /// over a persistent queue keeps the item's page; see
    /// `export::conformance`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_item_is_never_reported_delivered_by_a_feed() -> Result<()> {
        refused_in_every_format("a full disk", || RefusingStorage {
            durable_on_flush: true,
        })
        .await?;
        refused_in_every_format("a closed pipe", || ClosedPipeStorage).await?;
        // Every write to it fails with "no space left on device". Not on
        // other systems, which have no such device.
        #[cfg(target_os = "linux")]
        refused_in_every_format("/dev/full", || {
            super::super::FileStorage::truncate("/dev/full")
        })
        .await?;
        Ok(())
    }

    /// Proves the exporter's name says which format goes where, so a log line
    /// about one of several exporters identifies it.
    #[test]
    fn the_name_says_format_and_destination() {
        assert_eq!(
            FeedExporter::stdout(JsonLinesFormat::new()).name(),
            "jsonlines->stdout"
        );
        assert_eq!(
            FeedExporter::file(CsvFormat::new(), "items.csv").name(),
            "csv->file"
        );
    }
}
