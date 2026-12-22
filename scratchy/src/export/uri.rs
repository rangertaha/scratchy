//! Feed URIs: one string that says where items go and how they are encoded.
//!
//! # Why destinations are URIs
//!
//! Before this, each destination was its own thing: the command line had
//! `--output PATH`, the library had `FeedExporter::file` and
//! `FeedExporter::stdout`, and anything new would have meant another flag,
//! another constructor, and another branch in the command that wires them
//! together. A settings file could express none of them.
//!
//! A URI collapses all of that into one string with a scheme in front:
//!
//! ```text
//!   stdout:                          the terminal, flushed per item
//!   file:///var/data/items.jsonl     a local file
//!   gs://my-bucket/2026/items.csv    an object in Google Cloud Storage
//!   nats://nats.internal/items       one message per item on a subject
//! ```
//!
//! This is the shape of Scrapy's `FEEDS` setting, and it is what lets a
//! destination be *configuration*: a list of strings in a TOML file, with no
//! code change and no new flag when one is added. The file and standard-output
//! destinations that existed before go through this same parser, deliberately:
//! bolting the two new schemes on beside them would have left two ways to name
//! a destination, of which only one could be configured.
//!
//! # Why the format travels with the destination
//!
//! `gs://bucket/items.csv` says both where and how. The extension picks the
//! serialiser, because a file called `.csv` holding JSON Lines is a trap, and
//! because it means the common case needs no second setting. `?format=csv`
//! overrides it for a destination whose name does not end in anything
//! meaningful.
//!
//! # The one asymmetry, and it is the important one
//!
//! Three of the four schemes are **byte sinks**: something opens, bytes are
//! appended to it, and it is closed. A format matters to them — CSV must put
//! its header first, XML must wrap everything in one root element — so they
//! are an [`ItemFormat`] over a [`super::Storage`], glued by [`FeedExporter`].
//!
//! `nats:` is not. It is a **message transport**: the unit is one item, there
//! is no file, nothing to open a root element around, and nothing to close
//! and commit. So it is not a `Storage`; it is its own [`Exporter`], and this
//! module refuses a CSV or XML format on it rather than pretending the question
//! has an answer. Forcing a transport through a byte-stream sink is how this
//! design goes wrong: `finish()` would publish `</items>` as a message of its
//! own, and a CSV header would arrive at every consumer as an item.
//!
//! # Credentials never travel in a URI
//!
//! A destination is configuration, and configuration ends up in settings
//! files, version control, shell history and logs. So a credential is refused
//! wherever a URI can carry one, before anything else is looked at:
//!
//! * `user:password@` or `token@` before the host;
//! * **any `%` in the host, the bucket or the port.** No DNS name, IP literal,
//!   bucket name or port needs a percent-escape, and one is how
//!   `user%3Apassword%40host` hides the `@` from every check that looks for
//!   it, while anything that decodes the host later turns it back into a
//!   password in a log line;
//! * a `:` in the authority that is not the one before a port number, which is
//!   the `user:password` shape with the `@host` forgotten;
//! * a query option whose name marks it as a credential (`?token=`,
//!   `?password=`, `?key=` and their relatives), and any `#fragment`;
//! * a `%`-escaped `?` or `#` in the path, which would hide such an option or
//!   fragment from the two checks above.
//!
//! The authority is examined on the raw string, before the `url` crate parses
//! it, so the same rules hold for a string that does not parse at all. The
//! variables that should hold a credential instead are in `creds.rs`.
//!
//! # No error from this module repeats the destination
//!
//! **An error built here never contains any part of the text it was given**:
//! not the URI, not the scheme, not the host, bucket, port, path, subject,
//! object name or option name, raw or decoded. It names the *component* ("the
//! bucket name", "the NATS subject") and the rule it broke.
//!
//! The rule is absolute because the alternative — deciding, message by
//! message, which parts are safe to quote — is how secrets leaked here before:
//! a bucket name was quoted because bucket names are not secrets, and a
//! percent-escaped password made one. Every error is therefore built from a
//! `Refusal`, an enum whose variants carry only this module's other enums (a
//! scheme, a format) and `url::ParseError`, whose description is fixed text,
//! so a message *cannot* interpolate destination text without a reviewer
//! seeing a `String` added to it. A test in `message_scan.rs` reads this file
//! and fails if any other error constructor appears in it, and reads every
//! file in `export/` for a message that interpolates anything not listed as
//! safe to show.
//!
//! What a successfully parsed destination shows — the host, bucket, object
//! name or subject, through [`Destination::describe`] — is a name the
//! destination needs in order to be diagnosed, and the checks above are what
//! make it safe to show.
//!
//! # Rust notes for newcomers
//!
//! * [`Url`] comes from the `url` crate, already used for every request this
//!   crawler makes. It does the fiddly parts — splitting host from port,
//!   IPv6 literals in brackets, decoding `%20` in a file path — that
//!   hand-rolled `split(':')` code gets wrong.
//! * `#[cfg(feature = "gcs")]` on an item means "compile this only when that
//!   Cargo feature is on", and `cfg!(feature = "gcs")` is the same question as
//!   a `true`/`false` value. The arms for a missing feature are what turn it
//!   into a sentence a human can act on instead of a parse error or, worse, a
//!   destination silently dropped from the crawl.
//! * `#[derive(Clone, Copy)]` on `Refusal` is doing security work: a `Copy`
//!   type cannot contain a `String`, so the compiler refuses a variant that
//!   would carry text from the URI.
//!
//! # Read next
//!
//! `storage.rs` and `format.rs` for the two halves a byte sink is made of,
//! `gcs.rs` for the bucket, `nats.rs` for the exporter that is neither, and
//! `settings.rs` for the `feeds` key that holds a list of these strings.

use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use percent_encoding::percent_decode_str;
use url::Url;

use super::creds::{
    GOOGLE_APPLICATION_CREDENTIALS, NATS_CREDS, NATS_PASSWORD, NATS_TOKEN, NATS_USER,
};
use super::format::{CsvFormat, ItemFormat, JsonLinesFormat, XmlFormat};
use super::storage::{FileStorage, StdoutStorage, names_a_regular_file_now};
use super::{Exporter, FeedExporter};
use crate::error::{Error, Result};

/// The port a NATS server listens on unless told otherwise.
pub const DEFAULT_NATS_PORT: u16 = 4222;

/// Which serialiser a feed uses.
///
/// Separate from [`ItemFormat`] because that trait is stateful and owned by
/// one exporter, while this is a plain choice that can be parsed, compared and
/// copied. [`FeedFormat::build`] turns one into the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedFormat {
    /// One compact JSON object per line. The default, because it streams and
    /// can be appended to.
    JsonLines,
    /// Comma-separated rows under one header.
    Csv,
    /// One root element wrapping every item.
    Xml,
}

/// Every format, with the names `?format=` takes for it, its own first.
///
/// `FeedFormat::parse`, `FeedFormat::from_path`, `FeedFormat::name` and the
/// refusal of an unknown name read this one table. They were four lists kept
/// by hand, so a format added to the parser but not to the refusal was
/// accepted and never offered, and an extension the parser knew (`.ndjson`)
/// was not one a path implied.
const FORMATS: [(FeedFormat, &[&str]); 3] = [
    (FeedFormat::JsonLines, &["jsonlines", "jsonl", "ndjson"]),
    (FeedFormat::Csv, &["csv"]),
    (FeedFormat::Xml, &["xml"]),
];

impl FeedFormat {
    /// Parses the value of a `?format=` option.
    ///
    /// # Errors
    ///
    /// An unknown name, listing the ones that exist. Silently falling back to
    /// JSON Lines would answer a typed `?format=csvv` with a file of JSON,
    /// and the mistake would not surface until somebody opened it.
    pub fn parse(name: &str) -> Result<Self> {
        Self::named(name).map_or_else(|| refuse(Refusal::UnknownFormat), Ok)
    }

    /// The format `name` names in [`FORMATS`], whatever its case.
    fn named(name: &str) -> Option<Self> {
        FORMATS
            .iter()
            .find(|(_, names)| names.iter().any(|known| known.eq_ignore_ascii_case(name)))
            .map(|(format, _)| *format)
    }

    /// Guesses the format from the tail of a destination's path: the format
    /// whose name, any of those `?format=` takes, is its extension.
    ///
    /// Unrecognised or absent, the answer is JSON Lines: it is the format with
    /// no prologue and no trailer, so it is the one that is never wrong in a
    /// way that costs the whole document.
    #[must_use]
    pub fn from_path(path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        name.rsplit_once('.')
            .and_then(|(_, ext)| Self::named(ext))
            .unwrap_or(Self::JsonLines)
    }

    /// The name used in logs and in an exporter's name: its first in
    /// `FORMATS`.
    #[must_use]
    pub fn name(self) -> &'static str {
        FORMATS
            .iter()
            .find(|(format, _)| *format == self)
            .and_then(|(_, names)| names.first())
            .copied()
            .unwrap_or_default()
    }

    /// Whether a document of this format that a run finished can be added to
    /// by a later run: JSON Lines and CSV yes, XML no.
    ///
    /// A JSON Lines document is only its lines, and a CSV one a header a later
    /// run reads back and writes rows under. An XML document is closed by its
    /// root element's end tag, so [`XmlFormat`] refuses to begin over one
    /// that is already there. [`Feed::appending`] asks this, so a crawl that
    /// can resume refuses an XML file when it is checked rather than when a
    /// resumed run reopens the file; a test in `crawler.rs` opens and reopens
    /// every format to hold the answer to what the formats do.
    #[must_use]
    pub fn appendable(self) -> bool {
        match self {
            Self::JsonLines | Self::Csv => true,
            Self::Xml => false,
        }
    }

    /// Builds the stateful serialiser this choice names.
    ///
    /// Returns a `Box<dyn ItemFormat>` because the three formats are different
    /// types and [`FeedExporter`] holds exactly one of them.
    #[must_use]
    pub fn build(self) -> Box<dyn ItemFormat> {
        match self {
            Self::JsonLines => Box::new(JsonLinesFormat::new()),
            Self::Csv => Box::new(CsvFormat::new()),
            Self::Xml => Box::new(XmlFormat::new()),
        }
    }
}

/// Where a feed's items go.
///
/// Parsing produces this for every scheme, including ones the build has no
/// feature for. That is deliberate: a `gs://` URI in a settings file is
/// checked for shape whatever the build, so the error a user gets is "this
/// build has no `gcs` feature" rather than a parse failure or, worst of all, a
/// destination quietly dropped from the fan-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// The process's standard output.
    Stdout,
    /// A file on the local disk.
    File {
        /// Where the file lives.
        path: PathBuf,
        /// Add to the end rather than emptying it at open.
        append: bool,
    },
    /// An object in a Google Cloud Storage bucket.
    Gcs {
        /// The bucket, taken from the URI's host.
        bucket: String,
        /// The object name, taken from the URI's path without its leading
        /// slash and with its `%`-escapes decoded.
        key: String,
    },
    /// A subject on a NATS server.
    Nats {
        /// The server to connect to, as `nats://host:port`, with no path and
        /// never with credentials.
        server: String,
        /// The subject to publish on.
        subject: String,
    },
}

impl Destination {
    /// Where this destination points, safe to log.
    ///
    /// Safe because a destination cannot hold a credential: parsing refuses
    /// every place one can hide, including behind a `%`-escape in the host.
    /// It names the host and the bucket or subject, which is what a failure
    /// needs in order to be diagnosed.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Stdout => "stdout".to_owned(),
            Self::File { path, .. } => format!("file {}", path.display()),
            Self::Gcs { bucket, key } => format!("gs://{bucket}/{key}"),
            Self::Nats { server, subject } => format!("{server} subject {subject}"),
        }
    }

    /// What decides whether this destination and another are one; see
    /// [`refuse_shared_destinations`].
    fn target(&self) -> Target<'_> {
        match self {
            Self::Stdout => Target::Stdout,
            Self::File { path, .. } => Target::File(resolved_file(path)),
            Self::Gcs { bucket, key } => Target::Object { bucket, key },
            // A host name is case-insensitive, and the `url` crate keeps the
            // case of a host in a scheme it does not know. The port is
            // already in `server`, the default one included.
            Self::Nats { server, subject } => Target::Subject {
                server: server.to_ascii_lowercase(),
                subject,
            },
        }
    }
}

/// A destination reduced to what decides whether two feeds write to one
/// place. Never shown: a refusal names the kind ([`Shared`]) and the entries.
#[derive(PartialEq, Eq)]
enum Target<'a> {
    /// The process's standard output.
    Stdout,
    /// A file, by the path [`resolved_file`] gives.
    File(PathBuf),
    /// An object, by bucket and object name, exactly: bucket names are
    /// lower case by rule, and object names are case-sensitive.
    Object {
        /// The bucket.
        bucket: &'a str,
        /// The object name.
        key: &'a str,
    },
    /// A subject, by server in lower case and subject exactly, as NATS
    /// subjects are case-sensitive.
    Subject {
        /// `nats://host:port`, in lower case.
        server: String,
        /// The subject.
        subject: &'a str,
    },
}

impl Target<'_> {
    /// The kind of destination, as a refusal may name it.
    fn shared(&self) -> Shared {
        match self {
            Self::Stdout => Shared::Stdout,
            Self::File(_) => Shared::File,
            Self::Object { .. } => Shared::Object,
            Self::Subject { .. } => Shared::Subject,
        }
    }
}

/// The path two file feeds are compared by: `path` made absolute against the
/// working directory, with its directory resolved by the file system, so
/// `items.jsonl`, `./items.jsonl`, `out/../items.jsonl` and the `file://` URI
/// of the same place are one path, and so are two paths through a symbolic
/// link to one directory.
///
/// Only the directory is resolved, because the file itself need not exist
/// until the crawl opens it. A directory that cannot be resolved, which no
/// crawl could create its file in either, leaves the absolute path as it is
/// written.
fn resolved_file(path: &std::path::Path) -> PathBuf {
    let Ok(absolute) = std::path::absolute(path) else {
        return path.to_path_buf();
    };
    // `zip` pairs the directory with the file name when both exist; a path
    // that ends in `..` or is the root has no file name and is kept whole.
    let resolved = absolute
        .parent()
        .zip(absolute.file_name())
        .and_then(|(directory, name)| {
            std::fs::canonicalize(directory)
                .ok()
                .map(|directory| directory.join(name))
        });
    resolved.unwrap_or(absolute)
}

/// Where one feed of a crawl was configured, which is how a refusal about two
/// feeds names each: by its position, never by its destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The feed added at this index with `CrawlerBuilder::feed`, counting
    /// from zero. `gns crawl start --output` is one of these.
    Added(usize),
    /// The entry at this index of the `feeds` setting.
    Setting(usize),
}

impl fmt::Display for Entry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Added(index) => write!(
                formatter,
                "the feed added at index {index} with CrawlerBuilder::feed"
            ),
            // The key first, so a refusal of a settings entry begins with the
            // key it refuses, which is how `gns` finds the file it came from.
            Self::Setting(index) => write!(formatter, "feeds[{index}]"),
        }
    }
}

/// The kind of destination two feeds of a crawl were found to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shared {
    /// Standard output.
    Stdout,
    /// A local file.
    File,
    /// A Google Cloud Storage object.
    Object,
    /// A subject on one NATS server.
    Subject,
}

/// Refuses a crawl's feeds when two of them write to one destination, naming
/// the two by where they were configured, in the order given.
///
/// # Why two feeds may not share a destination
///
/// Every feed is its own exporter over its own handle, and nothing else
/// compares one feed with another. Two file feeds on one path each wrote the
/// file from its start: `feeds = [X, X]` finished a crawl of five items
/// with five lines in the file, and `X?format=jsonl` beside `X?format=csv`
/// left five JSON lines and no CSV, each crawl reporting success. Two objects
/// of one name are two uploads, the later replacing the earlier whole. Two
/// `stdout:` feeds interleave their documents in one stream.
///
/// Two `nats:` feeds on one server and subject lose nothing, but every
/// consumer receives every item twice. That is refused as a mistake rather
/// than allowed as a fan-out: a `nats:` feed takes no format and no option,
/// and its credentials come from the environment the two share, so nothing
/// can make the second feed publish anything the first does not. A fan-out
/// is two subjects, or two servers.
///
/// # When two destinations are one
///
/// * Standard output is one destination.
/// * Two file paths are one when they are equal once made absolute against
///   the working directory with their directory resolved through the file
///   system ([`resolved_file`]). The format, `?append=` and whether a URI or a
///   bare path named it make no difference.
/// * Two objects are one when bucket and object name are equal.
/// * Two subjects are one when the server, its host in lower case and its
///   port with the default filled in, and the subject are equal.
///
/// # What this cannot see
///
/// It compares names, so two different names for one destination pass: a
/// file whose last component is a symbolic link to, or a hard link of, the
/// other file; a path that differs from the other only in letter case on a
/// case-insensitive file system; `file:///dev/stdout` beside `stdout:`; a
/// directory that does not exist yet, compared as written; two host names or
/// addresses of one NATS server, or two servers of one cluster. A directory
/// replaced between this check and the crawl's open is not seen either, nor
/// is an exporter added in code with `CrawlerBuilder::exporter`, which has no
/// destination to compare.
pub(crate) fn refuse_shared_destinations(feeds: &[(Entry, &Feed)]) -> Result<()> {
    let targets: Vec<(Entry, Target<'_>)> = feeds
        .iter()
        .map(|(entry, feed)| (*entry, feed.destination.target()))
        .collect();
    for (position, (later, target)) in targets.iter().enumerate() {
        let earlier = targets
            .iter()
            .take(position)
            .find(|(_, other)| other == target);
        if let Some((earlier, _)) = earlier {
            return refuse(Refusal::SameDestination(target.shared(), *earlier, *later));
        }
    }
    Ok(())
}

/// One configured destination: where items go and how they are encoded.
///
/// Built by [`Feed::parse`] from a URI, by [`Feed::parse_or_path`] from a
/// command-line value that may be a bare path, or by [`Feed::stdout`] and
/// [`Feed::file`] in code. Every route ends at [`Feed::into_exporter`], so
/// there is one place that decides what a destination becomes.
///
/// The fields are private so that the only way to a Google Cloud Storage or
/// NATS destination is through the parser, which is where credentials are
/// refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    /// Where the items go.
    destination: Destination,
    /// How they are serialised. Always JSON Lines for NATS, one object per
    /// message.
    format: FeedFormat,
}

impl Feed {
    /// A feed to standard output in the given format.
    #[must_use]
    pub fn stdout(format: FeedFormat) -> Self {
        Self {
            destination: Destination::Stdout,
            format,
        }
    }

    /// A feed to a local file in the given format.
    ///
    /// `append` keeps what an earlier run wrote; see [`FileStorage::append`].
    #[must_use]
    pub fn file(format: FeedFormat, path: impl Into<PathBuf>, append: bool) -> Self {
        Self {
            destination: Destination::File {
                path: path.into(),
                append,
            },
            format,
        }
    }

    /// Where the items go.
    #[must_use]
    pub fn destination(&self) -> &Destination {
        &self.destination
    }

    /// How the items are serialised.
    #[must_use]
    pub fn format(&self) -> FeedFormat {
        self.format
    }

    /// Parses a feed URI.
    ///
    /// # The rules, and the reasoning behind the strict ones
    ///
    /// * The scheme picks the backend: `stdout`, `file`, `gs`, `nats`.
    /// * **A credential in the URI is refused**, before anything else, for
    ///   every scheme; see the module header for every place one is looked
    ///   for.
    /// * The format comes from the path's extension, or from `?format=`.
    /// * `?append=true` is accepted by `file:` alone. A blob store has no
    ///   append — the unit is the whole object — and a message transport has
    ///   no document to add to, so accepting it there and ignoring it would
    ///   be a promise the destination cannot keep.
    /// * An unknown or repeated query key is an error, the way an unknown
    ///   settings key is: `?formatt=csv` that parsed would leave a file of
    ///   JSON with a `.csv` name and nothing said.
    ///
    /// No error message here quotes any part of the URI; see the module
    /// header for why that has no exceptions.
    ///
    /// # Errors
    ///
    /// A URI that does not parse, an unknown scheme, a scheme used without the
    /// part it needs, an option that does not apply, or embedded credentials.
    pub fn parse(uri: &str) -> Result<Self> {
        // First, and on the raw text: a string that does not parse may still
        // carry a credential, and the checks after parsing only see what the
        // `url` crate chose to decode.
        refuse_credentials_in_authority(uri)?;
        // `url::ParseError`'s `Display` is a fixed description such as
        // "invalid port number", never a quotation of the input, so it may be
        // carried; see `Refusal::NotAUri`.
        let url = Url::parse(uri).map_err(|err| Error::from(Refusal::NotAUri(err)))?;
        let scheme = Scheme::named(url.scheme());
        refuse_credentials(&url, scheme)?;

        let options = Options::collect(&url)?;
        let feed = match scheme {
            Scheme::Stdout => Self::parse_stdout(&url, &options)?,
            Scheme::File => Self::parse_file(uri, &url, &options)?,
            Scheme::Gs => Self::parse_gcs(&url, &options)?,
            Scheme::Nats => Self::parse_nats(&url, &options)?,
            Scheme::Unknown => return refuse(Refusal::UnknownScheme),
        };
        options.reject_unused(scheme)?;
        Ok(feed)
    }

    /// Reads a command-line value that is either a bare path or a feed URI.
    ///
    /// # Why the rule is this narrow
    ///
    /// `--output` took a path for as long as the flag has existed, and scripts
    /// around the binary are an outward surface this crate does not get to
    /// change. So a value is a URI only when it plainly names one of the
    /// destinations this parser knows: it is exactly `stdout:`, or it begins
    /// with `file://`, `gs://` or `nats://` (the scheme in any letter case, as
    /// URL schemes are). **Every other value is a local file of JSON Lines,
    /// exactly as before**, whatever its extension.
    ///
    /// An earlier, broader rule — anything containing `://`, or starting with
    /// `stdout:` — turned `out/a://b.jsonl` and `stdout:items.jsonl`, both
    /// ordinary relative paths, into errors. `stdout:` followed by anything
    /// at all, `stdout:?format=csv` included, is therefore a file name, as it
    /// always was; standard output in another format is a `feeds` entry in a
    /// settings file. A URI of a scheme this parser does not know, such as
    /// `s3://bucket/items`, is a path too: under a directory called `s3:`,
    /// which is what it always named.
    ///
    /// # Errors
    ///
    /// Whatever [`Feed::parse`] refuses, for a value that is a URI.
    pub fn parse_or_path(value: &str) -> Result<Self> {
        if names_a_feed_uri(value) {
            Self::parse(value)
        } else {
            Ok(Self::file(FeedFormat::JsonLines, value, false))
        }
    }

    /// This feed, adding to what an earlier run left rather than replacing it.
    ///
    /// What a resumed crawl needs: with a persistent queue, emptying the
    /// output at open would destroy the items the interrupted run wrote. A
    /// file is switched to append. Standard output and NATS are unchanged,
    /// because neither has anything to empty.
    ///
    /// `CrawlerBuilder::build` calls this for every feed of a crawl that can
    /// resume, whichever way the feed was configured.
    ///
    /// # The format is asked as well as the destination
    ///
    /// This once asked the destination alone, so an XML file passed
    /// `CrawlerBuilder::check` for a crawl that can resume, and the resumed
    /// run was refused when it reopened the file, because an XML document
    /// cannot be added to ([`FeedFormat::appendable`]). A path that names a
    /// stream rather than a regular file, such as `/dev/null` or a FIFO, is
    /// written as a stream whatever the format, with nothing there to add to,
    /// so it is not refused; the path is looked at the way `FileStorage`
    /// looks at it when it opens, and a path naming nothing yet is a regular
    /// file once opened.
    ///
    /// # Errors
    ///
    /// A Google Cloud Storage object, which cannot be appended to: an upload
    /// replaces the object whole, so the resumed run would overwrite every
    /// item the earlier one uploaded. Refusing is the only honest answer.
    ///
    /// A regular file in a format that cannot be appended to, for the same
    /// reason: the resumed run could not reopen what the earlier one wrote.
    pub fn appending(self) -> Result<Self> {
        match self.destination {
            Destination::File { path, .. } => {
                if !self.format.appendable() && names_a_regular_file_now(&path) {
                    return refuse(Refusal::CannotAppendDocument(self.format));
                }
                Ok(Self::file(self.format, path, true))
            }
            Destination::Gcs { .. } => refuse(Refusal::CannotAppendObject),
            destination @ (Destination::Stdout | Destination::Nats { .. }) => Ok(Self {
                destination,
                format: self.format,
            }),
        }
    }

    /// This feed in the form a crawl must open it, or why no crawl can.
    ///
    /// For a crawl that resumes the feed is made [`appending`](Self::appending),
    /// and then this build is asked whether it can serve the destination at
    /// all ([`ensure_supported`](Self::ensure_supported)).
    ///
    /// # Why every route to a crawl goes through this one rule
    ///
    /// A feed reaches a crawl through `CrawlerBuilder::feed`, which the
    /// command line's `--output` uses, or through the `feeds` setting. The
    /// feature check was once made by `Settings::validate` for the setting
    /// and by `into_exporter` for everything, and `CrawlerBuilder::check`
    /// relied on the first: `--output nats://…` passed it in a build without
    /// `nats`, and `gns crawl start --db` created its database directory before
    /// `build` refused the feed. Checking the setting as it was read was wrong
    /// the other way as well, because `--output` replaces every entry: a
    /// `gs:` entry stopped `--config cfg.toml --output items.jsonl` in a build
    /// without `gcs`, though the crawl would open no bucket.
    ///
    /// So `CrawlerBuilder` calls this, for the feeds the crawl will actually
    /// use, whichever route each came by, and nothing else does:
    /// `Settings::validate` only parses its entries. A rule added here reaches
    /// every route, and no caller has one of its own to fall out of step.
    ///
    /// The resume refusal comes first, so a bucket feed on a crawl that
    /// resumes is refused for that reason in every build: rebuilding with the
    /// `gcs` feature would not make it work, and a message about the feature
    /// would suggest it could.
    ///
    /// This looks at one feed. Whether two feeds of the crawl write to one
    /// destination is a question about the set, asked where the set is
    /// resolved, `CrawlerBuilder::resolve_feeds`, of the feeds this has
    /// returned.
    ///
    /// # Errors
    ///
    /// An object on a crawl that resumes, a regular file in a format that
    /// cannot be appended to on a crawl that resumes, or a scheme whose Cargo
    /// feature this build does not have.
    pub(crate) fn for_crawl(self, resuming: bool) -> Result<Self> {
        let feed = if resuming { self.appending()? } else { self };
        feed.ensure_supported()?;
        Ok(feed)
    }

    /// Checks this build can serve the destination, without building it.
    ///
    /// Part of the rule every feed of a crawl is held to, `Feed::for_crawl`,
    /// which `CrawlerBuilder` applies to every feed the crawl uses, so a `gs:`
    /// feed in a build without `gcs` is refused before the crawl starts.
    ///
    /// # Errors
    ///
    /// A scheme whose Cargo feature this build does not have, naming the
    /// feature.
    pub fn ensure_supported(&self) -> Result<()> {
        match &self.destination {
            Destination::Stdout | Destination::File { .. } => Ok(()),
            Destination::Gcs { .. } if cfg!(feature = "gcs") => Ok(()),
            Destination::Nats { .. } if cfg!(feature = "nats") => Ok(()),
            Destination::Gcs { .. } => refuse(Refusal::MissingFeature(Feature::Gcs)),
            Destination::Nats { .. } => refuse(Refusal::MissingFeature(Feature::Nats)),
        }
    }

    /// Builds the exporter this feed describes.
    ///
    /// This is the one place a [`Destination`] becomes something the engine
    /// can run, which is why the feature checks live here: a build without
    /// `gcs` still parses `gs://` URIs and then says, once, that it cannot
    /// serve them. Nothing connects yet; that happens when the crawl opens
    /// its exporters, before the first request.
    ///
    /// # Errors
    ///
    /// A scheme whose Cargo feature this build does not have.
    pub fn into_exporter(self) -> Result<Arc<dyn Exporter>> {
        self.ensure_supported()?;
        match self.destination {
            Destination::Stdout => Ok(Arc::new(FeedExporter::from_boxed(
                self.format.build(),
                Box::new(StdoutStorage::new()),
            ))),
            Destination::File { path, append } => {
                let storage = if append {
                    FileStorage::append(path)
                } else {
                    FileStorage::truncate(path)
                };
                Ok(Arc::new(FeedExporter::from_boxed(
                    self.format.build(),
                    Box::new(storage),
                )))
            }
            #[cfg(feature = "gcs")]
            Destination::Gcs { bucket, key } => Ok(Arc::new(FeedExporter::from_boxed(
                self.format.build(),
                Box::new(super::gcs::GcsStorage::new(&bucket, &key)?),
            ))),
            #[cfg(feature = "nats")]
            Destination::Nats { server, subject } => Ok(Arc::new(
                super::nats::NatsExporter::from_parsed(server, subject),
            )),
            // Unreachable, because `ensure_supported` has already refused
            // these; kept so the match compiles in a build without the
            // feature, and so it still names the feature if it is ever reached.
            #[cfg(not(feature = "gcs"))]
            Destination::Gcs { .. } => refuse(Refusal::MissingFeature(Feature::Gcs)),
            #[cfg(not(feature = "nats"))]
            Destination::Nats { .. } => refuse(Refusal::MissingFeature(Feature::Nats)),
        }
    }

    /// `stdout:` — the terminal. Nothing to address, so anything addressed is
    /// a mistake worth reporting.
    fn parse_stdout(url: &Url, options: &Options) -> Result<Self> {
        if !url.path().is_empty() || url.host_str().is_some() {
            return refuse(Refusal::StdoutAddressed);
        }
        Ok(Self::stdout(options.format(FeedFormat::JsonLines)?))
    }

    /// `file:///absolute/path` — a local file.
    fn parse_file(raw: &str, url: &Url, options: &Options) -> Result<Self> {
        // The URL standard reads `file:items.jsonl` as `file:///items.jsonl`,
        // a file at the root of the disk. Somebody who wrote it meant a file
        // here, and writing to `/items.jsonl` instead would be a silent
        // surprise, so only the `file://` form is accepted.
        let written_with_slashes = raw
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"));
        if !written_with_slashes {
            return refuse(Refusal::FileWithoutSlashes);
        }
        // `to_file_path` handles percent-decoding and the Windows drive-letter
        // form (`file:///C:/out.jsonl`). It fails for a relative URI such as
        // `file:out.jsonl`, which has no defined meaning without a base, and
        // for a host other than `localhost`, so the message says what to write.
        let path = url
            .to_file_path()
            .map_err(|()| Error::from(Refusal::FileNotLocal))?;
        // Guessed from the decoded name, the file that is written: from the
        // URL's escaped path, `file:///tmp/a%2Ecsv` wrote JSON Lines into
        // `/tmp/a.csv`.
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let format = options.format(FeedFormat::from_path(&name))?;
        let append = options.append()?;
        Ok(Self::file(format, path, append))
    }

    /// `gs://bucket/key` — one object in a bucket.
    fn parse_gcs(url: &Url, options: &Options) -> Result<Self> {
        let bucket = url.host_str().unwrap_or_default();
        if bucket.is_empty() {
            return refuse(Refusal::NoBucket);
        }
        // A bucket is a name, not a server, so a port on one is a mistake —
        // and silently dropping it, as this parser once did, leaves text in
        // the URI that nothing checks.
        if url.port().is_some() {
            return refuse(Refusal::BucketPort);
        }
        check_bucket(bucket)?;
        let key = decode(url.path().trim_start_matches('/'), Part::ObjectName)?;
        if key.is_empty() {
            return refuse(Refusal::NoObject);
        }
        check_object_name(&key)?;
        // A blob store takes a whole object at a time: there is no offset to
        // append at and no way to add to an object that is already there
        // without downloading and rewriting it. Saying so is better than
        // accepting the option and quietly overwriting.
        if options.raw("append").is_some() {
            return refuse(Refusal::AppendOnBucket);
        }
        let format = options.format(FeedFormat::from_path(&key))?;
        Ok(Self {
            destination: Destination::Gcs {
                bucket: bucket.to_owned(),
                key,
            },
            format,
        })
    }

    /// `nats://host[:port]/subject` — one message per item.
    fn parse_nats(url: &Url, options: &Options) -> Result<Self> {
        // `host_str` gives an IPv6 literal with its brackets, `[::1]`, which
        // is the form the server address below needs.
        let host = url.host_str().unwrap_or_default();
        if host.is_empty() {
            return refuse(Refusal::NoNatsHost);
        }
        let subject = decode(url.path().trim_start_matches('/'), Part::Subject)?;
        if subject.is_empty() {
            return refuse(Refusal::NoSubject);
        }
        check_subject(&subject)?;
        // A format is a property of a document, and a message transport has
        // none. JSON Lines is the one format whose unit is one item, so it is
        // the one accepted; CSV and XML are refused rather than published as a
        // header message and a trailer message.
        if let Some(given) = options.raw("format") {
            let format = FeedFormat::parse(given)?;
            if format != FeedFormat::JsonLines {
                return Err(per_message_refusal(format));
            }
        }
        if options.raw("append").is_some() {
            return refuse(Refusal::AppendOnNats);
        }
        // `port_or_known_default()` knows nothing of `nats`, a scheme the URL
        // standard does not define, so the NATS default is named here.
        let port = url.port().unwrap_or(DEFAULT_NATS_PORT);
        Ok(Self {
            destination: Destination::Nats {
                server: format!("nats://{host}:{port}"),
                subject,
            },
            format: FeedFormat::JsonLines,
        })
    }
}

/// Whether a command-line value names a feed URI rather than a path.
///
/// See [`Feed::parse_or_path`] for why the answer is "only these four".
/// `str::get(..n)` returns `None` instead of panicking when `n` is past the
/// end or inside a multi-byte character, so a short or non-ASCII value is
/// simply not a match.
fn names_a_feed_uri(value: &str) -> bool {
    value.eq_ignore_ascii_case("stdout:")
        || ["file://", "gs://", "nats://"].iter().any(|prefix| {
            value
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
}

/// The refusal for a format that cannot be framed one item per message.
///
/// Shared by the parser and by `NatsExporter::new`, so a program building the
/// exporter in code is told the same thing as a settings file.
pub(crate) fn per_message_refusal(format: FeedFormat) -> Error {
    Refusal::PerMessage(format).into()
}

/// The schemes this module knows, as something a message may name.
///
/// A message names the scheme through this rather than through the text of
/// the URI, so a scheme nobody recognises — which could be anything at all,
/// including a secret pasted in the wrong place — is never repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scheme {
    /// `stdout:`
    Stdout,
    /// `file:`
    File,
    /// `gs:`
    Gs,
    /// `nats:`
    Nats,
    /// Anything else.
    Unknown,
}

/// Every scheme this module serves: the scheme, its name as written before
/// the `:`, how a destination of it begins, and the Cargo feature it needs.
///
/// `Scheme::named`, what a message calls a scheme, and the refusals of an
/// unknown scheme and of a missing feature read this one table, where each
/// was a list of its own kept by hand.
const SCHEMES: [(Scheme, &str, &str, Option<Feature>); 4] = [
    (Scheme::Stdout, "stdout", "stdout:", None),
    (Scheme::File, "file", "file://", None),
    (Scheme::Gs, "gs", "gs://", Some(Feature::Gcs)),
    (Scheme::Nats, "nats", "nats://", Some(Feature::Nats)),
];

impl Scheme {
    /// The scheme a URI's scheme text names. URL schemes are
    /// case-insensitive, so this is too.
    fn named(text: &str) -> Self {
        SCHEMES
            .iter()
            .find(|(_, name, _, _)| name.eq_ignore_ascii_case(text))
            .map_or(Self::Unknown, |(scheme, _, _, _)| *scheme)
    }

    /// Its name in [`SCHEMES`], or nothing for an unknown scheme.
    fn name(self) -> &'static str {
        SCHEMES
            .iter()
            .find(|(scheme, _, _, _)| *scheme == self)
            .map_or("", |(_, name, _, _)| name)
    }
}

/// `nats: ` and so on, or nothing for an unknown scheme, ready to put in front
/// of "feed destination".
impl fmt::Display for Scheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            "" => Ok(()),
            name => write!(formatter, "{name}: "),
        }
    }
}

/// Writes `choices` as a list a sentence can end with: `a, b or c`.
fn write_choices<'a>(
    formatter: &mut fmt::Formatter<'_>,
    choices: impl ExactSizeIterator<Item = &'a str>,
) -> fmt::Result {
    let last = choices.len().saturating_sub(1);
    for (at, choice) in choices.enumerate() {
        let separator = match at {
            0 => "",
            _ if at == last => " or ",
            _ => ", ",
        };
        formatter.write_str(separator)?;
        formatter.write_str(choice)?;
    }
    Ok(())
}

/// Where in a URI a credential was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// `user:password@` or `token@` before the host.
    BeforeHost,
    /// A `%` in the host, bucket or port.
    EscapedAuthority,
    /// A `:` in the authority not followed by a port number.
    ColonInAuthority,
    /// A query option whose name marks it as a credential.
    QueryOption,
    /// A `#fragment`.
    Fragment,
    /// A `%`-escaped `?` or `#` in the path.
    EscapedDelimiter,
}

/// A part of a destination whose `%`-escapes are decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// A Google Cloud Storage object name.
    ObjectName,
    /// A NATS subject.
    Subject,
}

/// A Cargo feature a scheme needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feature {
    /// `gcs`, for `gs:`.
    Gcs,
    /// `nats`, for `nats:`.
    Nats,
}

/// Why a feed destination was refused, as a value that cannot hold the
/// destination.
///
/// Every error this module returns is one of these turned into text, and
/// that is the whole of the defence against echoing a URI: the variants carry
/// only other enums and `url::ParseError`, whose description is fixed text, so
/// there is nothing in a `Refusal` a secret could be copied from. `Copy` makes
/// that a compiler rule rather than a convention, because a `String` field is
/// not `Copy`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Refusal {
    /// `?format=` names no format.
    UnknownFormat,
    /// The text does not parse as a URI.
    NotAUri(url::ParseError),
    /// A scheme this module does not serve.
    UnknownScheme,
    /// A credential, found in a destination of the given scheme.
    Credential(Scheme, Place),
    /// `stdout:` with a host or path.
    StdoutAddressed,
    /// `file:` not written as `file://`.
    FileWithoutSlashes,
    /// A `file:` URI that is not an absolute local path.
    FileNotLocal,
    /// `gs:` with no bucket.
    NoBucket,
    /// `gs:` with a port on the bucket.
    BucketPort,
    /// A bucket name Google Cloud Storage would reject.
    InvalidBucket,
    /// A decoded part that is not UTF-8.
    NotUtf8(Part),
    /// `gs:` with a bucket but no object.
    NoObject,
    /// An object name with an empty segment.
    EmptyObjectSegment,
    /// `?append=` on a bucket.
    AppendOnBucket,
    /// `nats:` with no host.
    NoNatsHost,
    /// `nats:` with no subject.
    NoSubject,
    /// A subject with a `/`.
    SubjectSlash,
    /// A subject with an empty token.
    SubjectEmptyToken,
    /// A subject with whitespace.
    SubjectWhitespace,
    /// A subject with a wildcard.
    SubjectWildcard,
    /// A document format on a message transport.
    PerMessage(FeedFormat),
    /// `?append=` on NATS.
    AppendOnNats,
    /// An option the scheme does not take.
    UnknownOption(Scheme),
    /// An option given twice.
    RepeatedOption,
    /// `?append=` that is not a boolean.
    AppendNotBoolean,
    /// A bucket object for a crawl that resumes.
    CannotAppendObject,
    /// A scheme whose feature this build lacks.
    MissingFeature(Feature),
    /// Two feeds of one crawl writing to one destination: what kind, and the
    /// earlier and the later entry.
    SameDestination(Shared, Entry, Entry),
    /// A regular file in a format that cannot be added to, for a crawl that
    /// resumes.
    CannotAppendDocument(FeedFormat),
}

impl fmt::Display for Refusal {
    // Each arm writes fixed text, and the only values interpolated are this
    // module's own enums and consts. A `write!` here that took a `&str` from
    // a URI would need a field to take it from, and there is none.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per refusal; splitting the table would part each message from its variant"
    )]
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnknownFormat => {
                formatter.write_str("unknown feed format in ?format=; expected ")?;
                write_choices(formatter, FORMATS.iter().map(|(format, _)| format.name()))
            }
            Self::NotAUri(reason) => write!(
                formatter,
                "a feed destination is not a valid URI ({reason}); write it as stdout:, \
                 file:///absolute/path.jsonl, gs://bucket/key.jsonl or nats://host/subject"
            ),
            Self::UnknownScheme => {
                formatter.write_str("unknown feed scheme; expected ")?;
                write_choices(formatter, SCHEMES.iter().map(|(_, _, written, _)| *written))
            }
            Self::Credential(scheme, place) => {
                let place = match place {
                    Place::BeforeHost => "before the host, as `user:password@` or `token@`",
                    Place::EscapedAuthority => {
                        "hidden behind a %-escape in the host, bucket or port, which no valid \
                         name or port needs (`user%3Apassword%40host` is `user:password@host` to \
                         anything that decodes it)"
                    }
                    Place::ColonInAuthority => {
                        "after a colon in the host that is not followed by a port number, the \
                         shape of `user:password`"
                    }
                    Place::QueryOption => {
                        "in a query option whose name marks it as one (such as ?token=, \
                         ?password= or ?key=)"
                    }
                    Place::Fragment => {
                        "possibly, in a `#fragment`, which no feed destination takes"
                    }
                    Place::EscapedDelimiter => {
                        "possibly, after a %-escaped `?` or `#` in the path, which would hide a \
                         query option or a fragment from the check for them"
                    }
                };
                let instead = match scheme {
                    Scheme::Nats => format!(
                        "set {NATS_CREDS} to a credentials file, or {NATS_TOKEN}, or {NATS_USER} \
                         and {NATS_PASSWORD}"
                    ),
                    Scheme::Gs => format!(
                        "set {GOOGLE_APPLICATION_CREDENTIALS} to a credentials file, or rely on \
                         application default credentials"
                    ),
                    Scheme::Stdout | Scheme::File | Scheme::Unknown => {
                        "this kind of destination takes no credential at all".to_owned()
                    }
                };
                write!(
                    formatter,
                    "a credential was found in a {scheme}feed destination, {place}. A \
                     destination is configuration that ends up in settings files, shell history \
                     and logs, so the credential must move to the environment: {instead}"
                )
            }
            Self::StdoutAddressed => formatter.write_str(
                "the stdout: feed destination takes no path or host; write it as `stdout:`",
            ),
            Self::FileWithoutSlashes => formatter.write_str(
                "a file: feed destination must be an absolute path written as \
                 `file:///absolute/path.jsonl`; for a path relative to the working directory, \
                 give the path itself rather than a URI",
            ),
            Self::FileNotLocal => formatter.write_str(
                "a file: feed destination must be an absolute path on this machine; write it as \
                 `file:///absolute/path.jsonl`",
            ),
            Self::NoBucket => formatter
                .write_str("the gs: feed destination needs a bucket: `gs://bucket/key.jsonl`"),
            Self::BucketPort => formatter.write_str(
                "the bucket in a gs: feed destination has a port; a bucket is a name, not a \
                 server, so write it as `gs://bucket/key.jsonl`",
            ),
            Self::InvalidBucket => formatter.write_str(
                "the bucket name in a gs: feed destination is not a valid Google Cloud Storage \
                 bucket name: use 3 to 222 lowercase letters, digits, dashes, underscores or \
                 dots, starting and ending with a letter or digit",
            ),
            Self::NotUtf8(part) => write!(
                formatter,
                "the {} in a feed destination is not valid UTF-8 once its %-escapes are decoded",
                match part {
                    Part::ObjectName => "object name",
                    Part::Subject => "NATS subject",
                }
            ),
            Self::NoObject => formatter.write_str(
                "the gs: feed destination names a bucket but no object; write it as \
                 `gs://bucket/items.jsonl`",
            ),
            Self::EmptyObjectSegment => formatter.write_str(
                "the object name in a gs: feed destination has an empty segment or ends in `/`; \
                 name one object, as in `exports/items.jsonl`",
            ),
            Self::AppendOnBucket => formatter.write_str(
                "?append= does not apply to a gs: feed: a blob store has no append, and the unit \
                 it takes is the whole object",
            ),
            Self::NoNatsHost => formatter
                .write_str("the nats: feed destination needs a host: `nats://host/subject`"),
            Self::NoSubject => formatter.write_str(
                "the nats: feed destination names a server but no subject; write it as \
                 `nats://host/items.scraped`",
            ),
            Self::SubjectSlash => formatter.write_str(
                "the NATS subject in a nats: feed destination contains a slash; NATS subjects \
                 are separated by dots, as in `items.scraped`",
            ),
            Self::SubjectEmptyToken => formatter.write_str(
                "the NATS subject in a nats: feed destination has an empty token: two dots \
                 together, or a dot at either end",
            ),
            Self::SubjectWhitespace => formatter.write_str(
                "the NATS subject in a nats: feed destination contains whitespace, which NATS \
                 does not allow",
            ),
            Self::SubjectWildcard => formatter.write_str(
                "the NATS subject in a nats: feed destination contains a wildcard; a subscriber \
                 may use `*` and `>`, a publisher must name one subject",
            ),
            Self::PerMessage(format) => write!(
                formatter,
                "the {name} format does not apply to a nats: feed: each item is published as one \
                 message holding one JSON object, and {name} needs a document — a header before \
                 the first item or a root element around them all — which would arrive at \
                 consumers as messages of their own; use jsonlines, or export {name} to a file \
                 or a bucket",
                name = format.name()
            ),
            Self::AppendOnNats => formatter
                .write_str("?append= does not apply to a nats: feed: there is no file to add to"),
            Self::UnknownOption(scheme) => write!(
                formatter,
                "unknown option on a {}feed destination, not repeated here in case it is a value \
                 pasted in the wrong place; {}; see docs/crawler/feed-exports.rst",
                scheme,
                match scheme {
                    Scheme::File => "this destination takes ?format= and ?append=",
                    Scheme::Nats => "this destination takes only ?format=jsonlines",
                    Scheme::Stdout | Scheme::Gs => "this destination takes only ?format=",
                    Scheme::Unknown => "this destination takes no options",
                }
            ),
            Self::RepeatedOption => formatter.write_str(
                "an option is given twice in a feed destination; give each of ?format= and \
                 ?append= at most once",
            ),
            Self::AppendNotBoolean => {
                formatter.write_str("?append= is not a boolean; write true or false")
            }
            Self::CannotAppendObject => formatter.write_str(
                "a gs: feed destination cannot be appended to: an object is replaced whole, so a \
                 resumed crawl would overwrite the items an earlier run uploaded; give each run \
                 its own object name, or export to a file",
            ),
            Self::MissingFeature(feature) => {
                let scheme = SCHEMES
                    .iter()
                    .find(|(_, _, _, needs)| *needs == Some(feature))
                    .map_or("", |(_, name, _, _)| name);
                let feature = match feature {
                    Feature::Gcs => "gcs",
                    Feature::Nats => "nats",
                };
                write!(
                    formatter,
                    "a {scheme}: feed destination needs the `{feature}` cargo feature, which this \
                     build was compiled without; rebuild with it enabled (for the gns binary, \
                     `cargo build -p gns --features {feature}`)"
                )
            }
            Self::SameDestination(shared, earlier, later) => {
                let (destination, consequence, remedy) = match shared {
                    Shared::Stdout => (
                        "standard output",
                        "the two would write into one stream, interleaved, and a CSV header or an \
                         XML root element would land in the middle of the other feed's items",
                        "keep one stdout: feed and send the others to files",
                    ),
                    Shared::File => (
                        "file",
                        "each would write the file from its start, so one feed's output would \
                         overwrite the other's and items would be lost. Two paths name one file \
                         when they are equal once made absolute and their directory is resolved, \
                         `.`, `..` and symbolic links included",
                        "give each feed its own file",
                    ),
                    Shared::Object => (
                        "gs: object",
                        "each upload replaces the object whole, so only one feed's items would \
                         remain",
                        "give each feed its own object name",
                    ),
                    Shared::Subject => (
                        "NATS subject on the same server",
                        "every consumer would receive each item twice, and nothing a nats: feed \
                         can be given would make the two publish anything different",
                        "keep one of them, or publish the other on a subject of its own",
                    ),
                };
                write!(
                    formatter,
                    "{later} writes to the same {destination} as {earlier}: {consequence}; \
                     {remedy}"
                )
            }
            Self::CannotAppendDocument(format) => write!(
                formatter,
                "a file feed in the {name} format cannot serve a crawl that can resume: a resumed \
                 crawl adds to the file, and a document in the {name} format cannot be added to \
                 once a run has finished it, so the resumed run would be refused when it reopened \
                 the file; use jsonlines or csv, or give each run its own file",
                name = format.name()
            ),
        }
    }
}

/// The one way a [`Refusal`] becomes the crate's error.
///
/// `?` calls this, so a function returning [`Result`] can use `?` on a
/// `Result<_, Refusal>`.
impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Config(refusal.to_string())
    }
}

/// `Err` of a refusal, for the common `return refuse(...)`.
fn refuse<T>(refusal: Refusal) -> Result<T> {
    Err(refusal.into())
}

/// Substrings of a query key that mark its value as a credential.
///
/// Matched as substrings of the lowercased key, so `access_token`,
/// `X-Goog-Signature`, `api_key` and `username` are all caught by one entry.
/// Deliberately broad: refusing a harmless option costs a clear message, and
/// accepting a credential costs a secret in a settings file. No option this
/// parser understands contains any of these.
const CREDENTIAL_KEY_PARTS: &[&str] = &[
    "token", "pass", "pwd", "secret", "key", "cred", "auth", "jwt", "seed", "sig", "user",
];

/// Refuses a credential in a URI's authority, read from the raw text.
///
/// # Why the raw text, and why before parsing
///
/// The `url` crate fills `username()` and `password()` only from a literal
/// `@`, and treats `crawler%3Asecret%40nats.internal` as a *host*: the
/// password then sails into the server address, the log line that names it
/// and every connection error. Looking at what the parser produced cannot
/// catch that, because the parser has already decided it is not a
/// credential. So the authority is read here from the string as written:
///
/// * **Any `%` is refused.** No valid DNS name, IP literal, bucket name or
///   port needs a percent-escape, so refusing all of them loses nothing and
///   removes every way to hide a delimiter. It also means the decoded
///   authority is the raw one, so the two checks below see what any later
///   decoder would.
/// * **Any `@` is refused**, whether or not the string parses: the URL
///   standard gives `file:` no user information, so `file://user:pw@host/x`
///   is no URI at all, but it is still a credential in a destination.
/// * **A `:` is allowed in one place only**: before a port made of digits,
///   after the host or after a bracketed IPv6 literal such as `[::1]:4222`.
///   Anything else is the `user:password` shape.
///
/// Only a string that starts with a plain scheme and `://` has an authority
/// to check; `stdout:` and `file:items.jsonl` do not. The text is first
/// trimmed of what the URL parser itself ignores — leading and trailing
/// control characters and spaces, and tabs and newlines anywhere — so that
/// `" nats://…"` or a newline inside the host is examined the way it will be
/// parsed. Where the two readings could still differ (a `\` in a `file:`
/// authority, which the parser treats as a slash), this errs toward
/// refusing.
fn refuse_credentials_in_authority(raw: &str) -> Result<()> {
    let cleaned: String = raw
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let Some((scheme_text, rest)) = cleaned.split_once("://") else {
        return Ok(());
    };
    let plain = scheme_text
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && scheme_text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !plain {
        return Ok(());
    }
    let scheme = Scheme::named(scheme_text);
    // The authority ends at the first `/`, `?` or `#`, as the URL standard
    // says for every scheme.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return refuse(Refusal::Credential(scheme, Place::BeforeHost));
    }
    if authority.contains('%') {
        return refuse(Refusal::Credential(scheme, Place::EscapedAuthority));
    }
    // The text after the port separator, if there is one: after the closing
    // bracket of an IPv6 literal, whose own colons are part of the address,
    // or after the first colon of anything else. An unclosed bracket, or
    // something other than a colon after one, is left to the parser, which
    // refuses it as not a URI.
    let port = match authority.strip_prefix('[') {
        Some(literal) => match literal.split_once(']') {
            Some((_, tail)) => tail.strip_prefix(':'),
            None => return Ok(()),
        },
        None => authority.split_once(':').map(|(_, port)| port),
    };
    // An empty port (`host:`) is one the URL standard allows and ignores. A
    // second colon, or anything but digits, is not a port at all.
    if port.is_some_and(|port| !port.bytes().all(|byte| byte.is_ascii_digit())) {
        return refuse(Refusal::Credential(scheme, Place::ColonInAuthority));
    }
    Ok(())
}

/// Refuses a URI that carries a credential anywhere the parsed URI shows one.
///
/// Runs after [`refuse_credentials_in_authority`], and repeats its `@` and
/// `%` checks on what the parser produced, for the strings that check could
/// not read an authority from (a scheme preceded by something the parser
/// strips, say). The query, fragment and path checks can only happen here.
fn refuse_credentials(url: &Url, scheme: Scheme) -> Result<()> {
    let place = if !url.username().is_empty() || url.password().is_some() {
        Some(Place::BeforeHost)
    } else if url.host_str().is_some_and(|host| host.contains('%')) {
        // The parser itself escapes a non-ASCII opaque host this way, so a
        // `nats://hôst` lands here too. That is a refusal of a host no NATS
        // server has, with a message that overstates it, and it is kept
        // simple on purpose: one rule, no `%` in a host, with no exceptions
        // to reason about.
        Some(Place::EscapedAuthority)
    } else if url.query_pairs().any(|(key, _)| {
        let key = key.to_ascii_lowercase();
        CREDENTIAL_KEY_PARTS.iter().any(|part| key.contains(part))
    }) {
        Some(Place::QueryOption)
    } else if url.fragment().is_some() {
        // A fragment has no meaning for any destination here, and
        // `#access_token=...` is a well-known way to carry one.
        Some(Place::Fragment)
    } else if percent_decode_str(url.path())
        .decode_utf8_lossy()
        .contains(['?', '#'])
    {
        // The path is where the destination's *name* lives — an object name,
        // a subject, a file path — and a name is shown in logs by design, so
        // it cannot be searched for secrets: `user@example.com/items.jsonl`
        // is a fine object name and `2026-09-11T10:00/items.jsonl` a fine
        // file name, which is why `@` and `:` are allowed there.
        //
        // What *can* be refused is text shaped to slip past the other checks.
        // A literal `?` or `#` would have started the query or fragment, so a
        // decoded one came from `%3F` or `%23`: `items.jsonl%3Ftoken%3D…` is a
        // query option the query check never saw, sitting in the object name.
        // One decode is what every consumer of a name applies, so an escape
        // escaped twice stays literal text everywhere and is not a hidden
        // delimiter anywhere.
        Some(Place::EscapedDelimiter)
    } else {
        None
    };
    place.map_or(Ok(()), |place| refuse(Refusal::Credential(scheme, place)))
}

/// Decodes the `%`-escapes in one part of a URI.
fn decode(raw: &str, part: Part) -> Result<String> {
    percent_decode_str(raw)
        .decode_utf8()
        .map(Cow::into_owned)
        .map_err(|_| Refusal::NotUtf8(part).into())
}

/// Checks a Google Cloud Storage bucket name.
///
/// Checked here rather than left to the service because a bad name is a typo
/// found by reading the settings, and the service only finds it after a site
/// has been crawled. The rule: 3 to 222 characters of lowercase letters,
/// digits, `-`, `_` and `.`, starting and ending with a letter or digit.
///
/// `GcsStorage::new` calls it too, so a bucket named in code is held to the
/// same rule as one in a `gs:` URI. It once took any name, and a name a
/// program built with a token in it went into the storage's target, which
/// open's messages and the logs repeat.
pub(super) fn check_bucket(bucket: &str) -> Result<()> {
    let allowed = bucket
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'));
    let ends_ok = bucket
        .chars()
        .next()
        .zip(bucket.chars().last())
        .is_some_and(|(first, last)| first.is_ascii_alphanumeric() && last.is_ascii_alphanumeric());
    if allowed && ends_ok && (3..=222).contains(&bucket.len()) {
        return Ok(());
    }
    refuse(Refusal::InvalidBucket)
}

/// Checks an object name has no empty segment.
///
/// `a//b` and a trailing `/` parse as URIs and fail at open against a real
/// bucket, which is after the crawl has been set going. Dot segments never get
/// this far: URL parsing resolves `a/../b` to `b`, as the URL standard defines,
/// so the object named is the one the URI resolves to.
fn check_object_name(key: &str) -> Result<()> {
    if key.split('/').any(str::is_empty) {
        return refuse(Refusal::EmptyObjectSegment);
    }
    Ok(())
}

/// Checks a NATS subject is one a publisher can use.
///
/// Every refusal here is a subject that publishes somewhere nobody listens —
/// the crawl looks fine and no consumer ever sees an item — or one the server
/// rejects only after the crawl has begun.
fn check_subject(subject: &str) -> Result<()> {
    // `items/scraped` is the mistake a URI invites.
    if subject.contains('/') {
        return refuse(Refusal::SubjectSlash);
    }
    for token in subject.split('.') {
        if token.is_empty() {
            return refuse(Refusal::SubjectEmptyToken);
        }
        if token.chars().any(char::is_whitespace) {
            return refuse(Refusal::SubjectWhitespace);
        }
        if token.contains('*') || token.contains('>') {
            return refuse(Refusal::SubjectWildcard);
        }
    }
    Ok(())
}

/// The `?key=value` options of one feed URI, and which have been read.
///
/// The "which have been read" half is what makes an unknown key an error
/// without every scheme listing the keys it does not accept: each scheme takes
/// what applies to it, and [`Options::reject_unused`] reports the rest.
struct Options {
    /// Every option, keys lowercased, in the order they appeared.
    pairs: Vec<(String, String)>,
    /// Keys some scheme has taken.
    ///
    /// `std::cell::RefCell` gives interior mutability: the reading methods
    /// take `&self`, because they read, yet they have to record that they
    /// read. Without it every call site would need `&mut`, which would spread
    /// through the parsing functions for no gain.
    used: std::cell::RefCell<Vec<String>>,
}

impl Options {
    /// Collects the query string of a URI, refusing a key given twice.
    ///
    /// `?format=csv&format=xml` has no right answer, and taking either one
    /// silently is a guess.
    fn collect(url: &Url) -> Result<Self> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (key, value) in url.query_pairs() {
            let key = key.to_ascii_lowercase();
            if pairs.iter().any(|(seen, _)| *seen == key) {
                return refuse(Refusal::RepeatedOption);
            }
            pairs.push((key, value.into_owned()));
        }
        Ok(Self {
            pairs,
            used: std::cell::RefCell::new(Vec::new()),
        })
    }

    /// The raw value of one option, marking it read.
    fn raw(&self, key: &str) -> Option<&str> {
        let found = self
            .pairs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str());
        if found.is_some() {
            self.used.borrow_mut().push(key.to_owned());
        }
        found
    }

    /// `?format=`, or the given fallback.
    fn format(&self, fallback: FeedFormat) -> Result<FeedFormat> {
        self.raw("format").map_or(Ok(fallback), FeedFormat::parse)
    }

    /// `?append=`, defaulting to `false`.
    fn append(&self) -> Result<bool> {
        match self.raw("append").map(str::to_ascii_lowercase).as_deref() {
            None | Some("false" | "0" | "no") => Ok(false),
            Some("true" | "1" | "yes") => Ok(true),
            Some(_) => refuse(Refusal::AppendNotBoolean),
        }
    }

    /// Reports any option the scheme did not take.
    ///
    /// A typo that parsed is the failure this prevents: `?formatt=csv` would
    /// leave a `.csv` file full of JSON Lines, and nothing would have said a
    /// word about it. The message lists the options the scheme *does* take
    /// rather than quoting the one it does not, so a typo is still found at a
    /// glance while a secret pasted in as an option name is not repeated.
    fn reject_unused(&self, scheme: Scheme) -> Result<()> {
        let used = self.used.borrow();
        let unknown = self
            .pairs
            .iter()
            .any(|(key, _)| !used.iter().any(|seen| seen == key));
        if unknown {
            return refuse(Refusal::UnknownOption(scheme));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::creds::generated_secret;
    use super::*;

    /// Parses, or panics naming the URI, so a test body stays readable.
    fn parsed(uri: &str) -> Feed {
        match Feed::parse(uri) {
            Ok(feed) => feed,
            Err(err) => panic!("{uri} should have parsed: {err}"),
        }
    }

    /// The error message for a URI that must be refused.
    fn refused(uri: &str) -> String {
        match Feed::parse(uri) {
            Ok(feed) => panic!("{uri} should have been refused, got {feed:?}"),
            Err(err) => err.to_string(),
        }
    }

    /// Proves each scheme reaches its own backend with the target pulled out
    /// of the right part of the URI.
    ///
    /// Get the split wrong — a GCS key taken with its leading slash, a NATS
    /// port lost — and the crawl writes to an object called `/items.jsonl` or
    /// connects to the wrong port, both of which fail only against a real
    /// service.
    #[test]
    fn the_scheme_selects_the_backend() {
        assert_eq!(parsed("stdout:").destination(), &Destination::Stdout);
        assert_eq!(
            parsed("file:///var/data/items.jsonl").destination(),
            &Destination::File {
                path: PathBuf::from("/var/data/items.jsonl"),
                append: false,
            }
        );
        assert_eq!(
            parsed("gs://my-bucket/2026/items%20today.jsonl").destination(),
            &Destination::Gcs {
                bucket: "my-bucket".to_owned(),
                key: "2026/items today.jsonl".to_owned(),
            },
            "the bucket is the host and the key is the decoded path without its slash"
        );
        assert_eq!(
            parsed("nats://nats.internal/items.scraped").destination(),
            &Destination::Nats {
                server: "nats://nats.internal:4222".to_owned(),
                subject: "items.scraped".to_owned(),
            },
            "an absent port must become the NATS default, not none"
        );
        assert_eq!(
            parsed("nats://127.0.0.1:4333/items").destination(),
            &Destination::Nats {
                server: "nats://127.0.0.1:4333".to_owned(),
                subject: "items".to_owned(),
            },
            "and a given port must be kept"
        );
        assert!(
            refused("redis://host/key").contains("unknown feed scheme"),
            "an unknown scheme must be named"
        );
    }

    /// Proves an IPv6 literal is read as a host, with or without a port,
    /// while the colons inside it are not mistaken for `user:password`.
    ///
    /// The credential check refuses a `:` in the authority that is not the
    /// port separator; a check that forgot the brackets would refuse every
    /// IPv6 server, and one that trusted them blindly would let
    /// `[::1]:password` through.
    #[test]
    fn an_ipv6_host_is_a_host_and_its_colons_are_not_a_credential() {
        assert_eq!(
            parsed("nats://[::1]:4222/items").destination(),
            &Destination::Nats {
                server: "nats://[::1]:4222".to_owned(),
                subject: "items".to_owned(),
            },
            "a bracketed literal with a port"
        );
        assert_eq!(
            parsed("nats://[2001:db8::7]/items").destination(),
            &Destination::Nats {
                server: "nats://[2001:db8::7]:4222".to_owned(),
                subject: "items".to_owned(),
            },
            "and without one, taking the default"
        );
        let secret = generated_secret();
        let message = refused(&format!("nats://[::1]:{secret}/items"));
        assert!(
            message.contains("credential was found") && !message.contains(&secret),
            "text after the literal that is not a port is the user:password shape: {message}"
        );
        assert!(
            refused("nats://[::1/items").contains("not a valid URI"),
            "an unclosed literal is malformed, not a credential"
        );
    }

    /// Proves the extension picks the serialiser and `?format=` overrides it.
    ///
    /// Without the inference, `gs://bucket/items.csv` would hold JSON Lines
    /// under a `.csv` name, and the mistake would surface only when somebody
    /// opened the file in a spreadsheet.
    #[test]
    fn the_extension_picks_the_format_and_the_option_overrides_it() {
        assert_eq!(
            parsed("file:///tmp/a.jsonl").format(),
            FeedFormat::JsonLines
        );
        // The name decoded is the file written, and the one guessed from.
        assert_eq!(parsed("file:///tmp/a%2Ecsv").format(), FeedFormat::Csv);
        assert_eq!(parsed("file:///tmp/a.csv").format(), FeedFormat::Csv);
        assert_eq!(parsed("gs://bucket/a.xml").format(), FeedFormat::Xml);
        assert_eq!(
            parsed("file:///tmp/a.CSV").format(),
            FeedFormat::Csv,
            "the extension must not be case-sensitive"
        );
        assert_eq!(
            parsed("file:///tmp/v1.5/items").format(),
            FeedFormat::JsonLines,
            "a dot in a directory is not an extension"
        );
        assert_eq!(
            parsed("file:///tmp/items.txt?format=xml").format(),
            FeedFormat::Xml,
            "an explicit format must win over the extension"
        );
        assert_eq!(parsed("stdout:?format=csv").format(), FeedFormat::Csv);
        assert!(
            refused("file:///tmp/a?format=csvv").contains("unknown feed format"),
            "a misspelt format must be refused, not silently defaulted"
        );
    }

    /// Proves a credential written into a feed URI is refused, wherever in
    /// the URI it is and whatever the scheme, and that the refusal repeats
    /// neither the credential nor the URI.
    ///
    /// A URI lives in a settings file, and a settings file lives in version
    /// control. `nats://user:secret@host/items` there is a password
    /// committed, and an error that echoed it would put it in the CI log too.
    #[test]
    fn a_credential_in_a_uri_is_refused_without_being_echoed() {
        let secret = generated_secret();
        let cases = [
            (
                format!("nats://crawler:{secret}@nats.internal/items"),
                NATS_CREDS,
            ),
            (format!("nats://{secret}@nats.internal/items"), NATS_TOKEN),
            (
                format!("nats://nats.internal/items?token={secret}"),
                NATS_USER,
            ),
            (
                format!("nats://nats.internal/items?password={secret}"),
                NATS_PASSWORD,
            ),
            (
                format!("gs://bucket/key.jsonl?key={secret}"),
                GOOGLE_APPLICATION_CREDENTIALS,
            ),
            (
                format!("gs://bucket/key.jsonl?X-Goog-Signature={secret}"),
                GOOGLE_APPLICATION_CREDENTIALS,
            ),
            (
                format!("gs://sa:{secret}@bucket/key.jsonl"),
                GOOGLE_APPLICATION_CREDENTIALS,
            ),
            (
                format!("file://user:{secret}@localhost/tmp/a.jsonl"),
                "no credential",
            ),
            (format!("stdout:?access_token={secret}"), "no credential"),
            (
                format!("nats://nats.internal/items?token:{secret}"),
                NATS_CREDS,
            ),
            (
                format!("nats://nats.internal/items#access_token={secret}"),
                NATS_CREDS,
            ),
            // The percent-escaped forms, which no check for a literal `@`
            // sees: the first was accepted, and put the password into the
            // server address that is logged when the crawl connects.
            (
                format!("nats://crawler%3A{secret}%40nats.internal/items"),
                NATS_CREDS,
            ),
            (
                format!("gs://sa%3A{secret}%40bucket/key.jsonl"),
                GOOGLE_APPLICATION_CREDENTIALS,
            ),
            (format!("nats://crawler:{secret}/items"), NATS_TOKEN),
            (
                format!("gs://bucket/key.jsonl%3Ftoken%3D{secret}"),
                GOOGLE_APPLICATION_CREDENTIALS,
            ),
        ];
        for (uri, instead) in cases {
            let message = refused(&uri);
            assert!(
                message.contains("credential was found") && message.contains("environment"),
                "a credential must be refused and sent to the environment: {message}"
            );
            assert!(
                !message.contains(&secret),
                "the refusal must not echo the secret: {message}"
            );
            assert!(
                message.contains(instead),
                "and must say what to use instead ({instead}): {message}"
            );
        }
    }

    /// Proves a URI too malformed to parse is not quoted in its error either.
    ///
    /// The check for credentials after parsing can only run on a URI that
    /// parses, so the parse failure is one place a secret could still slip
    /// into a message.
    #[test]
    fn a_malformed_uri_is_not_echoed() {
        let secret = generated_secret();
        let message = refused(&format!("nats://[{secret}/items"));
        assert!(
            message.contains("not a valid URI"),
            "the failure must still be explained: {message}"
        );
        assert!(
            !message.contains(&secret),
            "a malformed URI must not be quoted back: {message}"
        );
    }

    /// Proves an option is refused by the schemes it cannot mean anything to,
    /// which is the split between a byte sink and a message transport made
    /// enforceable.
    ///
    /// Accepting `?format=xml` on `nats:` and ignoring it is the quiet version
    /// of forcing a transport through a byte-stream sink: the user asked for
    /// XML, no XML happens, and nothing says so.
    #[test]
    fn an_option_the_scheme_cannot_honour_is_refused() {
        for format in ["csv", "xml"] {
            let message = refused(&format!("nats://host/items?format={format}"));
            assert!(
                message.contains("does not apply to a nats: feed")
                    && message.contains("one message"),
                "a document format on a message transport must be refused, saying why: {message}"
            );
        }
        assert_eq!(
            parsed("nats://host/items?format=jsonlines").format(),
            FeedFormat::JsonLines,
            "one JSON object per message is framed per message, so it is accepted"
        );
        assert!(refused("nats://host/items?append=true").contains("no file to add to"));

        let message = refused("gs://bucket/a.jsonl?append=true");
        assert!(
            message.contains("no append"),
            "a blob store takes whole objects: {message}"
        );

        assert_eq!(
            parsed("file:///tmp/a.jsonl?append=true").destination(),
            &Destination::File {
                path: PathBuf::from("/tmp/a.jsonl"),
                append: true,
            },
            "but a file does append"
        );
        assert!(
            refused("file:///tmp/a.jsonl?append=maybe").contains("not a boolean"),
            "and a non-boolean must be refused"
        );
    }

    /// Proves an unknown or repeated query key is an error rather than being
    /// ignored, the same rule `Settings` applies to unknown TOML keys.
    ///
    /// `?formatt=csv` that parsed would leave a file of JSON Lines named
    /// `.csv`, configured by somebody who believed they had asked for CSV.
    /// The message names the options the scheme takes, which is what makes
    /// the typo findable, and never the unknown key, which could be a value
    /// pasted into the wrong place.
    #[test]
    fn an_unknown_or_repeated_option_is_refused() {
        let message = refused("file:///tmp/a.jsonl?formatt=csv");
        assert!(
            message.contains("unknown option") && message.contains("?format="),
            "the options the scheme does take must be named: {message}"
        );
        assert!(
            !message.contains("formatt"),
            "and the unknown key must not be repeated: {message}"
        );
        assert!(
            refused("stdout:?colour=always").contains("unknown option"),
            "on every scheme"
        );
        assert!(
            refused("file:///tmp/a?format=csv&format=xml").contains("given twice"),
            "two answers to one question is not a choice to make silently"
        );
    }

    /// Proves a scheme used without the part it needs, or with a part the
    /// service would reject, is refused at parse time with a message showing
    /// what to write.
    ///
    /// These all fail at open against a real service otherwise, which is
    /// after the crawl has been set going.
    #[test]
    fn a_destination_the_service_would_reject_is_refused() {
        assert!(refused("gs://my-bucket").contains("no object"));
        assert!(refused("gs:///items.jsonl").contains("needs a bucket"));
        assert!(refused("gs://My_Bucket/items.jsonl").contains("bucket name"));
        assert!(refused("gs://ab/items.jsonl").contains("bucket name"));
        assert!(
            refused("gs://my-bucket:443/items.jsonl").contains("has a port"),
            "a port on a bucket must not be silently dropped"
        );
        assert!(refused("gs://bucket/a//b.jsonl").contains("empty"));
        assert_eq!(
            parsed("gs://bucket/a/../b.jsonl").destination(),
            &Destination::Gcs {
                bucket: "bucket".to_owned(),
                key: "b.jsonl".to_owned(),
            },
            "dot segments are resolved as the URL standard says, never sent as a name"
        );
        assert!(refused("gs://bucket/exports/").contains("ends in"));
        assert!(refused("nats://nats.internal").contains("no subject"));
        assert!(
            refused("nats://host/items/scraped").contains("separated by dots"),
            "a slash in a subject publishes where nobody is subscribed"
        );
        assert!(refused("nats://host/items..scraped").contains("empty token"));
        assert!(refused("nats://host/items.*").contains("wildcard"));
        assert!(refused("nats://host/items.%3E").contains("wildcard"));
        assert!(refused("nats://host/items%20scraped").contains("whitespace"));
        assert!(
            refused("file:items.jsonl").contains("absolute"),
            "a relative file URI has no meaning without a base"
        );
        assert!(refused("stdout://somewhere/else").contains("no path or host"));
    }

    /// Proves a name in the path may hold the characters real names hold,
    /// which is the other half of refusing only credential-shaped paths.
    ///
    /// An object named after an account (`user@example.com/…`) and a file
    /// named after a time (`…T10:00…`) are ordinary; refusing `@` or `:` in a
    /// path would break them to guard against a mistake nobody makes, since
    /// `user:password@` belongs before the host.
    #[test]
    fn a_name_keeps_the_characters_real_names_have() {
        assert_eq!(
            parsed("gs://bucket/crawler@example.com/items.jsonl").destination(),
            &Destination::Gcs {
                bucket: "bucket".to_owned(),
                key: "crawler@example.com/items.jsonl".to_owned(),
            }
        );
        assert_eq!(
            parsed("file:///tmp/2026-09-11T10:00/items.jsonl").destination(),
            &Destination::File {
                path: PathBuf::from("/tmp/2026-09-11T10:00/items.jsonl"),
                append: false,
            }
        );
        assert_eq!(
            parsed("gs://bucket/100%25/items.jsonl").destination(),
            &Destination::Gcs {
                bucket: "bucket".to_owned(),
                key: "100%/items.jsonl".to_owned(),
            },
            "an escaped percent sign is a character of the name"
        );
    }

    /// Proves a destination whose feature is off still parses and is refused
    /// when it is checked or built, naming the feature.
    ///
    /// The alternative — dropping it from the fan-out — is the worst outcome
    /// available: the crawl reports success and the bucket stays empty.
    #[test]
    fn a_destination_without_its_feature_names_the_feature() {
        let gcs = parsed("gs://bucket/items.jsonl");
        let nats = parsed("nats://host/items");
        #[cfg(not(feature = "gcs"))]
        {
            for outcome in [gcs.ensure_supported(), gcs.into_exporter().map(|_| ())] {
                let Err(err) = outcome else {
                    panic!("a gs: feed must not be accepted without the `gcs` feature");
                };
                assert!(
                    err.to_string().contains("`gcs` cargo feature"),
                    "the feature must be named: {err}"
                );
            }
        }
        #[cfg(feature = "gcs")]
        assert!(
            gcs.ensure_supported().is_ok() && gcs.into_exporter().is_ok(),
            "with the feature it must build"
        );
        #[cfg(not(feature = "nats"))]
        {
            for outcome in [nats.ensure_supported(), nats.into_exporter().map(|_| ())] {
                let Err(err) = outcome else {
                    panic!("a nats: feed must not be accepted without the `nats` feature");
                };
                assert!(
                    err.to_string().contains("`nats` cargo feature"),
                    "the feature must be named: {err}"
                );
            }
        }
        #[cfg(feature = "nats")]
        assert!(
            nats.ensure_supported().is_ok() && nats.into_exporter().is_ok(),
            "with the feature it must build"
        );
    }

    /// Proves the two destinations that existed before this parser come out
    /// of it as the exporters they always were, named the same way in logs.
    ///
    /// The migration is only worth anything if the old destinations go
    /// through the new parser rather than beside it; the names are what a
    /// user sees, so they are what must not have moved.
    #[test]
    fn the_existing_destinations_come_through_the_parser_unchanged() -> Result<()> {
        assert_eq!(
            parsed("stdout:").into_exporter()?.name(),
            "jsonlines->stdout",
            "`gns crawl start` with no --output must still be jsonlines->stdout"
        );
        assert_eq!(
            Feed::parse_or_path("/tmp/items.jsonl")?
                .into_exporter()?
                .name(),
            "jsonlines->file",
            "and --output PATH must still be jsonlines->file"
        );
        assert_eq!(
            parsed("file:///tmp/items.csv").into_exporter()?.name(),
            "csv->file"
        );
        Ok(())
    }

    /// Proves a bare path given to `--output` keeps meaning a JSON Lines file,
    /// whatever its name looks like, while a value that begins with one of the
    /// four known destinations is parsed as a URI.
    ///
    /// Scripts around the binary pass paths to `--output`; a rule broader than
    /// "one of these four" turned `out/a://b.jsonl` and `stdout:items.jsonl`,
    /// both files before feed URIs existed, into errors. A URI of a scheme
    /// this parser does not know was a path before too, and stays one.
    #[test]
    fn a_bare_path_stays_a_json_lines_file() -> Result<()> {
        for path in [
            "items.csv",
            "out/items.xml",
            r"C:\crawl\items.jsonl",
            "C://crawl/items.jsonl",
            "gs:items",
            "-",
            "out/a://b.jsonl",
            "stdout:items.jsonl",
            "stdout:?format=csv",
            " stdout:",
            "s3://bucket/items.jsonl",
            "gs:/bucket/items.jsonl",
        ] {
            match Feed::parse_or_path(path) {
                Ok(feed) => assert_eq!(
                    feed,
                    Feed::file(FeedFormat::JsonLines, path, false),
                    "{path} is a path, and a path is JSON Lines"
                ),
                Err(err) => panic!("{path} is a path, but was read as a URI and refused: {err}"),
            }
        }
        assert_eq!(
            Feed::parse_or_path("stdout:")?,
            Feed::stdout(FeedFormat::JsonLines)
        );
        assert_eq!(
            Feed::parse_or_path("STDOUT:")?,
            Feed::stdout(FeedFormat::JsonLines),
            "a scheme is case-insensitive"
        );
        assert_eq!(
            Feed::parse_or_path("file:///tmp/a.csv")?.format(),
            FeedFormat::Csv
        );
        assert_eq!(
            Feed::parse_or_path("GS://bucket/a.xml")?.format(),
            FeedFormat::Xml
        );
        assert!(
            Feed::parse_or_path("nats://host/items/scraped").is_err(),
            "a value that names a known destination is held to that destination's rules"
        );
        Ok(())
    }

    /// Proves what `--db` does to each destination: a file appends, a stream
    /// and a subject are unchanged, and a bucket object is refused.
    ///
    /// Accepting a bucket there would make a resumed crawl overwrite the
    /// object an interrupted run uploaded — the one thing `--db` exists to
    /// prevent — while reporting success.
    #[test]
    fn appending_refuses_an_object_and_keeps_a_file() -> Result<()> {
        assert_eq!(
            parsed("file:///tmp/a.jsonl").appending()?.destination(),
            &Destination::File {
                path: PathBuf::from("/tmp/a.jsonl"),
                append: true,
            }
        );
        assert_eq!(parsed("stdout:").appending()?, parsed("stdout:"));
        assert_eq!(
            parsed("nats://host/items").appending()?,
            parsed("nats://host/items")
        );
        let Err(err) = parsed("gs://bucket/items.jsonl").appending() else {
            panic!("an object cannot be appended to");
        };
        assert!(
            err.to_string().contains("cannot be appended"),
            "the refusal must say why: {err}"
        );
        // The format is asked too: XML in a regular file cannot be added to,
        // and on standard output there is nothing to add to.
        let Err(err) = parsed("file:///tmp/a.xml").appending() else {
            panic!("an XML file cannot be appended to");
        };
        assert!(
            err.to_string()
                .contains("xml format cannot serve a crawl that can resume"),
            "the refusal must say why: {err}"
        );
        assert_eq!(
            parsed("stdout:?format=xml").appending()?,
            parsed("stdout:?format=xml")
        );
        Ok(())
    }

    /// Every [`Refusal`], by number.
    ///
    /// There is deliberately no `_` arm. Adding a variant to `Refusal` stops
    /// this from compiling until the variant is numbered here, and numbering
    /// it means raising [`REFUSALS`], which fails
    /// `no_refusal_repeats_the_destination` until a witness for it is added.
    /// That chain is how the leak test is known to reach every error this
    /// module can build, rather than the ones somebody remembered.
    fn number(refusal: Refusal) -> usize {
        match refusal {
            Refusal::UnknownFormat => 0,
            Refusal::NotAUri(_) => 1,
            Refusal::UnknownScheme => 2,
            Refusal::Credential(_, Place::BeforeHost) => 3,
            Refusal::Credential(_, Place::EscapedAuthority) => 4,
            Refusal::Credential(_, Place::ColonInAuthority) => 5,
            Refusal::Credential(_, Place::QueryOption) => 6,
            Refusal::Credential(_, Place::Fragment) => 7,
            Refusal::Credential(_, Place::EscapedDelimiter) => 8,
            Refusal::StdoutAddressed => 9,
            Refusal::FileWithoutSlashes => 10,
            Refusal::FileNotLocal => 11,
            Refusal::NoBucket => 12,
            Refusal::BucketPort => 13,
            Refusal::InvalidBucket => 14,
            Refusal::NotUtf8(Part::ObjectName) => 15,
            Refusal::NotUtf8(Part::Subject) => 16,
            Refusal::NoObject => 17,
            Refusal::EmptyObjectSegment => 18,
            Refusal::AppendOnBucket => 19,
            Refusal::NoNatsHost => 20,
            Refusal::NoSubject => 21,
            Refusal::SubjectSlash => 22,
            Refusal::SubjectEmptyToken => 23,
            Refusal::SubjectWhitespace => 24,
            Refusal::SubjectWildcard => 25,
            Refusal::PerMessage(_) => 26,
            Refusal::AppendOnNats => 27,
            Refusal::UnknownOption(_) => 28,
            Refusal::RepeatedOption => 29,
            Refusal::AppendNotBoolean => 30,
            Refusal::CannotAppendObject => 31,
            Refusal::MissingFeature(Feature::Gcs) => 32,
            Refusal::MissingFeature(Feature::Nats) => 33,
            Refusal::SameDestination(Shared::Stdout, _, _) => 34,
            Refusal::SameDestination(Shared::File, _, _) => 35,
            Refusal::SameDestination(Shared::Object, _, _) => 36,
            Refusal::SameDestination(Shared::Subject, _, _) => 37,
            Refusal::CannotAppendDocument(_) => 38,
        }
    }

    /// How many numbers [`number`] hands out.
    const REFUSALS: usize = 39;

    /// Which public entry point a witness goes through.
    #[derive(Clone, Copy, Debug)]
    enum Via {
        /// [`Feed::parse`].
        Parse,
        /// [`Feed::parse_or_path`], as the command line calls it.
        CommandLine,
        /// [`Feed::parse`], then [`Feed::appending`], as a resumed crawl does.
        Resume,
        /// [`Feed::parse`], then [`Feed::ensure_supported`] and
        /// [`Feed::into_exporter`], as `Settings::validate` and the builder do.
        Build,
        /// [`Feed::parse`], then [`refuse_shared_destinations`] over two
        /// `feeds` entries holding it, as the builder resolves a crawl's feeds.
        Together,
    }

    /// Runs one witness through its entry point, returning what came out.
    fn outcome(via: Via, input: &str) -> Result<Feed> {
        match via {
            Via::Parse => Feed::parse(input),
            Via::CommandLine => Feed::parse_or_path(input),
            Via::Resume => Feed::parse(input)?.appending(),
            Via::Build => {
                let feed = Feed::parse(input)?;
                feed.ensure_supported()?;
                feed.clone().into_exporter()?;
                Ok(feed)
            }
            Via::Together => {
                let feed = Feed::parse(input)?;
                refuse_shared_destinations(&[
                    (Entry::Setting(0), &feed),
                    (Entry::Setting(1), &feed),
                ])?;
                Ok(feed)
            }
        }
    }

    /// The witnesses for `no_refusal_repeats_the_destination`: an entry
    /// point, a destination carrying the marker `s` in the component under
    /// test, and the refusal that destination must produce.
    #[expect(
        clippy::too_many_lines,
        reason = "a table with a row per way into each refusal reads best as one list"
    )]
    fn witnesses(s: &str) -> Vec<(Via, String, Refusal)> {
        vec![
            (
                Via::Parse,
                format!("file:///tmp/a?format={s}"),
                Refusal::UnknownFormat,
            ),
            (
                Via::Parse,
                format!("nats://[{s}/items"),
                Refusal::NotAUri(url::ParseError::InvalidIpv6Address),
            ),
            (
                Via::Parse,
                format!("nats://host:99999/{s}"),
                Refusal::NotAUri(url::ParseError::InvalidPort),
            ),
            (
                Via::Parse,
                format!("{s}://host/items"),
                Refusal::UnknownScheme,
            ),
            (
                Via::Parse,
                format!("nats://crawler:{s}@nats.internal/items"),
                Refusal::Credential(Scheme::Nats, Place::BeforeHost),
            ),
            (
                Via::Parse,
                format!("file://user:{s}@localhost/tmp/a.jsonl"),
                Refusal::Credential(Scheme::File, Place::BeforeHost),
            ),
            (
                Via::Parse,
                format!("{s}://user@host/items"),
                Refusal::Credential(Scheme::Unknown, Place::BeforeHost),
            ),
            (
                Via::Parse,
                format!("nats://crawler%3A{s}%40nats.internal/items"),
                Refusal::Credential(Scheme::Nats, Place::EscapedAuthority),
            ),
            (
                Via::CommandLine,
                format!("nats://crawler%3A{s}%40nats.internal/items"),
                Refusal::Credential(Scheme::Nats, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!("gs://sa%3A{s}%40bucket/items.jsonl"),
                Refusal::Credential(Scheme::Gs, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!("gs://{s}%2Ebucket/items.jsonl"),
                Refusal::Credential(Scheme::Gs, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!("nats://host:%34%32/{s}"),
                Refusal::Credential(Scheme::Nats, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!("nats://[::1%25{s}]:4222/items"),
                Refusal::Credential(Scheme::Nats, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!(" nats://crawler%3A{s}%40nats.internal/items"),
                Refusal::Credential(Scheme::Nats, Place::EscapedAuthority),
            ),
            (
                Via::Parse,
                format!("nats://crawler:{s}/items"),
                Refusal::Credential(Scheme::Nats, Place::ColonInAuthority),
            ),
            (
                Via::Parse,
                format!("nats://host:4222{s}/items"),
                Refusal::Credential(Scheme::Nats, Place::ColonInAuthority),
            ),
            (
                Via::Parse,
                format!("nats://host:4222:{s}/items"),
                Refusal::Credential(Scheme::Nats, Place::ColonInAuthority),
            ),
            (
                Via::Parse,
                format!("gs://bucket:{s}/items.jsonl"),
                Refusal::Credential(Scheme::Gs, Place::ColonInAuthority),
            ),
            (
                Via::Parse,
                format!("nats://[::1]:{s}/items"),
                Refusal::Credential(Scheme::Nats, Place::ColonInAuthority),
            ),
            (
                Via::Parse,
                format!("nats://host/items?token={s}"),
                Refusal::Credential(Scheme::Nats, Place::QueryOption),
            ),
            (
                Via::Parse,
                format!("stdout:?access_token={s}"),
                Refusal::Credential(Scheme::Stdout, Place::QueryOption),
            ),
            (
                Via::Parse,
                format!("gs://bucket/items.jsonl?{s}_key"),
                Refusal::Credential(Scheme::Gs, Place::QueryOption),
            ),
            (
                Via::Parse,
                format!("nats://host/items#{s}"),
                Refusal::Credential(Scheme::Nats, Place::Fragment),
            ),
            (
                Via::Parse,
                format!("gs://bucket/items.jsonl%3Ftoken%3D{s}"),
                Refusal::Credential(Scheme::Gs, Place::EscapedDelimiter),
            ),
            (
                Via::Parse,
                format!("nats://host/items%23{s}"),
                Refusal::Credential(Scheme::Nats, Place::EscapedDelimiter),
            ),
            (
                Via::Parse,
                format!("file:///tmp/items%3F{s}"),
                Refusal::Credential(Scheme::File, Place::EscapedDelimiter),
            ),
            (
                Via::Parse,
                format!("stdout://{s}/items"),
                Refusal::StdoutAddressed,
            ),
            (
                Via::Parse,
                format!("file:{s}.jsonl"),
                Refusal::FileWithoutSlashes,
            ),
            (
                Via::Parse,
                format!("file://{s}/tmp/items.jsonl"),
                Refusal::FileNotLocal,
            ),
            (Via::Parse, format!("gs:///{s}.jsonl"), Refusal::NoBucket),
            (
                Via::Parse,
                format!("gs://bucket:4222/{s}.jsonl"),
                Refusal::BucketPort,
            ),
            (
                Via::Parse,
                format!("gs://Bucket_{s}/items.jsonl"),
                Refusal::InvalidBucket,
            ),
            (
                Via::Parse,
                format!("gs://-{s}/items.jsonl"),
                Refusal::InvalidBucket,
            ),
            (
                Via::Parse,
                format!("gs://bucket/{s}%FF.jsonl"),
                Refusal::NotUtf8(Part::ObjectName),
            ),
            (
                Via::Parse,
                format!("nats://host/{s}%FF"),
                Refusal::NotUtf8(Part::Subject),
            ),
            (Via::Parse, format!("gs://{s}"), Refusal::NoObject),
            (
                Via::Parse,
                format!("gs://bucket/{s}//items.jsonl"),
                Refusal::EmptyObjectSegment,
            ),
            (
                Via::Parse,
                format!("gs://bucket/{s}.jsonl?append=true"),
                Refusal::AppendOnBucket,
            ),
            (Via::Parse, format!("nats:///{s}"), Refusal::NoNatsHost),
            (Via::Parse, format!("nats://{s}"), Refusal::NoSubject),
            (
                Via::CommandLine,
                format!("nats://{s}:4222"),
                Refusal::NoSubject,
            ),
            (
                Via::Parse,
                format!("nats://host/items/{s}"),
                Refusal::SubjectSlash,
            ),
            (
                Via::Parse,
                format!("nats://host/{s}..items"),
                Refusal::SubjectEmptyToken,
            ),
            (
                Via::Parse,
                format!("nats://host/{s}%20items"),
                Refusal::SubjectWhitespace,
            ),
            (
                Via::Parse,
                format!("nats://host/{s}.>"),
                Refusal::SubjectWildcard,
            ),
            (
                Via::Parse,
                format!("nats://host/{s}?format=xml"),
                Refusal::PerMessage(FeedFormat::Xml),
            ),
            (
                Via::Parse,
                format!("nats://host/{s}?append=true"),
                Refusal::AppendOnNats,
            ),
            (
                Via::Parse,
                format!("file:///tmp/items.jsonl?{s}=1"),
                Refusal::UnknownOption(Scheme::File),
            ),
            (
                Via::Parse,
                format!("nats://host/items?{s}"),
                Refusal::UnknownOption(Scheme::Nats),
            ),
            (
                Via::Parse,
                format!("file:///tmp/a?{s}=1&{s}=2"),
                Refusal::RepeatedOption,
            ),
            (
                Via::Parse,
                format!("file:///tmp/a?append={s}"),
                Refusal::AppendNotBoolean,
            ),
            (
                Via::Resume,
                format!("gs://{s}/{s}.jsonl"),
                Refusal::CannotAppendObject,
            ),
            // A directory named by the marker does not exist, so the file is
            // one a crawl would create: a regular file.
            (
                Via::Resume,
                format!("file:///tmp/{s}/{s}.xml"),
                Refusal::CannotAppendDocument(FeedFormat::Xml),
            ),
            (
                Via::Together,
                "stdout:".to_owned(),
                Refusal::SameDestination(Shared::Stdout, Entry::Setting(0), Entry::Setting(1)),
            ),
            (
                Via::Together,
                format!("file:///tmp/{s}/{s}.jsonl"),
                Refusal::SameDestination(Shared::File, Entry::Setting(0), Entry::Setting(1)),
            ),
            (
                Via::Together,
                format!("gs://{s}/{s}.jsonl"),
                Refusal::SameDestination(Shared::Object, Entry::Setting(0), Entry::Setting(1)),
            ),
            (
                Via::Together,
                format!("nats://{s}/{s}"),
                Refusal::SameDestination(Shared::Subject, Entry::Setting(0), Entry::Setting(1)),
            ),
        ]
    }

    /// Proves which pairs of destinations are one destination and which are
    /// not, by the rules [`refuse_shared_destinations`] states, and that a
    /// refusal names both entries in the order they were given.
    ///
    /// A pair that is one destination loses items or delivers them twice; a
    /// pair that is not must stay accepted, or a crawl writing JSON Lines and
    /// CSV side by side would be refused for nothing.
    #[test]
    fn two_feeds_share_a_destination_exactly_when_they_write_to_one_place() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub)?;
        let file = |name: &str| -> Result<String> {
            Ok(Url::from_file_path(dir.path().join(name))
                .map_err(|()| Error::other("a temporary directory has an absolute path"))?
                .to_string())
        };
        let one = [
            ("stdout:".to_owned(), "stdout:?format=csv".to_owned()),
            (file("a.jsonl")?, file("a.jsonl")?),
            (
                file("a.jsonl")?,
                format!("{}?format=csv&append=true", file("a.jsonl")?),
            ),
            (
                "gs://bucket/a.jsonl".to_owned(),
                "gs://bucket/a.jsonl?format=csv".to_owned(),
            ),
            (
                "nats://host/items".to_owned(),
                "nats://HOST:4222/items".to_owned(),
            ),
        ];
        for (first, second) in &one {
            let (first, second) = (Feed::parse(first)?, Feed::parse(second)?);
            let Err(err) = refuse_shared_destinations(&[
                (Entry::Added(0), &first),
                (Entry::Setting(3), &second),
            ]) else {
                panic!("{first:?} and {second:?} write to one place and must be refused");
            };
            // The message itself, without `Error`'s prefix: it must begin with
            // the key, which is how `gns` finds the settings file.
            let Error::Config(message) = err else {
                panic!("a refusal of the configuration is a configuration error: {err}");
            };
            assert!(
                message.starts_with("feeds[3] writes to the same ")
                    && message.contains("as the feed added at index 0 with CrawlerBuilder::feed"),
                "the later entry first, then the earlier, each by position: {message}"
            );
        }
        // A path through `sub/..` is the directory itself, once resolved.
        let through = Feed::file(FeedFormat::Csv, sub.join("..").join("a.jsonl"), false);
        let direct = Feed::file(FeedFormat::JsonLines, dir.path().join("a.jsonl"), true);
        assert!(
            refuse_shared_destinations(&[(Entry::Added(0), &through), (Entry::Added(1), &direct)])
                .is_err(),
            "a path through `..` names the file the direct path does"
        );

        let distinct = [
            (file("a.jsonl")?, file("b.jsonl")?),
            (file("a.jsonl")?, file("sub/a.jsonl")?),
            (file("a.jsonl")?, "stdout:".to_owned()),
            (
                "gs://bucket/a.jsonl".to_owned(),
                "gs://bucket/A.jsonl".to_owned(),
            ),
            (
                "gs://bucket/a.jsonl".to_owned(),
                "gs://other-bucket/a.jsonl".to_owned(),
            ),
            (
                "nats://host/items".to_owned(),
                "nats://host:4223/items".to_owned(),
            ),
            (
                "nats://host/items".to_owned(),
                "nats://host/items.other".to_owned(),
            ),
            // Not caught, as the rules say: a name for standard output that is
            // a path is compared as a path.
            ("stdout:".to_owned(), "file:///dev/stdout".to_owned()),
        ];
        for (first, second) in &distinct {
            let (first, second) = (Feed::parse(first)?, Feed::parse(second)?);
            if let Err(err) = refuse_shared_destinations(&[
                (Entry::Setting(0), &first),
                (Entry::Setting(1), &second),
            ]) {
                panic!("{first:?} and {second:?} are two destinations and must be accepted: {err}");
            }
        }
        Ok(())
    }

    /// Proves that no error this module builds, and nothing it logs or
    /// returns, repeats a secret written into a destination, for every
    /// refusal it has.
    ///
    /// # How the test starts from the code
    ///
    /// Each witness below names the [`Refusal`] it must produce and carries a
    /// generated marker in the component under test — userinfo, escaped
    /// userinfo, bucket, port, path, object name, subject, query key and
    /// value, fragment and scheme, well-formed and malformed. The test checks
    /// that the witness produces exactly that refusal's message, then that
    /// the marker is absent from the error's `Display` and `Debug`, from the
    /// `Display` of anything logged while it ran, and, where an entry point
    /// succeeds, from the returned feed's `describe` and `Debug`. Finally it
    /// checks every number [`number`] hands out was reached.
    ///
    /// Two things stop a new error path from escaping it: [`number`] has no
    /// wildcard arm, so a new `Refusal` does not compile until it is counted;
    /// and `every_error_in_uri_rs_is_a_refusal`, in `message_scan.rs`, fails
    /// if an error is built in this file any way other than from a `Refusal`.
    #[test]
    fn no_refusal_repeats_the_destination() {
        let s = generated_secret();
        let mut reached = [false; REFUSALS];
        // A feature this build has cannot be missing, so its refusal is
        // reached only in a build without it; the gate runs both builds.
        // Here it is still checked for the marker by constructing it, which
        // is all a variant carrying no text needs.
        let mut features = Vec::new();
        for (feature, compiled_in, uri) in [
            (
                Feature::Gcs,
                cfg!(feature = "gcs"),
                format!("gs://{s}/{s}.jsonl"),
            ),
            (
                Feature::Nats,
                cfg!(feature = "nats"),
                format!("nats://{s}/{s}"),
            ),
        ] {
            if compiled_in {
                let message = Refusal::MissingFeature(feature).to_string();
                assert!(!message.contains(&s), "{message}");
                reached[number(Refusal::MissingFeature(feature))] = true;
            } else {
                features.push((Via::Build, uri, Refusal::MissingFeature(feature)));
            }
        }

        // Everything logged on this thread, where every entry point runs.
        let capture = crate::logs::capture();
        for (via, input, expected) in witnesses(&s).into_iter().chain(features) {
            let err = match outcome(via, &input) {
                Err(err) => err,
                Ok(feed) => {
                    // Accepted where a refusal was expected. Whether it leaks
                    // is the more urgent thing to report, so it is checked
                    // first; the feed itself is not printed, as it may be the
                    // leak.
                    let described = feed.destination().describe();
                    let debugged = format!("{feed:?}");
                    assert!(
                        !described.contains(&s) && !debugged.contains(&s),
                        "{via:?} accepted a witness for refusal {} and the feed carries the \
                         marker into what is logged",
                        number(expected)
                    );
                    panic!(
                        "{via:?} of a witness for refusal {} was accepted; expected: {expected}",
                        number(expected)
                    );
                }
            };
            // The leak is checked first: it is the failure this test exists
            // for, and a message that differs from the expected one because
            // it quotes the destination should be reported as a leak.
            let shown = format!("{err}");
            let debugged = format!("{err:?}");
            assert!(
                !shown.contains(&s) && !debugged.contains(&s),
                "{via:?}: the error for refusal {} repeats the destination: {shown}",
                number(expected)
            );
            assert_eq!(
                shown,
                Error::from(expected).to_string(),
                "{via:?} of a witness reached a different refusal than {}",
                number(expected)
            );
            reached[number(expected)] = true;
        }

        // No entry point logs, and none spawns anything, so the positive
        // control is the probe: an event on this thread the capture recorded
        // proves it records every other one here.
        capture
            .probe()
            .never_contains("the marker in a refused destination", &s);
        let missed: Vec<usize> = (0..REFUSALS).filter(|index| !reached[*index]).collect();
        assert!(
            missed.is_empty(),
            "these refusals have no witness, so nothing proves they do not leak: {missed:?}"
        );
    }

    /// Proves the parser, the guess from a path, the names and the refusals
    /// all read `FORMATS` and `SCHEMES`: every name each table holds is
    /// parsed, implied by an extension and offered when a name is refused.
    #[test]
    fn every_format_and_scheme_is_read_from_its_one_table() {
        let unknown_format = Refusal::UnknownFormat.to_string();
        for (format, names) in FORMATS {
            for name in names {
                assert_eq!(FeedFormat::parse(name).ok(), Some(format), "{name}");
                assert_eq!(
                    FeedFormat::from_path(&format!("/tmp/items.{}", name.to_ascii_uppercase())),
                    format,
                    "an extension {name} must imply its format"
                );
            }
            assert!(
                unknown_format.contains(format.name()),
                "the refusal must offer {}: {unknown_format}",
                format.name()
            );
        }
        let unknown_scheme = Refusal::UnknownScheme.to_string();
        for (scheme, name, written, _) in SCHEMES {
            assert_eq!(Scheme::named(&name.to_ascii_uppercase()), scheme);
            assert_eq!(scheme.to_string(), format!("{name}: "));
            assert!(
                unknown_scheme.contains(written),
                "the refusal must offer {written}: {unknown_scheme}"
            );
        }
        assert_eq!(Scheme::Unknown.to_string(), "");
    }
}
