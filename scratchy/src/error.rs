//! Error type shared by every component of the framework.
//!
//! # Where this fits in the crawl
//!
//! There is exactly one error enum, `Error`, and one `Result` alias built on
//! it. Every fallible function in the crate, and every user-implemented
//! trait method (`Spider::parse`, `ItemPipeline::process_item`, and so on),
//! returns this `Result`. That uniformity is what lets the `?` operator work
//! everywhere without conversion boilerplate.
//!
//! # How errors are built
//!
//! The `thiserror` derive generates the `std::error::Error` and `Display`
//! impls from the `#[error("...")]` attributes. Variants marked `#[from]`
//! also get an automatic `From` impl, so a `url::ParseError` becomes
//! `Error::Url` when `?` is applied to it. Errors from crates whose types
//! should not appear in the public API (such as `toml`) are converted to a
//! `String` message by hand-written `From` impls at the bottom of the file.
//!
//! # What an error shows
//!
//! Another crate's error quotes its input: `toml` prints the document line,
//! serde the value, `reqwest` the URL. Every variant that holds or was built
//! from one shows it through `shown.rs`, which keeps a kind, a position and
//! fixed words and leaves the input out, and `Debug` is written by hand to do
//! the same. Only `Error::Url` keeps its inner error as the `source`, since
//! that one's text is fixed; `tests/it/shown_errors.rs` fails on a conversion or a
//! message that shows another crate's error any other way.
//!
//! # Retry decisions
//!
//! The retry middleware asks `Error::is_retryable` whether a failed download
//! is worth another attempt. Network-level failures are; a bad URL or a
//! serialisation error is not, because repeating it cannot help.
//!
//! # Read next
//!
//! `request.rs` and `settings.rs` to see `?` and the `From` conversions in
//! use, `middleware` for the retry logic.

use std::fmt;
use std::time::Duration;

pub use crate::shown::{Showing, Shown, ShownText, shown};

/// Errors produced by the framework or by user components.
///
/// `#[non_exhaustive]` means code outside this crate cannot match on every
/// variant without a `_` arm, so new variants can be added later without
/// breaking downstream builds. `#[derive(thiserror::Error)]` generates the
/// `Display` and `std::error::Error` impls from the `#[error]` attributes;
/// `{0}` in a message refers to the first tuple field and `{limit}` to a
/// named field.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A URL could not be parsed or resolved.
    ///
    /// `#[from]` generates `impl From<url::ParseError> for Error`, which is
    /// what the `?` operator calls to convert the inner error. It also makes
    /// the inner error the `source`, which is safe here alone: its text is a
    /// fixed sentence per variant and holds no part of the URL.
    #[error("invalid URL: {}", shown(.0))]
    Url(#[from] url::ParseError),
    /// The HTTP client failed to send a request or read a response.
    ///
    /// Shown as what failed (connecting, a timeout, a status, the body) and
    /// never the client's own text, which ends with the request's URL and, on
    /// some paths, a proxy's or a redirect's with its password. No `source`,
    /// for the same reason; the error itself is still here to inspect.
    #[error("HTTP error: {}", shown(.0))]
    Http(reqwest::Error),
    /// A download exceeded the configured timeout.
    ///
    /// The `Duration` is the limit that was hit, printed with `{0:?}` because
    /// `Duration` implements `Debug` (as `30s`) but not `Display`.
    #[error("download timed out after {0:?}")]
    Timeout(Duration),
    /// A response body exceeded `download_max_bytes`.
    #[error("response body exceeds {limit} bytes")]
    BodyTooLarge {
        /// The configured limit, in bytes.
        limit: u64,
    },
    /// An HTTP header name or value was invalid.
    ///
    /// Holds a message rather than the `http` error types because two
    /// distinct types (`InvalidHeaderName`, `InvalidHeaderValue`) map here.
    #[error("invalid header: {0}")]
    Header(String),
    /// A CSS selector failed to parse.
    #[error("invalid CSS selector: {0}")]
    Selector(String),
    /// A regular expression failed to compile.
    ///
    /// Its own variant rather than `Config` or `Selector` for the same
    /// reason those are separate: the message a user needs to fix a bad
    /// `allow` pattern on a link extractor is nothing like the one for a bad
    /// selector, and a caller matching on the error should be able to tell
    /// which of the two it got. Stored as a `String` so the `regex` crate's
    /// error type stays out of the public enum.
    #[error("invalid regular expression: {0}")]
    Regex(String),
    /// A `JSONPath` expression failed to parse, or the body it was applied to
    /// was not JSON.
    #[error("JSONPath query failed: {0}")]
    JsonPath(String),
    /// JSON serialization or deserialization failed.
    ///
    /// Shown without the value serde quotes, and with no
    /// [`source`](std::error::Error::source): the inner error's own text is
    /// the quote. The error itself is still here to inspect.
    #[error("serialization error: {}", shown(.0))]
    Serde(serde_json::Error),
    /// A settings file could not be parsed.
    ///
    /// Also used by `Settings::validate` for values that parse but make no
    /// sense, such as zero concurrency.
    #[error("configuration error: {0}")]
    Config(String),
    /// An I/O operation failed.
    ///
    /// Shown as the operating system's words, or as what `shown.rs` allows of
    /// another crate's error the I/O error carries. No `source`: an I/O error
    /// made from another crate's error displays that error's own text.
    #[error("I/O error: {}", shown(.0))]
    Io(std::io::Error),
    /// A middleware or filter dropped a request or response.
    ///
    /// Not a failure in the usual sense: the component decided on purpose
    /// not to continue, and the message says why.
    #[error("dropped: {0}")]
    Dropped(String),
    /// A spider callback failed.
    #[error("spider error: {0}")]
    Spider(String),
    /// The spider cannot handle this request at all, as distinct from failing
    /// on the page the request fetched.
    ///
    /// # What it is for
    ///
    /// A request can ask for something the running code no longer has. The
    /// persistent scheduler stores every request, callback name included, so
    /// a crawl interrupted with rows naming the callback `"product"`, and
    /// resumed after that callback was renamed, pops requests nothing in the
    /// new build can parse. Parsing them into nothing loses them for good:
    /// the engine acknowledges each row, which deletes it, while its
    /// fingerprint stays in the duplicate set, so the page is never fetched
    /// again and the crawl reports `finished`.
    ///
    /// Returned from [`Spider::parse`](crate::spider::Spider::parse), this
    /// makes the engine count the request in `engine/requests_unhandled`,
    /// leave its row claimed instead of acknowledging it, and close the crawl
    /// with [`CloseReason::Error`](crate::spider::CloseReason::Error). When
    /// the code is fixed and the crawl resumed, the next open releases the
    /// claim and the page is fetched and parsed.
    ///
    /// # Why an error, and not a method on `Spider`
    ///
    /// A spider holds no statistics handle and has no say over
    /// acknowledgement, so the refusal has to reach the engine, and the
    /// `Result` of `parse` is the channel a spider already has. A method such
    /// as `Spider::can_handle(&Request)`, asked before the download, would
    /// save one fetch, but it would be a second place that has to agree with
    /// `parse` about which requests are handled, and a spider that wraps
    /// another would silently answer the default "yes" unless it remembered
    /// to forward the call. An error raised where the routing actually
    /// happens cannot disagree with the routing, and `?` carries it out of a
    /// wrapper without anyone asking.
    ///
    /// # What a request that can never be handled costs
    ///
    /// On every open of a persistent queue: its claim is released, it is
    /// popped and downloaded once, counted once, held claimed for the rest of
    /// that run, and the run closes with an error. The refused response is
    /// not a scraped page, so it does not count against
    /// `close_spider_page_count`; counted, the old rows a resume is handed
    /// first spent the limit before the start page was reached.
    ///
    /// The engine reports each one to
    /// [`Scheduler::unhandled`](crate::scheduler::Scheduler::unhandled), and
    /// `SqliteScheduler` quarantines a row on the third run that cannot
    /// handle it: kept on disk, never handed out again, its URL logged once
    /// and counted in `engine/requests_quarantined`. That run still fails;
    /// later ones never meet the row. That is the trade: a few fetches and
    /// failed runs that say loudly the code is wrong, in place of pages lost
    /// without a trace, and then no charge on every later run for a request
    /// that is never handled, such as one built with a misspelt callback name.
    /// `docs/crawler/jobs.rst` shows how to return quarantined rows to the
    /// queue or forget them. With the in-memory scheduler there is no later
    /// run to keep the request for, but it is still counted and the crawl
    /// still closes with an error.
    ///
    /// Only for a request no page could satisfy. A page the spider cannot
    /// make sense of would fail the same way if fetched again; that is
    /// [`Error::Spider`], and its request is acknowledged.
    #[error("request not handled: {0}")]
    Unhandled(String),
    /// A scheduler backend failed.
    #[error("scheduler error: {0}")]
    Scheduler(String),
    /// A scheduler lost a transaction conflict to another writer, and kept
    /// losing it for as long as it retries.
    ///
    /// Its own variant, not [`Error::Scheduler`], because the store is busy
    /// rather than broken, and asking again shortly may well succeed. Two
    /// crawls sharing a queue produce it when they reach for the same request
    /// at the same moment. The engine counts it in `engine/scheduler_conflicts`
    /// and asks the scheduler again after a short wait instead of ending the
    /// crawl, and ends the crawl only once conflicts alone, no request
    /// handed out between them, have come for
    /// `engine::SCHEDULER_CONFLICT_LIMIT`, so a store that answers nothing
    /// else cannot keep a crawl waiting for ever.
    #[error("scheduler conflict: {0}")]
    SchedulerConflict(String),
    /// A response could not be parsed as a feed (RSS 2.0, Atom, RDF or
    /// JSON Feed) — see [`crate::response::Response::feed`].
    ///
    /// Shown as what `shown.rs` allows of `feed-rs`'s own error, not its
    /// own text: a JSON Feed's declared version, or the XML reader's
    /// message, may in principle quote the feed's own content. No
    /// `source`, for the same reason `Http`/`Serde`/`Io` have none.
    #[error("feed error: {}", shown(.0))]
    Feed(feed_rs::parser::ParseFeedError),
    /// Any other failure.
    ///
    /// The message is printed as-is (`{0}` with no prefix) so user code can
    /// choose its own wording.
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Builds an [`Error::Other`] from any message.
    ///
    /// `impl Into<String>` accepts both `&str` and `String`, so callers can
    /// pass a literal without writing `.to_owned()`.
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    /// Builds an [`Error::Spider`] from any message.
    pub fn spider(message: impl Into<String>) -> Self {
        Self::Spider(message.into())
    }

    /// Builds an [`Error::Unhandled`] from any message.
    pub fn unhandled(message: impl Into<String>) -> Self {
        Self::Unhandled(message.into())
    }

    /// Builds an [`Error::Dropped`] from any message.
    pub fn dropped(message: impl Into<String>) -> Self {
        Self::Dropped(message.into())
    }

    /// Whether retrying the request could reasonably succeed.
    ///
    /// Only transient network conditions qualify. Everything else, from a
    /// malformed URL to a pipeline failure, would fail the same way again.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        // `match` on `self` (a `&Error`) binds `err` as a reference to the
        // inner `reqwest::Error`; no move happens because we hold `&self`.
        match self {
            Self::Timeout(_) => true,
            // `reqwest` classifies its own errors; connection resets, DNS
            // hiccups, and truncated bodies are worth retrying, while
            // builder or redirect-policy errors are not.
            Self::Http(err) => {
                err.is_timeout() || err.is_connect() || err.is_request() || err.is_body()
            }
            // `_` is the catch-all arm required by the compiler because the
            // enum has more variants than are listed above.
            _ => false,
        }
    }
}

/// Converts an HTTP client error into `Error::Http`, so `?` works on
/// `reqwest`. By hand rather than `#[from]`, which would make it the `source`
/// and print the client's text, URL included, in every chain of causes.
impl From<reqwest::Error> for Error {
    fn from(err: reqwest::Error) -> Self {
        Self::Http(err)
    }
}

/// Converts an I/O error into `Error::Io`, so `?` works on `std::io`. By hand
/// rather than `#[from]`, for the reason given on the variant.
impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Converts a feed-parse error into `Error::Feed`, so `?` works on
/// `feed_rs::parser::parse`. By hand rather than `#[from]`, for the reason
/// given on the variant.
impl From<feed_rs::parser::ParseFeedError> for Error {
    fn from(err: feed_rs::parser::ParseFeedError) -> Self {
        Self::Feed(err)
    }
}

/// `Debug` shows what `Display` shows of an error from another crate.
///
/// Derived, it printed each inner error's own `Debug`: `serde_json`'s quotes
/// the value, `reqwest`'s the URL, and an I/O error's the message of the error
/// it was made from. A program whose `main` returns this crate's `Result`
/// prints the error with `Debug` when it fails.
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(err) => f.debug_tuple("Url").field(&shown(err).to_string()).finish(),
            Self::Http(err) => f
                .debug_tuple("Http")
                .field(&shown(err).to_string())
                .finish(),
            Self::Serde(err) => f
                .debug_tuple("Serde")
                .field(&shown(err).to_string())
                .finish(),
            Self::Io(err) => f.debug_tuple("Io").field(&shown(err).to_string()).finish(),
            Self::Timeout(limit) => f.debug_tuple("Timeout").field(limit).finish(),
            Self::BodyTooLarge { limit } => f
                .debug_struct("BodyTooLarge")
                .field("limit", limit)
                .finish(),
            Self::Header(message) => f.debug_tuple("Header").field(message).finish(),
            Self::Selector(message) => f.debug_tuple("Selector").field(message).finish(),
            Self::Regex(message) => f.debug_tuple("Regex").field(message).finish(),
            Self::JsonPath(message) => f.debug_tuple("JsonPath").field(message).finish(),
            Self::Config(message) => f.debug_tuple("Config").field(message).finish(),
            Self::Dropped(message) => f.debug_tuple("Dropped").field(message).finish(),
            Self::Spider(message) => f.debug_tuple("Spider").field(message).finish(),
            Self::Unhandled(message) => f.debug_tuple("Unhandled").field(message).finish(),
            Self::Scheduler(message) => f.debug_tuple("Scheduler").field(message).finish(),
            Self::SchedulerConflict(message) => {
                f.debug_tuple("SchedulerConflict").field(message).finish()
            }
            Self::Feed(err) => f
                .debug_tuple("Feed")
                .field(&shown(err).to_string())
                .finish(),
            Self::Other(message) => f.debug_tuple("Other").field(message).finish(),
        }
    }
}

/// Converts a JSON error into `Error::Serde`, so `?` works on `serde_json`.
///
/// Written by hand rather than with `#[from]`, which would also make the
/// inner error the `source`, and print serde's quote of the value in every
/// chain of causes, `anyhow`'s included.
impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Self::Serde(err)
    }
}

/// Converts TOML parse errors into `Error::Config` so `Settings::from_toml`
/// can use `?`. Written by hand rather than with `#[from]` so the `toml`
/// crate's error type stays out of the public enum.
///
/// The message is the position and what was expected, never the document:
/// `toml`'s own text prints the line under a caret, and a settings line may
/// hold a credential. See `shown.rs`.
impl From<toml::de::Error> for Error {
    fn from(err: toml::de::Error) -> Self {
        Self::Config(shown(&err).to_string())
    }
}

/// Converts an invalid header name (for example one containing a space) into
/// `Error::Header`, so `Request::with_header` can use `?`.
impl From<http::header::InvalidHeaderName> for Error {
    fn from(err: http::header::InvalidHeaderName) -> Self {
        Self::Header(shown(&err).to_string())
    }
}

/// Converts an invalid header value (for example one containing a newline)
/// into `Error::Header`. The value is never shown: it may be a credential.
impl From<http::header::InvalidHeaderValue> for Error {
    fn from(err: http::header::InvalidHeaderValue) -> Self {
        Self::Header(shown(&err).to_string())
    }
}

/// A specialised `Result` whose error defaults to [`Error`].
///
/// A `pub type` alias with a default type parameter: `Result<T>` means
/// `std::result::Result<T, Error>`, while `Result<T, E>` still works for
/// callers that need a different error type. This is the same pattern
/// `std::io::Result` uses.
pub type Result<T, E = Error> = std::result::Result<T, E>;
