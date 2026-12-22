//! Storages: where the bytes go.
//!
//! # The problem this half solves
//!
//! Opening a destination is the fiddly part of exporting: create or truncate,
//! append without losing what a previous run wrote, buffer for throughput but
//! flush for a human watching a terminal, and shut down cleanly so the last
//! buffer really reaches the disk. Written once per format it would be
//! written three times over, once more for every destination, and the copies
//! would drift.
//!
//! A storage therefore knows nothing about items. It hands back a sink for
//! bytes, and with it two facts about the destination it opened: what
//! document, if any, it already holds, and whether it is a stream, read as it
//! is written and so flushed after every item.
//! [`super::format`] holds the other half.
//!
//! # Nothing is replaced until the new document begins
//!
//! A destination that is replaced rather than added to (an emptied file, an
//! uploaded object) keeps what it held until the first byte of the new
//! document reaches it, or until a crawl that ran closes with nothing to
//! write. Opening is not that moment. The engine opens every exporter before
//! the first page is fetched, and anything opened after this one can still
//! fail: another exporter, the spider's own `opened` hook, the start requests.
//! A file emptied at open was therefore destroyed by a crawl that never
//! started. Such a crawl now tells its sinks so ([`ByteSink::abandon`]), and a
//! sink that has not yet been written to leaves the old document alone.
//!
//! # Rust notes for newcomers
//!
//! * `Box<dyn ByteSink>` reads as: a heap-allocated value of some type that
//!   implements [`ByteSink`]. That trait is declared as
//!   `ByteSink: AsyncWrite + Send + Unpin`, which makes those three its
//!   *supertraits*: anything that is a `ByteSink` can also be written to
//!   asynchronously, moved between threads (`Send`), and moved in memory
//!   freely (`Unpin`, which the tokio write helpers require). It is what lets
//!   one field hold standard output, a file or an object upload, which are
//!   different types.
//! * `tokio::fs` and `tokio::io` are the async twins of `std::fs` and
//!   `std::io`: their calls return futures rather than blocking the thread
//!   the crawl's workers are running on.
//! * `#[async_trait]` is needed because a plain trait cannot yet have an
//!   `async fn` that is callable through `dyn Trait`.

use std::future::Future;
use std::io::{self, SeekFrom};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt, AsyncWrite, BufWriter};

use crate::error::Result;
use crate::shown::shown;

/// Something bytes are written to, which can also be told that what it holds
/// is incomplete.
///
/// # Why this is more than `AsyncWrite`
///
/// For most sinks closing is the same whatever happened before it: flush
/// what is buffered and let go. A file or a terminal has shown every byte as
/// it arrived, so there is nothing to decide. An object store is different.
/// An object appears only when its upload is committed, and whatever watches
/// the bucket — a person, a notification that fires when an object is
/// finalised, a batch job — takes its appearance to mean the document is
/// whole. Committing an XML feed whose closing tag could not be written, or a
/// feed with a part missing from the middle, publishes something that looks
/// finished and is not.
///
/// So before a sink is shut down it is told when the document is known to be
/// incomplete, and [`ByteSink::abandon`] is that call. A sink whose bytes are
/// already visible ignores it, which is the default; one that publishes
/// atomically discards its upload instead of committing it.
///
/// # A crawl that never started is the same case
///
/// When the engine could not finish opening the crawl, no page was fetched
/// and what every sink holds is not the crawl's output. That is an incomplete
/// document in exactly the sense above, so the same call covers it and no
/// second one is needed. What matters there is that a sink which has not yet
/// replaced its destination must not replace it now: an upload aborts, so the
/// object keeps its old contents, and a file that was to be emptied is left as
/// it was.
///
/// Without it the exporter had two choices on a failed trailer, both wrong:
/// commit an incomplete object, or drop the sink unflushed — and dropping it
/// unflushed is exactly how a file once lost every buffered item.
///
/// A storage of your own implements this for its sink type; for a sink whose
/// bytes are visible as they are written the body is empty:
/// `impl ByteSink for MyWriter {}`.
pub trait ByteSink: AsyncWrite + Send + Unpin {
    /// Marks what was written as incomplete, before the sink is shut down.
    ///
    /// The exporter still flushes and shuts the sink down afterwards; this
    /// only changes what shutting down means. The default does nothing.
    fn abandon(&mut self) {}

    /// Whether a successful flush leaves what was written durable: handed
    /// to the operating system or to the service behind the sink, so the
    /// process being killed afterwards loses none of it.
    ///
    /// [`super::FeedExporter`] reads this to answer [`super::Exporter::flush`],
    /// which is what a persistent crawl waits on before it forgets a page;
    /// see there for why. `true` by default, which is what `AsyncWrite`
    /// promises of a flush and what a file, a pipe and standard output do. A
    /// sink that publishes only when it is shut down, like an upload
    /// committed at the end, answers `false`, and the pages its items came
    /// from are then kept until the exporter has closed.
    fn durable_on_flush(&self) -> bool {
        true
    }
}

/// An open destination for bytes.
///
/// The concrete type behind it is `tokio::io::Stdout`, the file sink
/// [`FileStorage`] opens, or the upload behind a `gs:` feed.
pub type Sink = Box<dyn ByteSink>;

/// A destination that has just been opened.
///
/// `existing` is the one thing a format needs from its storage, and the only
/// coupling between the two halves of the split: what the destination already
/// holds, when it holds anything. CSV reads the header there, so that its rows
/// go under the headings the file really has; XML refuses, because a document
/// with two roots is not a document. See
/// [`super::format::ItemFormat::begin`].
pub struct Opened {
    /// Where bytes are written.
    pub sink: Sink,
    /// The start of the document already at the destination, or `None` when
    /// there is none: a fresh or truncated file, a stream, an upload that
    /// replaces its object.
    ///
    /// This used to be a `resumed: bool`. A flag told CSV that a header was
    /// there but not what it said, so declared columns were trusted blindly
    /// and rows went under whichever headings an earlier run had chosen.
    /// `Option` keeps the flag, as `is_some()`, adds the content, and cannot
    /// say "there is a document" without saying what it starts with.
    pub existing: Option<ExistingDocument>,
    /// Whether the destination is a stream, read as it is written, rather
    /// than a document read once the crawl is done: `true` for standard
    /// output, a pipe, a FIFO or a terminal, `false` for a regular file or an
    /// object in a bucket.
    ///
    /// The exporter flushes a stream after every item, so a person watching a
    /// terminal, or a `jq` reading a pipe, sees each item as it is scraped
    /// rather than in blocks of eight kilobytes. A document is left to its
    /// buffer, which spares a system call per item that nobody is waiting for.
    ///
    /// # Why `open` reports it
    ///
    /// Whether a destination is a stream is a fact about the destination, and
    /// some destinations are not known until they are opened: `/dev/stdout`
    /// and a FIFO are paths as much as `items.jsonl` is, and only the opened
    /// handle can tell them apart. This used to be `Storage::flush_per_item`,
    /// a question put to the storage when the exporter was built, before
    /// anything was open. A file storage could only answer no, so `gns crawl start
    /// --output /dev/stdout | jq` got its items in eight-kilobyte blocks, or
    /// all at the end, while `stdout:` got one per item. Reported here, the
    /// answer cannot be asked for before the destination exists.
    pub stream: bool,
}

/// The start of a document a destination already holds.
///
/// # Why the leading bytes, rather than a first line or a parsed header
///
/// A storage knows nothing about formats, so it cannot know where a header
/// ends. A "first line" would already be a format decision, and a wrong one
/// for CSV: a quoted column name may contain a line break, so a header record
/// can span two lines. Leading bytes are the one thing every byte store can
/// supply without understanding them (a file reads its start, an object store
/// can ask for a byte range), and every format can interpret: CSV parses a
/// record out of them, and another format could check a signature there.
///
/// # Why they are capped
///
/// The document may be many gigabytes, and nothing guarantees its first
/// record ever ends; a binary file need not contain a line break at all. So at
/// most [`ExistingDocument::HEAD_LIMIT`] bytes are read, and `whole` says
/// whether that was all of it. A format that needs more than the cap refuses
/// rather than reading on.
///
/// # Why its last byte too
///
/// Appending writes straight after whatever the document ends with. A file
/// left by a crash can end partway through a line, and the first new record
/// would then share that line with the fragment, corrupting both. Whether a
/// separator is needed depends on the very last byte. The head holds it only
/// when the head is the whole document, so for anything larger the byte is
/// found by seeking to the end, never by reading up to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingDocument {
    /// The document's first bytes: all of them when `whole`, otherwise
    /// exactly [`ExistingDocument::HEAD_LIMIT`] of them. Never empty when
    /// read by [`ExistingDocument::read`], because an empty destination holds
    /// no document.
    pub head: Vec<u8>,
    /// Whether `head` is the entire document.
    ///
    /// A format needs this to tell "the record ends where the document ends"
    /// from "the record was cut off by the cap". The two look the same in the
    /// bytes and mean opposite things.
    pub whole: bool,
    /// The document's final byte.
    ///
    /// A plain byte rather than an "ends with a line break" flag, because
    /// what ends a record is the format's business, and a storage knows
    /// nothing about formats. There is always one, since an empty destination
    /// holds no document. [`super::FeedExporter`] reads it to start a
    /// line-framed format's first new record on a line of its own.
    pub last_byte: u8,
}

impl ExistingDocument {
    /// The most bytes kept from the start of an existing document: 64 KiB.
    ///
    /// Large enough for a CSV header naming thousands of columns, and small
    /// enough that reading it on every open costs nothing worth measuring.
    pub const HEAD_LIMIT: usize = 64 * 1024;

    /// Reads the end and the start of a document from `reader`: its last
    /// byte, found by seeking, then no more than
    /// [`ExistingDocument::HEAD_LIMIT`] bytes of its start and one more.
    ///
    /// The one extra byte is how `whole` is decided: if it arrives, the
    /// document runs on past the cap. It is then dropped, so `head` is never
    /// longer than the cap.
    ///
    /// The end is read first and the reader sent back to the start, so the
    /// reader is left where reading the head stopped. A reader left further
    /// on therefore still means the head was over-read, which is what the
    /// storage tests check.
    ///
    /// Returns `None` for an empty reader, which holds no document.
    ///
    /// `R: AsyncRead + AsyncSeek + Unpin + ?Sized` accepts any asynchronous
    /// reader that can also jump to a position, including a `dyn` one.
    /// `?Sized` lifts the usual rule that a type's size must be known, which
    /// is fine because the reader is only reached through a reference;
    /// `Unpin` is what tokio's read and seek helpers need in order to call it
    /// through that reference. A store that cannot seek, such as an object
    /// store answering byte-range requests, can build the value itself, since
    /// the fields are public.
    ///
    /// # Errors
    ///
    /// Whatever seeking or reading fails with.
    pub async fn read<R>(reader: &mut R) -> Result<Option<Self>>
    where
        R: AsyncRead + AsyncSeek + Unpin + ?Sized,
    {
        // `SeekFrom::End(0)` moves to the end and reports where that is,
        // which is the length. Asked first because an empty document has no
        // last byte to seek to; `checked_sub` is `None` exactly then.
        let length = reader.seek(SeekFrom::End(0)).await?;
        let Some(last_at) = length.checked_sub(1) else {
            return Ok(None);
        };
        reader.seek(SeekFrom::Start(last_at)).await?;
        // `read_exact` fills the one-byte array or fails; it never returns
        // having read less than it was given room for.
        let mut last = [0_u8; 1];
        reader.read_exact(&mut last).await?;
        reader.seek(SeekFrom::Start(0)).await?;

        // `take` wraps the reader so that it reports the end of input after
        // `limit` bytes. That is what bounds the read: `read_to_end` stops
        // there however large the file is, rather than reading all of it and
        // cutting afterwards. `try_from` rather than `as`, because an `as`
        // cast between integer widths is unchecked; the fallback cannot
        // happen for a constant this small.
        let limit = u64::try_from(Self::HEAD_LIMIT + 1).unwrap_or(u64::MAX);
        let mut head = Vec::new();
        AsyncReadExt::take(reader, limit)
            .read_to_end(&mut head)
            .await?;
        // Empty after all: the document was emptied between the two reads.
        if head.is_empty() {
            return Ok(None);
        }
        let whole = head.len() <= Self::HEAD_LIMIT;
        head.truncate(Self::HEAD_LIMIT);
        // `let [byte] = array;` takes the one element out of a one-element
        // array. The pattern cannot fail, because an array's length is part of
        // its type.
        let [last_byte] = last;
        Ok(Some(Self {
            head,
            whole,
            last_byte,
        }))
    }
}

/// A place an exporter can write bytes to.
///
/// Implement this to add a destination. You get no knowledge of items and no
/// say in their encoding, which is what lets every existing format work over
/// a new storage with no change to either.
#[async_trait]
pub trait Storage: Send + Sync {
    /// Name used in logs and in the exporter's own name.
    fn name(&self) -> &str;

    /// Opens the destination.
    ///
    /// Called once, before the first request is fetched. Failing here aborts
    /// the crawl before anything is downloaded, which is the point: a crawl
    /// whose output file cannot be created should not spend a site's
    /// bandwidth first.
    ///
    /// A destination that is added to rather than replaced reports what it
    /// already holds in [`Opened::existing`], read with
    /// [`ExistingDocument::read`] so the cap is the same for every storage.
    ///
    /// Every storage says whether what it opened is a stream, in
    /// [`Opened::stream`], which decides whether each item is flushed as it is
    /// written.
    async fn open(&self) -> Result<Opened>;
}

/// The process's standard output.
///
/// The default destination for `gns crawl start`, so that the command composes:
/// items on standard output, logs and the report on standard error.
///
/// A write that fails because the reader went away (`gns crawl start | head`)
/// is remembered for the process, and [`StdoutStorage::closed`] reports it,
/// so a command line can end the way a Unix tool killed by a closed pipe
/// does (141) rather than as a failed crawl. The feed itself still fails as
/// any feed whose output is gone does: the items after it were not written.
#[derive(Debug, Default, Clone, Copy)]
pub struct StdoutStorage;

/// Whether a write through [`StdoutStorage`] failed because the reader of
/// standard output went away. Process-wide, as standard output is.
static STDOUT_CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl StdoutStorage {
    /// Creates the storage.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Whether a write to standard output through this storage has failed,
    /// in this process, because its reader went away.
    #[must_use]
    pub fn closed() -> bool {
        STDOUT_CLOSED.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Standard output, remembering a broken pipe in [`STDOUT_CLOSED`].
struct NotedStdout(tokio::io::Stdout);

impl NotedStdout {
    fn noted<T>(result: io::Result<T>) -> io::Result<T> {
        if let Err(err) = &result
            && err.kind() == io::ErrorKind::BrokenPipe
        {
            STDOUT_CLOSED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        result
    }
}

impl AsyncWrite for NotedStdout {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf).map(Self::noted)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx).map(Self::noted)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx).map(Self::noted)
    }
}

/// Standard output shows each byte as it is written; there is nothing to
/// withhold.
impl ByteSink for NotedStdout {}

#[async_trait]
impl Storage for StdoutStorage {
    fn name(&self) -> &str {
        "stdout"
    }

    async fn open(&self) -> Result<Opened> {
        Ok(Opened {
            sink: Box::new(NotedStdout(tokio::io::stdout())),
            // A stream has no existing document to be added to: whatever was
            // printed before belongs to whoever printed it.
            existing: None,
            // Flushed per item, so a person watching the terminal sees each
            // item as it is scraped rather than in blocks of eight kilobytes.
            stream: true,
        })
    }
}

/// A file on the local disk.
///
/// The two constructors are the whole of the difference that `gns crawl start --db`
/// depends on: a resumed crawl must keep the items the interrupted run
/// already wrote, so it appends, while an ordinary run starts a fresh file.
///
/// # A path that is not a regular file
///
/// `/dev/stdout`, `/dev/null`, a FIFO made with `mkfifo` and a terminal are
/// paths, and scripts pass them where a file is expected, but they are
/// streams. A stream cannot be emptied (`set_len` fails with `EINVAL`), and
/// has no start to read and no end to seek to (seeking fails with `ESPIPE`,
/// and reading a pipe's head waits for data that may never come). Both
/// constructors used to try, so `gns crawl start --output /dev/stdout | jq` failed
/// on its first item, and with `--db` failed to open.
///
/// Such a destination is written as a stream whichever constructor made the
/// storage: nothing is emptied, nothing is read, [`Opened::existing`] is
/// `None`, so CSV writes its header and XML its prologue, and every item is
/// flushed as it is written ([`Opened::stream`]), all as on standard
/// output. It is opened for writing only, even to append. A FIFO or pipe that
/// this process also held open for reading would count it as a reader, so
/// once the real reader left (`| head -1`), writes would fill the pipe's
/// buffer and then wait for ever instead of failing with a broken pipe.
///
/// What the destination is comes from the opened handle's metadata, since the
/// handle is what is written to. The path is looked at first only because
/// whether to ask for read access has to be decided before opening; when the
/// handle then disagrees with the path, which takes the path being replaced
/// in between, the open is refused and nothing is written.
pub struct FileStorage {
    /// Where the file lives. `PathBuf` is the owned form of `Path`, the way
    /// `String` is the owned form of `str`.
    path: PathBuf,
    /// `true` to keep existing contents and add to the end; `false` to
    /// truncate at open.
    append: bool,
}

impl FileStorage {
    /// Creates the file, or empties it if it exists.
    ///
    /// The file is created at open, which proves it can be written before a
    /// page is fetched. An existing file is emptied only when the new document
    /// begins: just before its first byte is written, or at close for a crawl
    /// that ran and produced nothing, so that crawl still leaves an empty file
    /// rather than the previous run's contents.
    ///
    /// It used to be emptied at open. A crawl that then failed to start,
    /// because an exporter opened after this one could not open, say, had
    /// already destroyed the previous run's file without fetching a page. Such
    /// a crawl now abandons its sinks ([`ByteSink::abandon`]), and a file
    /// nothing was written to is left exactly as it was.
    ///
    /// `impl Into<PathBuf>` accepts anything convertible to a path (`&str`,
    /// `String`, `&Path`, `PathBuf`), so callers do not have to convert.
    #[must_use]
    pub fn truncate(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            append: false,
        }
    }

    /// Creates the file if needed and adds to the end of it otherwise.
    ///
    /// Pair this with a persistent scheduler: a resumed crawl that truncated
    /// would destroy exactly the work the persistent queue exists to save.
    ///
    /// A regular file must be readable as well as writable, because its start
    /// is read at open: a CSV format needs the header it is appending under.
    /// A path naming a pipe, a FIFO, a terminal or a device is only written
    /// to; see "A path that is not a regular file" above.
    #[must_use]
    pub fn append(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            append: true,
        }
    }
}

#[async_trait]
impl Storage for FileStorage {
    fn name(&self) -> &str {
        "file"
    }

    async fn open(&self) -> Result<Opened> {
        // `?` converts a `std::io::Error` into the crate's `Error` through
        // its `From` impl and returns early.
        //
        // `truncate(false)` in both modes: a file to be replaced is emptied
        // later, by its sink, once the new document begins. See
        // `FileStorage::truncate`.
        //
        // An appended regular file is opened for reading too, because the
        // format has to see what is already there. Reading and seeking move
        // the handle's position, which is harmless: in append mode the
        // operating system puts every write at the end of the file, wherever
        // the position is. Anything else is opened for writing only; see "A
        // path that is not a regular file" on `FileStorage`.
        let read = self.append && names_a_regular_file(&self.path).await;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .read(read)
            .write(true)
            .append(self.append)
            .truncate(false)
            .open(&self.path)
            .await?;
        // The handle's own metadata, not the path's: this is the very thing
        // that will be written to, whatever the path names by now.
        let regular = file.metadata().await?.is_file();
        if self.append && read != regular {
            let now = if regular {
                "is now a regular file"
            } else {
                "is no longer a regular file"
            };
            return Err(crate::Error::other(format!(
                "the output changed while it was being opened: it {now}, so whether it already \
                 holds a document cannot be told; nothing was written to it"
            )));
        }
        if !regular {
            // A stream: nothing to empty, no start to read, no end to seek
            // to, and nothing already there that a format should adapt to.
            // Someone is reading it as it is written, so it is flushed per
            // item.
            return Ok(Opened {
                sink: Box::new(FileSink::new(file, None)),
                existing: None,
                stream: true,
            });
        }
        if !self.append {
            // A file to be replaced reports no existing document: whatever it
            // holds is about to go, so no format should adapt to it.
            //
            // `try_clone` gives a second handle on the same open file, and the
            // emptying future owns it. A future borrowing the sink's own
            // handle could not be stored inside the sink beside that handle.
            let handle = file.try_clone().await?;
            let emptying: Emptying = Box::pin(async move { handle.set_len(0).await });
            return Ok(Opened {
                sink: Box::new(FileSink::new(file, Some(emptying))),
                existing: None,
                stream: false,
            });
        }
        // The start of an appended file is read through the same handle its
        // rows will be written through, so it describes the very file being
        // added to rather than whatever the path named a moment earlier.
        let existing = ExistingDocument::read(&mut file).await?;
        Ok(Opened {
            sink: Box::new(FileSink::new(file, None)),
            existing,
            stream: false,
        })
    }
}

/// Whether `path` names a regular file, or nothing yet, which opening it with
/// `create` makes a regular file.
///
/// Only a guess taken before opening, because whether to ask for read access
/// has to be decided then. [`FileStorage::open`] checks it against the opened
/// handle and refuses when the two disagree. A path that cannot be looked at
/// is guessed regular, so that opening it reports why, in its own words.
async fn names_a_regular_file(path: &std::path::Path) -> bool {
    regular_or_absent(tokio::fs::metadata(path).await)
}

/// [`names_a_regular_file`], asked without waiting, for a check made before
/// anything is opened: `Feed::appending` asks it of a format that cannot be
/// added to, so that its answer is the one this storage will act on.
pub(crate) fn names_a_regular_file_now(path: &std::path::Path) -> bool {
    regular_or_absent(std::fs::metadata(path))
}

/// The one rule both of the above apply to what looking at a path found.
///
/// `map_or` gives the fallback for an error and asks the closure for a
/// success. `metadata` follows symbolic links, as opening does.
fn regular_or_absent(metadata: std::io::Result<std::fs::Metadata>) -> bool {
    metadata.map_or(true, |metadata| metadata.is_file())
}

/// The deferred emptying of a file: `set_len(0)` on a second handle, not yet
/// started.
///
/// `Pin<Box<dyn Future ...>>` is a future of some type, kept on the heap and
/// pinned there, which is what polling it by hand requires. A Rust future
/// does nothing until it is polled, so holding one empties nothing until the
/// sink decides to poll it.
type Emptying = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

/// The sink behind a file feed: a buffered file that, when it is to replace
/// the file's contents, empties the file only once the new document begins.
///
/// # When the file is emptied
///
/// * Before the first byte written to the sink, so no byte of the new
///   document can ever sit beside a byte of the old one.
/// * At shutdown, if nothing was written and the sink was not abandoned: a
///   crawl that ran and produced no items leaves an empty file.
/// * Never, if nothing was written and the sink was abandoned: the crawl
///   never started, or its document is incomplete without a byte in it, so the
///   previous run's file stays as it was, as an object keeps its old contents
///   when an upload aborts.
///
/// Once anything has been written, `abandon` changes nothing: the bytes have
/// been reaching the disk as they were flushed, so withholding the rest would
/// only lose items that were already accepted.
struct FileSink {
    /// The file, behind a buffer. `BufWriter` collects small writes into one
    /// larger system call; without it every item would be its own `write(2)`.
    /// The cost is that data sits in memory until it is flushed, which is why
    /// `close` must run and why a failed close is a failed crawl.
    writer: BufWriter<tokio::fs::File>,
    /// Emptying still to do, or `None` once done, and always when appending.
    emptying: Option<Emptying>,
    /// Why emptying the file failed, once it has. Every later write refuses
    /// with it, because writing over old contents that were never removed
    /// would leave the new document followed by the tail of the old one.
    failed: Option<String>,
    /// Set by `abandon`.
    abandoned: bool,
}

impl FileSink {
    /// Wraps an open file, with the emptying to do first, if any.
    fn new(file: tokio::fs::File, emptying: Option<Emptying>) -> Self {
        Self {
            writer: BufWriter::new(file),
            emptying,
            failed: None,
            abandoned: false,
        }
    }

    /// Finishes emptying the file, if that is still to do.
    ///
    /// `ready!` returns `Poll::Pending` from this function while the future
    /// is still running, and otherwise evaluates to its result.
    fn poll_emptied(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(reason) = &self.failed {
            return Poll::Ready(Err(io::Error::other(reason.clone())));
        }
        let Some(emptying) = self.emptying.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        let outcome = ready!(emptying.as_mut().poll(cx));
        self.emptying = None;
        if let Err(err) = &outcome {
            self.failed = Some(format!(
                "emptying the file before writing to it failed: {}",
                shown(err)
            ));
        }
        Poll::Ready(outcome)
    }
}

impl AsyncWrite for FileSink {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        // `get_mut` is allowed because every field is `Unpin`: the buffered
        // file, and a future that is already pinned inside its box.
        let this = self.get_mut();
        ready!(this.poll_emptied(cx))?;
        Pin::new(&mut this.writer).poll_write(cx, buf)
    }

    /// Flushes without emptying the file. A flush is not a write, and the
    /// exporter flushes on its way to shutting down an abandoned sink too.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Some(reason) = &this.failed {
            return Poll::Ready(Err(io::Error::other(reason.clone())));
        }
        Pin::new(&mut this.writer).poll_flush(cx)
    }

    /// Empties a file nothing was written to, unless the sink was abandoned,
    /// then shuts the file down.
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.abandoned {
            // Dropping the future unpolled means the file is never emptied.
            this.emptying = None;
        }
        ready!(this.poll_emptied(cx))?;
        Pin::new(&mut this.writer).poll_shutdown(cx)
    }
}

impl ByteSink for FileSink {
    /// Leaves a file that nothing has been written to as it was; see
    /// [`FileSink`].
    fn abandon(&mut self) {
        self.abandoned = true;
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt as _;

    use super::*;

    /// Writes `text` through a storage, closes the sink, and returns what the
    /// storage said the destination already held.
    async fn write_through(storage: &dyn Storage, text: &str) -> Result<Option<ExistingDocument>> {
        let mut opened = storage.open().await?;
        opened.sink.write_all(text.as_bytes()).await?;
        opened.sink.flush().await?;
        opened.sink.shutdown().await?;
        Ok(opened.existing)
    }

    /// Proves `truncate` empties the file and `append` does not.
    ///
    /// This is the behaviour `gns crawl start --db … --output FILE` rests on: a
    /// resumed crawl that truncated would destroy the items the interrupted
    /// run wrote, which is the one thing the persistent queue exists to
    /// prevent.
    #[tokio::test]
    async fn append_keeps_what_truncate_would_destroy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.txt");

        write_through(&FileStorage::truncate(&path), "one\n").await?;
        write_through(&FileStorage::append(&path), "two\n").await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "one\ntwo\n",
            "appending must keep the earlier run's lines"
        );

        write_through(&FileStorage::truncate(&path), "three\n").await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "three\n",
            "truncating must not keep them"
        );
        Ok(())
    }

    /// Proves an existing document is reported only for a file with content
    /// being appended to, and that what is reported is that content, which
    /// is what lets CSV read the header it is appending under.
    #[tokio::test]
    async fn existing_is_reported_only_for_an_append_onto_content() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.txt");

        assert_eq!(
            write_through(&FileStorage::append(&path), "one\n").await?,
            None,
            "a file that did not exist holds no document"
        );
        assert_eq!(
            write_through(&FileStorage::append(&path), "two\n").await?,
            Some(ExistingDocument {
                head: b"one\n".to_vec(),
                whole: true,
                last_byte: b'\n',
            }),
            "a non-empty file being appended to does, and it is what the file held"
        );
        assert_eq!(
            write_through(&FileStorage::truncate(&path), "three\n").await?,
            None,
            "a truncated file is empty however much it held before"
        );
        assert!(
            StdoutStorage::new().open().await?.existing.is_none(),
            "a stream has no document to resume"
        );
        Ok(())
    }

    /// Proves the start of an existing file is read up to the cap and no
    /// further, however large the file and however long its first line.
    ///
    /// A multi-gigabyte file with no line break in it must not be read whole
    /// just to learn that it has no CSV header. The file here is sixteen
    /// times the cap and has no line break at all. Where the handle stands
    /// after the read is what proves the bound: reading everything and
    /// cutting it down afterwards would leave the same `head`, with the
    /// handle at the end of the file.
    #[tokio::test]
    async fn the_existing_document_is_read_only_up_to_the_cap() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.csv");
        let size = ExistingDocument::HEAD_LIMIT * 16;
        std::fs::write(&path, vec![b'a'; size])?;

        let mut file = tokio::fs::File::open(&path).await?;
        let Some(existing) = ExistingDocument::read(&mut file).await? else {
            panic!("a non-empty file holds a document");
        };
        let consumed = file.stream_position().await?;
        assert!(
            consumed <= u64::try_from(ExistingDocument::HEAD_LIMIT + 1).unwrap_or(u64::MAX),
            "the read must stop at the cap, but {consumed} of {size} bytes were read"
        );
        assert_eq!(
            (existing.head.len(), existing.whole),
            (ExistingDocument::HEAD_LIMIT, false),
            "the head is the cap's worth of bytes, marked as not the whole document"
        );

        let Some(opened) = FileStorage::append(&path).open().await?.existing else {
            panic!("the file storage must report the existing document");
        };
        assert_eq!(
            (opened.head.len(), opened.whole),
            (ExistingDocument::HEAD_LIMIT, false),
            "the file storage reads through the same cap"
        );
        Ok(())
    }

    /// Proves the last byte of an existing document is its real last byte
    /// even when the document is larger than the head, and that finding it
    /// reads nothing but that byte.
    ///
    /// A file that ends partway through a line needs a line feed before the
    /// next record, and only its very last byte says so. Taking the head's
    /// last byte instead would answer for a byte in the middle of the file.
    #[tokio::test]
    async fn the_last_byte_is_the_documents_own_however_large() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        let mut bytes = vec![b'\n'; ExistingDocument::HEAD_LIMIT * 4];
        bytes.push(b'}');
        std::fs::write(&path, &bytes)?;

        let Some(existing) = FileStorage::append(&path).open().await?.existing else {
            panic!("a non-empty file being appended to holds a document");
        };
        assert_eq!(
            (existing.last_byte, existing.whole),
            (b'}', false),
            "the last byte must be the file's, not the last byte of the head, which is a line feed"
        );
        Ok(())
    }

    /// Proves a file to be replaced is emptied only once its new document
    /// begins, and never by a sink abandoned before a byte was written.
    ///
    /// The file used to be emptied at open. A crawl whose later exporter then
    /// failed to open had destroyed the previous run's file without fetching
    /// a page. A crawl that ran and wrote nothing must still leave the file
    /// empty, and one that wrote must leave only what it wrote.
    #[tokio::test]
    async fn a_replaced_file_is_emptied_when_its_document_begins_and_not_before() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");

        std::fs::write(&path, "yesterday\n")?;
        let mut opened = FileStorage::truncate(&path).open().await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "yesterday\n",
            "opening must not empty the file: something opened later can still stop the crawl"
        );
        opened.sink.abandon();
        opened.sink.flush().await?;
        opened.sink.shutdown().await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "yesterday\n",
            "a sink abandoned before a byte was written must leave the file as it was"
        );

        let mut opened = FileStorage::truncate(&path).open().await?;
        opened.sink.flush().await?;
        opened.sink.shutdown().await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "",
            "a sink closed without a byte and not abandoned is a crawl that ran and found \
             nothing, which must leave the file empty"
        );

        std::fs::write(&path, "a much longer line from yesterday\n")?;
        write_through(&FileStorage::truncate(&path), "today\n").await?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "today\n",
            "a written document must replace the old one entirely, with no tail of it left"
        );
        Ok(())
    }

    /// Makes a FIFO at `path` with the `mkfifo` command, which every Unix
    /// has; the standard library has no call for it.
    #[cfg(unix)]
    fn mkfifo(path: &std::path::Path) -> Result<()> {
        let status = std::process::Command::new("mkfifo").arg(path).status()?;
        if !status.success() {
            return Err(crate::Error::other("mkfifo could not make a FIFO"));
        }
        Ok(())
    }

    /// Proves a path naming a stream rather than a regular file is written as
    /// a stream in both modes: nothing emptied, nothing read, no existing
    /// document reported, and every byte delivered.
    ///
    /// `--output /dev/stdout` and `--output /dev/null` are paths. Emptying
    /// them failed with `EINVAL` on the first write, so a crawl without
    /// `--db` lost its items and exited non-zero. With `--db`, opening them to
    /// append read the head of a pipe, which waits for ever, and once the end
    /// was found by seeking, failed with `ESPIPE`.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_path_that_is_not_a_regular_file_is_written_as_a_stream() -> Result<()> {
        for storage in [
            FileStorage::truncate("/dev/null"),
            FileStorage::append("/dev/null"),
        ] {
            assert_eq!(
                write_through(&storage, "one\n").await?,
                None,
                "a device holds no document, and writing to it must not try to empty it"
            );
        }

        let dir = tempfile::tempdir()?;
        for append in [false, true] {
            let fifo = dir.path().join(format!("fifo-{append}"));
            mkfifo(&fifo)?;
            let reading = fifo.clone();
            // Reads until every writer has closed the FIFO.
            let reader = std::thread::spawn(move || std::fs::read(reading));
            let storage = if append {
                FileStorage::append(&fifo)
            } else {
                FileStorage::truncate(&fifo)
            };
            let existing =
                crate::wait::within("a write to a FIFO", write_through(&storage, "one\n"))
                    .await??;
            let Ok(received) = reader.join() else {
                panic!("the FIFO's reader panicked");
            };
            assert_eq!(
                (existing, received?),
                (None, b"one\n".to_vec()),
                "a FIFO (append: {append}) holds no document and must receive every byte"
            );
        }
        Ok(())
    }

    /// Proves a FIFO being appended to is opened for writing only, so a
    /// write after its reader has gone fails instead of being taken in.
    ///
    /// A handle opened for reading as well is itself a reader. `gns crawl start
    /// --db … --output FIFO` read by `head -1` would then never see the
    /// reader leave: writes fill the pipe's buffer, then wait for ever. What
    /// is written here, a byte at a time, stays far below that buffer, so
    /// such a handle takes it all and the test fails rather than hangs.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_appended_fifo_is_not_held_open_for_reading() -> Result<()> {
        use std::io::Read as _;

        let dir = tempfile::tempdir()?;
        let fifo = dir.path().join("fifo");
        mkfifo(&fifo)?;
        let reading = fifo.clone();
        // Reads the first line's four bytes and goes, as `head -1` does.
        let reader = std::thread::spawn(move || {
            let mut line = [0_u8; 4];
            std::fs::File::open(reading)?.read_exact(&mut line)
        });
        let mut opened =
            crate::wait::within("a FIFO to open", FileStorage::append(&fifo).open()).await??;
        opened.sink.write_all(b"one\n").await?;
        opened.sink.flush().await?;
        let Ok(read) = reader.join() else {
            panic!("the FIFO's reader panicked");
        };
        read?;

        // One write taken in proves nothing. Tests in this binary run in
        // parallel and some start `mkfifo` as a process, and a process
        // being started holds a copy of every open descriptor, the reader's
        // included, until it runs the new program. Under load that can last
        // past the reader thread's close, and a write in that window is taken
        // in. A handle that is itself a reader takes every write for as long
        // as it stays open, so only that fails the test.
        let mut taken_in = 0_usize;
        let refused = crate::wait::until("a write to the FIFO to be refused", async || {
            let write = async {
                opened.sink.write_all(b"x").await?;
                opened.sink.flush().await
            };
            if write.await.is_err() {
                return Some(());
            }
            taken_in += 1;
            None
        })
        .await;
        if let Err(gave_up) = refused {
            panic!(
                "with its only reader gone, a write to the FIFO must fail with a broken pipe; \
                 {taken_in} one-byte writes were taken in, and then the test {gave_up}, so the \
                 storage holds the FIFO open for reading itself"
            );
        }
        Ok(())
    }

    /// Proves standard output and a device named by a path are reported as
    /// streams, and a regular file as not one in either mode. Get this
    /// backwards and either `gns crawl start | jq` stalls until the crawl ends, or
    /// every item costs a system call.
    ///
    /// Asked of what `open` returns, because only an opened path can say
    /// which it is. It used to be asked of the storage before opening, where a
    /// file storage could only say no, so `--output /dev/stdout` was buffered
    /// like a file. What reaches a reader is proved in `feed.rs`.
    #[tokio::test]
    async fn only_a_stream_is_flushed_per_item() -> Result<()> {
        assert!(
            StdoutStorage::new().open().await?.stream,
            "standard output is a stream"
        );
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("items.jsonl");
        for storage in [FileStorage::truncate(&path), FileStorage::append(&path)] {
            assert!(
                !storage.open().await?.stream,
                "a regular file must not be flushed per item"
            );
        }
        #[cfg(unix)]
        for storage in [
            FileStorage::truncate("/dev/null"),
            FileStorage::append("/dev/null"),
        ] {
            assert!(
                storage.open().await?.stream,
                "a device named by a path is a stream, and must be flushed per item"
            );
        }
        Ok(())
    }
}
