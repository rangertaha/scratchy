//! What a test's own code logs, captured whole while other tests run beside
//! it.
//!
//! # Why this module exists
//!
//! The tests that prove a secret never reaches the log each installed a
//! subscriber of their own: for one thread (`set_default`, `with_default`), for
//! one future (`with_subscriber`), or for the whole process
//! (`set_global_default`). A thread's or a future's subscriber misses what
//! the code under test logs from any other thread. Worse, `tracing` remembers
//! for every thread whether anything is interested in each log statement, and
//! decides it the first time the statement runs, on whichever thread gets there
//! first. A statement first reached by a test with no subscriber is remembered
//! as wanted by nobody, and a capture installed elsewhere never sees it again.
//! `an_unreadable_payload_is_quarantined_without_logging_its_values` failed
//! that way whenever the other quarantine tests ran beside it. A test that
//! asserts a secret is *absent* from such a capture passes when the capture saw
//! nothing at all, which is the one failure it cannot report.
//!
//! # How a capture is scoped
//!
//! One subscriber, [`Router`], is installed for the whole process the first
//! time a test calls [`capture`], and nothing else may install one:
//! `tests/it/captured_logs.rs` fails on any test that does. It tells `tracing`
//! that every statement is wanted *sometimes*, so no statement is ever
//! remembered as unwanted, and `tracing` asks it again at each event.
//!
//! A capture belongs to where [`capture`] was called. Called in a tokio
//! runtime, which each `#[tokio::test]` builds for itself, it records every
//! event emitted in that runtime's context: on its worker threads, on the
//! thread blocked on the test, and on its blocking pool, which enters the
//! runtime before running a `spawn_blocking` closure. Every task the code under
//! test spawns runs in one of those. Called outside a runtime, in a plain
//! `#[test]`, it records every event on that thread, including inside a
//! runtime the test blocks on there.
//!
//! So another test's event cannot land in yours: runtime ids and threads are
//! never reused within a process, and another test's code runs on its own
//! runtime or its own thread. And yours cannot be missed while the capture
//! lives, unless the code under test starts a thread or a runtime of its own
//! and logs from it (the NATS client does, and no capture covers it): the
//! positive control below is what makes that loud rather than silent.
//!
//! # Checks that cannot pass on nothing
//!
//! A capture has no absence check of its own. [`Capture::expect`] first
//! asserts that an event matching a test's description came from the crawling
//! library itself, never from a test or a test-only module, and only the
//! [`Seen`] it returns has [`Seen::never_contains`]. Neither ever prints a
//! value that was logged, since the value may be the leak; a failure names the
//! statements (file and line) instead.
//!
//! Unit tests include this file through a `#[path]` in `lib.rs`, integration
//! tests as `mod logs;` in `tests/it/main.rs`: one file, so both layers route
//! the same way.

#![allow(
    dead_code,
    reason = "unit tests, integration tests and the REST API's tests each use a different part"
)]

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::subscriber::Interest;
use tracing::{Metadata, span};

/// The names of the crawling library's test-only modules. An event from a
/// module path with any of these as a segment is test code, not the code under
/// test, and never satisfies [`Capture::expect`].
///
/// `tests/it/captured_logs.rs` fails when a `#[cfg(test)]` module in
/// `crawl/src` is missing from this list.
pub(crate) const TEST_MODULES: &[&str] = &[
    "conformance",
    "logs",
    "message_scan",
    "testing",
    "tests",
    "wait",
];

/// The crates whose own events satisfy [`Capture::expect`]: the crawling
/// library, and `service`, whose router's tests (`rest/tests/it/auth.rs`) include this
/// module to prove a token never reaches the log, with the crates split out
/// of it, `model`, `store` and `series`.
pub(crate) const LIBRARIES: &[&str] = &["scratchy"];

/// Where a capture listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// Everything emitted in one tokio runtime's context.
    Runtime(tokio::runtime::Id),
    /// Everything emitted on one thread, by its [`THREAD`] number.
    Thread(u64),
}

/// Numbers handed to threads, since a `ThreadId` cannot be read while a
/// thread's locals are being destroyed and a number read through `try_with`
/// can.
static THREADS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// This thread's number, from [`THREADS`].
    static THREAD: u64 = THREADS.fetch_add(1, Ordering::Relaxed);
}

/// Where the current event is being emitted: the runtime whose context the
/// thread is in, if any, and the thread's number, unless its locals are gone.
fn here() -> (Option<tokio::runtime::Id>, Option<u64>) {
    (
        tokio::runtime::Handle::try_current()
            .ok()
            .map(|handle| handle.id()),
        THREAD.try_with(|number| *number).ok(),
    )
}

impl Scope {
    /// Whether an event emitted at `here` belongs to this scope.
    fn holds(self, (runtime, thread): (Option<tokio::runtime::Id>, Option<u64>)) -> bool {
        match self {
            Self::Runtime(id) => runtime == Some(id),
            Self::Thread(number) => thread == Some(number),
        }
    }
}

/// What one capture has recorded.
type Records = Mutex<Vec<Logged>>;

/// One live capture, as the router sees it.
struct Listener {
    /// Where it listens.
    scope: Scope,
    /// Its records, gone once the capture is dropped.
    records: Weak<Records>,
}

/// Every live capture in the process.
///
/// Bounded by the tests running at once: a capture removes itself when it is
/// dropped.
static LISTENERS: Mutex<Vec<Listener>> = Mutex::new(Vec::new());

/// How many captures are live, so an event with none listening costs a load
/// and no lock.
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Locks `mutex`, carrying on past a test that panicked holding it: a record
/// list is still whole after any panic this module can see.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The records of every capture listening where the current event is emitted.
fn listening() -> Vec<Arc<Records>> {
    if LIVE.load(Ordering::Acquire) == 0 {
        return Vec::new();
    }
    let here = here();
    lock(&LISTENERS)
        .iter()
        .filter(|listener| listener.scope.holds(here))
        .filter_map(|listener| listener.records.upgrade())
        .collect()
}

/// What kind of record a [`Logged`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// An event: a log line.
    Event,
    /// A span, with the fields it was opened with.
    Span,
    /// Values recorded into a span after it was opened.
    SpanValues,
}

/// One record a capture holds: an event, a span, or values recorded into a
/// span, with every field's value as text.
#[derive(Clone)]
pub(crate) struct Logged {
    /// What kind of record it is.
    kind: Kind,
    /// The statement it came from; values recorded into a span carry none.
    metadata: Option<&'static Metadata<'static>>,
    /// Each field's name and value: a string as it is, an error with its
    /// sources, anything else by its `Debug`, which for a `%` field is its
    /// `Display`.
    fields: Vec<(&'static str, String)>,
}

impl Logged {
    /// The event's message, or `""` when it has none.
    pub(crate) fn message(&self) -> &str {
        self.field("message").unwrap_or_default()
    }

    /// The value of the field called `name`, as text.
    pub(crate) fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether this is an event emitted by a library under test itself — the
    /// crawling library, or the service's crates built on it ([`LIBRARIES`]) —
    /// not by a test or a test-only module.
    fn by_the_library(&self) -> bool {
        self.kind == Kind::Event
            && self
                .metadata
                .and_then(Metadata::module_path)
                .is_some_and(|path| {
                    path.split("::")
                        .next()
                        .is_some_and(|root| LIBRARIES.contains(&root))
                        && !path
                            .split("::")
                            .any(|segment| TEST_MODULES.contains(&segment))
                })
    }

    /// Where it came from, without any value it holds: fit for a failure
    /// message.
    fn place(&self) -> String {
        self.metadata.map_or_else(
            || "values recorded into a span".to_owned(),
            |metadata| {
                format!(
                    "{} {}:{}",
                    metadata.level(),
                    metadata.file().unwrap_or("?"),
                    metadata.line().unwrap_or(0)
                )
            },
        )
    }
}

/// Collects each field it is shown as a name and a text.
struct Fields(Vec<(&'static str, String)>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push((field.name(), value.to_owned()));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        // With its sources, as the command line's log prints it: a leak in a
        // cause is a leak.
        let mut text = value.to_string();
        let mut source = value.source();
        while let Some(cause) = source {
            let _ = write!(text, ": {cause}");
            source = cause.source();
        }
        self.0.push((field.name(), text));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push((field.name(), format!("{value:?}")));
    }
}

/// Hands a record to every capture listening where it is emitted.
///
/// The fields are read with no lock held, so a `Debug` that logs cannot
/// deadlock on its own capture.
fn deliver(
    kind: Kind,
    metadata: Option<&'static Metadata<'static>>,
    read: impl FnOnce(&mut Fields),
) {
    let listeners = listening();
    if listeners.is_empty() {
        return;
    }
    let mut fields = Fields(Vec::new());
    read(&mut fields);
    let logged = Logged {
        kind,
        metadata,
        fields: fields.0,
    };
    for records in listeners {
        lock(&records).push(logged.clone());
    }
}

/// The one subscriber of the process, which routes each record to the
/// captures listening where it is emitted.
struct Router;

impl tracing::Subscriber for Router {
    /// Every statement is wanted *sometimes*, so `tracing` asks
    /// [`enabled`](Self::enabled) at each event instead of remembering an
    /// answer made for whichever thread reached the statement first.
    fn register_callsite(&self, _metadata: &'static Metadata<'static>) -> Interest {
        Interest::sometimes()
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::TRACE)
    }

    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        !listening().is_empty()
    }

    fn new_span(&self, span: &span::Attributes<'_>) -> span::Id {
        deliver(Kind::Span, Some(span.metadata()), |fields| {
            span.record(fields);
        });
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, values: &span::Record<'_>) {
        deliver(Kind::SpanValues, None, |fields| values.record(fields));
    }

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        deliver(Kind::Event, Some(event.metadata()), |fields| {
            event.record(fields);
        });
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

/// Installs [`Router`] for the process, once.
///
/// # Panics
///
/// When another subscriber was installed for the process first, which
/// `tests/it/captured_logs.rs` exists to prevent.
fn install() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        if let Err(err) = tracing::subscriber::set_global_default(Router) {
            panic!("the log-capture router could not be installed: {err}");
        }
        // Installing rebuilds every statement's interest, but a statement
        // reached for the first time on another thread during the install can
        // store the answer it computed before the router was visible. Asked
        // again now, every statement answers `sometimes`.
        tracing::callsite::rebuild_interest_cache();
    });
}

/// Starts capturing what is logged where this is called: in the current tokio
/// runtime's context, or on the current thread outside one. Recording stops
/// when the capture is dropped.
///
/// # Panics
///
/// When another subscriber was installed for the process first.
#[must_use]
pub(crate) fn capture() -> Capture {
    install();
    let (runtime, thread) = here();
    let scope = match (runtime, thread) {
        (Some(id), _) => Scope::Runtime(id),
        (None, Some(number)) => Scope::Thread(number),
        (None, None) => panic!("a capture cannot start on a thread whose locals are gone"),
    };
    let records = Arc::new(Mutex::new(Vec::new()));
    let mut listeners = lock(&LISTENERS);
    listeners.push(Listener {
        scope,
        records: Arc::downgrade(&records),
    });
    LIVE.store(listeners.len(), Ordering::Release);
    drop(listeners);
    Capture { scope, records }
}

/// What was logged where a [`capture`] was started, while it lives.
pub(crate) struct Capture {
    /// Where it listens.
    scope: Scope,
    /// What it has recorded.
    records: Arc<Records>,
}

impl Capture {
    /// Asserts that the crawling library logged an event `matches` accepts,
    /// and returns the proof, on which absence can be checked.
    ///
    /// `what` names the event for the failure message, which lists where the
    /// library's events came from and never what they hold.
    ///
    /// # Panics
    ///
    /// When no event from the library matches.
    #[track_caller]
    pub(crate) fn expect(&self, what: &str, matches: impl Fn(&Logged) -> bool) -> Seen<'_> {
        // A copy, so a `matches` that logs cannot deadlock on this capture.
        let records = lock(&self.records).clone();
        if !records
            .iter()
            .any(|logged| logged.by_the_library() && matches(logged))
        {
            let mut places: Vec<String> = records
                .iter()
                .filter(|logged| logged.by_the_library())
                .map(Logged::place)
                .collect();
            places.sort();
            places.dedup();
            panic!(
                "expected the crawling library to log {what}, and it did not. The capture holds \
                 {} records; the library's events came from {places:?}. Their values are not \
                 shown: they may be a leak",
                records.len()
            );
        }
        Seen { capture: self }
    }

    /// Emits an event here and asserts this capture recorded it, as the
    /// positive control for synchronous code that logs nothing of its own.
    ///
    /// Only for a capture started outside a runtime, whose code under test
    /// runs on this one thread: there, an event this capture records from the
    /// thread proves it records every other. Code that spawns anything must
    /// name an event of its own with [`expect`](Self::expect).
    ///
    /// # Panics
    ///
    /// When the capture listens to a runtime, or the probe did not reach it.
    #[track_caller]
    pub(crate) fn probe(&self) -> Seen<'_> {
        let Scope::Thread(number) = self.scope else {
            panic!(
                "a capture started in a runtime must name an event the library logs, since its \
                 code runs on other threads a probe cannot vouch for"
            );
        };
        let marker = format!("probe of the capture on thread {number}");
        tracing::info!(probe = marker.as_str(), "a capture's probe");
        assert!(
            lock(&self.records)
                .iter()
                .any(|logged| logged.field("probe") == Some(marker.as_str())),
            "the probe did not reach its own capture, so the capture records nothing"
        );
        Seen { capture: self }
    }

    /// How many records `matches` accepts, from anything logged where the
    /// capture listens, a dependency of the library included.
    ///
    /// Not a check: a count proves nothing absent, and it is never shown. It
    /// is for a test that waits for code it drives to reach a point that code
    /// logs, as the embedded database traces each statement of a transaction
    /// as it starts it.
    pub(crate) fn count(&self, matches: impl Fn(&Logged) -> bool) -> usize {
        // A copy, so a `matches` that logs cannot deadlock on this capture.
        let records = lock(&self.records).clone();
        records.iter().filter(|logged| matches(logged)).count()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let mut listeners = lock(&LISTENERS);
        listeners.retain(|listener| {
            listener.records.strong_count() > 0
                && !std::ptr::eq(listener.records.as_ptr(), Arc::as_ptr(&self.records))
        });
        LIVE.store(listeners.len(), Ordering::Release);
    }
}

/// Proof that a [`Capture`] recorded an event it was expected to, which is
/// what makes an absence in it mean something.
pub(crate) struct Seen<'capture> {
    /// The capture the event was seen in.
    capture: &'capture Capture,
}

impl Seen<'_> {
    /// Asserts another expected event, as [`Capture::expect`] does.
    ///
    /// # Panics
    ///
    /// When no event from the library matches.
    #[track_caller]
    #[must_use]
    pub(crate) fn expect(self, what: &str, matches: impl Fn(&Logged) -> bool) -> Self {
        self.capture.expect(what, matches)
    }

    /// Asserts that no record the capture holds, event or span, has `text` in
    /// any field's value.
    ///
    /// `what` names the text, for the failure message, which names the
    /// statements that logged it and never shows it.
    ///
    /// # Panics
    ///
    /// When a record holds `text`, or when `text` is empty, which every record
    /// holds.
    #[track_caller]
    pub(crate) fn never_contains(&self, what: &str, text: &str) {
        assert!(
            !text.is_empty(),
            "never_contains was asked about {what}, which is empty and so in every record"
        );
        let records = lock(&self.capture.records);
        let mut places: Vec<String> = records
            .iter()
            .filter(|logged| logged.fields.iter().any(|(_, value)| value.contains(text)))
            .map(Logged::place)
            .collect();
        places.sort();
        places.dedup();
        assert!(
            places.is_empty(),
            "the log holds {what}, in records from {places:?}"
        );
    }
}
