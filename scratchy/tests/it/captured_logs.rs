//! No test captures logs any way but through the one router, and the router
//! records what it should.
//!
//! # Why this file exists
//!
//! Tests that prove a secret never reaches the log each installed a
//! subscriber of their own, for one thread, one future or the whole process.
//! `an_unreadable_payload_is_quarantined_without_logging_its_values` failed in
//! every full run of the unit tests and passed alone: `tracing` had remembered
//! its log statement as wanted by nobody, because another test reached the
//! statement first on a thread with no subscriber, so the capture on the test's
//! own thread never saw it. The same blindness passes any test that asserts a
//! secret is absent from what a capture saw. `tests/it/logs/mod.rs` explains the
//! router that replaced them all; this file keeps it the only way in.
//!
//! # What the scan reads
//!
//! Every file under each workspace member's `tests`, and from its `src` the
//! `#[cfg(test)]` items and test-only modules. Outside
//! [`HELPER_FILES`] it fails on:
//!
//! * a call of `set_default`, `with_default` or `set_global_default`, by
//!   whatever path: a subscriber for one thread, one closure or the process;
//! * the method `with_subscriber` or `with_current_subscriber`, or the trait
//!   `WithSubscriber`: a subscriber for one future;
//! * an implementation of `Subscriber` or `Layer`: a capture of its own;
//! * the crates `tracing_subscriber` and `tracing_test`, or the attribute
//!   `traced_test`: an installer the names above do not cover.
//!
//! Any other is listed in [`ALLOWED`] with the file, the function, the rule
//! and why; an entry that no longer matches fails the scan too. The scan also
//! fails when the router stops installing itself for the process or starts
//! telling `tracing` that a statement is wanted always or never, and when a
//! `#[cfg(test)]` module of `crawl/src` is missing from `TEST_MODULES`, whose
//! events must never pass for the library's.
//!
//! The rest of the file proves the router: what a capture records, what it does
//! not, and that its checks cannot pass on nothing.
//!
//! # What it cannot see
//!
//! A subscriber installed through another crate's function that none of these
//! names reaches, and code under test that logs from a thread or a runtime it
//! starts itself, which no capture covers and only a positive control notices.

use crate::logs;
use crate::source;

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::ensure;
use scratchy::export::{Exporter as _, FeedExporter, JsonLinesFormat};
use scratchy::spiders::LinkSpider;

use source::{NotScanned, Token, all_tokens, functions, is_at, test_sources};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// The files that may install a subscriber: the router, which every capture
/// goes through.
const HELPER_FILES: &[&str] = &["scratchy/tests/it/logs/mod.rs"];

/// A way for a test to capture logs outside the router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// `set_default`, `with_default` or `set_global_default`.
    Installs,
    /// A subscriber for one future.
    PerFuture,
    /// An implementation of `Subscriber` or `Layer`.
    Implements,
    /// A subscriber crate or its test attribute.
    SubscriberCrate,
}

/// Every capture outside the router that cannot miss or cross another test's
/// events: the file, the function, the rule, and why. Empty: every test that
/// reads the log goes through `tests/it/logs/mod.rs`.
const ALLOWED: &[(&str, &str, Rule, &str)] = &[];

/// One capture outside the router the scan found.
#[derive(Debug)]
struct Finding {
    /// The function it is in, or `(no function)`.
    function: String,
    /// What kind it is.
    rule: Rule,
    /// The line it is on.
    line: usize,
    /// What it is, for the failure message.
    what: String,
}

/// The function whose body holds the token at `at`, the innermost when
/// functions nest.
fn innermost<'a>(spans: &'a [(&'a str, usize, usize)], at: usize) -> Option<&'a str> {
    spans
        .iter()
        .filter(|(_, start, end)| *start <= at && at < *end)
        .max_by_key(|(_, start, _)| *start)
        .map(|(name, _, _)| *name)
}

/// Whether the tokens from `from` up to the next `for`, `{` or `;` are only
/// generic arguments followed by `for`: the trait half of an `impl`.
fn implemented_for(tokens: &[Token], from: usize) -> bool {
    for token in tokens.iter().skip(from) {
        if token.is("for") {
            return true;
        }
        let generic = token.word().is_some()
            || token.is("<")
            || token.is(">")
            || token.is(",")
            || token.is("'")
            || token.is(":");
        if !generic {
            return false;
        }
    }
    false
}

/// What rule, if any, the token at `at` breaks, and how to name it.
fn judge(tokens: &[Token], at: usize) -> Option<(Rule, String)> {
    let word = tokens[at].word()?;
    let before = at.checked_sub(1).map(|index| &tokens[index]);
    let called = is_at(tokens, at + 1, "(") && !before.is_some_and(|token| token.is("fn"));
    let method = before.is_some_and(|token| token.is("."));
    match word {
        "set_default" | "with_default" | "set_global_default" if called => {
            Some((Rule::Installs, format!("a call of `{word}`")))
        }
        "with_subscriber" | "with_current_subscriber" if called && method => {
            Some((Rule::PerFuture, format!("a call of `{word}`")))
        }
        "WithSubscriber" => Some((Rule::PerFuture, "the trait `WithSubscriber`".to_owned())),
        "Subscriber" | "Layer" if implemented_for(tokens, at + 1) => {
            Some((Rule::Implements, format!("an implementation of `{word}`")))
        }
        "tracing_subscriber" | "tracing_test" | "traced_test" => {
            Some((Rule::SubscriberCrate, format!("`{word}`")))
        }
        _ => None,
    }
}

/// Every capture outside the router in `tokens`, in the order they appear.
fn findings(tokens: &[Token]) -> Vec<Finding> {
    let spans = functions(tokens);
    (0..tokens.len())
        .filter_map(|at| {
            let (rule, what) = judge(tokens, at)?;
            Some(Finding {
                function: innermost(&spans, at).unwrap_or("(no function)").to_owned(),
                rule,
                line: tokens[at].line,
                what,
            })
        })
        .collect()
}

/// What is wrong with the router in `tokens`, a file of [`HELPER_FILES`]: it
/// must install itself for the process in `install`, and answer `sometimes`,
/// and nothing else, in `register_callsite`.
fn router_problems(path: &str, tokens: &[Token]) -> Vec<String> {
    let spans = functions(tokens);
    let body = |name: &str| {
        spans
            .iter()
            .find(|(function, _, _)| *function == name)
            .map(|(_, start, end)| &tokens[*start..*end])
    };
    let mut problems = Vec::new();
    match body("install") {
        Some(install) if install.iter().any(|token| token.is("set_global_default")) => {}
        _ => problems.push(format!(
            "{path}: `fn install` must install the router with `set_global_default`: a subscriber \
             for one thread or one future misses what the code under test logs elsewhere"
        )),
    }
    match body("register_callsite") {
        Some(register)
            if register.iter().any(|token| token.is("sometimes"))
                && !register
                    .iter()
                    .any(|token| token.is("always") || token.is("never")) => {}
        _ => problems.push(format!(
            "{path}: `fn register_callsite` must answer `Interest::sometimes()` and nothing else: \
             `tracing` remembers any other answer for every thread"
        )),
    }
    problems
}

/// Whether the item whose keyword is at `at` carries `#[cfg(test)]`, reading
/// back over its visibility and its attributes.
fn under_cfg_test(tokens: &[Token], at: usize) -> bool {
    let mut index = at;
    while index > 0 {
        let before = &tokens[index - 1];
        if ["pub", "crate", "super", "self", "in", "(", ")"]
            .iter()
            .any(|text| before.is(text))
        {
            index -= 1;
            continue;
        }
        if !before.is("]") {
            return false;
        }
        let mut depth = 0_usize;
        let mut open = index - 1;
        loop {
            if tokens[open].is("]") {
                depth += 1;
            } else if tokens[open].is("[") {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            if open == 0 {
                return false;
            }
            open -= 1;
        }
        if open == 0 || !tokens[open - 1].is("#") {
            return false;
        }
        let inside = &tokens[open + 1..index - 1];
        if let [cfg, left, test, right] = inside
            && cfg.is("cfg")
            && left.is("(")
            && test.is("test")
            && right.is(")")
        {
            return true;
        }
        index = open - 1;
    }
    false
}

/// Each module `tokens` declare, as `mod name;` or `mod name { ... }`, and
/// whether it is declared under `#[cfg(test)]`.
fn declared_modules(tokens: &[Token]) -> Vec<(String, bool)> {
    (0..tokens.len())
        .filter(|&at| tokens[at].is("mod"))
        .filter_map(|at| {
            let name = tokens.get(at + 1)?.word()?;
            (is_at(tokens, at + 2, ";") || is_at(tokens, at + 2, "{"))
                .then(|| (name.to_owned(), under_cfg_test(tokens, at)))
        })
        .collect()
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, found: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// What is wrong with `TEST_MODULES`: a `#[cfg(test)]` module of
/// `crawl/src` it does not name, whose events would pass for the
/// library's; a name no such module has; or a library module sharing a name
/// with one, whose events would never count.
fn test_module_problems() -> anyhow::Result<Vec<String>> {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    )?;
    let mut test_only = BTreeSet::new();
    let mut library = BTreeSet::new();
    let mut declarations = 0;
    for file in &files {
        for (name, test) in declared_modules(&all_tokens(&std::fs::read_to_string(file)?)?) {
            declarations += usize::from(test);
            if test {
                test_only.insert(name);
            } else {
                library.insert(name);
            }
        }
    }
    let named: BTreeSet<String> = logs::TEST_MODULES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let mut problems = Vec::new();
    for name in test_only.difference(&named) {
        problems.push(format!(
            "`#[cfg(test)] mod {name}` in crawl/src is not in TEST_MODULES in \
             tests/it/logs/mod.rs, so an event it logs would pass a capture's positive control as \
             the library's"
        ));
    }
    for name in named.difference(&test_only) {
        problems.push(format!(
            "TEST_MODULES names `{name}`, and no `#[cfg(test)]` module in crawl/src has that \
             name any more; remove it"
        ));
    }
    for name in named.intersection(&library) {
        problems.push(format!(
            "a library module in crawl/src is called `{name}`, a name in TEST_MODULES, so its \
             events never count as the library's; rename one of them"
        ));
    }
    ensure!(
        declarations > 50 && library.len() > 20,
        "the scan found {declarations} test-only module declarations and {} library module names \
         in crawl/src, so it is not reading the source right",
        library.len()
    );
    Ok(problems)
}

/// Proves no test installs a subscriber outside the router and [`ALLOWED`],
/// that every entry of `ALLOWED` still matches, that the router installs
/// itself and answers `sometimes`, and that `TEST_MODULES` names every
/// test-only module.
#[test]
fn no_test_captures_logs_outside_the_router() -> anyhow::Result<()> {
    let sources = test_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut allowed_used = BTreeSet::new();
    for source in &sources {
        let path = source.path.as_str();
        if HELPER_FILES.contains(&path) {
            problems.extend(router_problems(path, &source.tokens));
            continue;
        }
        for finding in findings(&source.tokens) {
            let entry = ALLOWED.iter().position(|(file, function, rule, _)| {
                *file == path && *function == finding.function && *rule == finding.rule
            });
            if let Some(entry) = entry {
                allowed_used.insert(entry);
                continue;
            }
            problems.push(format!(
                "{path}:{}: {} in `{}` ({:?}). Capture logs with `logs::capture()` from \
                 tests/it/logs/mod.rs, which no other test's events reach and no event of this \
                 test's escapes, or list it in ALLOWED with why it can do neither",
                finding.line, finding.what, finding.function, finding.rule
            ));
        }
    }
    for file in HELPER_FILES {
        if !sources.iter().any(|source| source.path == *file) {
            problems.push(format!("{file} is not there any more; update HELPER_FILES"));
        }
    }
    for (entry, (file, function, rule, _)) in ALLOWED.iter().enumerate() {
        if !allowed_used.contains(&entry) {
            problems.push(format!(
                "ALLOWED lists {rule:?} in `{function}` in {file}, which the scan no longer finds \
                 there; remove the entry"
            ));
        }
    }
    problems.extend(test_module_problems()?);
    ensure!(
        sources.len() > 50,
        "the scan read {} files, so it is not reading the tests right",
        sources.len()
    );
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each way a test captures logs outside the router,
/// and leaves alone what only shares a word with one: a settings default, a
/// trait object, a bound, a comment and a string.
#[test]
fn the_scan_finds_each_way_a_test_captures_logs_outside_the_router() -> anyhow::Result<()> {
    let fixture = r#"
        fn scoped() { let _guard = tracing::subscriber::set_default(capture.clone()); }
        fn imported() { use tracing::subscriber::with_default; with_default(capture, || work()); }
        fn global() { tracing::dispatcher::set_global_default(Dispatch::new(capture)).ok(); }
        async fn per_future() { use tracing::instrument::WithSubscriber as _; work().with_subscriber(capture).await; }
        struct Capture;
        impl tracing::Subscriber for Capture {}
        impl<S> Layer<S> for Capture {}
        fn crate_installer() { tracing_subscriber::fmt().init(); }
        #[traced_test] fn attributed() {}
        fn innocent() {
            let settings = Settings::default();
            let set_default = 3;
            let boxed: Box<dyn Subscriber + Send> = make();
            fn bound<T: Subscriber + for<'a> LookupSpan<'a>>() {}
            // tracing::subscriber::set_default(capture);
            let text = "set_default(capture)";
            let _ = logs::capture();
        }
    "#;
    let found: Vec<(String, Rule)> = findings(&all_tokens(fixture)?)
        .into_iter()
        .map(|finding| (finding.function, finding.rule))
        .collect();
    let expected: Vec<(String, Rule)> = [
        ("scoped", Rule::Installs),
        ("imported", Rule::Installs),
        ("global", Rule::Installs),
        ("per_future", Rule::PerFuture),
        ("per_future", Rule::PerFuture),
        ("(no function)", Rule::Implements),
        ("(no function)", Rule::Implements),
        ("crate_installer", Rule::SubscriberCrate),
        ("(no function)", Rule::SubscriberCrate),
    ]
    .into_iter()
    .map(|(function, rule)| (function.to_owned(), rule))
    .collect();
    assert_eq!(found, expected);

    let router = r"
        fn register_callsite(&self) -> Interest { Interest::always() }
        fn install() { tracing::subscriber::set_default(Router); }
    ";
    assert_eq!(
        router_problems("router.rs", &all_tokens(router)?).len(),
        2,
        "a router that answers `always` and installs itself for one thread must fail both checks"
    );

    let modules = r#"
        #[cfg(test)] mod tests { mod inner {} }
        #[cfg(test)] #[path = "x.rs"] pub(crate) mod helper;
        #[cfg(feature = "gcs")] pub mod gcs;
        pub mod storage;
    "#;
    assert_eq!(
        declared_modules(&all_tokens(modules)?),
        [
            ("tests".to_owned(), true),
            ("inner".to_owned(), false),
            ("helper".to_owned(), true),
            ("gcs".to_owned(), false),
            ("storage".to_owned(), false),
        ]
    );
    Ok(())
}

/// Makes the crawling library log, in the current runtime's context, the
/// warning about a file that ends partway through a line: an event from the
/// library whose context each test below chooses.
async fn log_from_the_library(dir: &Path) -> anyhow::Result<()> {
    static FILES: AtomicU64 = AtomicU64::new(0);
    let path = dir.join(format!(
        "partial-{}.jsonl",
        FILES.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, "{\"partial\":")?;
    let exporter = FeedExporter::append(JsonLinesFormat::new(), &path);
    let spider = LinkSpider::new(&["https://example.com/"])?;
    exporter.open(&spider).await?;
    exporter.close(&spider).await?;
    Ok(())
}

/// Whether `event` is the warning [`log_from_the_library`] makes.
fn the_warning(event: &logs::Logged) -> bool {
    event
        .message()
        .starts_with("the output being appended to does not end with a line break")
}

/// Whether `check` panics, which is how every check of a capture fails.
fn fails(check: impl FnOnce()) -> bool {
    catch_unwind(AssertUnwindSafe(check)).is_err()
}

/// Proves a capture records an event the library logs from a task the code
/// spawns on the test's runtime.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_records_what_a_spawned_task_logs() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let capture = logs::capture();
    let path = dir.path().to_owned();
    tokio::spawn(async move { log_from_the_library(&path).await }).await??;
    let _ = capture.expect("the warning, logged from a spawned task", the_warning);
    Ok(())
}

/// Proves a capture records an event the library logs on the test runtime's
/// blocking pool.
#[tokio::test]
async fn a_capture_records_what_the_blocking_pool_logs() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let capture = logs::capture();
    let path = dir.path().to_owned();
    tokio::task::spawn_blocking(move || {
        tokio::runtime::Handle::current().block_on(log_from_the_library(&path))
    })
    .await??;
    let _ = capture.expect("the warning, logged on the blocking pool", the_warning);
    Ok(())
}

/// Proves a capture records nothing another runtime logs, and still records
/// the same statement once the test's own runtime reaches it: the order that
/// hid the quarantine's log line from its test.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_records_nothing_from_another_runtime() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let capture = logs::capture();
    let path = dir.path().to_owned();
    // Another test's runtime, on another thread, reaches the statement first.
    std::thread::spawn(move || log_on_this_thread(&path))
        .join()
        .map_err(|_| anyhow::anyhow!("the other runtime's thread panicked"))??;
    ensure!(
        fails(|| {
            let _ = capture.expect("nothing yet", the_warning);
        }),
        "an event logged in another runtime reached this test's capture"
    );
    log_from_the_library(dir.path()).await?;
    let _ = capture.expect("the warning, logged in this test's runtime", the_warning);
    Ok(())
}

/// Makes the library log its warning on the current thread, in a runtime of
/// its own that this call builds and blocks on.
fn log_on_this_thread(dir: &Path) -> anyhow::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(log_from_the_library(dir))
}

/// Proves a capture started outside a runtime records what is logged on its
/// thread, a runtime it blocks on there included, and nothing from another
/// thread; and that only such a capture can vouch for itself with a probe.
#[test]
fn a_capture_outside_a_runtime_records_its_thread() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let capture = logs::capture();
    let path = dir.path().to_owned();
    std::thread::spawn(move || log_on_this_thread(&path))
        .join()
        .map_err(|_| anyhow::anyhow!("the other thread panicked"))??;
    ensure!(
        fails(|| {
            let _ = capture.expect("nothing yet", the_warning);
        }),
        "an event logged on another thread reached a capture started outside a runtime"
    );
    log_on_this_thread(dir.path())?;
    let _ = capture.expect("the warning, logged on this thread", the_warning);
    let _ = capture.probe();

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let in_runtime = runtime.block_on(async { logs::capture() });
    ensure!(
        fails(|| {
            let _ = in_runtime.probe();
        }),
        "a capture started in a runtime must not vouch for itself with a probe"
    );
    Ok(())
}

/// Proves a capture's checks cannot pass on nothing: an event the test logs
/// itself is not the library's, an empty text is refused, and a value the
/// library did log is found.
#[tokio::test]
async fn a_captures_checks_cannot_pass_on_nothing() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let capture = logs::capture();
    tracing::warn!(
        "the output being appended to does not end with a line break, said by the test itself"
    );
    ensure!(
        fails(|| {
            let _ = capture.expect("the warning, from the test", the_warning);
        }),
        "an event the test logged itself passed for the library's"
    );
    log_from_the_library(dir.path()).await?;
    let seen = capture.expect("the warning, from the library", the_warning);
    ensure!(
        fails(|| seen.never_contains("an empty text", "")),
        "an empty text must be refused, since every record holds it"
    );
    ensure!(
        fails(|| seen.never_contains("the exporter's name", "jsonlines")),
        "a value the library logged, the exporter's name, was not found"
    );
    seen.never_contains("a text nobody logged", "not-logged-by-anything");
    Ok(())
}
