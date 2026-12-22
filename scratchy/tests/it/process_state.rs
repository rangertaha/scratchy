//! No scheduler or duplicate filter keeps state of its own process.
//!
//! # Why this file exists
//!
//! Schedulers and duplicate filters run as one unit across instances: many
//! crawlers, in one process or many, share one queue and one set of
//! fingerprints. State a process keeps for itself is state the others never
//! see. The `SurrealDB` queue once kept three such statics: `HELD`, the claims this
//! process's schedulers held, which decided what an open released, so a
//! second process sharing the queue released claims the first was still
//! downloading and was handed its pages; and `CLAIMS` and `ENQUEUES`,
//! process-wide locks taken around every claim and enqueue of every store.
//! The holders and their leases are rows of the database now, and a lock the
//! storage engine still needs belongs to the store that needs it.
//!
//! # What the scan reads
//!
//! Every file compiled outside `cargo test` in every workspace member's `src`
//! but the directories [`NOT_SCANNED`] names, and of those the ones that are a
//! scheduler or a duplicate filter by their path ([`in_scope`]). In them it
//! fails on:
//!
//! * a `static` whose type or initialiser holds state that can change: a
//!   lock, a cell, an atomic, a channel end, a collection, or a lazily built
//!   value holding one of those ([`MUTABLE`]), and every `static mut`;
//! * a `thread_local!` or `task_local!`, whose values each thread or task
//!   keeps to itself.
//!
//! A `const` holds no state and is never looked at, and neither is a `static`
//! of a plain value (`&str`, a compiled `Regex`). An exception is listed in
//! [`ALLOWED`] with why it is not state the instances must share, and an entry
//! that no longer matches fails the scan.

use crate::source;

use anyhow::{Result, ensure};
use source::{NotScanned, Token, is_at, tokens, workspace_sources};

/// The directories this scan does not read, with why. None: every member's
/// `src` is read, and only its schedulers and duplicate filters are judged.
const NOT_SCANNED: &[NotScanned] = &[];

/// The `static`s a scheduler or duplicate filter may keep, as (path from the
/// workspace root, name, why it is no state the instances must share).
const ALLOWED: &[(&str, &str, &str)] = &[];

/// Type and function names that hold state that can change. A word starting
/// with `Atomic` is one too.
const MUTABLE: &[&str] = &[
    "Mutex",
    "RwLock",
    "Cell",
    "RefCell",
    "OnceCell",
    "UnsafeCell",
    "Semaphore",
    "Notify",
    "Condvar",
    "Barrier",
    "HashMap",
    "BTreeMap",
    "HashSet",
    "BTreeSet",
    "Vec",
    "VecDeque",
    "DashMap",
    "DashSet",
    "Sender",
    "Receiver",
];

/// Whether the file at `path`, from the workspace root, is a scheduler or a
/// duplicate filter: under a directory named `scheduler`, a file named
/// `scheduler.rs`, or a file whose name speaks of duplicates.
fn in_scope(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let Some(file) = parts.pop() else {
        return false;
    };
    let stem = file.trim_end_matches(".rs");
    parts.contains(&"scheduler")
        || stem == "scheduler"
        || stem.contains("dupe")
        || stem.contains("dedup")
}

/// One piece of process state found: the line, the name, and what it is.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    line: usize,
    name: String,
    what: &'static str,
}

/// Whether `word` names state that can change.
fn is_mutable(word: &str) -> bool {
    MUTABLE.contains(&word) || word.starts_with("Atomic")
}

/// Every piece of process state in `tokens`, a file's tokens outside its
/// tests.
///
/// A `static` item is `static`, `mut` or not, a name and a colon; a lifetime
/// (`&'static str`, `T: 'static`) reads as the word `static` followed by
/// anything else, because the lexer drops its quote.
fn process_state(tokens: &[Token]) -> Vec<Found> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if (token.is("thread_local") || token.is("task_local")) && is_at(tokens, at + 1, "!") {
            found.push(Found {
                line: token.line,
                name: token.word().unwrap_or_default().to_owned(),
                what: "a thread's or task's own value",
            });
            continue;
        }
        if !token.is("static") {
            continue;
        }
        let mutable_binding = is_at(tokens, at + 1, "mut");
        let name_at = at + 1 + usize::from(mutable_binding);
        let Some(name) = tokens.get(name_at).and_then(Token::word) else {
            continue;
        };
        if !is_at(tokens, name_at + 1, ":") {
            continue;
        }
        let end = tokens[name_at..]
            .iter()
            .position(|token| token.is(";"))
            .map_or(tokens.len(), |offset| name_at + offset);
        let holds_state = tokens[name_at + 2..end]
            .iter()
            .filter_map(Token::word)
            .any(is_mutable);
        if mutable_binding || holds_state {
            found.push(Found {
                line: token.line,
                name: name.to_owned(),
                what: if mutable_binding {
                    "a `static mut`"
                } else {
                    "a `static` holding state that can change"
                },
            });
        }
    }
    found
}

/// Proves no scheduler or duplicate filter in the workspace keeps state of
/// its process, but for the [`ALLOWED`] entries, each of which still matches.
#[test]
fn no_scheduler_or_duplicate_filter_keeps_state_of_its_process() -> Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut scanned = 0;
    for source in sources.iter().filter(|source| in_scope(&source.path)) {
        scanned += 1;
        for found in process_state(&source.tokens) {
            if let Some(entry) = ALLOWED
                .iter()
                .position(|(path, name, _)| *path == source.path && *name == found.name)
            {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{}: `{}` is {}, which only this process sees; a scheduler or duplicate \
                 filter shared by several instances keeps what they must agree on in its store, \
                 or list it in ALLOWED with why the instances need not share it",
                source.path, found.line, found.name, found.what
            ));
        }
    }
    for ((path, name, _), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists `{name}` in {path}, which the scan no longer finds; remove the entry"
            ));
        }
    }
    ensure!(
        scanned > 0,
        "no file of the workspace is a scheduler or a duplicate filter by its path, so this \
         scan reads nothing; did the layout change?"
    );
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each shape of process state, and passes constants,
/// plain statics and lifetimes.
#[test]
fn the_scan_finds_process_state_and_nothing_else() -> Result<()> {
    let fixture = r"
        const LIMIT: usize = 3;
        static NAME: &str = 'x';
        static PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new('x'));
        fn text() -> &'static str { NAME }
        fn spawn<T: Send + 'static>(value: T) {}
        struct Held { tokens: &'static [&'static str] }
        static CLAIMS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        static HELD: std::sync::Mutex<Held> = std::sync::Mutex::new(Held::new());
        fn token() -> u64 {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            COUNTER.fetch_add(1, Ordering::Relaxed)
        }
        static mut RUNS: u64 = 0;
        static SEEN: OnceLock<DashMap<String, u64>> = OnceLock::new();
        static CACHE: LazyLock<Vec<String>> = LazyLock::new(Vec::new);
        thread_local! { static LAST: Cell<u8> = const { Cell::new(0) }; }
    ";
    let names: Vec<String> = process_state(&tokens(fixture)?)
        .into_iter()
        .map(|found| found.name)
        .collect();
    assert_eq!(
        names,
        [
            "CLAIMS",
            "HELD",
            "COUNTER",
            "RUNS",
            "SEEN",
            "CACHE",
            "thread_local",
            "LAST"
        ],
        "the scan must find every static holding state and no other"
    );
    for path in [
        "scratchy/src/scheduler/sqlite/mod.rs",
        "scratchy/src/scheduler/dupefilter.rs",
    ] {
        assert!(
            in_scope(path),
            "{path} is a scheduler or a duplicate filter"
        );
    }
    for path in [
        "scratchy/src/engine.rs",
        "scratchy/src/markup.rs",
    ] {
        assert!(!in_scope(path), "{path} is neither");
    }
    Ok(())
}
