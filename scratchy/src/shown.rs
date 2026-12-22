//! What may be shown of another crate's error: never the input it quotes.
//!
//! # Why this module exists
//!
//! A dependency's error is written to help whoever wrote the input fix it, so
//! it quotes the input. `toml` prints the offending line of the document under
//! a caret, `serde` puts the value it did not expect in quotes, and a URL
//! parser's caller may hand back the URL. That is the right design for a
//! library and the wrong one here, where the text reaches a person through
//! the crate's `Error`, a log line, standard error, the statistics' finish
//! reason and a Prometheus label, and where the input is a settings file whose
//! values may be a credential or a queue whose rows hold request headers.
//!
//! A settings file with `feeds` written as a string where a
//! list belongs, printed a NATS password twice on standard error: once on the
//! document line `toml` quoted, and once in serde's `invalid type: string
//! "nats://crawler:…@…"`. The rule that a settings error names `feeds[N]` and
//! never quotes an entry lived in `Settings::validate`, which runs only after a
//! successful parse, and every other place that formatted a dependency's error
//! made the same choice on its own.
//!
//! # The rule
//!
//! **Another crate's error is shown through [`shown`], and nothing else.**
//! `shown(&err)` displays what [`Shown`] allows for that type: a kind or
//! category, a key path, a line and column, a byte offset, and fixed phrases.
//! A type reaches `shown` only by an `impl Shown` written here, beside the
//! reason its text is safe, so the compiler refuses an error nobody has
//! examined. `Error`'s own `Display` is built the same way, which is what lets
//! `shown(&err)` take the crate's `Error` too. `tests/it/shown_errors.rs` reads
//! `crawl/src` and `cli/src` and fails on an error formatted any other way
//! that its list does not excuse.
//!
//! # What is shown of a message that quotes values
//!
//! serde's and `toml`'s messages are sentences around quoted parts. A value is
//! quoted in double quotes (`string "…"`, written with `{:?}`) or backticks
//! (``integer `5` ``); a name chosen in code (``missing field `feeds` ``,
//! ``expected one of `a`, `b` ``) and a parser's token (``expected `=` ``) are
//! quoted in backticks too. [`without_values`] keeps the sentence and a
//! backtick-quoted part only where it is a key or a token: a bare TOML key
//! after `field`, `key`, `expected` or `one of`, or punctuation too short to
//! hold anything. Every other quoted part is left out, and a message that does
//! not begin the way serde's, `toml`'s and `serde_json`'s do is replaced by a
//! fixed phrase, since its words are nobody's convention this module knows.
//!
//! A key is shown on purpose: it names what to fix, and a key is not where a
//! secret is kept. A key that is not a bare key, such as a quoted
//! `"nats://…" = 1`, is left out like a value.
//!
//! # What is shown of a panic
//!
//! A panic's message is whatever the panicking code formatted, and most often
//! that is another crate's error printed with `Debug` by `unwrap` or `expect`:
//! `serde_json`'s quotes the value, `toml`'s holds the document. The engine
//! showed a plug-in's panic whole, in the log, the crawl's finish reason, a
//! signal and an exporter's rejection. [`Payload`] is how a panic is shown,
//! and every panic the engine and the exporter set catch is shown through it:
//!
//! * std's messages that carry no value, such as ``called `Option::unwrap()`
//!   on a `None` value`` or `attempt to add with overflow`, whole; an
//!   assertion as `assertion failed`, without the expression or the values
//!   compared; an index out of bounds with its two numbers;
//! * ``called `Result::unwrap()` on an `Err` value``, followed by the error's
//!   type or variant name and what [`without_values`] keeps of the first string
//!   in its `Debug`, which for a dependency's error is its message;
//! * nothing else. The words the panicking code wrote, `expect`'s included,
//!   are left out, and the text says so: a program's own sentence follows no
//!   convention this module could read values out of.
//!
//! A plug-in's own words still reach people when it returns them in an
//! `Error`, which is written to be read; a panic's message is not.

use std::any::Any;
use std::fmt;

/// An error whose text this module has examined, and knows how to show
/// without the input the error quotes.
pub trait Shown {
    /// Writes what may be shown of `self`.
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

/// `err`, displayed as [`Shown`] allows.
///
/// A value rather than a `String`, so a log line such as
/// `warn!(error = %shown(&err), …)` builds no text when the level is off.
#[must_use]
pub fn shown<E: Shown + ?Sized>(err: &E) -> Showing<'_, E> {
    Showing(err)
}

/// The value [`shown`] returns: an error that displays as [`Shown`] allows.
pub struct Showing<'err, E: ?Sized>(&'err E);

impl<E: Shown + ?Sized> fmt::Display for Showing<'_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.show(f)
    }
}

impl<E: Shown + ?Sized> Showing<'_, E> {
    /// What is shown of the error, as text a field bound for people holds.
    pub(crate) fn to_text(&self) -> ShownText {
        ShownText(self.to_string())
    }
}

/// Text that may be shown to people about a failure: what the crate shows of
/// an error or a panic, and words written in code, never input another crate's
/// error quotes.
///
/// # Why a type
///
/// Another crate's error quotes its input, and a settings file or a queued
/// request's headers may hold a credential. Every error is shown through one
/// routine that leaves the input out, but the text it made used to travel as a
/// `String`, in the crawl's close reason, the error of a signal and an
/// exporter's outcome, where any `String` fitted: text made some other way
/// looked the same, and the rule held only as far as every place that built one
/// remembered it. A `ShownText` is made only from an error shown the way the
/// crate's [`Error`](crate::Error) is shown, from a panic by the crate's rule
/// for panics, and from fixed words, so the compiler holds those fields to the
/// rule.
///
/// It reads as a `str`: it dereferences to one, compares with one, and
/// displays and debugs as one. [`ShownText::into_string`] gives the text up.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShownText(String);

impl ShownText {
    /// Words written in code, which quote nothing.
    #[must_use]
    pub fn fixed(words: &'static str) -> Self {
        Self(words.to_owned())
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The text as a `String`, for a field that holds text of other kinds too,
    /// such as the reason a pipeline gives for dropping an item.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    /// `parts`, one after another, with `separator` between each two.
    pub(crate) fn joined(parts: &[Self], separator: &'static str) -> Self {
        Self(
            parts
                .iter()
                .map(Self::as_str)
                .collect::<Vec<_>>()
                .join(separator),
        )
    }
}

/// What the crate shows of its own error: its `Display`, which shows every
/// other crate's error it holds through this module.
impl From<&crate::Error> for ShownText {
    fn from(err: &crate::Error) -> Self {
        shown(err).to_text()
    }
}

/// What the crate shows of its own error; see the borrowed conversion.
impl From<crate::Error> for ShownText {
    fn from(err: crate::Error) -> Self {
        shown(&err).to_text()
    }
}

impl From<ShownText> for String {
    fn from(text: ShownText) -> Self {
        text.0
    }
}

impl std::ops::Deref for ShownText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ShownText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ShownText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for ShownText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl PartialEq<str> for ShownText {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ShownText {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for ShownText {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}

/// What [`shown_text!`] may put into text: each implementation shows nothing
/// read from input.
pub(crate) trait Part: fmt::Display {}

impl<E: Shown + ?Sized> Part for Showing<'_, E> {}
impl Part for ShownText {}
impl Part for Name<'_> {}
impl Part for i64 {}
impl Part for u64 {}
impl Part for usize {}
impl<P: Part + ?Sized> Part for &P {}

/// A name a program chose in code, such as a plug-in's `name()` or a hook's,
/// as a [`Part`].
pub(crate) struct Name<'a>(pub(crate) &'a str);

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// `part`, as [`shown_text!`] formats it: the bound is the check.
pub(crate) fn part<P: Part + ?Sized>(part: &P) -> &P {
    part
}

/// The text [`shown_text!`] formatted. Called only by the macro, which has
/// checked every part; `tests/it/shown_errors.rs` fails on a call anywhere else.
pub(crate) fn assemble_shown_text(text: fmt::Arguments<'_>) -> ShownText {
    ShownText(text.to_string())
}

/// Whether `literal`, a format string, has no placeholder but `{}`, so every
/// value it formats is an argument [`shown_text!`] has checked, and none is a
/// name it captures from the code around it.
pub(crate) const fn only_positional(literal: &str) -> bool {
    let bytes = literal.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'{' {
            if at + 1 < bytes.len() && (bytes[at + 1] == b'}' || bytes[at + 1] == b'{') {
                at += 2;
                continue;
            }
            return false;
        }
        at += 1;
    }
    true
}

/// A [`ShownText`] formatted from a literal and [`Part`]s, as `format!`
/// formats a `String`: `shown_text!("exporter close failed: {}", shown(&err))`.
///
/// Every placeholder is `{}`, filled by the next argument, and every argument
/// is a `Part`; a named or numbered placeholder fails to compile, since it
/// could capture any `String` in scope.
macro_rules! shown_text {
    ($literal:literal $(, $part:expr)* $(,)?) => {{
        const {
            assert!(
                $crate::shown::only_positional($literal),
                "shown_text! takes empty placeholders only, each filled by an argument"
            );
        }
        $crate::shown::assemble_shown_text(::std::format_args!(
            $literal $(, $crate::shown::part(&$part))*
        ))
    }};
}
pub(crate) use shown_text;

/// A borrowed error shows as the error does, so `shown(err)` and
/// `shown(&err)` read the same wherever the error is already a reference.
impl<E: Shown + ?Sized> Shown for &E {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).show(f)
    }
}

/// Text this module made, such as a crawl's close reason: shown as it is.
impl Shown for ShownText {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The crate's own error, whose `Display` shows every dependency's error it
/// holds through this module.
impl Shown for crate::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A TOML document that could not be read into the type asked for.
///
/// Its `Display` prints the document's line under a caret, and its message is
/// serde's or the parser's. Shown: the line and column, or the key path when
/// there is no position, and the message without its values.
impl Shown for toml::de::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only the numbers are taken from the `Display`, whose first line is
        // `TOML parse error at line L, column C` when it has a position, and
        // whose last is ``in `a.b` `` when it has keys and no position. The
        // error keeps its keys to itself otherwise.
        let whole = self.to_string();
        let position = whole
            .lines()
            .next()
            .and_then(|first| first.strip_prefix("TOML parse error at line "))
            .and_then(|rest| rest.split_once(", column "))
            .and_then(|(line, column)| {
                Some((line.parse::<u64>().ok()?, column.parse::<u64>().ok()?))
            });
        let keys = whole
            .lines()
            .last()
            .and_then(|last| last.strip_prefix("in `"))
            .and_then(|path| path.strip_suffix('`'))
            .filter(|path| path.split('.').all(is_bare_key));
        match (position, keys) {
            (Some((line, column)), _) => write!(f, "line {line}, column {column}: ")?,
            (None, Some(path)) => write!(f, "in `{path}`: ")?,
            (None, None) => {}
        }
        f.write_str(&without_values(self.message()))
    }
}

/// A value that could not be written as TOML.
///
/// Its messages are `toml`'s own and serde's custom serializer messages. The
/// crate serialises only `Settings`; still shown without values, for a type
/// added later.
impl Shown for toml::ser::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&without_values(&self.to_string()))
    }
}

/// JSON that could not be read or written.
///
/// A syntax error's message is fixed text; a data error's is serde's, which
/// quotes the value, and a queued request's value may be a header. Shown: the
/// message without its values, the I/O error kind for an I/O failure, and the
/// line and column.
impl Shown for serde_json::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(kind) = self.io_error_kind() {
            write!(f, "I/O error ({kind})")?;
        } else {
            let whole = self.to_string();
            let suffix = format!(" at line {} column {}", self.line(), self.column());
            let message = whole.strip_suffix(&suffix).unwrap_or(&whole);
            f.write_str(&without_values(message))?;
        }
        if self.line() > 0 {
            write!(f, " at line {} column {}", self.line(), self.column())?;
        }
        Ok(())
    }
}

/// A header name that is not one. The `http` crate's text is fixed; this
/// writes its own, so a later version that quotes the name changes nothing.
impl Shown for http::header::InvalidHeaderName {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a valid header name")
    }
}

/// A header value that is not one, for example one holding a newline. A
/// header value may be a credential, so it is never shown; the text is fixed.
impl Shown for http::header::InvalidHeaderValue {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a valid header value")
    }
}

/// A URL that could not be parsed. `url::ParseError` is a field-less enum
/// whose `Display` is one fixed sentence per variant, such as `invalid port
/// number`, and holds no part of the URL.
/// Fixed words of this crate's (`crate::host`), naming no domain.
impl Shown for crate::host::DomainRefusal {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Shown for url::ParseError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A rotating user agent list the settings refused.
///
/// Its `Display` names the entry by its index, in fixed words, and never
/// quotes it: the type holds only the index.
impl Shown for crate::settings::UserAgentRefusal {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A response that could not be parsed as a feed (RSS 2.0, Atom, RDF or
/// JSON Feed).
///
/// Checked against `feed-rs` 2.4's source, not assumed: `ParseError`'s two
/// fixed variants and the `&'static str` element name in the third hold
/// nothing from the feed; an I/O failure and a JSON error already have
/// their own `Shown` impls above, reused here. `JsonUnsupportedVersion`
/// carries a JSON Feed's own declared `version` string verbatim, and the
/// XML reader's error nests `quick-xml`'s own error types deep enough
/// that this module has not read every one of them closely enough to
/// promise none quotes a document value — both are shown as fixed words
/// rather than guessed at.
impl Shown for feed_rs::parser::ParseFeedError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use feed_rs::parser::{ParseErrorKind, ParseFeedError as Failure};
        match self {
            Failure::ParseError(ParseErrorKind::NoFeedRoot) => f.write_str("no feed root element"),
            Failure::ParseError(ParseErrorKind::UnknownMimeType(_)) => {
                f.write_str("unsupported feed content type")
            }
            Failure::ParseError(ParseErrorKind::MissingContent(element)) => {
                write!(f, "missing content element `{element}`")
            }
            Failure::IoError(err) => err.show(f),
            Failure::JsonSerde(err) => err.show(f),
            Failure::JsonUnsupportedVersion(_) => f.write_str("unsupported JSON Feed version"),
            Failure::XmlReader(_) => f.write_str("the feed's XML could not be parsed"),
        }
    }
}

/// An HTTP client error.
///
/// Its `Display` ends with ` for url (…)`, the request's URL with its query,
/// and on some paths with a user name and password: a URL that fails before
/// the client takes the credentials out of it, a redirect's target, a proxy
/// named with its password. Shown: what failed, the status, and the I/O error
/// kind beneath it, such as `connection refused`. The caller names the URL
/// through `RedactedUrl` where it needs to.
impl Shown for reqwest::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = if self.is_timeout() {
            "the request timed out"
        } else if self.is_connect() {
            "could not connect"
        } else if self.is_builder() {
            "the request could not be built"
        } else if self.is_redirect() {
            "following a redirect failed"
        } else if self.is_status() {
            "the server answered with an error status"
        } else if self.is_decode() {
            "the body could not be decoded"
        } else if self.is_body() {
            "reading the body failed"
        } else if self.is_request() {
            "sending the request failed"
        } else {
            "the HTTP client failed"
        };
        f.write_str(what)?;
        // A status's `Display` is its code and the standard reason phrase.
        if let Some(status) = self.status() {
            write!(f, " ({status})")?;
        }
        if let Some(kind) = io_kind_beneath(self) {
            write!(f, " ({kind})")?;
        }
        // A test build's refusal to resolve a name, in its fixed words.
        if crate::hermetic::refused_beneath(self) {
            write!(f, " ({})", crate::hermetic::REFUSED)?;
        }
        Ok(())
    }
}

/// An I/O error.
///
/// One the operating system reported displays the operating system's words,
/// which name no path. One made from another error displays that error's
/// text, so an error of a crate this module knows is shown through it; any
/// other is a message this crate built, or a library's fixed words, such as
/// `stream did not contain valid UTF-8`.
impl Shown for std::io::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(inner) = self.get_ref() {
            if let Some(err) = inner.downcast_ref::<serde_json::Error>() {
                return err.show(f);
            }
            if let Some(err) = inner.downcast_ref::<csv::Error>() {
                return err.show(f);
            }
            if let Some(err) = inner.downcast_ref::<reqwest::Error>() {
                return err.show(f);
            }
            if let Some(err) = inner.downcast_ref::<crate::Error>() {
                return err.show(f);
            }
        }
        fmt::Display::fmt(self, f)
    }
}

/// A CSV error.
///
/// Reading and writing positions and counts name no cell; a serializer's or
/// deserializer's message is serde's, and quotes the value, so it is shown
/// without it.
impl Shown for csv::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind() {
            csv::ErrorKind::Io(err) => err.show(f),
            csv::ErrorKind::Serialize(message) => {
                write!(f, "CSV write error: {}", without_values(message))
            }
            csv::ErrorKind::Deserialize { pos, err } => {
                f.write_str("CSV read error")?;
                if let Some(pos) = pos {
                    write!(f, " on line {}", pos.line())?;
                }
                if let Some(field) = err.field() {
                    write!(f, " in field {field}")?;
                }
                write!(f, ": {}", without_values(&err.kind().to_string()))
            }
            // `Utf8`, `UnequalLengths` and `Seek`: positions and counts.
            _ => fmt::Display::fmt(self, f),
        }
    }
}

/// A task that did not return. Its `Display` carries the panic's message,
/// which is whatever the panicking code formatted, another crate's error
/// through `unwrap` included. Shown: whether it panicked or was cancelled.
impl Shown for tokio::task::JoinError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_cancelled() {
            "the task was cancelled"
        } else {
            "the task panicked"
        })
    }
}

/// A panic's payload: what `panic!` carried, as `catch_unwind`, a task's
/// `JoinError` or a resumed unwind hands it back.
pub(crate) struct Payload<'a>(pub(crate) &'a (dyn Any + Send));

/// A panic, by the rule in the module documentation: std's own words for it,
/// and what [`without_values`] keeps of the error an `unwrap` panicked over,
/// never the words the panicking code wrote.
impl Shown for Payload<'_> {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `panic!` with a literal alone carries a `&'static str`, and with
        // arguments a `String`; anything else came from `panic_any` or
        // `resume_unwind`.
        if let Some(message) = self.0.downcast_ref::<&'static str>() {
            f.write_str(&panic_message(message))
        } else if let Some(message) = self.0.downcast_ref::<String>() {
            f.write_str(&panic_message(message))
        } else if let Some(ended) = self.0.downcast_ref::<tokio::task::JoinError>() {
            // A task's end resumed as a panic, as the engine resumes a task
            // the runtime cancelled.
            ended.show(f)
        } else {
            f.write_str("a panic that carried no message")
        }
    }
}

/// A task that did not return: the payload of its panic, shown by the rule
/// for a panic, or that it was cancelled.
pub(crate) struct Ended(std::result::Result<Box<dyn Any + Send>, tokio::task::JoinError>);

impl From<tokio::task::JoinError> for Ended {
    fn from(err: tokio::task::JoinError) -> Self {
        Self(err.try_into_panic())
    }
}

impl Shown for Ended {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(payload) => Payload(payload.as_ref()).show(f),
            Err(cancelled) => cancelled.show(f),
        }
    }
}

/// The panic messages std writes that carry no value, kept whole.
const STD_PANICS: [&str; 17] = [
    "called `Option::unwrap()` on a `None` value",
    "explicit panic",
    "not implemented",
    "not yet implemented",
    "internal error: entered unreachable code",
    "attempt to add with overflow",
    "attempt to subtract with overflow",
    "attempt to multiply with overflow",
    "attempt to divide by zero",
    "attempt to divide with overflow",
    "attempt to calculate the remainder with a divisor of zero",
    "attempt to calculate the remainder with overflow",
    "attempt to negate with overflow",
    "attempt to shift left with overflow",
    "attempt to shift right with overflow",
    "`async fn` resumed after completion",
    "`async fn` resumed after panicking",
];

/// How std's assertions begin. What follows is the asserted expression, or
/// the message the assertion was given, and the values it compared are on the
/// lines after; only these words are kept.
const ASSERTIONS: [&str; 4] = [
    "assertion failed",
    "assertion `left == right` failed",
    "assertion `left != right` failed",
    "assertion `left matches right` failed",
];

/// How `Result::unwrap` panics, before `: ` and the error's `Debug`.
const UNWRAPPED_ERR: &str = "called `Result::unwrap()` on an `Err` value";

/// How `Result::unwrap_err` panics, before `: ` and the value's `Debug`,
/// which is never shown.
const UNWRAPPED_OK: &str = "called `Result::unwrap_err()` on an `Ok` value";

/// What is shown of a panic whose message is not one of std's.
const LEFT_OUT: &str = "the message is left out, since it may quote input";

/// What may be shown of a panic's message; see the module documentation.
///
/// Only the first line is read: `assert_eq!` writes the values it compared
/// on the lines after.
fn panic_message(message: &str) -> String {
    let line = message.lines().next().unwrap_or_default();
    if STD_PANICS.contains(&line) {
        return line.to_owned();
    }
    if let Some(assertion) = ASSERTIONS.iter().find(|assertion| {
        line.strip_prefix(**assertion)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
    }) {
        return (*assertion).to_owned();
    }
    if let Some(debugged) = line
        .strip_prefix(UNWRAPPED_ERR)
        .and_then(|rest| rest.strip_prefix(": "))
    {
        return format!("{UNWRAPPED_ERR}{}", debugged_error(debugged));
    }
    if line.starts_with(UNWRAPPED_OK) {
        return UNWRAPPED_OK.to_owned();
    }
    if let Some(numbers) = line.strip_prefix("index out of bounds: the len is ")
        && let Some((len, index)) = numbers.split_once(" but the index is ")
        && is_number(len)
        && is_number(index)
    {
        return line.to_owned();
    }
    LEFT_OUT.to_owned()
}

/// What may be shown of an error's `Debug`, as `Result::unwrap` panics with
/// it: its type's or variant's name, when it begins with one, and what
/// [`without_values`] keeps of the first string it holds, when that is a
/// message this module knows. Each is preceded by `: `; nothing else is kept.
///
/// A derived `Debug` begins with the name and puts every string in double
/// quotes, escaped, as `Error("invalid type: string \"…\"", line: 1, column:
/// 9)`, which is `serde_json`'s.
fn debugged_error(debugged: &str) -> String {
    let mut out = String::new();
    let name_end = debugged
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .unwrap_or(debugged.len());
    let (name, after) = debugged.split_at(name_end);
    if name.starts_with(|character: char| character.is_ascii_uppercase())
        && name.len() <= 64
        && (after.starts_with('(') || after.starts_with(" {"))
    {
        out.push_str(": ");
        out.push_str(name);
    }
    if let Some((_, body)) = debugged.split_once('"') {
        let kept = without_values(&unescaped_debug_string(body));
        if kept != UNRECOGNISED {
            out.push_str(": ");
            out.push_str(&kept);
        }
    }
    out
}

/// The string written with `{:?}` whose opening quote precedes `body`,
/// unescaped, up to its closing quote.
fn unescaped_debug_string(body: &str) -> String {
    let mut out = String::new();
    let mut characters = body.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => break,
            '\\' => match characters.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('0') => out.push('\0'),
                // `\u{7f}`: the braces around the hexadecimal digits.
                Some('u') => {
                    let digits: String = characters
                        .by_ref()
                        .skip(1)
                        .take_while(|digit| *digit != '}')
                        .collect();
                    if let Some(decoded) = u32::from_str_radix(&digits, 16)
                        .ok()
                        .and_then(char::from_u32)
                    {
                        out.push(decoded);
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

/// Whether `text` is a number written in decimal digits.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A `JSONPath` expression that could not be used.
///
/// Several of its messages quote the expression, which the program wrote, and
/// one prints a value of the JSON document the expression was applied to,
/// which the site wrote. Shown: which of those failed, in fixed words.
impl Shown for jsonpath_rust::parser::errors::JsonPathError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use jsonpath_rust::parser::errors::JsonPathError as Failure;
        match self {
            Failure::MaxNestingDepthExceeded(limit) => {
                write!(f, "the expression nests deeper than {limit}")
            }
            Failure::PestError(_) => f.write_str("the expression does not parse"),
            Failure::InvalidNumber(_) => f.write_str("a number in the expression is not one"),
            Failure::InvalidJsonPath(_) => {
                f.write_str("the expression does not apply to this document")
            }
            _ => f.write_str("the expression could not be used"),
        }
    }
}

/// The refusal of a document by libxml2: fixed words (`Got a Null pointer`,
/// `Document too large for i32.`), with no part of the document.
#[cfg(feature = "xpath")]
impl Shown for libxml::parser::XmlParseError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}






/// An object store's error.
///
/// Its text ends with the HTTP client's failure, which for Google Cloud
/// Storage names the request's URI, an upload's session among it, and repeats
/// the body the server answered with. Shown: what failed, for which object,
/// and the I/O error kind beneath it. The object's name is the destination a
/// feed checked, which `export/uri.rs` explains a failure must name.
#[cfg(feature = "gcs")]
impl Shown for object_store::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use object_store::Error as Store;
        match self {
            Store::NotFound { path, .. } => write!(f, "{path} was not found")?,
            Store::AlreadyExists { path, .. } => write!(f, "{path} already exists")?,
            Store::Precondition { path, .. } => write!(f, "a precondition failed for {path}")?,
            Store::NotModified { path, .. } => write!(f, "{path} was not modified")?,
            Store::PermissionDenied { path, .. } => write!(f, "permission was denied for {path}")?,
            Store::Unauthenticated { path, .. } => {
                write!(f, "the request for {path} was not authenticated")?;
            }
            Store::Generic { store, .. } => write!(f, "the {store} store failed")?,
            Store::InvalidPath { .. } => {
                f.write_str("the object name is not one the store accepts")?;
            }
            _ => f.write_str("the object store failed")?,
        }
        if let Some(kind) = io_kind_beneath(self) {
            write!(f, " ({kind})")?;
        }
        Ok(())
    }
}

/// A NATS client error: its kind, such as `timed out` or `authorization
/// violation`, which is fixed text, and the I/O error kind beneath it. The
/// server's own words, which the client puts beneath some kinds, are shown
/// only where `export/nats.rs` has checked what they are.
#[cfg(feature = "nats")]
impl<Kind> Shown for async_nats::error::Error<Kind>
where
    Kind: Clone + fmt::Debug + fmt::Display + PartialEq + 'static,
{
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.kind(), f)?;
        if let Some(kind) = io_kind_beneath(self) {
            write!(f, " ({kind})")?;
        }
        Ok(())
    }
}

/// Rendering or registering Prometheus metrics failed.
///
/// A registration conflict and a label count are fixed words and numbers; a
/// free-text message may name a label value, which the crawl's statistics
/// wrote, so it is left out, as is the encoder's.
#[cfg(feature = "prometheus")]
impl Shown for prometheus::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            prometheus::Error::AlreadyReg | prometheus::Error::InconsistentCardinality { .. } => {
                fmt::Display::fmt(self, f)
            }
            prometheus::Error::Io(err) => err.show(f),
            prometheus::Error::Msg(_) => f.write_str("the metrics could not be encoded"),
        }
    }
}

/// An HTTP connection the metrics endpoint served ended with an error. Its
/// text is one of `hyper`'s fixed descriptions, such as `connection closed
/// before message completed`, and names no request.
#[cfg(feature = "prometheus")]
impl Shown for hyper::Error {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An error the NATS server sent: fixed words for the kinds the client names,
/// and for any other the condition the server's sentence names, up to the
/// first thing it quotes, without a URL or an address, and the subject it
/// quotes when that is one.
///
/// nats-server's errors name a condition and then what it concerns, quoted
/// (`Permissions Violation for Publish to "crawl.items"`), but they are
/// another program's words, and the exporter scrubbed the credentials in use
/// out of each message it built from them by hand, one call site at a time.
/// Shown here, every place the text goes is covered by one rule.
#[cfg(feature = "nats")]
impl Shown for async_nats::ServerError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            async_nats::ServerError::AuthorizationViolation => {
                f.write_str("authorization violation")
            }
            async_nats::ServerError::SlowConsumer(_) => f.write_str("slow consumer"),
            async_nats::ServerError::Other(message) => {
                let line = message.lines().next().unwrap_or_default();
                let (condition, quoted) = line.split_once(['"', '\'', '`']).unwrap_or((line, ""));
                let words: Vec<&str> = condition
                    .split_whitespace()
                    .filter(|word| !word.contains("://") && !word.contains('@'))
                    .collect();
                if words.is_empty() {
                    return f.write_str("an error the server did not name");
                }
                f.write_str(&words.join(" "))?;
                // What the condition concerns, when it is a subject: the
                // crawl's own, or an inbox, in the characters a subject is
                // written in, which no credential needs.
                let subject = quoted.split(['"', '\'', '`']).next().unwrap_or_default();
                if quoted.len() > subject.len()
                    && (1..=256).contains(&subject.len())
                    && subject
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-*>".contains(&byte))
                {
                    write!(f, " \"{subject}\"")?;
                }
                Ok(())
            }
        }
    }
}

/// Draining a NATS connection failed: fixed words, and the I/O error kind
/// beneath, as for the client's other errors.
#[cfg(feature = "nats")]
impl Shown for async_nats::client::DrainError {
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("draining the connection failed")?;
        if let Some(kind) = io_kind_beneath(self) {
            write!(f, " ({kind})")?;
        }
        Ok(())
    }
}

/// The kind of the first I/O error among `err`'s causes.
fn io_kind_beneath(err: &(dyn std::error::Error + 'static)) -> Option<std::io::ErrorKind> {
    let mut cause = err.source();
    while let Some(current) = cause {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            return Some(io.kind());
        }
        cause = current.source();
    }
    None
}

/// Whether `text` is a TOML bare key: letters, digits, `_` and `-`, and not
/// so long that it reads as a value.
fn is_bare_key(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Whether `text` is a parser's token such as `=`, `]]` or `'''`: punctuation
/// alone, too short to hold anything.
fn is_token(text: &str) -> bool {
    (1..=3).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_punctuation())
}

/// How the messages this module keeps begin: serde's (`invalid type:`,
/// `unknown field`, …), `toml`'s and its parser's (`invalid basic string`,
/// `duplicate key`, `unclosed array`, …) and `serde_json`'s (`EOF while
/// parsing`, `trailing characters`, `key must be a string`, …).
const KNOWN_FIRST_WORDS: [&str; 22] = [
    "invalid",
    "unknown",
    "missing",
    "duplicate",
    "unexpected",
    "unclosed",
    "extra",
    "expected",
    "unquoted",
    "cannot",
    "wanted",
    "integer",
    "floating-point",
    "value",
    "recursion",
    "incomplete",
    "EOF",
    "trailing",
    "key",
    "number",
    "control",
    "lone",
];

/// The text [`without_values`] gives for a message it does not recognise.
const UNRECOGNISED: &str = "the input is not in the form expected";

/// `message` without the values it quotes; see the module documentation.
///
/// Only the first line is read: every message this module keeps is one line,
/// and a second would be a snippet of the input.
pub(crate) fn without_values(message: &str) -> String {
    let line = message.lines().next().unwrap_or_default();
    let mut out = String::new();
    let mut rest = line;
    // Whether the last quoted part was kept, so that `, ` and `or` continue a
    // list of names only when the list began with one.
    let mut listing = false;
    while let Some(at) = rest.find(['"', '`']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let mut characters = from.chars();
        let quote = characters.next();
        let body = characters.as_str();
        if quote == Some('"') {
            // A value written with `{:?}`, whose own quotes are escaped.
            rest = body.get(debug_string_end(body)..).unwrap_or_default();
            listing = false;
            continue;
        }
        let Some(end) = body.find('`') else {
            rest = "";
            break;
        };
        let (content, after) = body.split_at(end);
        rest = after.get(1..).unwrap_or_default();
        let preceding = out.trim_end();
        let names_a_key = ["field", "key", "expected", "of"]
            .iter()
            .any(|word| ends_with_word(preceding, word))
            || (listing && (preceding.ends_with(',') || ends_with_word(preceding, "or")));
        listing = (names_a_key && is_bare_key(content)) || is_token(content);
        if listing {
            out.push('`');
            out.push_str(content);
            out.push('`');
        }
    }
    out.push_str(rest);
    // A URL or an address written without quotes is left out too: nothing a
    // kept message says needs one.
    let words: Vec<&str> = out
        .split_whitespace()
        .filter(|word| !word.contains("://") && !word.contains('@'))
        .collect();
    let mut tidy = words.join(" ").replace(" ,", ",").replace(" :", ":");
    // `toml` lists a table's unexpected keys unquoted, as they were written.
    if let Some(at) = tidy.find("unexpected keys in table") {
        tidy.truncate(at + "unexpected keys in table".len());
    }
    let known = tidy
        .split_whitespace()
        .next()
        .is_some_and(|first| KNOWN_FIRST_WORDS.contains(&first.trim_end_matches(':')));
    if known { tidy } else { UNRECOGNISED.to_owned() }
}

/// Where the string written with `{:?}` whose opening quote precedes `body`
/// ends: one past its closing quote, or the end of `body`.
fn debug_string_end(body: &str) -> usize {
    let mut escaped = false;
    for (at, character) in body.char_indices() {
        match character {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1,
            _ => {}
        }
    }
    body.len()
}

/// Whether `text` ends with `word` as a whole word.
fn ends_with_word(text: &str, word: &str) -> bool {
    text.strip_suffix(word).is_some_and(|before| {
        before
            .chars()
            .next_back()
            .is_none_or(|character| !character.is_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::creds::generated_secret;

    /// Proves serde's and `toml`'s messages keep what says what to fix, and
    /// lose every value they quote.
    #[test]
    fn a_message_keeps_its_names_and_loses_its_values() {
        let secret = generated_secret();
        let cases = [
            (
                format!(
                    "invalid type: string \"nats://crawler:{secret}@host/items\", expected a sequence"
                ),
                "invalid type: string, expected a sequence".to_owned(),
            ),
            (
                format!("invalid type: string \"with \\\"escaped\\\" {secret}\", expected u64"),
                "invalid type: string, expected u64".to_owned(),
            ),
            (
                format!("invalid value: integer `{secret}`, expected u16"),
                "invalid value: integer, expected u16".to_owned(),
            ),
            (
                format!("unknown variant `{secret}`, expected `get` or `post`"),
                "unknown variant, expected `get` or `post`".to_owned(),
            ),
            (
                "unknown field `depth_limt`, expected one of `depth_limit`, `feeds`".to_owned(),
                "unknown field `depth_limt`, expected one of `depth_limit`, `feeds`".to_owned(),
            ),
            (
                format!("unknown field `nats://crawler:{secret}@host`, expected `feeds`"),
                "unknown field, expected `feeds`".to_owned(),
            ),
            (
                "missing field `url`".to_owned(),
                "missing field `url`".to_owned(),
            ),
            (
                "invalid basic string, expected `\"`".to_owned(),
                "invalid basic string, expected `\"`".to_owned(),
            ),
            ("extra `=`".to_owned(), "extra `=`".to_owned()),
            (
                format!("expected table key `0`, but was `{secret}`"),
                "expected table key `0`, but was".to_owned(),
            ),
            (
                format!("unexpected keys in table: {secret}, available keys: a, b"),
                "unexpected keys in table".to_owned(),
            ),
            (format!("proxy {secret} refused"), UNRECOGNISED.to_owned()),
            (
                format!("invalid proxy nats://crawler:{secret}@host"),
                "invalid proxy".to_owned(),
            ),
            (
                format!("duplicate key\nfeeds = \"{secret}\""),
                "duplicate key".to_owned(),
            ),
        ];
        for (message, expected) in cases {
            let kept = without_values(&message);
            assert!(
                !kept.contains(&secret),
                "the generated secret survived in what is shown of a message"
            );
            assert_eq!(kept, expected, "for a message shaped like {expected:?}");
        }
    }

    /// Proves a TOML error shows its position and not the document line its
    /// own `Display` prints.
    #[test]
    fn a_toml_error_shows_its_position_and_not_the_line() {
        let secret = generated_secret();
        let document =
            format!("depth_limit = 1\nfeeds = \"nats://crawler:{secret}@127.0.0.1/items\"\n");
        let Err(err) = toml::from_str::<crate::settings::Settings>(&document) else {
            panic!("a string where a list belongs must not parse");
        };
        assert!(
            err.to_string().contains(&secret),
            "this test is only worth something while toml's own text quotes the line"
        );
        let text = shown(&err).to_string();
        assert!(
            !text.contains(&secret),
            "the generated secret survived in what is shown of the TOML error"
        );
        assert!(
            text.starts_with("line 2, column 9: invalid type: string, expected a sequence"),
            "the position and what was expected must stay: {text}"
        );
    }

    /// A payload as `catch_unwind` hands one back.
    fn boxed<T: Any + Send>(value: T) -> Box<dyn Any + Send> {
        Box::new(value)
    }

    /// Proves a panic shows std's words, and the message of the error an
    /// `unwrap` panicked over without its values, and never the words the
    /// panicking code wrote.
    #[test]
    fn a_panic_shows_std_words_and_never_its_own() {
        let secret = generated_secret();
        let Err(serde) = serde_json::from_str::<u64>(&format!("\"{secret}\"")) else {
            panic!("a string is not a number");
        };
        let cases = [
            (
                boxed(format!("the token {secret} was refused")),
                LEFT_OUT.to_owned(),
            ),
            (boxed(secret.clone()), LEFT_OUT.to_owned()),
            (boxed("explicit panic"), "explicit panic".to_owned()),
            (
                boxed("called `Option::unwrap()` on a `None` value"),
                "called `Option::unwrap()` on a `None` value".to_owned(),
            ),
            (
                boxed(format!(
                    "called `Result::unwrap()` on an `Err` value: {serde:?}"
                )),
                format!("{UNWRAPPED_ERR}: Error: invalid type: string, expected u64"),
            ),
            (
                boxed(format!(
                    "called `Result::unwrap()` on an `Err` value: \"{secret}\""
                )),
                UNWRAPPED_ERR.to_owned(),
            ),
            (
                boxed(format!(
                    "called `Result::unwrap()` on an `Err` value: Refused {{ token: \
                     \"{secret}\" }}"
                )),
                format!("{UNWRAPPED_ERR}: Refused"),
            ),
            (
                boxed(format!(
                    "called `Result::unwrap_err()` on an `Ok` value: \"{secret}\""
                )),
                UNWRAPPED_OK.to_owned(),
            ),
            (
                boxed(format!(
                    "assertion `left == right` failed: {secret}\n  left: \"{secret}\"\n right: \"\""
                )),
                "assertion `left == right` failed".to_owned(),
            ),
            (
                boxed(format!("assertion failed: token == \"{secret}\"")),
                "assertion failed".to_owned(),
            ),
            (
                boxed("index out of bounds: the len is 3 but the index is 5"),
                "index out of bounds: the len is 3 but the index is 5".to_owned(),
            ),
            (
                boxed(format!(
                    "index out of bounds: the len is {secret} but the index is 5"
                )),
                LEFT_OUT.to_owned(),
            ),
            (boxed(7_u8), "a panic that carried no message".to_owned()),
        ];
        for (payload, expected) in cases {
            let text = shown(&Payload(payload.as_ref())).to_string();
            assert!(
                !text.contains(&secret),
                "the generated secret survived in what is shown of a panic"
            );
            assert_eq!(text, expected, "for a panic shown as {expected:?}");
        }
    }

    /// Proves a task's panic and its cancellation are shown by the same rule.
    #[tokio::test]
    async fn a_task_that_did_not_return_shows_by_the_same_rule() {
        let secret = generated_secret();
        let message = format!("the token {secret} was refused");
        let Some(panicked) = tokio::spawn(async move { panic!("{message}") }).await.err() else {
            panic!("a task that panics must not return");
        };
        let text = shown(&Ended::from(panicked)).to_string();
        assert!(
            !text.contains(&secret),
            "the generated secret survived in what is shown of a task's panic"
        );
        assert_eq!(text, LEFT_OUT);
        for resumed in [false, true] {
            let pending = tokio::spawn(std::future::pending::<()>());
            pending.abort();
            let Some(cancelled) = pending.await.err() else {
                panic!("an aborted task must not return");
            };
            // Resumed as a panic's payload, as the engine resumes a task the
            // runtime cancelled, it must say the same.
            let text = if resumed {
                shown(&Payload(&cancelled)).to_string()
            } else {
                shown(&Ended::from(cancelled)).to_string()
            };
            assert_eq!(text, "the task was cancelled");
        }
    }

    /// Proves a JSON data error shows serde's words, the position and no
    /// value.
    #[test]
    fn a_json_error_shows_its_position_and_not_the_value() {
        let secret = generated_secret();
        let Err(err) = serde_json::from_str::<u64>(&format!("\"{secret}\"")) else {
            panic!("a string is not a number");
        };
        let text = shown(&err).to_string();
        assert!(
            !text.contains(&secret),
            "the generated secret survived in what is shown of the JSON error"
        );
        assert!(
            text.starts_with("invalid type: string, expected u64 at line 1 column "),
            "serde's words and the position must stay: {text}"
        );
    }

    /// Proves an error the NATS server sent is shown by the condition it names
    /// and the subject it quotes, and never by a value, a URL or an address in
    /// it: the exporter used to scrub the credentials in use out of each
    /// message built from one by hand.
    #[cfg(feature = "nats")]
    #[test]
    fn a_nats_server_error_is_shown_by_its_condition_and_subject() {
        let secret = crate::export::creds::generated_secret();
        let cases = [
            (
                "Permissions Violation for Publish to \"crawl.items\"".to_owned(),
                "Permissions Violation for Publish to \"crawl.items\"",
            ),
            (
                format!("Authorization Violation for nats://crawler:{secret}@host:4222"),
                "Authorization Violation for",
            ),
            (
                format!("User Authentication Failed for \"{secret} with spaces\""),
                "User Authentication Failed for",
            ),
            (format!("'{secret}'"), "an error the server did not name"),
        ];
        for (sent, expected) in cases {
            let text = shown(&async_nats::ServerError::Other(sent)).to_string();
            assert_eq!(text, expected);
            assert!(
                !text.contains(&secret),
                "the value must not be shown: {text}"
            );
        }
        assert_eq!(
            shown(&async_nats::ServerError::AuthorizationViolation).to_string(),
            "authorization violation"
        );
    }
}
