//! Proves no message built anywhere in `export/` interpolates anything that
//! has not been listed as safe to show, by reading the source.
//!
//! # The rule
//!
//! **An error or log line in `export/` never interpolates text read from a
//! destination, and names a destination only once it has been checked.** A
//! file being appended to may hold anything, a secret pasted into the wrong
//! file among it, and a destination as written may carry a credential. What
//! a message holds is printed by the program running the crawl, kept by
//! whatever collects its standard error, and logged by the engine.
//!
//! # Why it is checked by reading the code
//!
//! The rule used to be held file by file. `uri.rs` holds it with a type,
//! `Refusal`, and a scan of itself alone. `format.rs` stated it in a comment
//! beside one refusal while three others quoted the file being appended to,
//! and `gcs.rs` quoted an object name it refused. Each fix was right where it
//! was made, and the next message was written without it.
//!
//! A type holds the rule where a message can be built from fixed parts:
//! `Refusal` in `uri.rs` and `AppendRefusal` in `format.rs`. Most messages here
//! also carry things no type vouches for, another crate's error or a server's
//! address, so this test finds every place production code builds a message
//! (each `format!`, `write!`, error constructor, `write_str` and `tracing`
//! macro) and lists what each one interpolates: a `{name}` in its format
//! string, an argument after the string, a field of a log line, or the value
//! handed to a constructor. Each of those must appear in [`ALLOWED`] for its
//! file and the function it is in, beside the reason it is safe to show. A new
//! message that interpolates something new fails here until that reason is
//! written down where a reviewer reads it, and an entry nothing uses any more
//! fails too, so the list stays true.
//!
//! An entry names the function because a name means different things in
//! different places: `declared` is a count of columns where a refusal is
//! displayed, and was the list of column names where the refusals that
//! leaked were built.
//!
//! This catches the shape. The marker-secret tests in `uri.rs`, `feed.rs` and
//! `gcs.rs` catch a value slipping through something this list allows.
//!
//! # What it does not see
//!
//! It reads text, not types. Text reaches a message unseen only if it is
//! handed over without passing through one of the calls above, such as a
//! `String` from elsewhere put straight into `ExportFlow::Stop`. Test code, a
//! `mod tests` or an item marked `#[cfg(test)]`, is not scanned.

use std::collections::BTreeSet;

use crate::error::Result;

/// Every source file in `export/`, whichever features compile it, as the text
/// this test was compiled with.
const SOURCES: [(&str, &str); 8] = [
    ("creds.rs", include_str!("creds.rs")),
    ("feed.rs", include_str!("feed.rs")),
    ("format.rs", include_str!("format.rs")),
    ("gcs.rs", include_str!("gcs.rs")),
    ("mod.rs", include_str!("mod.rs")),
    ("nats.rs", include_str!("nats.rs")),
    ("storage.rs", include_str!("storage.rs")),
    ("uri.rs", include_str!("uri.rs")),
];

/// Files in `export/` that only tests compile, and so are not scanned.
const TEST_ONLY: [&str; 1] = ["message_scan.rs"];

/// What each message in `export/` may interpolate, and why that is safe to
/// show: `(file, function, expression, reason)`.
///
/// The function is the innermost `fn` the message is built in. The expression
/// is matched as written, with runs of whitespace read as one space, every
/// string literal read as `"…"`, and a message-building call nested inside it
/// read as `format!(…)`.
///
/// Two kinds of name are shown on purpose. A checked destination's name (the
/// host, bucket, object or subject a URI parsed to, a file path) is what a
/// failure must name to be diagnosed, as `uri.rs` explains. A name a program
/// chose in code, such as a format's name or an XML tag, is not the
/// destination's to keep secret. Neither is text read from a destination.
const ALLOWED: &[(&str, &str, &str, &str)] = &[
    // creds.rs: describing credentials, never exposing one.
    (
        "creds.rs",
        "describe",
        "path.display()",
        "the path of a credentials file, as the operator named it; the file is never read into \
         a message",
    ),
    (
        "creds.rs",
        "describe",
        "user",
        "a NATS user name, shown to say which credentials are in use; the password beside it is a \
         `Secret`",
    ),
    (
        "creds.rs",
        "from_env",
        "NATS_PASSWORD",
        "the name of an environment variable, a constant",
    ),
    (
        "creds.rs",
        "from_env",
        "NATS_USER",
        "the name of an environment variable, a constant",
    ),
    // feed.rs: the exporter.
    (
        "feed.rs",
        "from_boxed",
        "format.name()",
        "a format's name, such as `csv`, chosen in code",
    ),
    (
        "feed.rs",
        "from_boxed",
        "storage.name()",
        "a storage's name, such as `file`, chosen in code",
    ),
    (
        "feed.rs",
        "latch",
        "shown(&err)",
        "an I/O error from the sink, through `shown`: the operating system's words, or a message a \
         sink built where this scan reads it",
    ),
    (
        "feed.rs",
        "open",
        "self.name.as_str()",
        "the exporter's name, `format->storage`, from the two names chosen in code",
    ),
    (
        "feed.rs",
        "export",
        "shown(&err)",
        "an I/O error from the sink, as in `latch`",
    ),
    (
        "feed.rs",
        "export",
        "reason",
        "the latched I/O error from the sink, as text",
    ),
    (
        "feed.rs",
        "close",
        "shown(&err)",
        "an I/O error from the sink, as in `latch`, or the error a format's `finish` returned, \
         through `shown`",
    ),
    (
        "feed.rs",
        "close",
        "self.name.as_str()",
        "the exporter's name, from the two names chosen in code",
    ),
    (
        "feed.rs",
        "close",
        "format.name()",
        "a format's name, chosen in code",
    ),
    (
        "feed.rs",
        "close",
        "trailer",
        "why the trailer is missing: a fixed sentence, or the format's `finish` error above",
    ),
    (
        "feed.rs",
        "close",
        "message",
        "the sentence built from `trailer` and the sink's error just above it",
    ),
    (
        "feed.rs",
        "close",
        "reason",
        "the latched I/O error from the sink, as text",
    ),
    (
        "feed.rs",
        "flush",
        "shown(&err)",
        "an I/O error from the sink's flush, as in `latch`",
    ),
    (
        "feed.rs",
        "flush",
        "reason",
        "the latched I/O error from the sink, as text",
    ),
    // format.rs: the formats, and the refusals to append.
    (
        "format.rs",
        "encode",
        "UNKNOWN_FIELDS_NAMED",
        "a constant of the crate, how many field names are logged",
    ),
    (
        "format.rs",
        "finish",
        "UNKNOWN_FIELDS_NAMED",
        "a constant of the crate, how many field names were logged",
    ),
    (
        "format.rs",
        "finish",
        "self.unnamed_dropped",
        "a count of values dropped, a number; neither a value nor a name",
    ),
    (
        "format.rs",
        "record",
        "shown(&err)",
        "the csv crate's error writing one record into memory, through `shown`, which gives \
         positions and counts and serde's words without the value, never a cell",
    ),
    (
        "format.rs",
        "record",
        "shown(err.error())",
        "the I/O error beneath the csv writer's failure to hand back its buffer, through `shown`",
    ),
    (
        "format.rs",
        "encode",
        "shape_of(item.value())",
        "a fixed word for the shape of an item the crawl produced",
    ),
    (
        "format.rs",
        "encode",
        "object.len()",
        "how many fields an item has",
    ),
    (
        "format.rs",
        "encode",
        "key.as_str()",
        "the name of a field of an item the crawl produced, never read from the destination",
    ),
    (
        "format.rs",
        "begin",
        "self.root",
        "the XML root tag chosen in code, written into the document, not a message",
    ),
    (
        "format.rs",
        "finish",
        "self.root",
        "the XML root tag chosen in code, written into the document, not a message",
    ),
    (
        "format.rs",
        "xml_name",
        "name",
        "an XML element name made from an item's field, written into the document, not a message",
    ),
    (
        "format.rs",
        "fmt",
        "limit",
        "`ExistingDocument::HEAD_LIMIT`, a constant",
    ),
    (
        "format.rs",
        "fmt",
        "why",
        "a fixed reason chosen by `NotAHeader`",
    ),
    (
        "format.rs",
        "fmt",
        "first",
        "a column position held by `AppendRefusal`",
    ),
    (
        "format.rs",
        "fmt",
        "again",
        "a column position held by `AppendRefusal`",
    ),
    (
        "format.rs",
        "fmt",
        "at",
        "a column position held by `AppendRefusal`",
    ),
    (
        "format.rs",
        "fmt",
        "declared",
        "a count of declared columns held by `AppendRefusal`",
    ),
    (
        "format.rs",
        "fmt",
        "found",
        "a count of the header's columns held by `AppendRefusal`",
    ),
    (
        "format.rs",
        "from",
        "refusal.to_string()",
        "an `AppendRefusal`, which holds no text",
    ),
    // gcs.rs: the object store.
    (
        "gcs.rs",
        "new",
        "bucket",
        "the bucket, built into `target`: a checked gs: URI's, or one a program chose in code",
    ),
    (
        "gcs.rs",
        "new",
        "key",
        "the object name, built into `target`: a checked gs: URI's, or one a program chose in code",
    ),
    (
        "gcs.rs",
        "with_store",
        "key",
        "the object name a program chose in code, built into `target`",
    ),
    (
        "gcs.rs",
        "with_store",
        "store",
        "the object store's description of itself, for a store supplied in code",
    ),
    (
        "gcs.rs",
        "connect",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "the name of an environment variable, a constant",
    ),
    (
        "gcs.rs",
        "connect",
        "credentials.describe()",
        "which credentials are in use, as creds.rs describes them, never a secret",
    ),
    (
        "gcs.rs",
        "connect",
        "self.target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "connect",
        "setup_failure(&err)",
        "a reason rebuilt from the client error's causes by kind, never the client's own words",
    ),
    (
        "gcs.rs",
        "setup_failure",
        "kind",
        "an `io::ErrorKind`, a fixed phrase the standard library chooses",
    ),
    (
        "gcs.rs",
        "setup_failure",
        "category",
        "a fixed phrase chosen by serde_json's error category",
    ),
    (
        "gcs.rs",
        "setup_failure",
        "line",
        "a line number in the credentials file",
    ),
    (
        "gcs.rs",
        "setup_failure",
        "column",
        "a column number in the credentials file",
    ),
    (
        "gcs.rs",
        "location",
        "reason",
        "a fixed reason chosen by the kind of path error, never the name",
    ),
    (
        "gcs.rs",
        "open",
        "credentials.describe()",
        "which credentials are in use, as creds.rs describes them, never a secret",
    ),
    (
        "gcs.rs",
        "open",
        "self.target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "open",
        "shown(&err)",
        "the object store's error starting the upload, through `shown`, which names what failed \
         and the object, never the request or the server's answer",
    ),
    (
        "gcs.rs",
        "fail",
        "message",
        "a failure built by a `format!` in this file, which this scan reads",
    ),
    (
        "gcs.rs",
        "poll_part",
        "self.target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "poll_part",
        "shown(&err)",
        "the object store's error uploading a part, or the task's join error, through `shown`",
    ),
    (
        "gcs.rs",
        "finish",
        "target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "finish",
        "reason",
        "the upload's first failure, built by a `format!` in this file",
    ),
    (
        "gcs.rs",
        "finish",
        "message",
        "why the upload was withheld, built by a `format!` just above it",
    ),
    (
        "gcs.rs",
        "finish",
        "shown(&err)",
        "the object store's error committing or uploading the object, through `shown`",
    ),
    (
        "gcs.rs",
        "abort",
        "target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "abort",
        "shown(&err)",
        "the object store's error aborting the upload, through `shown`",
    ),
    (
        "gcs.rs",
        "poll_write",
        "reason.clone()",
        "the upload's first failure, built by a `format!` in this file",
    ),
    (
        "gcs.rs",
        "poll_write",
        "this.target",
        "the object's `gs://bucket/key`, named so a failure can be diagnosed",
    ),
    (
        "gcs.rs",
        "poll_flush",
        "reason.clone()",
        "the upload's first failure, built by a `format!` in this file",
    ),
    (
        "gcs.rs",
        "poll_shutdown",
        "Error::other as a function",
        "turns the closing future's error, a `String` built by a `format!` in `finish`, into an \
         I/O error",
    ),
    // mod.rs: the set of exporters.
    (
        "mod.rs",
        "close_each",
        "exporter.name()",
        "an exporter's name, chosen in code",
    ),
    (
        "mod.rs",
        "close_each",
        "shown(&err)",
        "what closing one exporter came to: its close error, whose messages are built where this \
         scan reads them, or, when the engine closes, its panic, which `shown.rs` shows by the \
         rule for a panic's payload, or the engine's own words that the close did not return in \
         time, which name the hook, the exporter and the limit",
    ),
    (
        "mod.rs",
        "flush_counted",
        "name",
        "an exporter's name, chosen in code, taken before its flush was spawned",
    ),
    (
        "mod.rs",
        "flush_counted",
        "shown(&err)",
        "an exporter's flush error, whose messages are built where this scan reads them, or the \
         panic of its task, which `shown.rs` shows by the rule for a panic's payload",
    ),
    // nats.rs: the NATS exporter.
    (
        "nats.rs",
        "account",
        "self.published",
        "a count of items published",
    ),
    (
        "nats.rs",
        "account",
        "self.written",
        "a count of items the server confirmed",
    ),
    (
        "nats.rs",
        "account",
        "self.unconfirmed",
        "a count of items published and not confirmed",
    ),
    (
        "nats.rs",
        "account",
        "self.unpublished",
        "a count of items refused unpublished because the connection had gone",
    ),
    (
        "nats.rs",
        "new",
        "server.trim_end_matches('/')",
        "the server address handed to the URI parser, which checks it; not a message",
    ),
    (
        "nats.rs",
        "new",
        "subject",
        "the subject handed to the URI parser, which checks it; not a message",
    ),
    (
        "nats.rs",
        "stop",
        "self.server",
        "the `nats://host:port` the URI parser checked, which never carries a credential",
    ),
    (
        "nats.rs",
        "at_risk",
        "self.server",
        "the `nats://host:port` the URI parser checked, which never carries a credential",
    ),
    (
        "nats.rs",
        "authenticate",
        "path.display()",
        "the credentials file's path, as the operator named it",
    ),
    (
        "nats.rs",
        "authenticate",
        "NATS_CREDS",
        "the name of an environment variable, a constant",
    ),
    (
        "nats.rs",
        "authenticate",
        "err.kind()",
        "the kind of error reading a credentials file, never its message, which may quote the file",
    ),
    (
        "nats.rs",
        "connect_options",
        "refusal",
        "the server's error for a refused confirmation, only when `refuses_confirmation` matched it, through `shown`: the condition it names and the subject it quotes",
    ),
    (
        "nats.rs",
        "open",
        "refusal",
        "the NATS server's refusal of the message confirmations travel on, through `shown`: the condition it names and the subject it quotes",
    ),
    (
        "nats.rs",
        "open",
        "FLUSH_TIMEOUT.as_secs()",
        "a constant number of seconds",
    ),
    (
        "nats.rs",
        "open",
        "why",
        "a reason built just above from a fixed phrase, a constant or the server's refusal through `shown`",
    ),
    (
        "nats.rs",
        "export",
        "refusal",
        "the NATS server's refusal of the message confirmations travel on, through `shown`: the condition it names and the subject it quotes",
    ),
    (
        "nats.rs",
        "close",
        "refusal",
        "the NATS server's refusal of the message confirmations travel on: the text of a permission violation, which names the permission and an `_INBOX` subject, never a credential",
    ),
    (
        "nats.rs",
        "open",
        "self.server",
        "the `nats://host:port` the URI parser checked, which never carries a credential",
    ),
    (
        "nats.rs",
        "open",
        "self.subject",
        "the NATS subject the URI parser checked",
    ),
    (
        "nats.rs",
        "open",
        "credentials.describe()",
        "which credentials are in use, as creds.rs describes them, never a secret",
    ),
    (
        "nats.rs",
        "connect_options",
        "server",
        "a copy of `self.server` for the client's event callback",
    ),
    (
        "nats.rs",
        "connect_options",
        "other",
        "a NATS client event, which names a state of the connection",
    ),
    (
        "nats.rs",
        "open",
        "shown(&err)",
        "the client's connection error through `shown`, its kind and an I/O error kind",
    ),
    (
        "nats.rs",
        "account",
        "self.refused",
        "a count of items not confirmed because the server sent an error first",
    ),
    (
        "nats.rs",
        "connect_options",
        "text",
        "an error the NATS server sent, through `shown`: the condition it names and the \
         subject it quotes, as in `Permissions Violation for Publish to \"crawl.items\"`",
    ),
    (
        "nats.rs",
        "open",
        "shown(&stopped)",
        "the join error of the task that connects, through `shown`, which says it panicked or was \
         cancelled and nothing else",
    ),
    (
        "nats.rs",
        "export",
        "self.first_error()",
        "the first error the NATS server sent, or a fixed phrase: nats-server's errors name a \
         condition, a permission or a subject, and it is kept as `shown` shows it",
    ),
    (
        "nats.rs",
        "close",
        "self.first_error()",
        "the first error the NATS server sent, or a fixed phrase: nats-server's errors name a \
         condition, a permission or a subject, and it is kept as `shown` shows it",
    ),
    (
        "nats.rs",
        "close",
        "self.confirmations.errors.load(Ordering::SeqCst)",
        "a count of errors the server sent",
    ),
    ("nats.rs", "export", "size", "the size of an item, in bytes"),
    (
        "nats.rs",
        "export",
        "self.server",
        "the `nats://host:port` the URI parser checked, which never carries a credential",
    ),
    (
        "nats.rs",
        "export",
        "self.subject",
        "the NATS subject the URI parser checked",
    ),
    ("nats.rs", "export", "FLUSH_TIMEOUT.as_secs()", "a constant"),
    (
        "nats.rs",
        "close",
        "shown(&err)",
        "the client's error draining the connection, through `shown`: fixed words and an I/O \
         error kind",
    ),
    ("nats.rs", "close", "FLUSH_TIMEOUT.as_secs()", "a constant"),
    (
        "nats.rs",
        "close",
        "self.server",
        "the `nats://host:port` the URI parser checked, which never carries a credential",
    ),
    (
        "nats.rs",
        "close",
        "ledger.account()",
        "the ledger's counts, in words",
    ),
    (
        "nats.rs",
        "close",
        "ledger.replaced",
        "a count of connections",
    ),
    (
        "nats.rs",
        "close",
        "reason",
        "why flushing failed: a fixed sentence or the client's flush error",
    ),
    // storage.rs: files and standard output.
    (
        "storage.rs",
        "open",
        "now",
        "a fixed phrase chosen by whether the output is now a regular file",
    ),
    (
        "storage.rs",
        "poll_emptied",
        "shown(err)",
        "the operating system's error emptying the file, through `shown`, which does not name it",
    ),
    (
        "storage.rs",
        "poll_emptied",
        "reason.clone()",
        "why emptying the file failed, built by the `format!` below it",
    ),
    (
        "storage.rs",
        "poll_flush",
        "reason.clone()",
        "why emptying the file failed, built by the `format!` in `poll_emptied`",
    ),
    // uri.rs: parsing destinations, where every error is a `Refusal`.
    (
        "uri.rs",
        "describe",
        "path.display()",
        "a parsed file destination's path; `uri.rs` explains why a checked destination is named",
    ),
    (
        "uri.rs",
        "describe",
        "bucket",
        "a checked gs: destination's bucket",
    ),
    (
        "uri.rs",
        "describe",
        "key",
        "a checked gs: destination's object name",
    ),
    (
        "uri.rs",
        "describe",
        "server",
        "a checked nats: destination's server, which never carries a credential",
    ),
    (
        "uri.rs",
        "describe",
        "subject",
        "a checked nats: destination's subject",
    ),
    (
        "uri.rs",
        "parse",
        "Refusal::NotAUri(err)",
        "a `Refusal`, holding `url::ParseError`, whose description is fixed text",
    ),
    (
        "uri.rs",
        "parse_file",
        "Refusal::FileNotLocal",
        "a `Refusal`, which holds no text",
    ),
    (
        "uri.rs",
        "parse_nats",
        "host",
        "the host after the checks that refuse a credential in it, built into the server address",
    ),
    (
        "uri.rs",
        "parse_nats",
        "port",
        "a port number, built into the server address",
    ),
    (
        "uri.rs",
        "fmt",
        "reason",
        "`url::ParseError`, whose description is fixed text",
    ),
    (
        "uri.rs",
        "fmt",
        "NATS_CREDS",
        "the name of an environment variable, a constant",
    ),
    (
        "uri.rs",
        "fmt",
        "NATS_TOKEN",
        "the name of an environment variable, a constant",
    ),
    (
        "uri.rs",
        "fmt",
        "NATS_USER",
        "the name of an environment variable, a constant",
    ),
    (
        "uri.rs",
        "fmt",
        "NATS_PASSWORD",
        "the name of an environment variable, a constant",
    ),
    (
        "uri.rs",
        "fmt",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "the name of an environment variable, a constant",
    ),
    ("uri.rs", "fmt", "place", "a fixed phrase chosen by `Place`"),
    (
        "uri.rs",
        "fmt",
        "index",
        "a feed's position in the list it was configured in, a number",
    ),
    (
        "uri.rs",
        "fmt",
        "later",
        "an `Entry`, which shows a position and holds no text",
    ),
    (
        "uri.rs",
        "fmt",
        "earlier",
        "an `Entry`, which shows a position and holds no text",
    ),
    (
        "uri.rs",
        "fmt",
        "destination",
        "fixed words chosen by `Shared`, naming a kind of destination and none in particular",
    ),
    (
        "uri.rs",
        "fmt",
        "consequence",
        "a fixed sentence chosen by `Shared`",
    ),
    (
        "uri.rs",
        "fmt",
        "remedy",
        "a fixed sentence chosen by `Shared`",
    ),
    (
        "uri.rs",
        "fmt",
        "instead",
        "a fixed sentence chosen by the scheme",
    ),
    ("uri.rs", "fmt", "name", "a scheme's name, from `SCHEMES`"),
    (
        "uri.rs",
        "write_choices",
        "separator",
        "fixed punctuation between the choices",
    ),
    (
        "uri.rs",
        "write_choices",
        "choice",
        "a format's name from `FORMATS` or how a destination of a scheme begins, from `SCHEMES`",
    ),
    (
        "uri.rs",
        "fmt",
        "match part { Part::ObjectName => \"…\", Part::Subject => \"…\", }",
        "fixed words chosen by `Part`",
    ),
    ("uri.rs", "fmt", "format.name()", "a format's fixed name"),
    (
        "uri.rs",
        "fmt",
        "match scheme { Scheme::File => \"…\", Scheme::Nats => \"…\", Scheme::Stdout | Scheme::Gs \
         => \"…\", Scheme::Unknown => \"…\", }",
        "fixed words chosen by `Scheme`",
    ),
    (
        "uri.rs",
        "fmt",
        "scheme",
        "a fixed scheme name chosen by `Feature`",
    ),
    (
        "uri.rs",
        "fmt",
        "feature",
        "a fixed feature name chosen by `Feature`",
    ),
    (
        "uri.rs",
        "from",
        "refusal.to_string()",
        "a `Refusal`, which holds no text from the URI",
    ),
];

/// What a byte of source is part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Code, which is what the scan reads.
    Code,
    /// A comment, which it skips.
    Comment,
    /// A string or character literal, quotes included. Its text is read
    /// only for the `{name}` captures of a format string.
    Literal,
}

/// How a call takes the text it builds a message from.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// A format string after this many other arguments, then the string's
    /// arguments, as `format!` and `write!` take them.
    Format(usize),
    /// A `tracing` macro: fields, then a message and its arguments.
    Log,
    /// Finished text: an error constructor or `write_str`.
    Message,
}

/// Every call that builds text a person may read, spelled up to and
/// including its opening parenthesis.
const CALLS: [(&str, Shape); 21] = [
    ("format!(", Shape::Format(0)),
    ("format_args!(", Shape::Format(0)),
    ("write!(", Shape::Format(1)),
    ("writeln!(", Shape::Format(1)),
    ("print!(", Shape::Format(0)),
    ("println!(", Shape::Format(0)),
    ("eprint!(", Shape::Format(0)),
    ("eprintln!(", Shape::Format(0)),
    ("panic!(", Shape::Format(0)),
    ("trace!(", Shape::Log),
    ("debug!(", Shape::Log),
    ("info!(", Shape::Log),
    ("warn!(", Shape::Log),
    ("error!(", Shape::Log),
    ("event!(", Shape::Log),
    ("Error::other(", Shape::Message),
    ("Error::Config(", Shape::Message),
    ("Error::from(", Shape::Message),
    ("Self::other(", Shape::Message),
    ("Self::Config(", Shape::Message),
    (".write_str(", Shape::Message),
];

/// Error constructors, which can also be handed over as functions, as in
/// `.map_err(io::Error::other)`, and then take text this scan cannot see.
const CONSTRUCTORS: [&str; 5] = [
    "Error::other",
    "Error::Config",
    "Error::from",
    "Self::other",
    "Self::Config",
];

/// Finished text written as a literal turned into a `String`: fixed text.
const FIXED_TEXT: [&str; 4] = [
    "\"…\".to_owned()",
    "\"…\".to_string()",
    "\"…\".into()",
    "String::from(\"…\")",
];

/// Whether `byte` can be part of an identifier.
fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Where `needle` first starts in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// One past the closing quote of the string literal whose opening quote is at
/// `open`.
fn string_end(bytes: &[u8], open: usize) -> usize {
    let mut at = open + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// One past a raw string literal starting at `at` (`r"…"`, `r#"…"#`,
/// `br"…"`), or `None` when none starts there.
fn raw_string_end(bytes: &[u8], at: usize) -> Option<usize> {
    if at > 0 && bytes.get(at - 1).is_some_and(|byte| is_ident(*byte)) {
        return None;
    }
    let (_, rest) = bytes.split_at(at);
    let prefix = if rest.starts_with(b"br") {
        2
    } else if rest.starts_with(b"r") {
        1
    } else {
        return None;
    };
    let hashes = rest
        .iter()
        .skip(prefix)
        .take_while(|byte| **byte == b'#')
        .count();
    if rest.get(prefix + hashes) != Some(&b'"') {
        return None;
    }
    let open = prefix + hashes + 1;
    let mut closing = vec![b'"'];
    closing.extend(std::iter::repeat_n(b'#', hashes));
    let (_, body) = rest.split_at(open);
    Some(find(body, &closing).map_or(bytes.len(), |close| at + open + close + closing.len()))
}

/// One past a character literal whose opening quote is at `open`, or `None`
/// when the quote starts a lifetime such as `'_` or `'static`.
fn char_end(bytes: &[u8], open: usize) -> Option<usize> {
    let next = *bytes.get(open + 1)?;
    if next == b'\\' {
        // The escaped character is skipped, so `'\''` does not end at its
        // second quote.
        let (_, after) = bytes.split_at((open + 3).min(bytes.len()));
        return after
            .iter()
            .position(|byte| *byte == b'\'')
            .map(|close| open + 3 + close + 1);
    }
    let width = match next {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    };
    (bytes.get(open + 1 + width) == Some(&b'\'')).then_some(open + 2 + width)
}

/// Marks each byte of `source` as code, comment or literal.
fn classify(source: &str) -> Vec<Kind> {
    let bytes = source.as_bytes();
    let mut kinds = vec![Kind::Code; bytes.len()];
    let mut at = 0;
    while at < bytes.len() {
        let (_, rest) = bytes.split_at(at);
        let span = if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |line| at + line);
            Some((Kind::Comment, end))
        } else if rest.starts_with(b"/*") {
            Some((
                Kind::Comment,
                find(rest, b"*/").map_or(bytes.len(), |close| at + close + 2),
            ))
        } else if let Some(end) = raw_string_end(bytes, at) {
            Some((Kind::Literal, end))
        } else if rest.first() == Some(&b'"') {
            Some((Kind::Literal, string_end(bytes, at)))
        } else if rest.first() == Some(&b'\'') {
            char_end(bytes, at).map(|end| (Kind::Literal, end))
        } else {
            None
        };
        match span {
            Some((kind, end)) => {
                if let Some(marked) = kinds.get_mut(at..end) {
                    marked.fill(kind);
                }
                at = end;
            }
            None => at += 1,
        }
    }
    kinds
}

/// One past the bracket that closes the one at `open`, counting only
/// brackets in code.
fn closing(bytes: &[u8], kinds: &[Kind], open: usize, left: u8, right: u8) -> usize {
    let mut depth = 0_usize;
    for (at, byte) in bytes.iter().enumerate().skip(open) {
        if kinds.get(at) != Some(&Kind::Code) {
            continue;
        }
        if *byte == left {
            depth += 1;
        } else if *byte == right {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return at + 1;
            }
        }
    }
    bytes.len()
}

/// Where the first `{` or `;` in code after `from` is.
fn body_or_end(bytes: &[u8], kinds: &[Kind], from: usize) -> Option<usize> {
    (from..bytes.len()).find(|index| {
        kinds.get(*index) == Some(&Kind::Code) && matches!(bytes.get(*index), Some(b'{' | b';'))
    })
}

/// The byte ranges of test code in `source`: every item marked
/// `#[cfg(test)]`, `mod tests` included, from the attribute to its first `;`
/// or to the brace closing its first `{`.
fn test_code(source: &str, kinds: &[Kind]) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut spans = Vec::new();
    for (at, attribute) in source.match_indices("#[cfg(test)]") {
        if kinds.get(at) != Some(&Kind::Code) {
            continue;
        }
        let end = match body_or_end(bytes, kinds, at + attribute.len()) {
            Some(stop) if bytes.get(stop) == Some(&b';') => stop + 1,
            Some(stop) => closing(bytes, kinds, stop, b'{', b'}'),
            None => bytes.len(),
        };
        spans.push((at, end));
    }
    spans
}

/// Every function with a body in `source`: its name and the span of its
/// body.
fn functions<'text>(source: &'text str, kinds: &[Kind]) -> Vec<(&'text str, usize, usize)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    for (at, keyword) in source.match_indices("fn ") {
        let joined = at > 0 && bytes.get(at - 1).is_some_and(|byte| is_ident(*byte));
        if kinds.get(at) != Some(&Kind::Code) || joined {
            continue;
        }
        let name_start = at + keyword.len();
        let length = bytes
            .iter()
            .skip(name_start)
            .take_while(|byte| is_ident(**byte))
            .count();
        let Some(name) = source.get(name_start..name_start + length) else {
            continue;
        };
        // A declaration with no body, such as a trait's required method,
        // ends at `;` and holds nothing to scan.
        match body_or_end(bytes, kinds, name_start) {
            Some(open) if !name.is_empty() && bytes.get(open) == Some(&b'{') => {
                out.push((name, open, closing(bytes, kinds, open, b'{', b'}')));
            }
            _ => {}
        }
    }
    out
}

/// A message-building call found in production code.
#[derive(Clone, Copy, Debug)]
struct Call {
    /// Where its name starts.
    at: usize,
    /// Where its opening parenthesis is.
    open: usize,
    /// One past its closing parenthesis.
    end: usize,
    /// Its name, as in [`CALLS`].
    name: &'static str,
    /// How it takes its text.
    shape: Shape,
}

/// Something a message interpolates.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Found {
    /// The line the call starts on.
    line: usize,
    /// The innermost function the call is in, or empty outside every one.
    function: String,
    /// The call's name.
    call: &'static str,
    /// What it interpolates, as [`ALLOWED`] spells it.
    expression: String,
}

/// A source file, read.
struct Source<'text> {
    /// The text.
    text: &'text str,
    /// What each byte is part of.
    kinds: Vec<Kind>,
    /// The spans of test code.
    tests: Vec<(usize, usize)>,
    /// Every function with a body.
    functions: Vec<(&'text str, usize, usize)>,
    /// Every message-building call in production code.
    calls: Vec<Call>,
}

impl<'text> Source<'text> {
    /// Reads `text` and finds its calls.
    fn read(text: &'text str) -> Self {
        let kinds = classify(text);
        let mut source = Self {
            text,
            tests: test_code(text, &kinds),
            functions: functions(text, &kinds),
            kinds,
            calls: Vec::new(),
        };
        let bytes = text.as_bytes();
        for (name, shape) in CALLS {
            for (at, _) in text.match_indices(name) {
                let starts_a_word = name.starts_with(|c: char| c.is_ascii_alphabetic());
                let joined = at > 0 && bytes.get(at - 1).is_some_and(|byte| is_ident(*byte));
                if !source.in_production(at) || (starts_a_word && joined) {
                    continue;
                }
                let open = at + name.len() - 1;
                let end = closing(bytes, &source.kinds, open, b'(', b')');
                source.calls.push(Call {
                    at,
                    open,
                    end,
                    name,
                    shape,
                });
            }
        }
        source.calls.sort_by_key(|call| call.at);
        source
    }

    /// Whether `at` is code outside every span of test code.
    fn in_production(&self, at: usize) -> bool {
        self.kinds.get(at) == Some(&Kind::Code)
            && !self
                .tests
                .iter()
                .any(|(start, end)| (*start..*end).contains(&at))
    }

    /// The line `at` is on, counting from one.
    fn line(&self, at: usize) -> usize {
        self.text
            .get(..at)
            .map_or(0, |before| before.matches('\n').count())
            + 1
    }

    /// The name of the innermost function whose body holds `at`.
    fn function(&self, at: usize) -> String {
        self.functions
            .iter()
            .filter(|(_, start, end)| (*start..*end).contains(&at))
            .max_by_key(|(_, start, _)| *start)
            .map_or_else(String::new, |(name, _, _)| (*name).to_owned())
    }

    /// `span` without the whitespace and comments at either end.
    fn trimmed(&self, (mut start, mut end): (usize, usize)) -> (usize, usize) {
        let bytes = self.text.as_bytes();
        let blank = |at: usize| {
            self.kinds.get(at) == Some(&Kind::Comment)
                || bytes.get(at).is_some_and(u8::is_ascii_whitespace)
        };
        while start < end && blank(start) {
            start += 1;
        }
        while end > start && blank(end - 1) {
            end -= 1;
        }
        (start, end)
    }

    /// The arguments of `call`, split at the commas outside every bracket.
    fn arguments(&self, call: Call) -> Vec<(usize, usize)> {
        let bytes = self.text.as_bytes();
        let last = call.end.saturating_sub(1);
        let mut arguments = Vec::new();
        let mut depth = 0_usize;
        let first = call.open + 1;
        let mut start = first;
        for at in first..last {
            if self.kinds.get(at) != Some(&Kind::Code) {
                continue;
            }
            match bytes.get(at) {
                Some(b'(' | b'[' | b'{') => depth += 1,
                Some(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
                Some(b',') if depth == 0 => {
                    arguments.push((start, at));
                    start = at + 1;
                }
                _ => {}
            }
        }
        arguments.push((start, last));
        arguments
            .into_iter()
            .map(|span| self.trimmed(span))
            .filter(|(start, end)| start < end)
            .collect()
    }

    /// The text inside the string literal that `span` is, or `None` when it
    /// is anything else.
    fn string_literal(&self, span: (usize, usize)) -> Option<&'text str> {
        let (start, end) = self.trimmed(span);
        let whole_literal = (start..end).all(|at| self.kinds.get(at) == Some(&Kind::Literal));
        let text = self.text.get(start..end)?;
        if !whole_literal
            || !(text.starts_with('"') || text.starts_with('r') || text.starts_with('b'))
        {
            return None;
        }
        let open = text.find('"')?;
        let close = text.rfind('"')?;
        text.get(open + 1..close)
    }

    /// Whether `span` is exactly one message-building call, optionally
    /// borrowed, which is scanned on its own.
    fn is_a_call(&self, span: (usize, usize)) -> bool {
        let (mut start, end) = self.trimmed(span);
        if self.text.as_bytes().get(start) == Some(&b'&') {
            start += 1;
        }
        self.calls
            .iter()
            .any(|call| call.at == start && call.end == end)
    }

    /// `span` as [`ALLOWED`] spells it: comments dropped, runs of whitespace
    /// read as one space, every string literal read as `"…"`, and each call
    /// nested in it read as `name…)`.
    fn expression(&self, span: (usize, usize)) -> String {
        let (start, end) = self.trimmed(span);
        let bytes = self.text.as_bytes();
        let mut text = String::new();
        let mut at = start;
        while at < end {
            if let Some(call) = self.calls.iter().find(|call| {
                call.at == at && call.end <= end && (call.at, call.end) != (start, end)
            }) {
                text.push_str(call.name);
                text.push_str("…)");
                at = call.end;
                continue;
            }
            // A string literal starts at its quote, or at the `r` of a raw
            // one; a character literal, which starts at `'`, is kept.
            if self.kinds.get(at) == Some(&Kind::Literal)
                && matches!(bytes.get(at), Some(b'"' | b'r'))
            {
                text.push_str("\"…\"");
                while at < end && self.kinds.get(at) == Some(&Kind::Literal) {
                    at += 1;
                }
                continue;
            }
            let Some(character) = self.text.get(at..).and_then(|rest| rest.chars().next()) else {
                break;
            };
            if self.kinds.get(at) == Some(&Kind::Comment) {
                text.push(' ');
            } else {
                text.push(character);
            }
            at += character.len_utf8();
        }
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// What a format string and the arguments after it interpolate.
    fn format_string(
        &self,
        string: (usize, usize),
        arguments: &[(usize, usize)],
        out: &mut Vec<String>,
    ) {
        let Some(literal) = self.string_literal(string) else {
            // Not a literal: whatever text it is, is interpolated.
            out.push(self.expression(string));
            out.extend(arguments.iter().map(|argument| self.expression(*argument)));
            return;
        };
        let mut named = BTreeSet::new();
        for argument in arguments {
            if self.string_literal(*argument).is_some() {
                continue;
            }
            let expression = self.expression(*argument);
            match expression.split_once(" = ") {
                Some((name, value)) if name.bytes().all(is_ident) => {
                    named.insert(name.to_owned());
                    out.push(value.to_owned());
                }
                _ => out.push(expression),
            }
        }
        out.extend(
            captures(literal)
                .into_iter()
                .filter(|capture| !named.contains(capture)),
        );
    }

    /// What `call` interpolates.
    fn interpolated(&self, call: Call) -> Vec<String> {
        let arguments = self.arguments(call);
        let mut out = Vec::new();
        match call.shape {
            Shape::Format(skip) => {
                if let Some((string, rest)) = arguments.get(skip..).and_then(<[_]>::split_first) {
                    self.format_string(*string, rest, &mut out);
                }
            }
            Shape::Log => {
                for (index, argument) in arguments.iter().enumerate() {
                    if self.string_literal(*argument).is_some() {
                        let rest = arguments.get(index + 1..).unwrap_or_default();
                        self.format_string(*argument, rest, &mut out);
                        break;
                    }
                    let field = self.expression(*argument);
                    if ["target:", "parent:", "name:"]
                        .iter()
                        .any(|meta| field.starts_with(meta))
                    {
                        continue;
                    }
                    let value = field
                        .split_once(" = ")
                        .map_or(field.as_str(), |(_, value)| value)
                        .trim_start_matches(['%', '?'])
                        .trim();
                    if !value.starts_with('"') {
                        out.push(value.to_owned());
                    }
                }
            }
            Shape::Message => {
                for argument in arguments {
                    if self.string_literal(argument).is_some() || self.is_a_call(argument) {
                        continue;
                    }
                    let expression = self.expression(argument);
                    if !FIXED_TEXT.contains(&expression.replace(' ', "").as_str()) {
                        out.push(expression);
                    }
                }
            }
        }
        out
    }

    /// Everything the production code in this file interpolates into a
    /// message.
    fn found(&self) -> Vec<Found> {
        let mut found = Vec::new();
        for call in &self.calls {
            for expression in self.interpolated(*call) {
                found.push(Found {
                    line: self.line(call.at),
                    function: self.function(call.at),
                    call: call.name,
                    expression,
                });
            }
        }
        let bytes = self.text.as_bytes();
        for name in CONSTRUCTORS {
            for (at, _) in self.text.match_indices(name) {
                let next = bytes.get(at + name.len());
                let used_as_a_function =
                    next != Some(&b'(') && !next.is_some_and(|byte| is_ident(*byte));
                if self.in_production(at) && used_as_a_function {
                    found.push(Found {
                        line: self.line(at),
                        function: self.function(at),
                        call: name,
                        expression: format!("{name} as a function"),
                    });
                }
            }
        }
        found.sort();
        found
    }

    /// The production code alone, with every comment and literal blanked out,
    /// for searching for spellings without matching prose.
    fn code(&self) -> String {
        self.text
            .char_indices()
            .map(|(at, character)| {
                if self.in_production(at) {
                    character
                } else {
                    ' '
                }
            })
            .collect()
    }
}

/// The names captured inline by a format string, as in `{name}` or
/// `{name:?}`. Positional placeholders capture nothing here; their arguments
/// are read after the string.
fn captures(literal: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut characters = literal.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '{' {
            continue;
        }
        if characters.peek() == Some(&'{') {
            characters.next();
            continue;
        }
        let inside: String = characters.by_ref().take_while(|c| *c != '}').collect();
        let name = inside.split(':').next().unwrap_or_default().trim();
        if !name.is_empty() && !name.bytes().all(|byte| byte.is_ascii_digit()) {
            out.push(name.to_owned());
        }
    }
    out
}

/// Proves no message in `export/` interpolates anything [`ALLOWED`] does not
/// list for its file and function, and that every entry there is still used.
#[test]
fn no_message_in_export_interpolates_anything_unlisted() {
    let mut unlisted = Vec::new();
    let mut used = BTreeSet::new();
    for (file, text) in SOURCES {
        for found in Source::read(text).found() {
            let entry = ALLOWED
                .iter()
                .position(|(allowed_file, function, expression, _)| {
                    *allowed_file == file
                        && *function == found.function
                        && *expression == found.expression
                });
            match entry {
                Some(index) => {
                    used.insert(index);
                }
                None => unlisted.push(format!(
                    "{file}:{} in fn {}: {}…) interpolates `{}`",
                    found.line, found.function, found.call, found.expression
                )),
            }
        }
    }
    let stale: Vec<String> = ALLOWED
        .iter()
        .enumerate()
        .filter(|(index, _)| !used.contains(index))
        .map(|(_, (file, function, expression, _))| {
            format!("{file} in fn {function}: `{expression}`")
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "these messages interpolate something no entry in ALLOWED vouches for. If it is safe to \
         show, add it there with the reason; if it is text from a destination, or a destination's \
         name that has not been checked, it must not be shown:\n{}",
        unlisted.join("\n")
    );
    assert!(
        stale.is_empty(),
        "these ALLOWED entries match nothing any more, and must be removed:\n{}",
        stale.join("\n")
    );
}

/// Proves every error `uri.rs` builds is a `Refusal`, the stricter rule that
/// file holds itself to, by reading it.
///
/// This was that file's own scan before this module read every file.
/// `no_refusal_repeats_the_destination` covers every `Refusal`, but an error
/// written directly as `Error::Config(format!(…))` would be invisible to it,
/// and that is exactly the shape the leaks had. Comments and literals are
/// blanked out first, so prose about errors cannot hide or fake one.
#[test]
fn every_error_in_uri_rs_is_a_refusal() {
    let code = Source::read(include_str!("uri.rs")).code();
    // `Error::from(` is counted too, because `Error` also converts from
    // `url::ParseError` and `std::io::Error`, whose own messages that module
    // does not control.
    assert_eq!(
        code.matches("Error::").count(),
        code.matches("Error::from(Refusal::").count(),
        "an error is built in uri.rs some way other than from a `Refusal`"
    );
    assert_eq!(
        code.matches("Self::Config(").count(),
        1,
        "the only direct constructor must be the one in `impl From<Refusal> for Error`"
    );
    assert!(
        !code.contains("Url::parse(uri)?"),
        "a bare `?` on the URL parser would convert through `Error::Url`, bypassing `Refusal`"
    );
}

/// Proves every source file in `export/` is scanned, so a new file cannot
/// escape the rule by not being listed.
#[test]
fn every_source_file_in_export_is_scanned() -> Result<()> {
    let listed: BTreeSet<&str> = SOURCES
        .iter()
        .map(|(file, _)| *file)
        .chain(TEST_ONLY)
        .collect();
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/src/export");
    for entry in std::fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if std::path::Path::new(&name)
            .extension()
            .is_some_and(|extension| extension == "rs")
        {
            assert!(
                listed.contains(name.as_str()),
                "{name} is in export/ but not in SOURCES, so its messages are not scanned"
            );
        }
    }
    Ok(())
}

/// Proves the scan finds what a message interpolates, in every shape it
/// reads, in the function it is in, and nothing in comments, literals or test
/// code.
///
/// Without this, a scan that found nothing would pass the test above as
/// surely as code that interpolates nothing.
#[test]
fn the_scan_finds_what_each_kind_of_message_interpolates() {
    let fixture = r#"
fn production(&self) {
    // format!("{in_a_comment}")
    let text = "format!(\"{in_a_string}\")";
    let c = '"';
    let a = format!("x {header:?} {} {{escaped}}", self.name, count = n.len());
    write!(formatter, "{position}")?;
    write!(formatter, "{}", match part { Part::A => "a", Part::B => "b" })?;
    warn!(field = %key, other = ?value, fixed = "literal", "text {inline}");
    Error::other(message);
    Error::other("fixed");
    Error::Config("fixed".to_owned());
    Error::other(format!("{nested}"));
    redact(Error::Config(scrub(&format!("{deep}"))));
    formatter.write_str(reason);
    outcome.map_err(io::Error::other);
}

#[cfg(test)]
fn helper() {
    format!("{in_test_code}");
}
"#;
    let found = Source::read(fixture).found();
    assert!(
        found.iter().all(|found| found.function == "production"),
        "every call is in `production`: {found:?}"
    );
    let mut found: Vec<&str> = found
        .iter()
        .map(|found| found.expression.as_str())
        .collect();
    let mut expected = vec![
        "self.name",
        "n.len()",
        "header",
        "position",
        "match part { Part::A => \"…\", Part::B => \"…\" }",
        "key",
        "value",
        "inline",
        "message",
        "nested",
        "scrub(&format!(…))",
        "deep",
        "reason",
        "Error::other as a function",
    ];
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(
        found, expected,
        "the scan must find each interpolation once, and nothing from a comment, a literal or \
         test code"
    );
}
