//! Google Cloud Storage: a whole feed uploaded as one object.
//!
//! # The problem this solves
//!
//! A crawl that runs on a machine torn down afterwards — a batch job, a
//! container, a spot instance — loses a local file with the machine. Writing
//! the feed to a bucket leaves it somewhere durable, where whatever consumes
//! it can find it.
//!
//! # A bucket is not a disk, and the differences decide the design
//!
//! **An upload is not an append.** An object appears only when its upload is
//! committed, and it appears whole. So this storage starts a *multipart
//! upload* when the crawl opens, sends the feed in parts of
//! [`PART_SIZE`] bytes as items accumulate, and commits it when the crawl
//! closes. Until then nobody reading the bucket sees anything, and an object
//! already at that name keeps its old contents. Starting the upload at open
//! rather than at the first full part is deliberate: it proves the
//! credentials, the bucket and the permission to write before a single page
//! is fetched, rather than after the whole site has been crawled.
//!
//! A feed smaller than one part — including an empty one — never uses the
//! multipart upload: at close it is abandoned and the bytes go up in one
//! request, which is cheaper and is also how a crawl with no items leaves an
//! empty object, as it would leave an empty file.
//!
//! **Nothing incomplete is committed.** Whatever reads a bucket takes an
//! object's appearance to mean the document is finished; a notification that
//! fires when an object is finalised has no way to say "except it is not". So
//! when a part fails to upload, or the format's trailer cannot be written,
//! the upload is *aborted* instead of committed, and the close reports it.
//! This is the one place the storage behaves differently from a file, which
//! keeps whatever reached the disk: a file's bytes were visible all along, so
//! withholding them helps nobody. See `ByteSink::abandon` in `storage.rs`.
//!
//! **A crawl that never closes leaves no object.** If the process is killed
//! outright, nothing commits the upload, so the object does not appear and
//! the parts already sent stay in the bucket as an incomplete upload, billed
//! as storage, until something removes them. Give the bucket a lifecycle rule
//! that deletes incomplete multipart uploads after a day or so.
//!
//! **There is no append.** `?append=true` on a `gs:` URI, and a `gs:` feed
//! on a crawl with a persistent scheduler, are refused: a resumed crawl would replace the object an
//! earlier run uploaded, destroying exactly the work a persistent queue exists
//! to keep. Give each run its own object name instead.
//!
//! # Credentials
//!
//! Located by name, never written down (`creds.rs`):
//! `GOOGLE_APPLICATION_CREDENTIALS` naming a credentials file wins, and
//! without it the client uses application default credentials — the file
//! `gcloud auth application-default login` leaves in the home directory, or
//! the metadata server on a Google-managed instance. Only the Google client
//! opens the file; this module sees a path.
//!
//! # Rust notes for newcomers
//!
//! * `AsyncWrite` is implemented by hand below, as `poll_*` methods. A `poll`
//!   method is asked "can you make progress now?" and answers
//!   `Poll::Ready(result)` or `Poll::Pending`; when it answers `Pending` it
//!   has arranged, through the `Context`, to be asked again once progress is
//!   possible. `async fn` generates exactly this machinery for you, but a
//!   trait of `poll` methods has to be written out.
//! * `std::task::ready!(expr)` returns `Poll::Pending` from the enclosing
//!   function if `expr` is pending, and otherwise evaluates to the ready value.
//! * `tokio::spawn` runs an upload as a task of its own, so it keeps making
//!   progress while the crawl waits for its next item. Without that a part
//!   would only move when the next item was written, which on a slow crawl
//!   could be hours later — long after the request had timed out.
//!
//! # Read next
//!
//! `storage.rs` for the trait this implements, `feed.rs` for the exporter that
//! drives it, and `docs/crawler/feed-exports.rst` for the operator's view.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use async_trait::async_trait;
use object_store::gcp::GoogleCloudStorageBuilder;
use object_store::path::Path;
use object_store::{MultipartUpload, ObjectStore, PutMultipartOptions, PutOptions, PutPayload};
use tokio::io::AsyncWrite;
use tokio::task::JoinHandle;
use tracing::{info, warn};

use super::creds::{GOOGLE_APPLICATION_CREDENTIALS, GcsCredentials};
use super::storage::{ByteSink, Opened, Storage};
use crate::error::{Error, Result};
use crate::shown::shown;

/// How many bytes are gathered before they are sent as one part.
///
/// Above the five mebibytes the multipart protocol requires of every part but
/// the last, and small enough that holding one part in memory, plus one in
/// flight, is no burden on a crawler.
pub const PART_SIZE: usize = 8 * 1024 * 1024;

/// A feed written to one object in a Google Cloud Storage bucket.
///
/// Pair it with any format through `FeedExporter::new`; a `gs://` URI in the
/// `feeds` setting builds exactly that.
pub struct GcsStorage {
    /// `gs://bucket/key`, for messages and logs.
    target: String,
    /// The object's name within the store.
    location: Path,
    /// Where the object store comes from.
    backend: Backend,
    /// Bytes per part; [`PART_SIZE`] outside tests.
    part_size: usize,
}

/// Where a [`GcsStorage`] gets its object store.
enum Backend {
    /// Google Cloud Storage, connected at open. `None` reads the credentials
    /// from the environment then; `Some` was chosen in code.
    Google {
        /// The bucket to connect to.
        bucket: String,
        /// Credentials chosen in code, or `None` for the environment.
        credentials: Option<GcsCredentials>,
    },
    /// A store supplied in code: another cloud, or an in-memory store in a
    /// test.
    Store(Arc<dyn ObjectStore>),
}

impl GcsStorage {
    /// Writes to `key` in `bucket`, with credentials from the environment.
    ///
    /// Nothing is contacted here; the bucket is reached when the crawl opens.
    ///
    /// # Errors
    ///
    /// A bucket name Google Cloud Storage does not allow, by the rule a `gs:`
    /// URI is held to, or an object name the store would refuse, such as one
    /// with an empty or `..` segment. Neither refusal repeats the name.
    pub fn new(bucket: &str, key: &str) -> Result<Self> {
        // The same check a `gs:` URI gets. Without it a bucket named in code
        // skipped the URI parser's refusals, and a name carrying a token went
        // into `target`, which open's messages and the logs repeat.
        super::uri::check_bucket(bucket)?;
        Ok(Self {
            target: format!("gs://{bucket}/{key}"),
            location: location(key)?,
            backend: Backend::Google {
                bucket: bucket.to_owned(),
                credentials: None,
            },
            part_size: PART_SIZE,
        })
    }

    /// Uses these credentials instead of reading the environment at open.
    ///
    /// For a program that locates its credentials some other way. It changes
    /// nothing for a storage built with [`GcsStorage::with_store`], whose
    /// store brought its own.
    #[must_use]
    pub fn with_credentials(mut self, chosen: GcsCredentials) -> Self {
        if let Backend::Google { credentials, .. } = &mut self.backend {
            *credentials = Some(chosen);
        }
        self
    }

    /// Writes to `key` in an object store supplied in code.
    ///
    /// The same upload, commit and abort rules, over any `object_store`
    /// backend. The tests use an in-memory store, which is what lets them
    /// prove those rules without a bucket.
    ///
    /// # Errors
    ///
    /// An object name the store would refuse.
    pub fn with_store(store: Arc<dyn ObjectStore>, key: &str) -> Result<Self> {
        Ok(Self {
            target: format!("{store}/{key}"),
            location: location(key)?,
            backend: Backend::Store(store),
            part_size: PART_SIZE,
        })
    }

    /// Sends parts of `bytes` instead of [`PART_SIZE`], so a test can cross a
    /// part boundary with a few items. Real stores refuse parts this small.
    #[cfg(test)]
    fn with_part_size(mut self, bytes: usize) -> Self {
        self.part_size = bytes.max(1);
        self
    }

    /// Builds the Google client for `bucket` with the chosen credentials.
    ///
    /// Only the path of a credentials file is handed over, as an
    /// application-credentials file, which the client reads whether it holds
    /// a service account key or a `gcloud` user login. With no file the client
    /// looks for application default credentials itself. Nothing here reads
    /// other `GOOGLE_*` variables: one documented name is easier to audit than
    /// a family of them.
    fn connect(&self, bucket: &str, credentials: &GcsCredentials) -> Result<Arc<dyn ObjectStore>> {
        let mut builder = GoogleCloudStorageBuilder::new().with_bucket_name(bucket);
        // In a test build, a client that resolves loopback names only.
        #[cfg(feature = "hermetic")]
        {
            builder = builder.with_http_connector(crate::hermetic::GcsConnector);
        }
        if let GcsCredentials::ServiceAccountFile(path) = credentials {
            let Some(path) = path.to_str() else {
                return Err(Error::Config(format!(
                    "{GOOGLE_APPLICATION_CREDENTIALS} names a path that is not valid UTF-8, which \
                     the Google client cannot open"
                )));
            };
            builder = builder.with_application_credentials(path);
        }
        let store = builder.build().map_err(|err| {
            Error::Config(format!(
                "could not set up Google Cloud Storage for {} using {}: {}",
                self.target,
                credentials.describe(),
                setup_failure(&err)
            ))
        })?;
        Ok(Arc::new(store))
    }
}

/// Why the Google client could not be set up, in words that are not its own.
///
/// # Why the client's message is not repeated
///
/// The client's error for a credentials file it cannot decode is `serde_json`'s
/// message, and serde quotes the value it did not expect: a private key pasted
/// into the file as a JSON string came back, key and all, in an error the
/// command line prints. So the reason is rebuilt from the error's causes by
/// kind. A file that cannot be read gives the I/O error kind, a file that is
/// not the JSON the client wants gives `serde_json`'s category and position, and
/// anything else a fixed phrase. None of those can carry the file's contents.
fn setup_failure(err: &(dyn std::error::Error + 'static)) -> String {
    let mut cause = Some(err);
    while let Some(current) = cause {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            let kind = io.kind();
            return format!("the credentials file could not be read ({kind})");
        }
        if let Some(json) = current.downcast_ref::<serde_json::Error>() {
            let category = match json.classify() {
                serde_json::error::Category::Io => "it could not be read",
                serde_json::error::Category::Syntax => "it is not valid JSON",
                serde_json::error::Category::Data => {
                    "its JSON is not a credentials file the client accepts"
                }
                serde_json::error::Category::Eof => "it ends before its JSON does",
            };
            let (line, column) = (json.line(), json.column());
            return format!(
                "the credentials file was refused: {category} (line {line}, column {column})"
            );
        }
        cause = current.source();
    }
    "the Google client refused its settings or credentials".to_owned()
}

/// Parses an object name the way the store will.
///
/// # A refusal does not repeat the name
///
/// The name is the destination, and a refusal of a destination never quotes
/// it, for the reason `uri.rs` gives: deciding which rejected names are safe
/// to print is how secrets leak. This one used to print the name and the
/// store's message, which prints it again. `gs://bucket/%01…` passes the URI
/// parser, whose percent-decoding turns it into a control character only the
/// store refuses, so the name reached this message from a settings file too.
/// The reason is picked from the kind of error, and is fixed text.
fn location(key: &str) -> Result<Path> {
    Path::parse(key).map_err(|err| {
        // The error type is `#[non_exhaustive]`, so a kind added to it later
        // falls to the last arm rather than failing to compile.
        let reason = match err {
            object_store::path::Error::EmptySegment { .. } => {
                "it has an empty segment, as `a//b` does"
            }
            object_store::path::Error::BadSegment { .. } => {
                "a segment of it is `.` or `..`, or holds a control character"
            }
            _ => "the store cannot parse it",
        };
        Error::Config(format!(
            "the object name is not one the store accepts: {reason}"
        ))
    })
}

#[async_trait]
impl Storage for GcsStorage {
    fn name(&self) -> &str {
        "gcs"
    }

    /// Connects and starts the upload, so every way the bucket can refuse the
    /// crawl — credentials, a missing bucket, no permission to write — is
    /// found before the first page is fetched.
    async fn open(&self) -> Result<Opened> {
        let store = match &self.backend {
            Backend::Store(store) => Arc::clone(store),
            Backend::Google {
                bucket,
                credentials,
            } => {
                let credentials = credentials
                    .clone()
                    .unwrap_or_else(GcsCredentials::from_process_env);
                info!(
                    object = %self.target,
                    credentials = %credentials.describe(),
                    "opening a gs: feed"
                );
                self.connect(bucket, &credentials)?
            }
        };
        let upload = store
            .put_multipart_opts(&self.location, PutMultipartOptions::default())
            .await
            .map_err(|err| {
                Error::other(format!(
                    "could not start an upload to {}: {}",
                    self.target,
                    shown(&err)
                ))
            })?;
        Ok(Opened {
            sink: Box::new(ObjectSink::new(
                self.target.clone(),
                store,
                self.location.clone(),
                upload,
                self.part_size,
            )),
            // An upload replaces the object; there is never a document to add
            // to, and `appending` refuses a gs: feed before this is reached.
            existing: None,
            // Nobody can read the object until it is committed, at close, so
            // a flush per item would only wait on the upload more often.
            stream: false,
        })
    }
}

/// What closing an upload turns into, once decided: a commit, a single
/// upload, or an abort.
type Closing = Pin<Box<dyn Future<Output = std::result::Result<(), String>> + Send>>;

/// The byte sink behind a feed in an object store.
///
/// Buffers up to one part, uploads full parts on a task of their own, and at
/// shutdown commits, uploads in one request, or aborts, as the module header
/// describes.
pub(crate) struct ObjectSink {
    /// What the object is called in messages.
    target: String,
    /// The store, for the single-request upload of a small feed.
    store: Arc<dyn ObjectStore>,
    /// The object's name.
    location: Path,
    /// The upload started at open. `None` once closing has taken it.
    upload: Option<Box<dyn MultipartUpload>>,
    /// Bytes per part.
    part_size: usize,
    /// Bytes not yet sent.
    buffer: Vec<u8>,
    /// Parts that finished uploading.
    parts_sent: usize,
    /// The part being uploaded, if any. At most one, which is what bounds the
    /// memory a slow bucket can make the crawl hold.
    in_flight: Option<JoinHandle<object_store::Result<()>>>,
    /// The close, once it has been decided.
    closing: Option<Closing>,
    /// The first failure, after which nothing more is sent and nothing is
    /// committed.
    failed: Option<String>,
    /// Set by `abandon`: the document is incomplete, so do not commit it.
    abandoned: bool,
    /// Whether shutdown has finished.
    closed: bool,
}

impl ObjectSink {
    /// Wraps an upload that has already been started.
    pub(crate) fn new(
        target: String,
        store: Arc<dyn ObjectStore>,
        location: Path,
        upload: Box<dyn MultipartUpload>,
        part_size: usize,
    ) -> Self {
        Self {
            target,
            store,
            location,
            upload: Some(upload),
            part_size,
            buffer: Vec::new(),
            parts_sent: 0,
            in_flight: None,
            closing: None,
            failed: None,
            abandoned: false,
            closed: false,
        }
    }

    /// Records the first failure and returns it as an I/O error.
    fn fail(&mut self, message: String) -> io::Error {
        if self.failed.is_none() {
            self.failed = Some(message.clone());
        }
        io::Error::other(message)
    }

    /// Waits for the part being uploaded, if there is one.
    fn poll_part(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let Some(task) = self.in_flight.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        // A `JoinHandle` is itself a future, resolving to what the task
        // returned, or to an error if the task panicked.
        let outcome = ready!(Pin::new(task).poll(cx));
        self.in_flight = None;
        match outcome {
            Ok(Ok(())) => {
                self.parts_sent += 1;
                Poll::Ready(Ok(()))
            }
            Ok(Err(err)) => Poll::Ready(Err(self.fail(format!(
                "uploading a part of {} failed: {}",
                self.target,
                shown(&err)
            )))),
            Err(err) => Poll::Ready(Err(self.fail(format!(
                "the task uploading a part of {} failed: {}",
                self.target,
                shown(&err)
            )))),
        }
    }

    /// Sends the buffer as the next part, on a task of its own.
    fn start_part(&mut self) {
        let Some(upload) = self.upload.as_mut() else {
            return;
        };
        let part = upload.put_part(PutPayload::from(std::mem::take(&mut self.buffer)));
        self.in_flight = Some(tokio::spawn(part));
    }

    /// Decides what closing means, and returns the work that does it.
    fn finish(&mut self) -> Closing {
        let target = self.target.clone();
        let upload = self.upload.take();
        let data = std::mem::take(&mut self.buffer);
        let withheld = match (&self.failed, self.abandoned) {
            (Some(reason), _) => Some(format!(
                "{target} was not written, because uploading it failed ({reason})"
            )),
            (None, true) => Some(format!(
                "{target} was not committed, because the document it holds is incomplete"
            )),
            (None, false) => None,
        };
        if let Some(message) = withheld {
            return Box::pin(async move {
                abort(upload, &target).await;
                Err(format!(
                    "{message}; the upload was aborted, so the object keeps whatever it held before"
                ))
            });
        }
        let store = Arc::clone(&self.store);
        let location = self.location.clone();
        let parts_sent = self.parts_sent;
        Box::pin(async move {
            let Some(mut upload) = upload else {
                return Err(format!("{target} has no upload to finish"));
            };
            if parts_sent == 0 {
                // Nothing has been sent, so the whole feed fits in one request.
                // That is cheaper than completing a one-part upload, and an
                // empty feed would be an upload with no parts at all, which not
                // every store accepts.
                abort(Some(upload), &target).await;
                return store
                    .put_opts(&location, PutPayload::from(data), PutOptions::default())
                    .await
                    .map(|_| ())
                    .map_err(|err| format!("uploading {target} failed: {}", shown(&err)));
            }
            let tail = if data.is_empty() {
                Ok(())
            } else {
                upload.put_part(PutPayload::from(data)).await
            };
            let committed = match tail {
                Ok(()) => upload.complete().await.map(|_| ()),
                Err(err) => Err(err),
            };
            match committed {
                Ok(()) => Ok(()),
                Err(err) => {
                    abort(Some(upload), &target).await;
                    Err(format!(
                        "committing {target} failed ({}); the upload was aborted, so the object \
                         keeps whatever it held before",
                        shown(&err)
                    ))
                }
            }
        })
    }
}

/// Aborts an upload, logging rather than failing if the abort itself fails.
///
/// An abort that fails leaves parts in the bucket, which a lifecycle rule
/// removes; it does not change what the crawl reports, which is already a
/// failure or already decided.
async fn abort(upload: Option<Box<dyn MultipartUpload>>, target: &str) {
    let Some(mut upload) = upload else {
        return;
    };
    if let Err(err) = upload.abort().await {
        warn!(
            object = target,
            error = %shown(&err),
            "aborting an upload failed; its parts stay in the bucket until a lifecycle rule removes them"
        );
    }
}

impl AsyncWrite for ObjectSink {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        // `get_mut` is allowed because every field is `Unpin`: nothing here
        // relies on staying at one address.
        let this = self.get_mut();
        if let Some(reason) = &this.failed {
            return Poll::Ready(Err(io::Error::other(reason.clone())));
        }
        if this.closing.is_some() || this.closed {
            return Poll::Ready(Err(io::Error::other(format!(
                "{} is already closed",
                this.target
            ))));
        }
        // Back pressure: a new write waits for the part in flight, so a slow
        // bucket slows the crawl instead of filling memory.
        ready!(this.poll_part(cx))?;
        this.buffer.extend_from_slice(buf);
        if this.buffer.len() >= this.part_size {
            this.start_part();
        }
        Poll::Ready(Ok(buf.len()))
    }

    /// Waits for the part in flight. Does not send a partial part: the
    /// protocol requires full parts but the last, and the last is sent at
    /// shutdown.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Some(reason) = &this.failed {
            return Poll::Ready(Err(io::Error::other(reason.clone())));
        }
        this.poll_part(cx)
    }

    /// Commits the object, uploads it in one request, or aborts, as decided
    /// in `finish`.
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.closing.is_none() {
            if this.closed {
                return Poll::Ready(Ok(()));
            }
            // Let the part in flight land, or fail, before deciding; a failure
            // is recorded in `failed`, which `finish` reads.
            if this.poll_part(cx).is_pending() {
                return Poll::Pending;
            }
            this.closing = Some(this.finish());
        }
        let Some(closing) = this.closing.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        let outcome = ready!(closing.as_mut().poll(cx));
        this.closing = None;
        this.closed = true;
        Poll::Ready(outcome.map_err(io::Error::other))
    }
}

impl ByteSink for ObjectSink {
    /// Marks the object as not to be committed; see the module header.
    fn abandon(&mut self) {
        self.abandoned = true;
    }

    /// Nothing is in the bucket until the upload is committed at close, so no
    /// flush makes an item durable; see the module header. A persistent crawl
    /// therefore keeps the pages whose items went here until this feed has
    /// closed.
    fn durable_on_flush(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use object_store::memory::InMemory;
    use object_store::{ObjectStoreExt as _, PutResult, UploadPart};

    use super::super::format::{CsvFormat, ItemFormat, JsonLinesFormat, XmlFormat};
    use super::super::{ExportFlow, Exporter, FeedExporter};
    use super::*;
    use crate::item::Item;
    use crate::spiders::LinkSpider;

    /// An item from a JSON literal.
    fn item(value: serde_json::Value) -> Item {
        Item::from_value(value)
    }

    /// The object at `key`, or `None` if nothing has been committed there.
    async fn read(store: &InMemory, key: &str) -> Result<Option<String>> {
        match store.get(&Path::from(key)).await {
            Ok(found) => {
                let bytes = found
                    .bytes()
                    .await
                    .map_err(|err| Error::other(err.to_string()))?;
                Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
            }
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(err) => Err(Error::other(err.to_string())),
        }
    }

    /// An upload that counts its parts, records an abort, and can be told to
    /// fail one part, standing in for a connection dropping mid-crawl.
    #[derive(Debug)]
    struct WatchedUpload {
        /// The real upload the parts go to.
        inner: Box<dyn MultipartUpload>,
        /// Parts sent so far.
        parts: Arc<AtomicUsize>,
        /// The part number that fails, if any.
        fail_at: Option<usize>,
        /// Whether abort was called.
        aborted: Arc<AtomicBool>,
        /// Whether the commit at the end is refused, as a bucket refuses one
        /// the credentials may not write.
        refuse_commit: bool,
    }

    #[async_trait]
    impl MultipartUpload for WatchedUpload {
        fn put_part(&mut self, data: PutPayload) -> UploadPart {
            let number = self.parts.fetch_add(1, Ordering::SeqCst) + 1;
            if Some(number) == self.fail_at {
                return Box::pin(async {
                    Err(object_store::Error::Generic {
                        store: "watched",
                        source: "the connection dropped".into(),
                    })
                });
            }
            self.inner.put_part(data)
        }

        async fn complete(&mut self) -> object_store::Result<PutResult> {
            if self.refuse_commit {
                return Err(object_store::Error::Generic {
                    store: "watched",
                    source: "the bucket refused the commit".into(),
                });
            }
            self.inner.complete().await
        }

        async fn abort(&mut self) -> object_store::Result<()> {
            self.aborted.store(true, Ordering::SeqCst);
            self.inner.abort().await
        }
    }

    /// A storage over an in-memory store whose uploads are watched.
    struct WatchedStorage {
        store: Arc<InMemory>,
        key: &'static str,
        part_size: usize,
        fail_at: Option<usize>,
        parts: Arc<AtomicUsize>,
        aborted: Arc<AtomicBool>,
        refuse_commit: bool,
    }

    impl WatchedStorage {
        fn new(store: &Arc<InMemory>, key: &'static str, part_size: usize) -> Self {
            Self {
                store: Arc::clone(store),
                key,
                part_size,
                fail_at: None,
                parts: Arc::new(AtomicUsize::new(0)),
                aborted: Arc::new(AtomicBool::new(false)),
                refuse_commit: false,
            }
        }
    }

    #[async_trait]
    impl Storage for WatchedStorage {
        fn name(&self) -> &str {
            "watched"
        }

        async fn open(&self) -> Result<Opened> {
            let location = Path::from(self.key);
            let inner = self
                .store
                .put_multipart(&location)
                .await
                .map_err(|err| Error::other(err.to_string()))?;
            let upload = WatchedUpload {
                inner,
                parts: Arc::clone(&self.parts),
                fail_at: self.fail_at,
                aborted: Arc::clone(&self.aborted),
                refuse_commit: self.refuse_commit,
            };
            let store: Arc<dyn ObjectStore> = self.store.clone();
            Ok(Opened {
                sink: Box::new(ObjectSink::new(
                    self.key.to_owned(),
                    store,
                    location,
                    Box::new(upload),
                    self.part_size,
                )),
                existing: None,
                stream: false,
            })
        }
    }

    /// Proves a feed is one object that appears only when the crawl closes,
    /// with the CSV header first.
    ///
    /// Committing as items arrive is not possible for an object, and
    /// pretending otherwise — uploading each item as a new version, say —
    /// would publish a document without its later rows to anyone watching
    /// the bucket.
    #[tokio::test]
    async fn the_object_appears_at_close_with_the_header_first() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(
            CsvFormat::new(),
            GcsStorage::with_store(store.clone(), "exports/items.csv")?,
        );
        exporter.open(&spider).await?;
        exporter
            .export(&item(serde_json::json!({ "a": 1, "b": 2 })), &spider)
            .await?;
        exporter
            .export(&item(serde_json::json!({ "a": 3, "b": 4 })), &spider)
            .await?;
        assert_eq!(
            read(&store, "exports/items.csv").await?,
            None,
            "nothing may be visible before the crawl closes"
        );
        exporter.close(&spider).await?;
        assert_eq!(
            read(&store, "exports/items.csv").await?.as_deref(),
            Some("a,b\n1,2\n3,4\n"),
            "one object, header first, every row"
        );
        Ok(())
    }

    /// Proves an XML feed in a bucket is a whole document: prologue, root and
    /// closing root.
    #[tokio::test]
    async fn an_xml_feed_is_one_closed_document() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(
            XmlFormat::new(),
            GcsStorage::with_store(store.clone(), "items.xml")?,
        );
        exporter.open(&spider).await?;
        exporter
            .export(&item(serde_json::json!({ "n": 1 })), &spider)
            .await?;
        exporter.close(&spider).await?;
        let document = read(&store, "items.xml").await?.unwrap_or_default();
        assert!(
            document.starts_with("<?xml") && document.trim_end().ends_with("</items>"),
            "the object must be a closed document: {document}"
        );
        Ok(())
    }

    /// Proves a feed larger than a part is sent in several parts and
    /// reassembled in order.
    ///
    /// Buffering the whole feed until close would hold a large crawl's entire
    /// output in memory; the parts are what bound it.
    #[tokio::test]
    async fn a_large_feed_is_sent_in_parts_and_reassembled_in_order() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let storage = WatchedStorage::new(&store, "items.jsonl", 64);
        let parts = Arc::clone(&storage.parts);
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(JsonLinesFormat::new(), storage);
        exporter.open(&spider).await?;
        for n in 0..50 {
            exporter
                .export(&item(serde_json::json!({ "n": n })), &spider)
                .await?;
        }
        exporter.close(&spider).await?;
        let contents = read(&store, "items.jsonl").await?.unwrap_or_default();
        let numbers: Vec<String> = contents.lines().map(ToOwned::to_owned).collect();
        let expected: Vec<String> = (0..50).map(|n| format!("{{\"n\":{n}}}")).collect();
        assert_eq!(numbers, expected, "every item, once, in order");
        assert!(
            parts.load(Ordering::SeqCst) > 1,
            "a feed this size must have been sent in parts, not held whole"
        );
        Ok(())
    }

    /// Proves a crawl with no items leaves an empty object, as it leaves an
    /// empty file, rather than no object or a failed close.
    #[tokio::test]
    async fn an_empty_feed_leaves_an_empty_object() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(
            JsonLinesFormat::new(),
            GcsStorage::with_store(store.clone(), "items.jsonl")?.with_part_size(64),
        );
        exporter.open(&spider).await?;
        exporter.close(&spider).await?;
        assert_eq!(read(&store, "items.jsonl").await?.as_deref(), Some(""));
        Ok(())
    }

    /// Proves a bucket feed never reports an item delivered that the bucket
    /// refused, in every format, whether a part fails to upload or the
    /// commit is refused, and that a crawl over a persistent queue keeps the
    /// item's page; see `export::conformance`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_item_is_never_reported_delivered_to_a_bucket() -> Result<()> {
        for (failure, fail_at, refuse_commit) in [
            ("a part fails to upload", Some(1), false),
            ("the commit is refused", None, true),
        ] {
            let storage = || {
                let mut storage = WatchedStorage::new(&Arc::new(InMemory::new()), "items", 8);
                storage.fail_at = fail_at;
                storage.refuse_commit = refuse_commit;
                storage
            };
            let feeds = |storage: &dyn Fn() -> WatchedStorage| -> [(&str, Arc<dyn Exporter>); 3] {
                [
                    (
                        "JSON Lines",
                        Arc::new(FeedExporter::new(JsonLinesFormat::new(), storage())),
                    ),
                    (
                        "CSV",
                        Arc::new(FeedExporter::new(CsvFormat::new(), storage())),
                    ),
                    (
                        "XML",
                        Arc::new(FeedExporter::new(XmlFormat::new(), storage())),
                    ),
                ]
            };
            for ((format, checked), (_, crawled)) in
                feeds(&storage).into_iter().zip(feeds(&storage))
            {
                let what = format!("a {format} feed in a bucket where {failure}");
                super::super::conformance::a_refused_item_is_never_delivered(
                    checked.as_ref(),
                    &what,
                )
                .await?;
                super::super::conformance::a_refused_items_page_is_never_acknowledged(
                    crawled, &what,
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Proves a part that fails to upload stops the crawl, aborts the upload,
    /// commits nothing, and fails the close.
    ///
    /// Committing what was left would publish a feed with a hole in the
    /// middle that looks complete to anyone watching the bucket; carrying on
    /// would crawl for an upload that can no longer succeed.
    #[tokio::test]
    async fn a_failed_part_aborts_the_upload_and_stops_the_crawl() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let mut storage = WatchedStorage::new(&store, "items.jsonl", 8);
        storage.fail_at = Some(2);
        let aborted = Arc::clone(&storage.aborted);
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(JsonLinesFormat::new(), storage);
        exporter.open(&spider).await?;

        let mut stopped = false;
        for n in 0..20 {
            let flow = exporter
                .export(&item(serde_json::json!({ "n": n })), &spider)
                .await?;
            if matches!(flow, ExportFlow::Stop { .. }) {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "a failed upload must ask for the crawl to stop");

        let Err(err) = exporter.close(&spider).await else {
            panic!("a feed that failed to upload must fail the close");
        };
        assert!(
            err.to_string().contains("items were lost"),
            "the close must say items were lost: {err}"
        );
        assert!(
            aborted.load(Ordering::SeqCst),
            "the upload must be aborted, not left for a lifecycle rule"
        );
        assert_eq!(
            read(&store, "items.jsonl").await?,
            None,
            "nothing may be committed: {err}"
        );
        Ok(())
    }

    /// A format whose trailer cannot be written.
    struct FailingTrailer;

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

    /// Proves a document whose trailer failed is not committed to a bucket,
    /// and that the close says so.
    ///
    /// A file keeps its items without the trailer because its bytes were
    /// visible all along. An object only appears when committed, and its
    /// appearance is what readers take to mean finished, so an incomplete one
    /// is aborted instead.
    #[tokio::test]
    async fn a_failed_trailer_commits_no_object() -> Result<()> {
        let store = Arc::new(InMemory::new());
        let spider = LinkSpider::new(&["https://example.com/"])?;
        let exporter = FeedExporter::new(
            FailingTrailer,
            GcsStorage::with_store(store.clone(), "items.jsonl")?,
        );
        exporter.open(&spider).await?;
        for n in 0..3 {
            exporter
                .export(&item(serde_json::json!({ "n": n })), &spider)
                .await?;
        }
        let Err(err) = exporter.close(&spider).await else {
            panic!("a failed trailer must be reported");
        };
        let message = err.to_string();
        assert!(
            message.contains("cannot write trailer") && message.contains("not committed"),
            "the close must give the trailer's error and what happened to the object: {message}"
        );
        assert_eq!(
            read(&store, "items.jsonl").await?,
            None,
            "an incomplete document must not be committed"
        );
        Ok(())
    }

    /// Proves the credentials file named by the environment is the one the
    /// Google client is given.
    ///
    /// A missing file fails while the client is being built, which needs no
    /// network, and the message naming that file is proof it was passed on.
    /// Ignoring the variable would send the crawl looking for ambient
    /// credentials under an identity nobody chose.
    #[tokio::test]
    async fn the_named_credentials_file_is_given_to_the_google_client() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("missing-credentials.json");
        let storage = GcsStorage::new("crawl-bucket", "items.jsonl")?
            .with_credentials(GcsCredentials::ServiceAccountFile(path.clone()));
        let opened = crate::wait::within(
            "the open to fail without reaching for the network",
            storage.open(),
        )
        .await?;
        let Err(err) = opened else {
            panic!("a credentials file that does not exist must fail the open");
        };
        assert!(
            err.to_string().contains(&path.display().to_string()),
            "the file from the environment must be the one the client tried: {err}"
        );
        Ok(())
    }

    /// Proves an object name the store refuses is refused without repeating
    /// it, whether it comes from code or from a `gs:` URI.
    ///
    /// The refusal used to quote the name and then the store's own message,
    /// which quotes it again. The URI parser decodes `%01` into a control
    /// character and leaves refusing it to the store, so a settings file
    /// reached this message as well as code did.
    #[test]
    fn an_unusable_object_name_is_refused_without_repeating_it() -> Result<()> {
        let s = super::super::creds::generated_secret();
        let mut refusals = Vec::new();
        for key in [
            format!("a//{s}.jsonl"),
            format!("{s}/../items.jsonl"),
            format!("a/\u{1}{s}.jsonl"),
        ] {
            refusals.push(GcsStorage::new("bucket", &key).err());
        }
        let feed = super::super::uri::Feed::parse(&format!("gs://bucket/%01{s}.jsonl"))?;
        refusals.push(feed.into_exporter().err());
        for (index, refusal) in refusals.into_iter().enumerate() {
            let Some(err) = refusal else {
                panic!("object name {index} must be refused");
            };
            let (shown, debugged) = (err.to_string(), format!("{err:?}"));
            assert!(
                !shown.contains(&s) && !debugged.contains(&s),
                "refusal {index} repeats the object name: {shown}"
            );
            assert!(
                shown.contains("the object name is not one the store accepts"),
                "refusal {index} must still say what was wrong: {shown}"
            );
        }
        Ok(())
    }

    /// Proves a bucket name outside the rule is refused from code, as it is
    /// from a `gs:` URI, and without repeating it.
    ///
    /// `GcsStorage::new` used to take any bucket name, so a name a program
    /// built with a token in it went into the storage's target, which open's
    /// messages and the logs repeat, where the same name in a URI is refused.
    #[test]
    fn a_bucket_name_outside_the_rule_is_refused_from_code_too() {
        let s = super::super::creds::generated_secret();
        for bucket in [
            format!("bucket%3a{s}"),
            format!("Bucket-{s}"),
            format!("{s}@bucket"),
        ] {
            let Err(err) = GcsStorage::new(&bucket, "items.jsonl") else {
                panic!("a bucket name outside the rule must be refused from code");
            };
            let (shown, debugged) = (err.to_string(), format!("{err:?}"));
            assert!(
                !shown.contains(&s) && !debugged.contains(&s),
                "the refusal repeats the bucket name"
            );
        }
    }

    /// Proves a credentials file the Google client cannot decode is refused
    /// without its contents in the error or the log.
    ///
    /// The client's decode error is `serde_json`'s message, which quotes the
    /// value it did not expect, so a private key pasted into the file as a
    /// JSON string came back in full in an error a caller prints.
    #[tokio::test]
    async fn an_undecodable_credentials_file_is_refused_without_quoting_it() -> Result<()> {
        let s = super::super::creds::generated_secret();
        let dir = tempfile::tempdir()?;
        // Everything logged in this test's runtime while the storages open.
        let capture = crate::logs::capture();
        let mut said = Vec::new();
        for (name, contents) in [
            ("string.json", format!("\"-----BEGIN PRIVATE KEY-----{s}\"")),
            (
                "wrong-type.json",
                format!("{{\"type\": \"service_account\", \"private_key\": [\"{s}\"]}}"),
            ),
            (
                "not-json.json",
                format!("-----BEGIN PRIVATE KEY-----\n{s}\n"),
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, contents)?;
            let storage = GcsStorage::new("crawl-bucket", "items.jsonl")?
                .with_credentials(GcsCredentials::ServiceAccountFile(path));
            let opened = crate::wait::within(
                "the open to fail without reaching for the network",
                storage.open(),
            )
            .await?;
            let Err(err) = opened else {
                panic!("an undecodable credentials file ({name}) must fail the open");
            };
            said.push((name, err.to_string(), format!("{err:?}")));
        }
        for (name, shown, debugged) in &said {
            capture
                .expect(
                    &format!("the open naming {name} as its credentials"),
                    |event| {
                        event.message() == "opening a gs: feed"
                            && event
                                .field("credentials")
                                .is_some_and(|credentials| credentials.ends_with(name))
                    },
                )
                .never_contains(&format!("the contents of {name}"), &s);
            assert!(
                !shown.contains(&s) && !debugged.contains(&s),
                "the refusal for {name} repeats the credentials file"
            );
            assert!(
                shown.contains("credentials file was refused")
                    || shown.contains("credentials file could not be read"),
                "the refusal for {name} must still say what was wrong: {shown}"
            );
        }
        Ok(())
    }
}
