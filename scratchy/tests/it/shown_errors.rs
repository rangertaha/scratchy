//! Every error shown to people goes through `shown`, checked by reading the
//! code and by reading settings files that hold a generated secret.
//!
//! # Why this file exists
//!
//! The since-removed `gns settings --config bad.toml`, with `feeds` written as a string where a
//! list belongs, printed the NATS password in it twice on standard error:
//! `toml`'s error printed the document's line under a caret, and serde's
//! message inside it quoted the string it did not expect. An unknown key
//! beside a credential printed it once. The rule that a settings error names
//! `feeds[N]` and never quotes an entry lived in `Settings::validate`, which
//! runs only once the document has parsed, and the conversion that made the
//! parse error kept the whole of `toml`'s text.
//!
//! That conversion was one of many places that turned another crate's error
//! into text on its own: serde's quote of a queued request's value reached the
//! scheduler's log, and `reqwest`'s text, which ends with a URL, reached the
//! crawl's finish reason through the crate's `Error`. Each choice was made
//! where its message was written, and nothing said an error quotes its input.
//!
//! # The rule
//!
//! `crawl/src/shown.rs` decides what may be shown of an error, and
//! `shown(&err)` is how an error is shown. A type reaches `shown` only through
//! an `impl Shown` written beside the reason its text is safe, so the compiler
//! refuses an error nobody examined; the crate's own `Error` is one of them.
//! The trait is public (`scratchy::error::Shown`): `model/src/error.rs`
//! implements it for `service`'s own `Error`, `service/src/shown.rs`,
//! `service/src/shown/foreign.rs`, `series/src/shown.rs` and
//! `store/src/objects/shown.rs`, through their wrappers, for the errors of
//! crates `crawl` does not depend on (see its own module doc), and `cli/src/failure.rs` is for what `gns`
//! prints of a failed command (`CliFailure`, made of typed parts). The first
//! test here reads the `src` of every workspace member but those
//! [`NOT_SCANNED`] names, those six files aside, and fails on each of these that [`ALLOWED`] does not list
//! with its reason:
//!
//! * **An error's text taken without `shown`.** An error is a name bound by
//!   `Err(name)`, by the closure handed to `map_err`, `inspect_err`,
//!   `or_else`, `unwrap_or_else`, `map_or_else` or `is_err_and`, or by a
//!   parameter whose type names an `…Error`. Its text is taken where a message
//!   formats it (a log field, an argument after a format string, a `{name}` the
//!   string captures, as `source::messages` reads them) or where `.to_string()`
//!   is called on it.
//! * **A function handed to `map_err` by name**, as in
//!   `map_err(io::Error::other)`, which takes the error's text where no message
//!   shows it. `map_err(Error::from)` and `map_err(Into::into)` convert through
//!   a `From` impl, which the next rule reads.
//! * **A conversion from another crate's error**: `impl From<path::Type> for
//!   Error`, or a `thiserror` `#[from]` or `#[source]` field of such a type,
//!   which carries that error's own text into every chain of causes.
//! * **A `thiserror` message formatting a field of another crate's type**
//!   other than through `shown`, `#[error(transparent)]` included.
//! * **A type deriving `Debug` over another crate's error**, whose `Debug`
//!   prints the inner error's: `toml`'s holds the whole document.
//! * **`.context(…)` or `.with_context(…)`**, which put the error before them,
//!   whatever its type, into `anyhow`'s chain of causes, which a caller may
//!   print in full.
//! * **A panic's payload read as text**, with `downcast_ref` or `downcast` to
//!   a `str` or a `String`. A panic's message is most often another crate's
//!   error printed with `Debug` by `unwrap`, and it quotes that crate's input;
//!   `shown.rs` shows a panic by its rule, through `Payload` and `Ended`.
//! * **A field, variant or parameter named for a failure that holds a
//!   `String`**: a field or parameter named `error`, `err`, `reason`,
//!   `message`, `cause`, `why`, `failure` or `rejection`, or a tuple variant
//!   named `Error`, `Failed`, `Panicked`, `Rejected` or `Refused`. A `String`
//!   takes any text, and carried text built past every check above into the
//!   crawl's close reason, a signal and an exporter's outcome. Such a field is
//!   a `ShownText`, which only `shown`, the panic rule and fixed words make, so
//!   the compiler holds what goes into it.
//! * **A call of `assemble_shown_text`**, which makes a `ShownText` of what it
//!   is given, anywhere but inside `shown_text!`, which checks each part first.
//! * **A `?` in a function whose signature names `anyhow`**, which hands the
//!   error before it to `anyhow`, whose chain of causes a caller may print in
//!   full (`gns` itself shows it through `cli/src/failure.rs`).
//!   The scan reads no types, so each is listed with the type it hands on and
//!   why that type's text goes through `shown`. A `?` after `.context` is the
//!   rule for `.context`'s.
//!
//! # What it does not see
//!
//! It reads names and spellings, not types. An error bound some other way
//! (`let broken = result.err()`), or turned into text by a function it is
//! handed to, is not found. A `?` into `anyhow` is found, but the type it hands
//! on is what its entry says: a listed call whose error type later changes
//! keeps its entry, and an error made `anyhow`'s by `anyhow::Error::from`,
//! `.into()` or `anyhow!(err)`, or by a `?` in a function whose signature does
//! not say `anyhow`, is not found. A `String` carrying error text under a name
//! that says
//! nothing of a failure is not found either; the fields that reach people are
//! typed `ShownText`, which the compiler holds. A message whose words are
//! another crate's convention is cut down by `shown.rs`, which cannot know
//! every convention; it keeps only
//! messages that begin the way serde's, `toml`'s and `serde_json`'s do. The
//! last test here, `cli/tests/it/cli.rs`, and the unit tests in `shown.rs` and the
//! scheduler put a generated secret through the paths a malformed settings
//! file, a failed crawl and an unreadable queue row take, and find it nowhere.
//! Test code, a `#[cfg(test)]` item, is not read.

use crate::logs;
use crate::source;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use anyhow::{bail, ensure};
use scratchy::export::Durability;
use scratchy::prelude::*;
use scratchy::scheduler::MemoryScheduler;
use scratchy::spiders::LinkSpider;
use source::{
    Formatted, Message, NotScanned, Tok, Token, arguments, bare, closing, functions, is_at,
    messages, render, tokens, workspace_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's `src` is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[
];

/// Why a webhook's `why` and a delivery's `last_error` are no error text.
const WEBHOOK_WORDS: &str = "read back from the service's own row, which only the service \
                             writes, with fixed words: `PAUSED_WHY`, a `DeliveryFailure`'s words (a \
                             status, never the URL or the receiver's answer), a script's exit in \
                             words, or an error shown through `shown`";

/// An error shown some way other than through `shown`, on purpose.
struct Allowed {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The innermost function it is in, or empty for an item outside every
    /// function.
    function: &'static str,
    /// What the scan reports, as the failure message spells it.
    expression: &'static str,
    /// Why what it shows cannot hold the input.
    why: &'static str,
}

/// Every such error. An entry that matches nothing any more fails the test,
/// so this list cannot outlive the code it excuses.
const ALLOWED: &[Allowed] = &[
    // error.rs: the conversions `?` uses, each the mechanism's own route.
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "#[from] url::ParseError",
        why: "the `source` of `Error::Url`: `url::ParseError` is a field-less enum whose text is \
              one fixed sentence per variant, such as `invalid port number`, with no part of the \
              URL",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<reqwest::Error> for Error",
        why: "keeps the error in `Error::Http`, whose `Display` and `Debug` show it through \
              `shown`, and makes it no `source`",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<std::io::Error> for Error",
        why: "keeps the error in `Error::Io`, whose `Display` and `Debug` show it through `shown`, \
              and makes it no `source`",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<serde_json::Error> for Error",
        why: "keeps the error in `Error::Serde`, whose `Display` and `Debug` show it through \
              `shown`, and makes it no `source`",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<toml::de::Error> for Error",
        why: "builds `Error::Config` from `shown(&err)`: the position and what was expected, \
              never the document's line",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<feed_rs::parser::ParseFeedError> for Error",
        why: "keeps the error in `Error::Feed`, whose `Display` and `Debug` show it through \
              `shown`, and makes it no `source`",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<http::header::InvalidHeaderName> for Error",
        why: "builds `Error::Header` from `shown(&err)`, which is fixed words",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "",
        expression: "impl From<http::header::InvalidHeaderValue> for Error",
        why: "builds `Error::Header` from `shown(&err)`, which is fixed words and never the value",
    },
    // engine.rs: the engine's own errors about plug-in calls.
    Allowed {
        file: "scratchy/src/engine.rs",
        function: "when_opened",
        expression: "gave_up",
        why: "the engine's `GaveUp`: the hook, the plug-in's name and the limit the call did not \
              return within, all chosen in code",
    },
    Allowed {
        file: "scratchy/src/engine.rs",
        function: "supervised",
        expression: "gave_up",
        why: "the engine's `GaveUp`: the hook, the plug-in's name and the limit the call did not \
              return within, all chosen in code",
    },
    // export/: what the export scan in `export/message_scan.rs` also vouches for.
    Allowed {
        file: "scratchy/src/export/gcs.rs",
        function: "poll_shutdown",
        expression: "map_err(io::Error::other)",
        why: "turns the closing future's error, a `String` built by a `format!` in `finish` \
              through `shown`, into an I/O error",
    },
    Allowed {
        file: "scratchy/src/export/nats.rs",
        function: "authenticate",
        expression: "err.kind()",
        why: "the kind of the error reading a credentials file, fixed words; its message, which \
              may quote the file, is not shown",
    },
    Allowed {
        file: "scratchy/src/export/nats.rs",
        function: "open",
        expression: "why",
        why: "a `String` built just above from fixed words, a constant or the server's refusal, \
              and scrubbed by `credentials.redact`",
    },
    Allowed {
        file: "scratchy/src/export/nats.rs",
        function: "close",
        expression: "reason",
        why: "a `String` built just above from fixed words, a constant or the server's refusal of \
              the message that confirms items, and scrubbed by `self.redact`",
    },
    Allowed {
        file: "scratchy/src/export/uri.rs",
        function: "",
        expression: "derive(Debug) Refusal: url::ParseError",
        why: "`url::ParseError`'s `Debug` is the name of its field-less variant, with no part of \
              the URL",
    },
    // Code a program wrote, quoted back to the program.
    Allowed {
        file: "scratchy/src/linkextractor.rs",
        function: "compile",
        expression: "err.to_string()",
        why: "`regex` quotes the pattern, which is an `allow` or `deny` pattern the program wrote \
              for its link extractor, never text the crawl read",
    },
    Allowed {
        file: "scratchy/src/selector.rs",
        function: "css",
        expression: "err.to_string()",
        why: "`scraper` quotes a token of the selector, which is a CSS selector the program wrote, \
              never text the crawl read",
    },
    // Fields and parameters named for a failure whose text is not an error's.
    Allowed {
        file: "scratchy/src/engine.rs",
        function: "undelivered",
        expression: "reason: String",
        why: "the reason given in `Signal::ItemDropped`: a pipeline's or an exporter's `Stop` \
              reason, in its own words, or the engine's `Exported::Rejected`, a \
              `ShownText` given up with `into_string`",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "dropped",
        expression: "message: impl Into<String>",
        why: "the crate's `Error` holds a caller's own words, written to be read; another crate's \
              error reaches it only through `shown`, which the rules above hold",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "other",
        expression: "message: impl Into<String>",
        why: "the crate's `Error` holds a caller's own words, written to be read; another crate's \
              error reaches it only through `shown`, which the rules above hold",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "spider",
        expression: "message: impl Into<String>",
        why: "the crate's `Error` holds a caller's own words, written to be read; another crate's \
              error reaches it only through `shown`, which the rules above hold",
    },
    Allowed {
        file: "scratchy/src/error.rs",
        function: "unhandled",
        expression: "message: impl Into<String>",
        why: "the crate's `Error` holds a caller's own words, written to be read; another crate's \
              error reaches it only through `shown`, which the rules above hold",
    },
    Allowed {
        file: "scratchy/src/export/gcs.rs",
        function: "fail",
        expression: "message: String",
        why: "a message `GcsStorage` built through `shown` where `export/message_scan.rs` reads \
              it, kept as the first failure and turned into an I/O error",
    },
    Allowed {
        file: "scratchy/src/export/mod.rs",
        function: "",
        expression: "ExportFlow::Stop.reason: String",
        why: "why an exporter stops the crawl, in its own words; the built-in exporters' are \
              built where `export/message_scan.rs` reads them",
    },
    Allowed {
        file: "scratchy/src/export/nats.rs",
        function: "",
        expression: "Unconfirmed::Refused(String)",
        why: "the server's refusal of a confirmation, or a client error through `shown`; every \
              message built from it is listed in `export/message_scan.rs` and scrubbed of \
              the credentials",
    },
    Allowed {
        file: "scratchy/src/middleware/downloader.rs",
        function: "",
        expression: "Downloaded::Dropped.reason: String",
        why: "why a downloader middleware discarded a request or a response, in its own words; \
              the built-in ones write fixed words or a status code, and an error reaches them \
              only through `shown`",
    },
    Allowed {
        file: "scratchy/src/middleware/downloader.rs",
        function: "",
        expression: "RequestFlow::Drop.reason: String",
        why: "why a downloader middleware discarded a request, in its own words; the built-in \
              ones write fixed words or a status code, and an error reaches them only through \
              `shown`",
    },
    Allowed {
        file: "scratchy/src/middleware/downloader.rs",
        function: "",
        expression: "ResponseFlow::Drop.reason: String",
        why: "why a downloader middleware discarded a response, in its own words; the built-in \
              ones write fixed words or a status code, and an error reaches them only through \
              `shown`",
    },
    Allowed {
        file: "scratchy/src/pipeline/mod.rs",
        function: "",
        expression: "PipelineFlow::Drop.reason: String",
        why: "why a pipeline discarded an item, in its own words; the built-in ones write fixed \
              words or a status code, and an error reaches them only through `shown`",
    },
    Allowed {
        file: "scratchy/src/pipeline/mod.rs",
        function: "",
        expression: "PipelineFlow::Stop.reason: String",
        why: "why a pipeline stops the crawl, in its own words; the built-in ones write fixed \
              words",
    },
    Allowed {
        file: "scratchy/src/signals.rs",
        function: "",
        expression: "Signal::ItemDropped.reason: String",
        why: "a pipeline's or an exporter's own words, or the engine's rejection of an item, a \
              `ShownText` given up with `into_string`; the field holds both",
    },
    Allowed {
        file: "scratchy/src/signals.rs",
        function: "",
        expression: "Signal::RequestDropped.reason: String",
        why: "why a downloader middleware discarded a request, in its own words; the built-in \
              ones write fixed words or a status code, and an error reaches them only through \
              `shown`",
    },
    Allowed {
        file: "scratchy/src/signals.rs",
        function: "",
        expression: "Signal::ResponseIgnored.reason: String",
        why: "a downloader middleware's own words, or the engine's `shown` text of a spider \
              middleware's error, given up as a `String`; the field holds both",
    },
    // cli: what `anyhow` prints when `gns` fails.
    // cli: what `?` hands to `anyhow`.
    // The spider commands, the backup, the health sweep and the MCP
    // server over spiders.
    // `spec_file`: a spider, extractor or expectations file, read for the
    // commands above, and a spider written for `export --hcl`.
    // The one name matcher (`cli/src/names.rs`, `resolve::IdOrName`): a
    // glob's matches listed or refused in a `CliFailure` built here, the
    // service's answers through `api_error`.
    // `stats::spider_stats`: the service's answer through `api_error`, the
    // rest built here.
    // `spiders::spider_to_validate` and `commands::extractor_to_validate`: a file
    // the person named, dropped for fixed words as `read_spider`'s are, or a
    // record the service answered, through `api_error`.
    // `commands::run`'s `report`, and the printing of a report and a
    // validation: the service's answer through `api_error`, and the
    // printers' own errors, each listed above for `print_value` and
    // `print_json`.
    // `crawl/src/extract/`: what compiling a schema finds says what is wrong
    // at a path of the schema, in fixed words and the names of what is
    // wrong; a transform's factory says which parameter, by name.
    Allowed {
        file: "scratchy/src/extract/mod.rs",
        function: "",
        expression: "Problem.message: String",
        why: SCHEMA_WORDS,
    },
    Allowed {
        file: "scratchy/src/extract/compile.rs",
        function: "error",
        expression: "message: impl Into<String>",
        why: SCHEMA_WORDS,
    },
    Allowed {
        file: "scratchy/src/extract/compile.rs",
        function: "warning",
        expression: "message: impl Into<String>",
        why: SCHEMA_WORDS,
    },
    Allowed {
        file: "scratchy/src/extract/compile.rs",
        function: "push",
        expression: "message: String",
        why: SCHEMA_WORDS,
    },
    Allowed {
        file: "scratchy/src/extract/compile.rs",
        function: "compile_stage",
        expression: "why",
        why: SCHEMA_WORDS,
    },
    // `wire/src/report.rs`: a validation's finding says what is
    // wrong at its path in fixed words; the one error text it carries, a
    // cron's that does not parse, is `service::shown::shown`'s.
    // `service`: `service::Error`'s own text is now safe to show
    // (`A_SERVICE_ERROR`, added once `service::shown` existed to guarantee
    // it — see the `project-gns-service-plan` memory) — `Config::load`,
    // `Store::open` and `scheduler.recover()` all show it. `axum`'s and
    // `tokio::task::JoinError`'s are not held to that guarantee, so those
    // two, and `TcpListener::bind`'s `std::io::Error`, stay fixed words
    // naming only `--listen`, which the person running `gns service`
    // typed themselves.
    // `load_store`: the config file and the store it names, for `service
    // run` and `service reset-admin` both.
    // `bootstrap_admin`/`reset_admin`/`write_token`: the first admin's
    // token, and a recovery token. Every `service::Error` here is shown as
    // `service` shows one; a file that cannot be created or written is fixed
    // words naming only the path the person gave. The token itself is never
    // in an error, only in the banner and the file it was asked for in.
    // `gns service backup`/`restore` and the restore on a first start
    // (`commands::bundles`): the store opened as `reset-admin` opens it, a
    // bundle's place read as `service` reads a URL, and every
    // `service::Error` of the backup shown through `CliFailure::said`.
    // `user`/`token`: the same shapes as `kind`'s (`connect`, the resolver,
    // `api_error`), over the users and tokens routes; `expires_after` names
    // only `--expires`.
    // `service::boot::open` opens and readies the service; `service`
    // reaches it through the `?` below.
    // TLS: `--tls-cert`/`--tls-key`/`[tls]` on the service, `--ca-cert` on
    // the client, and the systemd unit that reads them (`rest::tls`).
    // `systemd::install` and its sandbox (`systemd::sandbox`): the config
    // and the store as `load_store` reads them, the TLS pair as `rest::tls`
    // reads it, every path made absolute or a directory made through
    // `CliFailure::io`, naming only the path, and `unit_word`'s refusal of a
    // word no unit can hold, fixed words.
    // The packages' unit (`gns service unit`): the same sandbox and
    // `unit_word`, over fixed paths.
    // `gns service health`: the config `service run` would read, what it
    // would serve, the probe's client, and its `/healthz` answer as a
    // `CliFailure`.
    // `unit_word` refuses a word no unit can hold, in an `anyhow::Error`
    // naming the word, which is one of the command line's own paths.
    // `spiders::spider`: every `client::Error` reaching this function has
    // already gone through `api_error` (see its own entry below), which
    // shows a 4xx `Api` error's `message` — this API's own fixed strings,
    // built from a spider's name or id, never a foreign crate's text (see
    // `service::app::spiders`) — and fixed words for anything else
    // (`Http`, `Url`, a 5xx `Api`, whose text `service` does not yet
    // guarantee is safe the same way). `connect` builds its own
    // `anyhow::Error` the same way `service`'s `connect`-equivalent calls
    // above do: fixed words naming only `--service-url`, which the person
    // running `gns crawl spider` typed themselves.
    // `spiders::apply_file`: the same shapes, plus reading and parsing the
    // `FILE` the person named, each dropped for fixed words naming only it.
    // The `update` commands' patches, each built from the flags given.
    // `kind`/`rules::rule`: the same shapes as `spiders::spider`'s
    // entries above (`connect`, `api_error`), one route family over each.
    // Every command's answer: every refusal is the service's `client::Error`,
    // told through `api_error` in fixed words or an API message
    // `client/src/error.rs`'s `Shown` impl allows, the same as `kind`'s.
    // `backup::import_specs`/`export_specs` and `import_urls`/`export_urls`:
    // the same shapes as `spiders::spider`'s entries above (`connect`,
    // `api_error`) plus local file operations and the JSON serializer,
    // each dropped for fixed words naming only the `FILE` argument the
    // person running the command typed themselves — the same reasoning
    // `spiders::spider`'s `connect` entries already rely on.
    // `health::sweep`: the same `connect`/`api_error` shapes as the
    // `backup` functions above, plus building the one shared downloader
    // (`scratchy::Error`, already safe) and a spawned worker's join failure,
    // dropped for fixed words the same way `service`'s scheduler task
    // join is.
    // `search`: the same `connect`/`api_error` shapes
    // `backup::import_specs`/`export_specs` above already establish; its own
    // result now prints through `print_value` (see that function's own
    // entry below) rather than serializing directly here.
    // `print_value`/`print_csv`: table/CSV rendering shared by every
    // command above whose result is data, not a plain confirmation.
    // `mcp`: the same shape as `service`'s startup arm — `connect` builds its
    // own fixed-words `anyhow::Error` (see `spiders::spider`'s entries above), and the
    // two `rmcp` failures are dropped for fixed words the same way `service`
    // drops `axum::serve`'s and the scheduler task's, because `rmcp`'s error
    // text does not go through `shown()` either.
    // model/src/error.rs: `Error`'s own definition. `Crawl` wraps a
    // `scratchy::Error`, already safe (`A_CRAWLING_ERROR`); `Schedule.reason`
    // is a `String` only because this crate has no local `ShownText` type —
    // every constructor of it, in `schedule.rs`, either writes a fixed
    // literal or has already called `shown(&err)` (see that file); the
    // hand-written `From<std::io::Error>` right above it in `error.rs` is
    // exactly that: its own body calls `shown`, never `#[from]`'s raw
    // passthrough.
    // model/src/run.rs and wire/src/dto.rs: `Run.error`/`RunOut.error`
    // are `String` for the same reason `Error::Schedule.reason` is (no local
    // `ShownText` type, and these also have to serialize over the wire and
    // into the database, which a `ShownText` cannot yet). `finish_run` in
    // `scheduler/finish.rs` is `Run.error`'s only constructor, and writes either a
    // fixed literal or a `scratchy::error::ShownText::to_string()` — already
    // redacted by that crate's own policy. `RunOut.error` only ever copies
    // `Run.error` (see `dto.rs`'s own `From<Run>` conversion).
    // `gns model`: the same `connect` shape every other client command
    // uses; its answers go through `print_list`'s `api_error`.
    // `gns stage`: the same `connect` shape, its answers through
    // `api_error`.
    // `gns stage` and `gns story`'s desk commands: the same shapes, their
    // answers through `api_error`, a reference through `resolve`.
    // A task's `error`: `Scheduler::run_task` writes `shown(&err)` into
    // `TaskEnd::Failed`; every other writer writes fixed words and record
    // keys (`TASK_GAVE_UP`, `cancelled_by` in `store/src/sql/crawl/tasks.rs` and in
    // `service/src/app/tasks.rs`), as `Run.error`'s are above.
    // A run's refused requests (`pages_seen.*.error`), and the report that
    // lists them and the run's own error: `spider::Refusals` is the one
    // writer, from the crawl's signals, whose texts are a `ShownText`
    // (`DownloadError`) or a middleware's fixed reason (`RequestDropped`,
    // `ResponseIgnored`, the latter `shown(&err)` in the engine).
    // `spider::errors::entry`: the one reading of a crawl's signals, whose
    // texts are a `ShownText` (`DownloadError`, `SpiderError`), a
    // middleware's fixed reason (`RequestDropped`, `ResponseIgnored`), or
    // fixed words and a status (`ResponseReceived`).
    // `SpiderState.error`/`StateOut.error` (their entries above): the
    // spider's own summary of its last run, written only by the claim's
    // finish, as `SPIDER_RUN_FAILED` or `SPIDER_DISABLED`, each one fixed
    // literal; the run's own text stays on `Run.error`.
    // `RunIn.error` (full CRUD on `Run`, unlike `Run.error`'s own single,
    // scheduler-only constructor above): a caller's own words, typed directly into a
    // create/update request for a record this route lets them write any
    // field of — the same reasoning `Error::config`'s `message` parameter
    // is excused for above, not `Run.error`'s "only one, already-redacted
    // constructor" reasoning, since this one has several callers, none of
    // them a foreign crate's error.
    // `cli/src/mcp.rs`: `ToolError` is every tool's `Err`, the text a tool
    // answered as a bare `String` before its findings were carried beside
    // it.
    // rest/src/lib.rs: `ApiError::from(crate::Error)` shows the whole
    // `service::Error` to the HTTP client — safe now that every variant's
    // text is, see A_SERVICE_ERROR.
    // `refusals::Refused::plain` makes an `ErrorOut` of a refusal's text,
    // for REST and gRPC alike.
    // `ErrorOut` is the body `ApiError` answers with: its `error` is the
    // `ApiError`'s text, moved as it is.
    // service/src/scheduler/{tick,run,finish}.rs: the tick/dispatch loops log `service::Error`
    // (safe, A_SERVICE_ERROR); `finish_run` shows `scratchy::Error` (safe,
    // A_CRAWLING_ERROR) from the crawl it just ran.
    // service/src/spider/syndication.rs: `Response::feed`'s error is a
    // `scratchy::Error`, safe for the same reason `finish_run`'s is.
    // service/src/spider/exporter.rs: `export` folds a `service::Error`
    // (safe, A_SERVICE_ERROR) from the store into a `scratchy::Error::other`
    // — a documented escape hatch in `scratchy::Error` for exactly a caller
    // that has already vetted its own text, which this has.
    // cli/src/commands.rs: `item` and `run` are the same shape as
    // `spiders::spider` above — `connect`'s own fixed words, and
    // `api_error`, which is what turns a `client::Error` into text (a 4xx
    // `Api`'s message is the service's own, already shown through
    // `service/src/shown.rs`; anything else becomes fixed words).
    // `gns crawl train`: `service::learn::train::train` refuses a request with a
    // `service::Error`, and every other `?` hands on what the command line
    // built.
    // `gns crawl spider test` and `validate --local` (`commands::probe`):
    // the service's refusal through `api_error`, a file the person named
    // dropped for fixed words, a local probe's `service::Error` shown whole;
    // and the probe's crawl failure, a `scratchy::Error`, in its report.
    // `gns crawl spider learn`: the service's refusal through `api_error`, a
    // domain the person typed dropped for fixed words, the pure analysis'
    // own `service::Error` shown whole, and the HCL writer's own refusal —
    // all built in the CLI for the person running it.
    // `gns settings` and `gns alert`: the same `connect` shape, their
    // answers through `api_error`, a file read through `CliFailure`.
    // `gns webhook`: the same `connect` shape, its answers through
    // `api_error`.
    // A webhook's `why` and a delivery's `last_error`, as the store keeps
    // them and the API answers them: only ever the fixed words the service
    // wrote there, `store::PAUSED_WHY` and `model::DeliveryFailure`'s (a
    // status, never the URL or what the receiver answered), a script's
    // exit in words, or an error shown through `shown`
    // (`scheduler::deliveries`).
    // The follows: `cli/src/commands/follow.rs` and each command's
    // `Source`, printing its events and answering `api_error`'s.
    // `gns topic` and `gns crawl item label`, `--topic` on the item
    // filters and `item tail`: the same shapes as `kind`'s, `resolve`
    // and `api_error` over the topic routes.
    // `gns crawl train --remote`: the service's refusal goes through
    // `api_error`, and every other `?` hands on what the command line built.
    // `TrainIn::from_fields` refuses a field named twice with a
    // `service::Error` naming the field the command line was given.
    // The MCP `train` tool: `parse_field`'s and `train`'s refusals are
    // `service::Error`s, handed to the agent as the tool's error, and so
    // are `parse_field`'s when the tool builds the service's body.
    // cli/src/systemd.rs: nothing here carries text from a crawl or a
    // response. `require_linux_root` and the unit-writing failures are
    // fixed words plus a path this crate chose (`/etc/systemd/system/
    // gns.service`), never a caller's; `current_exe` names no path at all,
    // only what it was for. `systemctl`'s own standard error is passed on
    // deliberately: it is systemd describing a unit this code just wrote,
    // which is the one thing that actually explains a failed install, and
    // it can hold nothing a crawl ever touched.
    // The review of proposed rules (`rest::rules`, `gns crawl rule`): a
    // rejected rule's reason is a person's own words.
    // The command line's failures, made of `CliFailure`'s typed parts.
    // The generated calls of the `client` crate, each answer through
    // `api_error` (or `refused`), the rest built here.
];

/// Why a `?` that hands on the crate's `Error` may: its text is shown through
/// `shown`.
const A_CRAWLING_ERROR: &str = "a `scratchy::Error`, whose text is shown through `shown`";

/// Why a `?` that hands on a `CliFailure` may: `cli/src/failure.rs` makes
/// it of parts whose types may be shown (fixed words, a path, a count, an
/// I/O error's kind, a spec file's `Refusal`, `Said` of an examined error),
/// the error before it dropped or shown through `failure::Said`.
const A_CLI_FAILURE: &str = "a `CliFailure` of typed parts (cli/src/failure.rs): fixed words, a path, a \
                             count, an I/O error's kind, or what `failure::Said` shows of an \
                             examined error; the error it replaces dropped";

/// Why showing `service::Error`'s own text (its `Display`, taken whole) may:
/// every variant's text is either fixed words, a `scratchy::Error`'s own
/// (already safe, see [`A_CRAWLING_ERROR`]), or built through
/// `service::shown::shown` before the variant was ever constructed — see
/// `model/src/error.rs` and the entries above it in this list.
const A_SERVICE_ERROR: &str = "a `service::Error`, whose every variant's text is fixed, a `scratchy::Error`'s own, or \
     already built through `service::shown::shown` — see model/src/error.rs";

/// Why a refused request's text may be a `String`: `spider::Refusals`
/// writes it from the crawl's signals, each already shown.
const REFUSAL_TEXT: &str = "written by `spider::Refusals` from the crawl's signals: a \
                            `DownloadError`'s `ShownText`, or a drop reason the crawl wrote \
                            through `shown` or in fixed words";

/// Why a schema's problem may be a `String`: `scratchy::extract`'s compiler
/// writes it in fixed words and the names of what is wrong.
const SCHEMA_WORDS: &str = "a compiled schema's problem in fixed words and the names of what is \
                            wrong (a type, a transform, a parameter), never a page's text nor \
                            another crate's error";

/// Why a validation finding's message may be a `String`: it is the
/// validation's own fixed words about a path of the record, and the one
/// error text a finding carries, a cron's, went through `service::shown`.
const VALIDATION_WORDS: &str = "a validation finding's own fixed words about a path of the record; \
                                the one error a finding carries, a cron's, through \
                                `service::shown::shown`";

/// Why the text of a spider, extractor or expectations file's refusal may be
/// shown: it names where the file does not read (a line and column, the
/// HCL grammar's own fixed words for what it expected there, a path of
/// blocks, a JSON path of field names and indices), never a value the file
/// holds; `service/src/spec_file.rs` and its `hcl_map` build it.
const A_PLACE_IN_A_FILE: &str = "where a spider or extractor file does not read: a line and column, the \
                                 HCL grammar's fixed words, a path of blocks or of JSON fields; \
                                 never a value the file holds (service/src/spec_file.rs)";

/// Why a `?` that hands on a `client::connect::Error` may.
const A_CONNECT_ERROR: &str = "a `client::connect::Error`: fixed words, a file's path, a profile's \
                               name, or `service::Error`'s own for its config file; never a value \
                               the profiles file holds";

/// Why a `?` that hands on a `service::boot::Error` may: its text is fixed
/// words, a path the person named, and a `service::Error` shown through
/// `shown` (`service/src/boot/error.rs`).
const A_BOOT_ERROR: &str = "a `service::boot::Error`: fixed words, a path, and a `service::Error` \
                            shown through `shown` (service/src/boot/error.rs)";

/// Why a `?` that hands on a `rest::tls::Error` may.
const A_TLS_ERROR: &str = "a `rest::tls::Error`: fixed words, the paths of the certificate and \
                           key the person named, an I/O error's kind, and a `service::Error` \
                           shown through `shown` (rest/src/tls.rs)";

/// Why a `?` that hands on an `anyhow::Error` a function of the command line
/// built may: every error that went into it is one the entries here list.
const BUILT_IN_THE_CLI: &str = "an `anyhow::Error` a function of the command line built, from \
                                the `scratchy::Error`s, `.context` and `?` listed here";

/// The files that decide what may be shown of an error, and so read errors'
/// own text to cut it down; the files the rule is not applied to.
/// `cli/src/failure.rs` is the command line's: what `gns` prints for a
/// failed command, one `CliFailure` of typed parts.
const MECHANISM: [&str; 1] = [
    "scratchy/src/shown.rs",
];

/// The methods whose closure's parameter is an error.
const HANDLERS: [&str; 6] = [
    "map_err",
    "inspect_err",
    "or_else",
    "unwrap_or_else",
    "map_or_else",
    "is_err_and",
];

/// Which rule a finding breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    /// An error's text taken without `shown`.
    Text,
    /// A function handed to `map_err` by name.
    Handed,
    /// A conversion from another crate's error, or a `source` of one.
    Conversion,
    /// A `thiserror` message formatting another crate's type as it is.
    Attribute,
    /// A type deriving `Debug` over another crate's error.
    Debug,
    /// `anyhow`'s `.context` or `.with_context`.
    Context,
    /// A panic's payload read as text.
    Payload,
    /// A field, variant or parameter named for a failure that holds a
    /// `String`.
    Carrier,
    /// A call of `shown.rs`'s `assemble_shown_text` outside `shown_text!`.
    Assembled,
    /// A `?` that hands an error to `anyhow`.
    Propagated,
}

impl Rule {
    /// What to do about a finding.
    fn advice(self) -> &'static str {
        match self {
            Self::Text => {
                "an error's text is taken without `shown`, and another crate's error quotes its \
                 input. Format `shown(&err)`, which the compiler holds to the types \
                 crawl/src/shown.rs has examined"
            }
            Self::Handed => {
                "a function handed to `map_err` by name takes the error's text where no message \
                 shows it. Use a closure that builds the message through `shown(&err)`, or a \
                 `From` impl"
            }
            Self::Conversion => {
                "a conversion from another crate's error carries its text into every message and \
                 chain of causes. Build the message through `shown`, and do not make the error a \
                 `source`"
            }
            Self::Attribute => {
                "a `thiserror` message formats another crate's type as it is. Format it as \
                 `shown(.0)`"
            }
            Self::Debug => {
                "a derived `Debug` prints the inner error's own `Debug`. Write `Debug` by hand, \
                 through `shown`"
            }
            Self::Context => {
                "`anyhow` prints the error before `.context` in full, with every cause. Convert \
                 it into `scratchy::Error` first, or replace it with fixed words"
            }
            Self::Propagated => {
                "`?` hands the error before it to `anyhow`, whose chain of causes a caller may \
                 print in full, and nothing here reads its type. List it with the type \
                 it hands on and why that type's text goes through `shown`, or convert it into \
                 `scratchy::Error` first"
            }
            Self::Carrier => {
                "a field, variant or parameter named for a failure holds a `String`, which takes \
                 any text, another crate's error text included, past every check here. Make it a \
                 `ShownText`, which only `shown`, the panic rule and fixed words make, or list it \
                 with why its text is not error text"
            }
            Self::Assembled => {
                "`assemble_shown_text` makes a `ShownText` of whatever it is given; only \
                 `shown_text!` calls it, having checked every part. Use `shown_text!`"
            }
            Self::Payload => {
                "a panic's payload is read as text, and a panic's message is most often another \
                 crate's `Debug`, which quotes its input. Show it as `shown(&Payload(payload))` \
                 or `shown(&Ended::from(join_error))`, which keep std's words and leave the rest \
                 out"
            }
        }
    }
}

/// Something the scan found.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Found {
    /// The line it is on.
    line: usize,
    /// The innermost function it is in, or empty outside every one.
    function: String,
    /// What it is, as [`ALLOWED`] spells it.
    expression: String,
    /// Which rule it breaks.
    rule: Rule,
}

/// What one file does with errors.
#[derive(Default)]
struct Scan {
    /// Every finding, each once.
    found: BTreeSet<Found>,
    /// How many times `shown(…)` is called.
    shown: usize,
}

impl Scan {
    /// Records a finding.
    fn add(&mut self, line: usize, function: &str, expression: String, rule: Rule) {
        self.found.insert(Found {
            line,
            function: function.to_owned(),
            expression,
            rule,
        });
    }
}

/// Whether `name` can be a binding: not `_`, and not a type or a constant.
fn is_binding(name: &str) -> bool {
    name != "_" && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
}

/// Whether `tokens`, a type, name a type ending in `Error`, as
/// `&std::io::Error` and `JoinError` do.
fn names_an_error(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .any(|token| token.word().is_some_and(|word| word.ends_with("Error")))
}

/// Where the `:` of `name: Type` is in `tokens`, a `::` not counting.
fn type_colon(tokens: &[Token]) -> Option<usize> {
    (0..tokens.len()).find(|&at| {
        tokens[at].is(":")
            && !is_at(tokens, at + 1, ":")
            && !at
                .checked_sub(1)
                .is_some_and(|before| is_at(tokens, before, ":"))
    })
}

/// `tokens`, a field, without the attributes in front of it.
fn without_attributes(mut tokens: &[Token]) -> &[Token] {
    while is_at(tokens, 0, "#") && is_at(tokens, 1, "[") {
        tokens = &tokens[closing(tokens, 1).min(tokens.len())..];
    }
    tokens
}

/// Whether `tokens`, a type, is a path, as another crate's type is written:
/// `url::ParseError`, `std::io::Error`. A path from `crate`, `self` or
/// `super` is the crate's own type, as [`error_types`] reads it too, so a
/// crate can name its own error in full where the `Debug` rule needs it.
fn is_a_path(tokens: &[Token]) -> bool {
    tokens.iter().any(|token| token.is(":"))
        && !tokens
            .first()
            .is_some_and(|start| start.is("crate") || start.is("self") || start.is("super"))
}

/// The names the function spanning `start..end` binds to an error.
fn error_names(tokens: &[Token], start: usize, end: usize) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    // The parameters, in the first `(` before the body.
    let open = (start..end)
        .take_while(|&at| !tokens[at].is("{") && !tokens[at].is(";"))
        .find(|&at| tokens[at].is("("));
    if let Some(open) = open {
        for parameter in arguments(tokens, open) {
            if let Some(colon) = type_colon(parameter)
                && let Some(name) = colon
                    .checked_sub(1)
                    .and_then(|before| parameter[before].word())
                && is_binding(name)
                && names_an_error(&parameter[colon + 1..])
            {
                names.insert(name);
            }
        }
    }
    for at in start..end {
        let Some(word) = tokens[at].word() else {
            continue;
        };
        if word == "Err"
            && is_at(tokens, at + 1, "(")
            && is_at(tokens, at + 3, ")")
            && let Some(name) = tokens.get(at + 2).and_then(Token::word)
            && is_binding(name)
        {
            names.insert(name);
        }
        if HANDLERS.contains(&word) && is_at(tokens, at + 1, "(") {
            let bar = if is_at(tokens, at + 2, "move") {
                at + 3
            } else {
                at + 2
            };
            if is_at(tokens, bar, "|")
                && is_at(tokens, bar + 2, "|")
                && let Some(name) = tokens.get(bar + 1).and_then(Token::word)
                && is_binding(name)
            {
                names.insert(name);
            }
        }
    }
    names
}

/// The index of the `>` closing the `<` at `open`, or the end of `tokens`.
fn angle_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for at in open..tokens.len() {
        if tokens[at].is("<") {
            depth += 1;
        } else if tokens[at].is(">") && !(at > 0 && tokens[at - 1].is("-")) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return at;
            }
        }
    }
    tokens.len()
}

/// The index of the bracket opening the one closing at `close`.
fn opening(tokens: &[Token], close: usize) -> usize {
    let mut depth = 0_usize;
    for at in (0..=close).rev() {
        match tokens[at].tok {
            Tok::Punct(')' | ']' | '}') => depth += 1,
            Tok::Punct('(' | '[' | '{') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    0
}

/// Where the chain of calls a `.method(…)` at `dot` is called on begins.
fn chain_start(tokens: &[Token], dot: usize) -> usize {
    let mut at = dot;
    while at > 0 {
        let before = &tokens[at - 1];
        if before.is(")") || before.is("]") {
            at = opening(tokens, at - 1);
        } else if before.is(".")
            || before.is("?")
            || before.is(":")
            || before.is("&")
            || before.word().is_some_and(|word| {
                !matches!(word, "let" | "return" | "match" | "if" | "in" | "else")
            })
        {
            at -= 1;
        } else {
            break;
        }
    }
    at
}

/// The placeholders a format string names, as in `{0}`, `{source}` or
/// `{name:?}`, positional numbers included.
fn placeholders(literal: &str) -> Vec<String> {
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
        if !name.is_empty() {
            out.push(name.to_owned());
        }
    }
    out
}

/// Judges one `thiserror` `#[error(...)]` attribute: whether it formats a
/// field holding another crate's type other than through `shown`.
fn attribute(tokens: &[Token], message: &Message<'_>, scan: &mut Scan) {
    // Past the attribute, and any other attributes, to the variant.
    let mut item = closing(tokens, message.at - 1);
    while is_at(tokens, item, "#") && is_at(tokens, item + 1, "[") {
        item = closing(tokens, item + 1);
    }
    let Some(variant) = tokens.get(item).and_then(Token::word) else {
        return;
    };
    let mut fields = BTreeSet::new();
    if is_at(tokens, item + 1, "(") {
        for (index, field) in arguments(tokens, item + 1).into_iter().enumerate() {
            if is_a_path(without_attributes(field)) {
                fields.insert(index.to_string());
            }
        }
    } else if is_at(tokens, item + 1, "{") {
        for field in arguments(tokens, item + 1) {
            let field = without_attributes(field);
            if let Some(colon) = type_colon(field)
                && let Some(name) = colon.checked_sub(1).and_then(|before| field[before].word())
                && is_a_path(&field[colon + 1..])
            {
                fields.insert(name.to_owned());
            }
        }
    }
    if fields.is_empty() {
        return;
    }
    match arguments(tokens, message.at + 1).first() {
        Some([only]) if only.is("transparent") => {
            scan.add(
                message.line,
                "",
                format!("#[error(transparent)] {variant}"),
                Rule::Attribute,
            );
        }
        Some([only]) => {
            if let Tok::Str(literal) = &only.tok {
                for name in placeholders(literal) {
                    if fields.contains(&name) {
                        scan.add(
                            message.line,
                            "",
                            format!("#[error] {variant}: {{{name}}}"),
                            Rule::Attribute,
                        );
                    }
                }
            }
        }
        _ => {}
    }
    for formatted in &message.formats {
        if let Formatted::Value { expression, .. } = formatted {
            let expression = bare(expression);
            if is_at(expression, 0, ".")
                && expression
                    .get(1)
                    .and_then(Token::word)
                    .is_some_and(|field| fields.contains(field))
            {
                scan.add(
                    message.line,
                    "",
                    format!("#[error] {variant}: {}", render(expression)),
                    Rule::Attribute,
                );
            }
        }
    }
}

/// The types ending in `Error` that `body`, a type's fields, holds and that
/// are not this crate's `Error`: `url::ParseError`, `std::io::Error`,
/// `JoinError`. A variant named `…Error` is not a type.
fn error_types(body: &[Token]) -> Vec<String> {
    let mut open: Vec<char> = Vec::new();
    let mut found = Vec::new();
    for (at, token) in body.iter().enumerate() {
        match &token.tok {
            Tok::Punct(bracket @ ('(' | '[' | '{' | '<')) => open.push(*bracket),
            Tok::Punct(')' | ']' | '}') => {
                while open.pop().is_some_and(|bracket| bracket == '<') {}
            }
            Tok::Punct('>') if at > 0 && !body[at - 1].is("-") && !body[at - 1].is("=") => {
                if open.last() == Some(&'<') {
                    open.pop();
                }
            }
            Tok::Word(word) if word.ends_with("Error") && at > 0 => {
                let before = &body[at - 1];
                let in_a_type = before.is(":")
                    || before.is("<")
                    || before.is("(")
                    || before.is("&")
                    || (before.is(",") && matches!(open.last(), Some('<' | '(')));
                // Where the path starts: `crate::Error` is this crate's.
                let mut first = at;
                while first >= 2 && body[first - 1].is(":") && body[first - 2].is(":") {
                    first = first.saturating_sub(3);
                }
                let own = body.get(first).is_some_and(|start| {
                    start.is("crate") || start.is("crawl") || start.is("super")
                }) || (word == "Error" && first == at);
                if in_a_type && !own {
                    found.push(render(&body[first..=at]));
                }
            }
            _ => {}
        }
    }
    found
}

/// Every `struct` and `enum` in `tokens` that derives `Debug` over another
/// crate's error: its line, its name and those errors.
fn debug_over_errors(tokens: &[Token]) -> Vec<(usize, String, Vec<String>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < tokens.len() {
        if !(tokens[at].is("#") && tokens[at + 1].is("[")) {
            at += 1;
            continue;
        }
        let end = closing(tokens, at + 1);
        let attribute = &tokens[at + 2..end.saturating_sub(1)];
        at = end;
        if !(attribute.first().is_some_and(|word| word.is("derive"))
            && attribute.iter().any(|word| word.is("Debug")))
        {
            continue;
        }
        let mut item = end;
        while is_at(tokens, item, "#") && is_at(tokens, item + 1, "[") {
            item = closing(tokens, item + 1);
        }
        if is_at(tokens, item, "pub") {
            item += 1;
            if is_at(tokens, item, "(") {
                item = closing(tokens, item);
            }
        }
        if !(is_at(tokens, item, "struct") || is_at(tokens, item, "enum")) {
            continue;
        }
        let Some(name) = tokens.get(item + 1).and_then(Token::word) else {
            continue;
        };
        let errors = error_types(&tokens[item + 2..source::end_of_item(tokens, item)]);
        if !errors.is_empty() {
            found.push((tokens[item].line, name.to_owned(), errors));
        }
    }
    found
}

/// Judges the token at `at`, in `function`, as a function handed to `map_err`
/// by name, or as `anyhow`'s `.context` or `.with_context`.
fn handed_or_context(tokens: &[Token], at: usize, function: &str, scan: &mut Scan) {
    let line = tokens[at].line;
    let after_a_dot = at > 0 && tokens[at - 1].is(".");
    if tokens[at].is("map_err") && after_a_dot && is_at(tokens, at + 1, "(") {
        let handed = arguments(tokens, at + 1);
        if let [only] = handed.as_slice()
            && !only.iter().any(|token| token.is("|") || token.is("move"))
            && !only
                .iter()
                .rev()
                .find_map(Token::word)
                .is_some_and(|last| matches!(last, "from" | "into" | "drop"))
        {
            scan.add(
                line,
                function,
                format!("map_err({})", render(only)),
                Rule::Handed,
            );
        }
    }
    if tokens[at].is(".")
        && (is_at(tokens, at + 1, "context") || is_at(tokens, at + 1, "with_context"))
        && is_at(tokens, at + 2, "(")
    {
        let start = chain_start(tokens, at);
        let end = closing(tokens, at + 2);
        scan.add(line, function, render(&tokens[start..end]), Rule::Context);
    }
}

/// Judges the token at `at` as the start of a conversion from another
/// crate's error: an `impl From<path::Type> for Error`, or a `#[from]` or
/// `#[source]` field of such a type.
fn conversion(tokens: &[Token], at: usize, scan: &mut Scan) {
    let line = tokens[at].line;
    if tokens[at].is("impl") && is_at(tokens, at + 1, "From") && is_at(tokens, at + 2, "<") {
        let close = angle_end(tokens, at + 2);
        let body = (close..tokens.len())
            .find(|&index| tokens[index].is("{"))
            .unwrap_or(tokens.len());
        let from = &tokens[(at + 3).min(close)..close];
        let target = &tokens[(close + 2).min(body)..body];
        if is_at(tokens, close + 1, "for")
            && target.last().is_some_and(|last| last.is("Error"))
            && is_a_path(from)
        {
            scan.add(
                line,
                "",
                format!("impl From<{}> for {}", render(from), render(target)),
                Rule::Conversion,
            );
        }
    }
    if tokens[at].is("#")
        && is_at(tokens, at + 1, "[")
        && (is_at(tokens, at + 2, "from") || is_at(tokens, at + 2, "source"))
        && is_at(tokens, at + 3, "]")
    {
        // The field runs to the `,`, `)` or `}` that ends it at its own depth.
        let end = (at + 4..tokens.len())
            .scan(0_usize, |depth, index| {
                let token = &tokens[index];
                if token.is("<") || token.is("(") || token.is("[") {
                    *depth += 1;
                } else if *depth == 0
                    && (token.is(",") || token.is(")") || token.is("}") || token.is("]"))
                {
                    return None;
                } else if token.is(">") || token.is(")") || token.is("]") {
                    *depth = depth.saturating_sub(1);
                }
                Some(index + 1)
            })
            .last()
            .unwrap_or(at + 4);
        let field = &tokens[at + 4..end];
        let written = if is_at(tokens, at + 2, "from") {
            "from"
        } else {
            "source"
        };
        let field = type_colon(field).map_or(field, |colon| &field[colon + 1..]);
        if is_a_path(field) {
            scan.add(
                line,
                "",
                format!("#[{written}] {}", render(field)),
                Rule::Conversion,
            );
        }
    }
}

/// The names a field or a parameter carries error text under.
const CARRIER_NAMES: [&str; 8] = [
    "error",
    "err",
    "reason",
    "message",
    "cause",
    "why",
    "failure",
    "rejection",
];

/// The names of a tuple variant whose field is error text.
const CARRIER_VARIANTS: [&str; 5] = ["Error", "Failed", "Panicked", "Rejected", "Refused"];

/// Whether `tokens`, a type, is or holds a `String`.
fn holds_a_string(tokens: &[Token]) -> bool {
    tokens.iter().any(|token| token.is("String"))
}

/// `field`, a named field or a parameter, as its name and its type, when it
/// is one named for a failure that holds a `String`.
fn carried(field: &[Token]) -> Option<(&str, &[Token])> {
    let mut field = without_attributes(field);
    if is_at(field, 0, "pub") {
        field = if is_at(field, 1, "(") {
            &field[closing(field, 1).min(field.len())..]
        } else {
            &field[1..]
        };
    }
    let colon = type_colon(field)?;
    let name = colon
        .checked_sub(1)
        .and_then(|before| field[before].word())?;
    let kind = &field[colon + 1..];
    (CARRIER_NAMES.contains(&name) && holds_a_string(kind)).then_some((name, kind))
}

/// Every field, tuple variant and parameter in `tokens` that carries error
/// text in a `String`: its line, the function a parameter belongs to, and how
/// [`ALLOWED`] spells it.
fn carriers(tokens: &[Token]) -> Vec<(usize, String, String)> {
    let mut found = Vec::new();
    for at in 0..tokens.len() {
        let is_enum = tokens[at].is("enum");
        if !(is_enum || tokens[at].is("struct")) {
            continue;
        }
        let Some(item) = tokens.get(at + 1).and_then(Token::word) else {
            continue;
        };
        // The body, past any generics: a tuple or unit struct names nothing.
        let Some(open) = (at + 2..tokens.len())
            .find(|&index| tokens[index].is("{") || tokens[index].is("(") || tokens[index].is(";"))
        else {
            continue;
        };
        if !tokens[open].is("{") {
            continue;
        }
        for member in arguments(tokens, open) {
            let member = without_attributes(member);
            let line = member.first().map_or(tokens[at].line, |first| first.line);
            if !is_enum {
                if let Some((name, kind)) = carried(member) {
                    found.push((
                        line,
                        String::new(),
                        format!("{item}.{name}: {}", render(kind)),
                    ));
                }
                continue;
            }
            let Some(variant) = member.first().and_then(Token::word) else {
                continue;
            };
            if is_at(member, 1, "(") {
                let fields = arguments(member, 1);
                if CARRIER_VARIANTS.contains(&variant)
                    && fields.iter().any(|field| holds_a_string(field))
                {
                    let fields: Vec<String> = fields.iter().map(|field| render(field)).collect();
                    found.push((
                        line,
                        String::new(),
                        format!("{item}::{variant}({})", fields.join(", ")),
                    ));
                }
            } else if is_at(member, 1, "{") {
                for field in arguments(member, 1) {
                    if let Some((name, kind)) = carried(field) {
                        found.push((
                            line,
                            String::new(),
                            format!("{item}::{variant}.{name}: {}", render(kind)),
                        ));
                    }
                }
            }
        }
    }
    for (function, start, end) in functions(tokens) {
        let open = (start..end)
            .take_while(|&at| !tokens[at].is("{") && !tokens[at].is(";"))
            .find(|&at| tokens[at].is("("));
        let Some(open) = open else {
            continue;
        };
        for parameter in arguments(tokens, open) {
            if let Some((name, kind)) = carried(parameter) {
                let line = parameter
                    .first()
                    .map_or(tokens[open].line, |first| first.line);
                found.push((
                    line,
                    function.to_owned(),
                    format!("{name}: {}", render(kind)),
                ));
            }
        }
    }
    found
}

/// Judges the token at `at`, in `function`, as a panic's payload read as
/// text, or as a call of `assemble_shown_text` outside `shown_text!`.
fn text_made_elsewhere(tokens: &[Token], at: usize, function: &str, scan: &mut Scan) {
    let line = tokens[at].line;
    let after_a_dot = at > 0 && tokens[at - 1].is(".");
    if tokens[at].is("assemble_shown_text")
        && is_at(tokens, at + 1, "(")
        && !(at > 0 && tokens[at - 1].is("fn"))
    {
        scan.add(
            line,
            function,
            "assemble_shown_text(…)".to_owned(),
            Rule::Assembled,
        );
    }
    // A panic's payload is text only as a `&str` or a `String`.
    if let Some(method @ ("downcast_ref" | "downcast")) = tokens[at].word()
        && after_a_dot
        && is_at(tokens, at + 1, ":")
        && is_at(tokens, at + 2, ":")
        && is_at(tokens, at + 3, "<")
    {
        let close = angle_end(tokens, at + 3);
        let target = &tokens[(at + 4).min(close)..close];
        if target
            .iter()
            .any(|token| token.is("str") || token.is("String"))
        {
            scan.add(
                line,
                function,
                format!("{method}::<{}>", render(target)),
                Rule::Payload,
            );
        }
    }
}

/// Judges the token at `at` as a `?` that hands an error to `anyhow`: one in
/// `function`, whose tokens start at `start`, when its signature names
/// `anyhow`. A `?` after `.context` or `.with_context` is that rule's.
fn propagated(tokens: &[Token], at: usize, (function, start): (&str, usize), scan: &mut Scan) {
    if !tokens[at].is("?") {
        return;
    }
    let returns_anyhow = (start..at)
        .take_while(|&index| !tokens[index].is("{"))
        .any(|index| tokens[index].is("anyhow"));
    if !returns_anyhow {
        return;
    }
    let expression = render(&tokens[chain_start(tokens, at)..at]);
    if expression.contains(".context(") || expression.contains(".with_context(") {
        return;
    }
    scan.add(
        tokens[at].line,
        function,
        format!("{expression}?"),
        Rule::Propagated,
    );
}

/// What the code in `tokens` does with errors.
fn scan(tokens: &[Token]) -> Scan {
    let functions = functions(tokens);
    let names: Vec<BTreeSet<&str>> = functions
        .iter()
        .map(|(_, start, end)| error_names(tokens, *start, *end))
        .collect();
    let innermost = |at: usize| {
        functions
            .iter()
            .enumerate()
            .filter(|(_, (_, start, end))| (*start..*end).contains(&at))
            .max_by_key(|(_, (_, start, _))| *start)
            .map(|(index, (name, _, _))| (index, *name))
    };
    let mut scan = Scan::default();
    // The spans of the messages, so `.to_string()` inside one is judged once,
    // as the value the message formats.
    let mut spans = Vec::new();
    for message in messages(tokens) {
        if message.attribute {
            attribute(tokens, &message, &mut scan);
            continue;
        }
        spans.push((message.at, closing(tokens, message.at + 2)));
        let Some((index, function)) = innermost(message.at) else {
            continue;
        };
        for formatted in &message.formats {
            match formatted {
                Formatted::Value { expression, .. } => {
                    let expression = bare(expression);
                    if let Some(first) = expression.first().and_then(Token::word)
                        && names[index].contains(first)
                        && !is_at(expression, 1, "(")
                        && !is_at(expression, 1, ":")
                    {
                        scan.add(message.line, function, render(expression), Rule::Text);
                    }
                }
                Formatted::Capture(name) => {
                    if names[index].contains(name.as_str()) {
                        scan.add(message.line, function, name.clone(), Rule::Text);
                    }
                }
            }
        }
    }
    for at in 0..tokens.len() {
        let line = tokens[at].line;
        let function = innermost(at).map_or("", |(_, name)| name);
        let after_a_dot = at > 0 && tokens[at - 1].is(".");
        if tokens[at].is("shown")
            && is_at(tokens, at + 1, "(")
            && !(at > 0 && tokens[at - 1].is("fn"))
        {
            scan.shown += 1;
        }
        if let Some(name) = tokens[at].word()
            && !after_a_dot
            && is_at(tokens, at + 1, ".")
            && is_at(tokens, at + 2, "to_string")
            && is_at(tokens, at + 3, "(")
            && !spans
                .iter()
                .any(|(start, end)| (*start..*end).contains(&at))
            && innermost(at).is_some_and(|(index, _)| names[index].contains(name))
        {
            scan.add(line, function, format!("{name}.to_string()"), Rule::Text);
        }
        handed_or_context(tokens, at, function, &mut scan);
        conversion(tokens, at, &mut scan);
        text_made_elsewhere(tokens, at, function, &mut scan);
        if let Some((index, name)) = innermost(at) {
            propagated(tokens, at, (name, functions[index].1), &mut scan);
        }
    }
    for (line, name, errors) in debug_over_errors(tokens) {
        scan.add(
            line,
            "",
            format!("derive(Debug) {name}: {}", errors.join(", ")),
            Rule::Debug,
        );
    }
    for (line, function, expression) in carriers(tokens) {
        scan.add(line, &function, expression, Rule::Carrier);
    }
    scan
}

/// Proves no code in `crawl/src`, `cli/src` or `service/src` shows an
/// error other than through `shown`, apart from what [`ALLOWED`] lists.
#[test]
fn every_error_shown_to_people_goes_through_shown() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut shown = 0;
    let mut mechanism = [false; MECHANISM.len()];
    for source in workspace_sources(NOT_SCANNED)? {
        if let Some(at) = MECHANISM.iter().position(|file| *file == source.path) {
            mechanism[at] = true;
            continue;
        }
        let scan = scan(&source.tokens);
        shown += scan.shown;
        for found in scan.found {
            if let Some(entry) = ALLOWED.iter().position(|entry| {
                entry.file == source.path
                    && entry.function == found.function
                    && entry.expression == found.expression
            }) {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{} in fn {}: `{}`: {}",
                source.path,
                found.line,
                found.function,
                found.expression,
                found.rule.advice()
            ));
        }
    }
    for (entry, used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists `{}` in fn {} in {} ({}), which the scan no longer finds; remove \
                 the entry",
                entry.expression, entry.function, entry.file, entry.why
            ));
        }
    }
    for (file, found) in MECHANISM.iter().zip(mechanism) {
        ensure!(
            found,
            "{file} is not among the sources any more, so a file this test means to skip is not \
             the file it means to"
        );
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        shown >= 40,
        "the scan saw only {shown} calls of `shown`, fewer than the code makes, so it is not \
         reading the code it should"
    );
    Ok(())
}

/// Proves the scan finds an error shown in every shape it reads, and nothing
/// shown through `shown`, nothing in a comment or a string, and nothing in
/// test code.
///
/// Without this, a scan that found nothing would pass the test above as
/// surely as code that shows every error through `shown`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one fixture holding every shape the scan reads, and the one set it must find"
)]
fn the_scan_finds_each_way_an_error_is_shown() -> anyhow::Result<()> {
    let fixture = r#"
fn production(path: &Path, failure: &reqwest::Error, count: usize) -> Result<()> {
    let parsed = toml::from_str(text).map_err(|err| Error::Config(err.to_string()))?;
    match load() {
        Ok(value) => value,
        Err(error) => warn!(error = %error, "a field"),
    }
    if let Err(cause) = run() {
        error!("inline {cause} and positional {}", cause.kind());
    }
    let fine = format!("{}", shown(&failure));
    debug!(error = %shown(failure), count, "through shown");
    let debugged = format!("{failure:?}");
    outcome.map_err(io::Error::other)?;
    outcome.map_err(Error::from)?;
    let document = fs::read(path).with_context(|| "reading")?;
    if let Some(message) = payload.downcast_ref::<&'static str>() {}
    let owned = payload.downcast::<String>();
    let kept = payload.downcast_ref::<Panicked>();
    // warn!(error = %err, "in a comment");
    let quoted = "err.to_string()";
}

impl From<toml::de::Error> for Error {
    fn from(err: toml::de::Error) -> Self {
        Self::Config(shown(&err).to_string())
    }
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Config(refusal.to_string())
    }
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),
    #[error("HTTP error: {}", shown(.0))]
    Http(reqwest::Error),
    #[error("reading {path} failed: {source}")]
    Read { path: String, #[source] source: std::io::Error },
    #[error(transparent)]
    Json(serde_json::Error),
    #[error("timed out after {0:?}")]
    Timeout(Duration),
}

#[derive(Debug)]
struct Own { err: crate::Error, other: Error }

enum Outcome { Failed(String), Stop(String), Panicked(crate::error::ShownText) }

struct Report { reason: String, name: String, pub error: Option<String> }

fn fail(message: String, count: usize) -> ShownText {
    assemble_shown_text(format_args!("{}", message))
}

fn command(path: &Path) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let settings = Settings::from_toml(&text).context("reading")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    fn helper() {
        if let Err(err) = run() {
            warn!(error = %err, "in test code");
        }
    }
}
"#;
    let scan = scan(&tokens(fixture)?);
    let found: BTreeSet<(Rule, &str, &str)> = scan
        .found
        .iter()
        .map(|found| {
            (
                found.rule,
                found.function.as_str(),
                found.expression.as_str(),
            )
        })
        .collect();
    let expected: BTreeSet<(Rule, &str, &str)> = [
        (Rule::Text, "production", "err.to_string()"),
        (Rule::Text, "production", "error"),
        (Rule::Text, "production", "cause"),
        (Rule::Text, "production", "cause.kind()"),
        (Rule::Text, "production", "failure"),
        (Rule::Handed, "production", "map_err(io::Error::other)"),
        (Rule::Payload, "production", "downcast_ref::<&static str>"),
        (Rule::Payload, "production", "downcast::<String>"),
        (Rule::Carrier, "", "Outcome::Failed(String)"),
        (Rule::Carrier, "", "Report.reason: String"),
        (Rule::Carrier, "", "Report.error: Option<String>"),
        (Rule::Carrier, "fail", "message: String"),
        (Rule::Assembled, "fail", "assemble_shown_text(…)"),
        (
            Rule::Propagated,
            "command",
            "std::fs::read_to_string(path)?",
        ),
        (
            Rule::Context,
            "command",
            "Settings::from_toml(&text).context(\"reading\")",
        ),
        (
            Rule::Context,
            "production",
            "fs::read(path).with_context(||\"reading\")",
        ),
        (Rule::Conversion, "", "impl From<toml::de::Error> for Error"),
        (Rule::Conversion, "", "#[from] url::ParseError"),
        (Rule::Conversion, "", "#[source] std::io::Error"),
        (Rule::Attribute, "", "#[error] Url: {0}"),
        (Rule::Attribute, "", "#[error] Read: {source}"),
        (Rule::Attribute, "", "#[error(transparent)] Json"),
        (
            Rule::Debug,
            "",
            "derive(Debug) Failure: url::ParseError, reqwest::Error, std::io::Error, \
             serde_json::Error",
        ),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        found, expected,
        "the scan must find each error shown some way other than `shown`, once"
    );
    assert_eq!(
        scan.shown, 4,
        "the scan must count each call of `shown`, and not its definition"
    );
    Ok(())
}

/// A value to stand in for a credential, made at run time so no credential,
/// not even an invented one, is written in a source file.
fn generated_secret() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    format!("gen{}x{nanos}q", std::process::id())
}

/// Everything a person can be shown of `err`: its `Display` and `Debug`, and
/// those of every error in its chain of causes, as `anyhow` prints them.
fn everything_shown(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = format!("{err}\n{err:?}\n");
    let mut cause = err.source();
    while let Some(current) = cause {
        let _ = writeln!(text, "{current}\n{current:?}");
        cause = current.source();
    }
    text
}

/// Proves a settings file that does not parse, in each shape a person can get
/// one wrong, is refused without showing the secret it holds, and still says
/// where and what.
///
/// The since-removed `gns settings --config` printed a NATS password from the first of these
/// twice, on the line `toml` quoted and in serde's message. The command line's
/// own run of these shapes is `cli/tests/it/cli.rs`.
#[test]
fn a_malformed_settings_file_never_shows_the_secret_it_holds() -> anyhow::Result<()> {
    let secret = generated_secret();
    let uri = format!("nats://crawler:{secret}@127.0.0.1/items");
    let shapes = [
        (
            "a string where a list belongs",
            format!("feeds = \"{uri}\"\n"),
        ),
        (
            "a list where a string belongs",
            format!("user_agent = [\"{uri}\"]\n"),
        ),
        (
            "a table where a list belongs",
            format!("[feeds]\nfirst = \"{uri}\"\n"),
        ),
        ("an unknown key", format!("feed = \"{uri}\"\n")),
        (
            "a value of the wrong type among the feeds",
            format!("feeds = [\"stdout:\", {{ uri = \"{uri}\" }}]\n"),
        ),
        (
            "a string where a number belongs",
            format!("concurrent_requests = \"{secret}\"\n"),
        ),
        (
            "an unterminated string on the secret's line",
            format!("depth_limit = 1\nfeeds = [\"{uri}\n"),
        ),
        (
            "a duplicate key",
            format!("feeds = [\"{uri}\"]\nfeeds = [\"{uri}\"]\n"),
        ),
        (
            "a quoted key holding the secret",
            format!("\"{uri}\" = 1\n"),
        ),
        (
            "an invalid escape after the secret",
            format!("user_agent = \"{secret}\\q\"\n"),
        ),
        (
            "a feed that parses and is refused",
            format!("feeds = [\"{uri}\"]\n"),
        ),
    ];
    for (shape, document) in &shapes {
        let Err(err) = Settings::from_toml(document) else {
            bail!("{shape} must be refused");
        };
        ensure!(
            !everything_shown(&err).contains(&secret),
            "{shape}: the generated secret is in what the refusal shows"
        );
    }
    let Err(err) = Settings::from_toml(&shapes[0].1) else {
        bail!("a string where a list belongs must be refused");
    };
    // Quoted only with the secret taken out, so a failure here cannot print
    // it, whatever the loop above missed.
    let message = err.to_string();
    ensure!(
        message.contains("line 1, column 9") && message.contains("expected a sequence"),
        "the refusal must still say where and what was expected: {}",
        message.replace(&secret, "[the generated secret]")
    );
    let Err(err) = Settings::from_toml(&shapes[3].1) else {
        bail!("an unknown key must be refused");
    };
    let message = err.to_string();
    ensure!(
        message.contains("unknown field `feed`"),
        "the refusal must still name the unknown key: {}",
        message.replace(&secret, "[the generated secret]")
    );

    // The same file read from disk, with bytes that are not UTF-8 after the
    // secret.
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.toml");
    let mut bytes = format!("feeds = [\"{uri}").into_bytes();
    bytes.extend_from_slice(&[0xff, 0xfe, b'"', b']', b'\n']);
    std::fs::write(&path, &bytes)?;
    let Err(err) = Settings::from_file(&path) else {
        bail!("a file that is not UTF-8 must be refused");
    };
    ensure!(
        !everything_shown(&err).contains(&secret),
        "a file that is not UTF-8: the generated secret is in what the refusal shows"
    );
    Ok(())
}

/// An extension whose opening fails the way `?` on a malformed document
/// fails in a program's own plug-in: with serde's error about a value, here
/// one holding `secret`.
struct FailsToOpen {
    /// The value serde is asked to read as a number.
    secret: String,
}

#[async_trait::async_trait]
impl scratchy::extension::Extension for FailsToOpen {
    fn name(&self) -> &str {
        "fails-to-open"
    }

    async fn open(&self, _context: &scratchy::context::CrawlContext) -> scratchy::Result<()> {
        let _: u64 = serde_json::from_str(&format!("\"{}\"", self.secret))?;
        Ok(())
    }
}

/// Proves a crawl that fails with another crate's error about a value keeps
/// the value out of its finish reason, its statistics, its report and its
/// log, and still says what failed.
///
/// The reason was the error's `Display`, and `Error::Serde`'s was serde's
/// message, quote and all: the value reached the `finish_reason` statistic,
/// the report `gns` prints, the Prometheus label and the `failed to open
/// crawl` log line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_crawl_keeps_the_value_its_error_quotes_out_of_everything() -> anyhow::Result<()> {
    // Everything logged in this test's runtime, the engine's tasks included.
    let capture = logs::capture();
    let secret = generated_secret();
    let report = Crawler::builder(LinkSpider::new(&["http://127.0.0.1:1/".to_owned()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..Settings::default()
        })
        .extension(FailsToOpen {
            secret: secret.clone(),
        })
        .build()?
        .run()
        .await?;
    let CloseReason::Error(reason) = &report.reason else {
        bail!(
            "a crawl whose extension cannot open must fail, not end {:?}",
            report.reason
        );
    };
    // Every leak is looked for before anything is printed: a failing
    // assertion that quoted the reason would print the secret it found.
    ensure!(
        !reason.contains(&secret),
        "the crawl's finish reason holds the generated secret"
    );
    ensure!(
        !format!("{:?}", report.stats.get("finish_reason")).contains(&secret),
        "the finish_reason statistic holds the generated secret"
    );
    ensure!(
        !report.to_string().contains(&secret),
        "the crawl's report holds the generated secret"
    );
    capture
        .expect(
            "the engine's line saying the crawl failed to open",
            |event| event.message() == "failed to open crawl",
        )
        .never_contains("the generated secret", &secret);
    ensure!(
        reason.contains("invalid type: string, expected u64"),
        "the reason must still say what serde refused: {}",
        reason.replace(&secret, "[the generated secret]")
    );
    Ok(())
}

/// Keeps the panics the tests below cause from printing their secret: the
/// default hook prints every panic's message on standard error, caught or not,
/// and the output of a failing test is shown. Any other panic is printed as
/// the default hook prints it.
fn quiet_panics() {
    static QUIET: OnceLock<()> = OnceLock::new();
    QUIET.get_or_init(|| {
        let marker = format!("gen{}x", std::process::id());
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied());
            if message.is_some_and(|message| message.contains(&marker)) {
                eprintln!("a plug-in panicked with a generated secret, which is not printed");
            } else {
                default(info);
            }
        }));
    });
}

/// A downloader that answers every request at once, with no network.
struct Canned;

#[async_trait::async_trait]
impl Downloader for Canned {
    async fn fetch(&self, request: &Request) -> scratchy::Result<Response> {
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            http::StatusCode::OK,
            http::HeaderMap::new(),
            bytes::Bytes::from_static(b"<html><title>page</title></html>"),
        ))
    }
}

/// The page every crawl below starts from.
const START: &str = "http://site.test/";

/// A spider of one page, which yields one item; its `parse` and `idle` panic
/// with `secret` when there is one.
struct OnePage {
    /// What `parse` and `idle` panic with, if they panic.
    secret: Option<String>,
}

#[async_trait::async_trait]
impl Spider for OnePage {
    fn name(&self) -> &str {
        "panics"
    }

    fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
        Ok(vec![Request::get(START)?])
    }

    async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
        if let Some(secret) = &self.secret {
            panic!("the parse token {secret} was refused");
        }
        Ok(vec![Output::item(
            &serde_json::json!({ "page": response.url.path() }),
        )?])
    }

    async fn idle(&self) -> scratchy::Result<Vec<Request>> {
        if let Some(secret) = &self.secret {
            panic!("the idle token {secret} was refused");
        }
        Ok(Vec::new())
    }
}

/// How a plug-in below panics.
#[derive(Clone, Copy)]
enum How {
    /// With the secret in the message it formats.
    Message,
    /// Through `unwrap()` on serde's error about a value holding the secret.
    Unwrap,
}

/// Panics with `secret` as `how` says.
#[allow(
    clippy::unwrap_used,
    reason = "the panic `unwrap` makes over another crate's error is what is tested"
)]
fn panic_with(secret: &str, how: How, hook: &str) -> ! {
    match how {
        How::Message => panic!("{hook}: the token {secret} was refused"),
        How::Unwrap => {
            let _: u64 = serde_json::from_str(&format!("\"{secret}\"")).unwrap();
            unreachable!("a string is not a number")
        }
    }
}

/// A pipeline whose `process_item` and `close` panic.
struct PanickingPipeline {
    /// What it panics with.
    secret: String,
    /// How.
    how: How,
}

#[async_trait::async_trait]
impl ItemPipeline for PanickingPipeline {
    fn name(&self) -> &str {
        "panics"
    }

    async fn process_item(&self, _item: Item, _spider: &dyn Spider) -> scratchy::Result<PipelineFlow> {
        panic_with(&self.secret, self.how, "process_item")
    }

    async fn close(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        panic_with(&self.secret, self.how, "close")
    }
}

/// An exporter whose `export` and `close` panic.
struct PanickingExporter {
    /// What it panics with.
    secret: String,
}

#[async_trait::async_trait]
impl Exporter for PanickingExporter {
    fn name(&self) -> &str {
        "panics"
    }

    async fn export(&self, _item: &Item, _spider: &dyn Spider) -> scratchy::Result<ExportFlow> {
        panic_with(&self.secret, How::Message, "export")
    }

    async fn flush(&self, _spider: &dyn Spider) -> scratchy::Result<Durability> {
        Ok(Durability::Durable)
    }

    async fn close(&self, _spider: &dyn Spider) -> scratchy::Result<()> {
        panic_with(&self.secret, How::Message, "close")
    }
}

/// An extension whose `on_signal` and `close` panic.
struct PanickingExtension {
    /// What it panics with.
    secret: String,
}

#[async_trait::async_trait]
impl Extension for PanickingExtension {
    fn name(&self) -> &str {
        "panics"
    }

    async fn on_signal(&self, _signal: &Signal) -> scratchy::Result<()> {
        panic_with(&self.secret, How::Message, "on_signal")
    }

    async fn close(&self) -> scratchy::Result<()> {
        panic_with(&self.secret, How::Message, "close")
    }
}

/// An extension that keeps the `Debug` of every signal the crawl emits.
struct Recorded(Arc<Mutex<Vec<String>>>);

#[async_trait::async_trait]
impl Extension for Recorded {
    fn name(&self) -> &str {
        "recorded"
    }

    async fn on_signal(&self, signal: &Signal) -> scratchy::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{signal:?}"));
        Ok(())
    }
}

/// What a crawl whose plug-in panicked showed: its report, and the `Debug` of
/// every signal it emitted, the `ItemError` of a pipeline and the reason an
/// item no exporter wrote was dropped among them.
struct Shown {
    /// The report `run` returned.
    report: CrawlReport,
    /// Every signal, one per line.
    signals: String,
}

/// Runs a crawl of [`START`] over `spider`, with what `plug` adds to the
/// builder.
async fn crawl_with(
    spider: OnePage,
    plug: impl FnOnce(CrawlerBuilder) -> CrawlerBuilder,
) -> anyhow::Result<Shown> {
    quiet_panics();
    let signals = Arc::new(Mutex::new(Vec::new()));
    let builder = Crawler::builder(spider)
        .settings(Settings {
            concurrent_requests: 1,
            ..Settings::default()
        })
        .without_defaults()
        .downloader(Arc::new(Canned))
        .scheduler(Arc::new(MemoryScheduler::new()))
        .extension(Recorded(Arc::clone(&signals)));
    let report = plug(builder).build()?.run().await?;
    let signals = signals
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .join("\n");
    Ok(Shown { report, signals })
}

/// Fails, naming `what` and never printing `secret`, when `secret` is in the
/// finish reason, the `finish_reason` statistic, the report or a signal.
fn nowhere_in(shown: &Shown, what: &str, secret: &str) -> anyhow::Result<()> {
    ensure!(
        !shown.report.reason.to_string().contains(secret),
        "the crawl's finish reason holds the secret {what} panicked with"
    );
    ensure!(
        !format!("{:?}", shown.report.stats.get("finish_reason")).contains(secret),
        "the finish_reason statistic holds the secret {what} panicked with"
    );
    ensure!(
        !shown.report.to_string().contains(secret),
        "the crawl's report holds the secret {what} panicked with"
    );
    ensure!(
        !shown.signals.contains(secret),
        "a signal holds the secret {what} panicked with: an `ItemError`, or the reason an item no \
         exporter wrote was dropped"
    );
    Ok(())
}

/// The finish reason with `secret` taken out, fit for a failure message.
fn reason_without(shown: &Shown, secret: &str) -> String {
    shown
        .report
        .reason
        .to_string()
        .replace(secret, "[the generated secret]")
}

/// Whether an event is the line `message` with an `error` field holding
/// `holds`.
fn logged(event: &logs::Logged, message: &str, holds: &str) -> bool {
    event.message() == message
        && event
            .field("error")
            .is_some_and(|error| error.contains(holds))
}

/// Proves a spider's panic in `parse` and in `idle` keeps the secret it
/// panicked with out of everything the crawl shows, and still names the hook.
///
/// The worker's panic was logged as `the task panicked`, and the idle hook's
/// panic ended the crawl with the message as the spider formatted it, secret
/// and all, in the finish reason, its statistic, the report and the log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spider_that_panics_keeps_its_secret_out_of_everything() -> anyhow::Result<()> {
    let capture = logs::capture();
    let secret = generated_secret();
    let shown = crawl_with(
        OnePage {
            secret: Some(secret.clone()),
        },
        |builder| builder,
    )
    .await?;
    nowhere_in(&shown, "the spider", &secret)?;
    capture
        .expect(
            "the worker whose parse panicked, naming the hook",
            |event| {
                logged(
                    event,
                    "worker task failed",
                    "Spider::parse (panics) panicked",
                )
            },
        )
        .expect("the idle hook's panic ending the crawl", |event| {
            logged(
                event,
                "idle handling failed",
                "Spider::idle (panics) panicked",
            )
        })
        .never_contains("the secret the spider panicked with", &secret);
    ensure!(
        shown
            .report
            .reason
            .to_string()
            .contains("Spider::idle (panics) panicked: the message is left out"),
        "the reason must still name the hook that panicked: {}",
        reason_without(&shown, &secret)
    );
    Ok(())
}

/// Runs the pipeline tests below: a pipeline panicking `how` in
/// `process_item` and `close`, named `what` in a failure.
async fn a_pipeline_that_panics(how: How, what: &str, kept: &str) -> anyhow::Result<()> {
    let capture = logs::capture();
    let secret = generated_secret();
    let pipeline = PanickingPipeline {
        secret: secret.clone(),
        how,
    };
    let shown = crawl_with(OnePage { secret: None }, |builder| {
        builder.pipeline(pipeline)
    })
    .await?;
    nowhere_in(&shown, what, &secret)?;
    capture
        .expect("the pipeline's panic on the item", |event| {
            logged(
                event,
                "a pipeline panicked; this item is lost, the page's other items carry on",
                "ItemPipeline::process_item (item pipelines) panicked",
            )
        })
        .expect("the pipeline's panic on close", |event| {
            logged(
                event,
                "pipeline close failed; scraped items may not have been written",
                "ItemPipeline::close (panics) panicked",
            )
        })
        .never_contains(&format!("the secret {what} panicked with"), &secret);
    ensure!(
        shown
            .signals
            .contains("ItemError { error: \"ItemPipeline::process_item (item pipelines) panicked"),
        "the item's error signal must still name the hook that panicked"
    );
    ensure!(
        shown.report.reason.to_string().contains(kept),
        "the reason must say what the panic rule keeps, {kept:?}: {}",
        reason_without(&shown, &secret)
    );
    Ok(())
}

/// Proves a pipeline's panic, on an item and on close, keeps the secret it
/// panicked with out of everything the crawl shows.
///
/// The message reached the `a pipeline panicked` log line, the `ItemError`
/// signal, and, through the close, the finish reason, its statistic and the
/// report.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pipeline_that_panics_keeps_its_secret_out_of_everything() -> anyhow::Result<()> {
    a_pipeline_that_panics(
        How::Message,
        "the pipeline",
        "ItemPipeline::close (panics) panicked: the message is left out",
    )
    .await
}

/// Proves a pipeline that panics through `unwrap()` on serde's error about a
/// value holding the secret keeps the value out of everything the crawl shows,
/// and still says what serde refused.
///
/// `unwrap` panics with the error's `Debug`, and `serde_json`'s quotes the
/// value it could not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pipeline_that_unwraps_serdes_error_keeps_the_value_out_of_everything()
-> anyhow::Result<()> {
    a_pipeline_that_panics(
        How::Unwrap,
        "the pipeline that unwrapped serde's error",
        "called `Result::unwrap()` on an `Err` value: Error: invalid type: string, expected u64",
    )
    .await
}

/// Proves an exporter's panic, on an item and on close, keeps the secret it
/// panicked with out of everything the crawl shows, the reason the item was
/// not written included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_exporter_that_panics_keeps_its_secret_out_of_everything() -> anyhow::Result<()> {
    let capture = logs::capture();
    let secret = generated_secret();
    let exporter = PanickingExporter {
        secret: secret.clone(),
    };
    let shown = crawl_with(OnePage { secret: None }, |builder| {
        builder.exporter(exporter)
    })
    .await?;
    nowhere_in(&shown, "the exporter", &secret)?;
    capture
        .expect("the exporter's panic on the item", |event| {
            logged(
                event,
                "an exporter panicked; the others keep their items",
                "the message is left out",
            )
        })
        .expect("the exporter's panic on close", |event| {
            logged(
                event,
                "exporter close failed; scraped items may not have been written",
                "Exporter::close (panics) panicked",
            )
        })
        .never_contains("the secret the exporter panicked with", &secret);
    ensure!(
        shown.signals.contains(
            "no exporter wrote this item: panics panicked: the message is left out, since it may \
             quote input"
        ),
        "the item's rejection must still say the exporter panicked"
    );
    ensure!(
        shown
            .report
            .reason
            .to_string()
            .contains("Exporter::close (panics) panicked: the message is left out"),
        "the reason must still name the hook that panicked: {}",
        reason_without(&shown, &secret)
    );
    Ok(())
}

/// Proves an extension's panic, on a signal and on close, keeps the secret it
/// panicked with out of everything the crawl shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_extension_that_panics_keeps_its_secret_out_of_everything() -> anyhow::Result<()> {
    let capture = logs::capture();
    let secret = generated_secret();
    let extension = PanickingExtension {
        secret: secret.clone(),
    };
    let shown = crawl_with(OnePage { secret: None }, |builder| {
        builder.extension(extension)
    })
    .await?;
    nowhere_in(&shown, "the extension", &secret)?;
    capture
        .expect("the extension's panic on a signal", |event| {
            logged(
                event,
                "extension panicked; others keep their signals",
                "Extension::on_signal (panics) panicked",
            )
        })
        .expect("the extension's panic on close", |event| {
            logged(
                event,
                "extension panicked while closing",
                "Extension::close (panics) panicked",
            )
        })
        .never_contains("the secret the extension panicked with", &secret);
    Ok(())
}
