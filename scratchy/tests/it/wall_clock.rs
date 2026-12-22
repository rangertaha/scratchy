//! No test's verdict depends on how fast the machine runs it.
//!
//! # Why this file exists
//!
//! The merge gate runs every test binary at once on a loaded machine with
//! little memory, and a test that measures time there fails on a working
//! crawler, or passes on a broken one. Each failure cost a whole gate run, and
//! they came one at a time: a pop timed against a pop from a queue sixteen
//! times shallower, which a full gate made look four times as slow; a crawl
//! cancelled 300 ms after it started, on the guess that its download was under
//! way by then; a crawl killed two seconds after a page was requested, on the
//! guess that the page was written by then, which could only make the test
//! pass without the kill it was about.
//!
//! So a test waits for what it needs, a signal, a request the server has
//! received, a line in a file, through the wait helpers: `until` asks a
//! condition again until it holds, and `within` bounds a future. Their only
//! clock is `DEADLINE`, a minute, which ends a test that would otherwise hang
//! and is never what a test asserts. Where the code under test keeps time with
//! tokio, a test may run on paused time (`start_paused`), where a timer fires
//! only once every task is waiting, so the order of events does not depend on
//! the machine.
//!
//! # What the scan reads
//!
//! Every file under each workspace member's `tests`, and from its `src` the
//! `#[cfg(test)]` items and test-only modules, but the directories
//! [`NOT_SCANNED`] names. In them it
//! fails on:
//!
//! * a call to `sleep` or `sleep_until`, the standard library's or tokio's;
//! * a query that sleeps: `SLEEP` and a duration in a string literal, which
//!   the embedded database waits out on the test's clock;
//! * a clock read as an interval: a call of `elapsed`, `duration_since`,
//!   `saturating_duration_since` or `checked_duration_since`, except
//!   `duration_since(UNIX_EPOCH)`, which makes a timestamp;
//! * a `timeout`, `timeout_at` or `recv_timeout` shorter than `DEADLINE`, or
//!   of a length the scan cannot read. It reads a literal `Duration`, a
//!   `const` of the same file holding one, and `DEADLINE`.
//!
//! None of them fails the scan in a test on paused time, after a
//! `time::pause()` in the same function, in a function only tests on paused
//! time call, or in the helpers themselves ([`HELPERS`]). Any other is
//! listed in [`ALLOWED`] with why no load can fail a working crawler on it: a
//! lower bound, which a slow machine only meets more surely, or a window that
//! a slow machine can only let a defect through. An entry that no longer
//! matches fails the scan too.
//!
//! # Paused time and work the runtime cannot see
//!
//! Paused time orders events among the runtime's own tasks and nothing else.
//! A paused runtime moves its clock whenever every task on it is waiting,
//! whatever for, so while a test waits for work done off the runtime, every
//! timer can fire. The scheduler's race tests ordered the embedded database's
//! `SLEEP` that way: in full runs the pop waited for a lock another test's
//! runtime held, the clock ran past the `SLEEP`, and the test failed on a
//! working scheduler (held on purpose for 50 ms, the clock ran 80 seconds).
//! So the scan also fails on a test on paused time, as above or through a call
//! to a function that pauses the clock, that reaches, in its own body or in a
//! function of the same file it calls however deeply:
//!
//! * the embedded database (`SqliteScheduler`), whose driver works on
//!   threads of its own and whose claims wait on the one writer every test
//!   over it shares;
//! * a thread or a runtime of its own (`thread::spawn`, `thread::Builder`,
//!   `block_on`, `new_current_thread`, `new_multi_thread`);
//! * a process (`Command`);
//! * a socket or a mock server (`TcpListener`, `TcpStream`, `UdpSocket`,
//!   `MockSite`), whose other end may be served from another runtime.
//!
//! It leaves alone `spawn_blocking`, and what runs through it (`tokio::fs`,
//! the library's `off_worker`): tokio does not move a paused clock while a
//! task of the runtime's blocking pool runs. It leaves alone a blocking call,
//! such as one of `std::fs`, which holds the runtime's only thread, so no task
//! is waiting while it runs. For the same reason it leaves alone a function
//! that holds the clock still, one that spawns onto the blocking pool before
//! it pauses the clock, and the tests that call it: that clock moves only when
//! a test moves it (`HeldClock` in the scheduler's tests). A test it fails on
//! is listed in [`ALLOWED`] with why its order does not depend on the clock
//! moving by itself.
//!
//! # What it cannot see
//!
//! A clock compared by hand (`Instant::now() < deadline` in a loop with no
//! sleep, or two instants subtracted); a timer made another way, such as
//! `interval`; a response a mock server holds for a set time; a crawl setting
//! in seconds the code under test obeys; and a standard library `Instant` in a
//! test on paused time, which pausing tokio's clock does not stop.
//!
//! Of work off the runtime: what the code under test does behind a call a test
//! makes into it, such as a crawl whose exporter talks to a server from a
//! thread of its own, or a lock inside the library that another test holds;
//! what a function of another file or crate does; and a function called
//! through a closure, a pointer or a macro. Calls are tied to the functions of
//! the same file by name alone, so every function of that name is followed.

use crate::source;

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::ensure;

use source::{
    NotScanned, Tok, Token, all_tokens, arguments, functions, is_at, render, test_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// How long the helpers wait before a test fails instead of hanging.
const DEADLINE: Duration = Duration::from_mins(1);

/// The files the helpers are in, one per kind of test crate, since a unit
/// test, an integration test, a test of the binary and a test of the service
/// cannot share a module.
/// Each declares a `DEADLINE` of its own, which must be [`DEADLINE`].
const HELPER_FILES: &[&str] = &[
    "scratchy/src/wait.rs",
    "scratchy/tests/it/wait/mod.rs",
];

/// The functions of each file in [`HELPER_FILES`] that wait on the clock,
/// because bounding a wait is what they are for.
const HELPERS: &[&str] = &["until", "within"];

/// A way of waiting on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// A call to `sleep` or `sleep_until`.
    Sleep,
    /// `SLEEP` and a duration in a query.
    QuerySleep,
    /// A clock read as an interval.
    Elapsed,
    /// A timeout shorter than [`DEADLINE`], or of a length the scan cannot
    /// read.
    Timeout,
    /// A test on paused time that reaches work its runtime cannot see.
    OffRuntime,
}

/// Every wait on the clock that no load can turn into a failure of a working
/// crawler: the file, the function, the rule, and why.
const ALLOWED: &[(&str, &str, Rule, &str)] = &[
    (
        "scratchy/tests/it/crawl.rs",
        "next",
        Rule::Sleep,
        "`SlowScheduler`, a store taking past the engine's limit on a call, built only by \
         `a_scheduler_slow_past_the_call_limit_for_some_calls_completes_its_crawl`, which runs \
         on paused time with a downloader off the network: the clock moves only when every task \
         waits, so no load decides which calls the engine gives up on",
    ),
    (
        "scratchy/tests/it/crawl.rs",
        "enqueue_many",
        Rule::Sleep,
        "`StoredThenSlow`, a store taking past the engine's limit on one call, built only by \
         `an_enqueue_given_up_on_is_offered_again_and_its_links_are_crawled`, which runs on \
         paused time with a downloader off the network: the clock moves only when every task \
         waits, so no load decides which calls the engine gives up on",
    ),
    (
        "scratchy/tests/it/crawl.rs",
        "close",
        Rule::Sleep,
        "`SlowClose`, an exporter whose close takes past the engine's limit on a call, built \
         only by `an_exporter_close_is_waited_for_as_long_as_its_close_limit`, which runs on \
         paused time with a downloader off the network: the clock moves only when every task \
         waits, so no load decides whether the close is given up on",
    ),
    (
        "scratchy/src/export/nats.rs",
        "a_server_behind_at_close_still_receives_every_item_written",
        Rule::Timeout,
        "a window for a defect to show in: an exporter that does not wait for the stalled server \
         closes inside it, and one that waits cannot close before the stall is lifted. A slow \
         machine can only let the defect close after the window, never fail an exporter that \
         waits",
    ),
    (
        "scratchy/tests/it/concurrent_settles.rs",
        "enqueue_many",
        Rule::Sleep,
        "`Stalling`, a store taking ten seconds a call, built only by \
         `waiting_for_another_pages_call_does_not_count_against_the_limit`, which runs on paused \
         time with a downloader off the network: the clock moves only when every task waits, so \
         no load decides what the engine gives up on",
    ),
    (
        "scratchy/tests/it/concurrent_settles.rs",
        "flush",
        Rule::Sleep,
        "`SlowFlush`, an exporter taking ten seconds a flush, built only by the same test on \
         paused time as `Stalling`",
    ),
    (
        "scratchy/tests/it/crawl.rs",
        "on_signal",
        Rule::Sleep,
        "two extensions slow on purpose: `SlowExtension`, so that a bus of one signal must lag, \
         and `Awkward` when slow, built only by a test on paused time. A slow machine only makes \
         either slower",
    ),
];

/// One wait on the clock the scan found.
#[derive(Debug)]
struct Finding {
    /// The function it is in, or `(no function)`.
    function: String,
    /// What kind of wait it is.
    rule: Rule,
    /// The line it is on.
    line: usize,
    /// What it is, for the failure message.
    what: String,
}

/// The function whose body holds the token at `at`, the innermost when
/// functions nest: its name, and where it starts and ends.
fn innermost<'a>(
    spans: &'a [(&'a str, usize, usize)],
    at: usize,
) -> Option<&'a (&'a str, usize, usize)> {
    spans
        .iter()
        .filter(|(_, start, end)| *start <= at && at < *end)
        .max_by_key(|(_, start, _)| *start)
}

/// Whether tokio's clock is paused by hand, `time::pause()`, between `start`
/// and `at`: a test that must set up on the running clock pauses it after.
fn paused_by_hand(tokens: &[Token], start: usize, at: usize) -> bool {
    (start..at).any(|index| {
        tokens[index].is("pause")
            && is_at(tokens, index + 1, "(")
            && index > 0
            && tokens[index - 1].is(":")
    })
}

/// Whether the attributes of the function whose `fn` is at `at` put it on
/// paused time: `start_paused = true`.
fn attributed_paused(tokens: &[Token], at: usize) -> bool {
    let mut index = at;
    while index > 0 {
        index -= 1;
        let token = &tokens[index];
        if token.is(";") || token.is("{") || token.is("}") {
            return false;
        }
        if token.is("start_paused")
            && is_at(tokens, index + 1, "=")
            && is_at(tokens, index + 2, "true")
        {
            return true;
        }
    }
    false
}

/// The functions in `tokens` that run only on paused time: each test on
/// paused time, and each function called only from those, to the end.
fn paused<'a>(tokens: &[Token], spans: &'a [(&'a str, usize, usize)]) -> BTreeSet<&'a str> {
    let mut paused: BTreeSet<&str> = spans
        .iter()
        .filter(|(_, start, _)| attributed_paused(tokens, *start))
        .map(|(name, _, _)| *name)
        .collect();
    loop {
        let mut grew = false;
        for (name, _, _) in spans {
            if paused.contains(name) {
                continue;
            }
            let mut calls = (1..tokens.len())
                .filter(|&at| {
                    tokens[at].is(name) && is_at(tokens, at + 1, "(") && !tokens[at - 1].is("fn")
                })
                .peekable();
            if calls.peek().is_some()
                && calls.all(|at| {
                    innermost(spans, at).is_some_and(|(caller, _, _)| paused.contains(caller))
                })
            {
                paused.insert(name);
                grew = true;
            }
        }
        if !grew {
            return paused;
        }
    }
}

/// Each word that names work a runtime cannot see, and what that work is.
/// `thread::spawn` and `thread::Builder` are recognised in [`off_runtime_at`].
const OFF_RUNTIME: &[(&str, &str)] = &[
    ("SqliteScheduler", "the embedded database"),
    ("block_on", "a runtime of its own"),
    ("new_current_thread", "a runtime of its own"),
    ("new_multi_thread", "a runtime of its own"),
    ("Command", "a process"),
    ("TcpListener", "a socket"),
    ("TcpStream", "a socket"),
    ("UdpSocket", "a socket"),
    ("MockSite", "a mock server"),
];

/// The work off the runtime the token at `at` names, if any: how it is
/// written, and what it is.
fn off_runtime_at(tokens: &[Token], at: usize) -> Option<(String, &'static str)> {
    let word = tokens[at].word()?;
    if word == "thread" && is_at(tokens, at + 1, ":") && is_at(tokens, at + 2, ":") {
        return tokens
            .get(at + 3)
            .and_then(Token::word)
            .filter(|next| *next == "spawn" || *next == "Builder")
            .map(|next| (format!("thread::{next}"), "a thread of its own"));
    }
    OFF_RUNTIME
        .iter()
        .find(|(name, _)| *name == word)
        .map(|(name, what)| ((*name).to_owned(), *what))
}

/// The functions of `spans` that the function spanning `start..end` calls:
/// every word before a `(` that names one. A method and an associated
/// function count, since the scan cannot tell which type a call is on.
fn callees<'a>(
    tokens: &[Token],
    spans: &'a [(&'a str, usize, usize)],
    (start, end): (usize, usize),
) -> BTreeSet<&'a str> {
    (start + 2..end)
        .filter(|&at| is_at(tokens, at + 1, "(") && !tokens[at - 1].is("fn"))
        .filter_map(|at| tokens[at].word())
        .filter_map(|word| {
            spans
                .iter()
                .find(|(name, _, _)| *name == word)
                .map(|(name, _, _)| *name)
        })
        .collect()
}

/// Whether the function spanning `start..end` holds tokio's clock still
/// rather than letting it run paused: it spawns onto the runtime's blocking
/// pool before it pauses the clock, and tokio does not move a paused clock by
/// itself while such a task runs. The scan trusts the task to run for as long
/// as the clock must stay still.
fn holds_the_clock(tokens: &[Token], start: usize, end: usize) -> bool {
    let Some(pause) = (start..end).find(|&index| paused_by_hand(tokens, start, index + 1)) else {
        return false;
    };
    (start..pause).any(|index| tokens[index].is("spawn_blocking") && is_at(tokens, index + 1, "("))
}

/// The functions in `tokens` on paused time: those [`paused`] finds, each
/// that pauses tokio's clock by hand without holding it still, and each that
/// calls one that does, to the end.
fn on_paused_time<'a>(tokens: &[Token], spans: &'a [(&'a str, usize, usize)]) -> BTreeSet<&'a str> {
    let mut pausing: BTreeSet<&str> = spans
        .iter()
        .filter(|(_, start, end)| {
            paused_by_hand(tokens, *start, *end) && !holds_the_clock(tokens, *start, *end)
        })
        .map(|(name, _, _)| *name)
        .collect();
    loop {
        let mut grew = false;
        for (name, start, end) in spans {
            let calls_a_pause = callees(tokens, spans, (*start, *end))
                .iter()
                .any(|callee| pausing.contains(callee));
            if calls_a_pause && pausing.insert(name) {
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    pausing.extend(paused(tokens, spans));
    pausing
}

/// Every test on paused time in `tokens` that reaches work its runtime cannot
/// see: for each function on paused time that no other one calls, the first
/// word naming such work in its body or in a function of the file it calls,
/// however deeply.
fn off_runtime(tokens: &[Token]) -> Vec<Finding> {
    let spans = functions(tokens);
    let paused = on_paused_time(tokens, &spans);
    let calls: Vec<BTreeSet<&str>> = spans
        .iter()
        .map(|(_, start, end)| callees(tokens, &spans, (*start, *end)))
        .collect();
    let mut found = Vec::new();
    for (index, (name, _, _)) in spans.iter().enumerate() {
        let called_on_paused_time = spans.iter().enumerate().any(|(caller, (by, _, _))| {
            caller != index && paused.contains(by) && calls[caller].contains(name)
        });
        if !paused.contains(name) || called_on_paused_time {
            continue;
        }
        let mut reached = BTreeSet::from([index]);
        let mut queue = std::collections::VecDeque::from([index]);
        while let Some(at) = queue.pop_front() {
            let (function, start, end) = spans[at];
            let work = (start..end).find_map(|token| {
                off_runtime_at(tokens, token).map(|(word, what)| (word, what, tokens[token].line))
            });
            if let Some((word, what, line)) = work {
                found.push(Finding {
                    function: (*name).to_owned(),
                    rule: Rule::OffRuntime,
                    line,
                    what: format!("`{word}`, {what}, reached in `{function}` on paused time"),
                });
                break;
            }
            for callee in &calls[at] {
                for (next, _) in spans
                    .iter()
                    .enumerate()
                    .filter(|(_, (n, _, _))| n == callee)
                {
                    if reached.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
        }
    }
    found
}

/// Proves the scan finds a test on paused time that reaches work its runtime
/// cannot see, in its body or through a helper, on paused time from its start,
/// after a pause by hand or through a function that pauses; and leaves alone
/// one whose work runs on the blocking pool or blocks the runtime, and one on
/// the running clock.
#[test]
fn the_scan_finds_a_test_on_paused_time_that_reaches_work_off_its_runtime() -> anyhow::Result<()> {
    let fixture = r#"
        #[tokio::test(start_paused = true)]
        async fn opens_a_store() { let scheduler = SqliteScheduler::memory().await; }
        #[tokio::test(start_paused = true)]
        async fn through_a_helper() { let [memory, disk] = engines().await; }
        async fn engines() -> [Store; 2] { [open_memory().await, open_disk().await] }
        async fn open_memory() -> Store { SqliteScheduler::memory().await }
        async fn open_disk() -> Store { Store::default() }
        #[tokio::test]
        async fn pauses_after_opening() { let scheduler = SqliteScheduler::memory().await; tokio::time::pause(); }
        #[tokio::test]
        async fn calls_a_pause() { stop_the_clock(); let server = MockSite::start().await; }
        fn stop_the_clock() { tokio::time::pause(); }
        #[tokio::test(start_paused = true)]
        async fn starts_a_thread() { std::thread::spawn(|| work()); }
        #[tokio::test(start_paused = true)]
        async fn blocks_or_uses_the_pool() { tokio::task::spawn_blocking(|| std::fs::read("page")).await; std::fs::write("page", "x"); tokio::fs::read("page").await; }
        #[tokio::test]
        async fn on_the_running_clock() { let scheduler = SqliteScheduler::memory().await; std::thread::spawn(|| work()); }
        #[tokio::test]
        async fn on_a_held_clock() { let clock = hold(); let scheduler = SqliteScheduler::memory().await; }
        fn hold() { handle.spawn_blocking(move || released.recv()); tokio::time::pause(); }
    "#;
    let found: Vec<(String, Rule)> = off_runtime(&all_tokens(fixture)?)
        .into_iter()
        .map(|finding| (finding.function, finding.rule))
        .collect();
    let expected: Vec<(String, Rule)> = [
        "opens_a_store",
        "through_a_helper",
        "pauses_after_opening",
        "calls_a_pause",
        "starts_a_thread",
    ]
    .into_iter()
    .map(|function| (function.to_owned(), Rule::OffRuntime))
    .collect();
    assert_eq!(found, expected);
    Ok(())
}

/// The value of `const name` in `tokens`, when it is a duration the scan can
/// read.
fn constant(tokens: &[Token], name: &str, depth: usize) -> Option<Duration> {
    let at = (0..tokens.len()).find(|&at| {
        tokens[at].is("const") && is_at(tokens, at + 1, name) && is_at(tokens, at + 2, ":")
    })?;
    let equals = (at..tokens.len()).find(|&index| tokens[index].is("="))?;
    let end = (equals..tokens.len()).find(|&index| tokens[index].is(";"))?;
    duration(tokens, &tokens[equals + 1..end], depth + 1)
}

/// The length of `expression`, when the scan can read it: a `Duration` built
/// from a literal, `Duration::ZERO` or `MAX`, a `const` of the file, or the
/// helpers' `DEADLINE`.
fn duration(tokens: &[Token], expression: &[Token], depth: usize) -> Option<Duration> {
    if depth > 4 {
        return None;
    }
    let is_path = |part: &[Token]| {
        part.iter()
            .all(|token| token.word().is_some() || token.is(":"))
    };
    if let [path @ .., ty, first, second, unit, open, number, close] = expression
        && is_path(path)
        && ty.is("Duration")
        && first.is(":")
        && second.is(":")
        && open.is("(")
        && close.is(")")
    {
        let count: u64 = number.word()?.replace('_', "").parse().ok()?;
        return match unit.word()? {
            "from_nanos" => Some(Duration::from_nanos(count)),
            "from_micros" => Some(Duration::from_micros(count)),
            "from_millis" => Some(Duration::from_millis(count)),
            "from_secs" => Some(Duration::from_secs(count)),
            "from_mins" => Some(Duration::from_secs(count.checked_mul(60)?)),
            "from_hours" => Some(Duration::from_secs(count.checked_mul(3600)?)),
            _ => None,
        };
    }
    if let [path @ .., ty, first, second, name] = expression
        && is_path(path)
        && ty.is("Duration")
        && first.is(":")
        && second.is(":")
    {
        return match name.word()? {
            "ZERO" => Some(Duration::ZERO),
            "MAX" => Some(Duration::MAX),
            _ => None,
        };
    }
    if is_path(expression)
        && let Some(name) = expression.last().and_then(Token::word)
    {
        return constant(tokens, name, depth).or((name == "DEADLINE").then_some(DEADLINE));
    }
    None
}

/// Whether `text` holds a query statement that sleeps: `SLEEP` and then a
/// duration or a parameter.
fn sleeps_in_query(text: &str) -> bool {
    text.match_indices("SLEEP ").any(|(at, _)| {
        text[at + "SLEEP ".len()..]
            .trim_start()
            .starts_with(|c: char| c.is_ascii_digit() || c == '$')
    })
}

/// What rule, if any, the token at `at` breaks, and how to name it.
fn judge(tokens: &[Token], at: usize) -> Option<(Rule, String)> {
    let token = &tokens[at];
    if let Tok::Str(text) = &token.tok {
        return sleeps_in_query(text).then(|| (Rule::QuerySleep, "a query that sleeps".to_owned()));
    }
    let word = token.word()?;
    let before = at.checked_sub(1).map(|index| &tokens[index]);
    if !is_at(tokens, at + 1, "(") || before.is_some_and(|token| token.is("fn")) {
        return None;
    }
    let method = before.is_some_and(|token| token.is("."));
    let length = |name: &str| {
        let arguments = arguments(tokens, at + 1);
        let first = arguments.first().copied().unwrap_or_default();
        match duration(tokens, first, 0) {
            Some(length) if length >= DEADLINE => None,
            Some(length) => Some((
                Rule::Timeout,
                format!("`{name}` of {length:?}, shorter than DEADLINE"),
            )),
            None => Some((
                Rule::Timeout,
                format!(
                    "`{name}` of `{}`, a length the scan cannot read",
                    render(first)
                ),
            )),
        }
    };
    match word {
        "sleep" | "sleep_until" => Some((Rule::Sleep, format!("`{word}`"))),
        "elapsed" | "duration_since" | "saturating_duration_since" | "checked_duration_since"
            if method =>
        {
            let epoch = arguments(tokens, at + 1)
                .first()
                .and_then(|argument| argument.last())
                .is_some_and(|last| last.is("UNIX_EPOCH"));
            (!epoch).then(|| (Rule::Elapsed, format!("`{word}`")))
        }
        "timeout" if !method => length(word),
        "recv_timeout" if method => length(word),
        "timeout_at" => Some((
            Rule::Timeout,
            "`timeout_at`, which ends at an instant".to_owned(),
        )),
        _ => None,
    }
}

/// Every wait on the clock in `tokens` outside a function on paused time, in
/// the order they appear.
fn findings(tokens: &[Token]) -> Vec<Finding> {
    let spans = functions(tokens);
    let paused = paused(tokens, &spans);
    let mut found = Vec::new();
    for at in 0..tokens.len() {
        let Some((rule, what)) = judge(tokens, at) else {
            continue;
        };
        let span = innermost(&spans, at);
        let function = span.map_or("(no function)", |(name, _, _)| *name);
        if paused.contains(function)
            || span.is_some_and(|(_, start, _)| paused_by_hand(tokens, *start, at))
        {
            continue;
        }
        found.push(Finding {
            function: function.to_owned(),
            rule,
            line: tokens[at].line,
            what,
        });
    }
    found
}

/// Proves no test waits on the clock outside paused time, the helpers and
/// [`ALLOWED`], that every entry of `ALLOWED` still matches a wait, and that
/// every helper file declares the one deadline.
#[test]
fn no_test_waits_on_the_clock() -> anyhow::Result<()> {
    let sources = test_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut allowed_used = BTreeSet::new();
    let mut paused_tests = 0;
    for source in &sources {
        let path = source.path.as_str();
        let spans = functions(&source.tokens);
        paused_tests += paused(&source.tokens, &spans).len();
        let helper_file = HELPER_FILES.contains(&path);
        if helper_file {
            let deadline = constant(&source.tokens, "DEADLINE", 0);
            if deadline != Some(DEADLINE) {
                problems.push(format!(
                    "{path} must declare `const DEADLINE: Duration = Duration::from_mins(1);`, the \
                     one deadline every wait in a test has; it declares {deadline:?}"
                ));
            }
            for helper in HELPERS {
                if !spans.iter().any(|(name, _, _)| name == helper) {
                    problems.push(format!(
                        "{path} has no `fn {helper}` any more; update HELPERS"
                    ));
                }
            }
        }
        for finding in findings(&source.tokens)
            .into_iter()
            .chain(off_runtime(&source.tokens))
        {
            if helper_file && HELPERS.contains(&finding.function.as_str()) {
                continue;
            }
            let entry = ALLOWED.iter().position(|(file, function, rule, _)| {
                *file == path && *function == finding.function && *rule == finding.rule
            });
            if let Some(entry) = entry {
                allowed_used.insert(entry);
                continue;
            }
            let advice = if finding.rule == Rule::OffRuntime {
                "A paused runtime moves its clock whenever its tasks all wait, on that work too, so \
                 no timer orders anything here. Order the events the test is about without the \
                 clock, or list it in ALLOWED with why its order does not depend on the clock \
                 moving by itself"
            } else {
                "Wait for what the test needs with `until` or `within`, run the test on paused \
                 time if the code under test keeps time with tokio and does no work off its \
                 runtime, or list it in ALLOWED with why no load can fail a working crawler on it"
            };
            problems.push(format!(
                "{path}:{}: {} in `{}` ({:?}). {advice}",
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
    ensure!(
        sources.len() > 50 && paused_tests > 0,
        "the scan read {} files and found {paused_tests} functions on paused time, so it is not \
         reading the tests right",
        sources.len()
    );
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each way a test waits on the clock, and leaves alone
/// what does not: a timestamp, a builder's `timeout`, a long enough timeout, a
/// test on paused time and a function only such tests call.
#[test]
fn the_scan_finds_each_way_a_test_waits_on_the_clock() -> anyhow::Result<()> {
    // The query is spelled apart so this file's own literal does not sleep.
    let fixture = r#"
        const PATIENCE: Duration = Duration::from_secs(30);
        const LONG: Duration = std::time::Duration::from_mins(2);
        async fn sleeps() { tokio::time::sleep(Duration::from_millis(300)).await; }
        fn blocks() { std::thread::sleep(std::time::Duration::from_millis(500)); }
        fn times() { let started = Instant::now(); assert!(started.elapsed() < Duration::from_secs(1)); }
        fn stamps() -> u128 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()) }
        async fn short() { tokio::time::timeout(PATIENCE, work()).await; }
        async fn long() { tokio::time::timeout(LONG, work()).await; timeout(DEADLINE, work()).await; wait::within("work", work()).await; }
        async fn unread(limit: Duration) { tokio::time::timeout(limit, work()).await; }
        fn receives(rx: Receiver<()>) { rx.recv_timeout(Duration::from_secs(5)); }
        async fn queries(db: &Db) { db.query("BEGIN; NAP 300ms; COMMIT;").await; db.query("SELECT sleep FROM t").await; }
        fn configures(builder: Builder) { builder.timeout(Duration::from_secs(1)); }
        #[tokio::test(start_paused = true)]
        async fn on_paused_time() { tokio::time::sleep(Duration::from_secs(5)).await; helps().await; }
        async fn helps() { let at = Instant::now(); tokio::time::sleep(Duration::from_secs(1)).await; at.elapsed(); }
        #[tokio::test]
        async fn not_paused() { shared().await; }
        #[tokio::test(flavor = "current_thread", start_paused = true)]
        async fn paused_too() { shared().await; }
        async fn shared() { tokio::time::sleep(Duration::from_secs(1)).await; }
        async fn pauses_itself() { tokio::time::sleep(Duration::from_secs(1)).await; tokio::time::pause(); db.query("NAP 3s;").await; tokio::time::sleep(Duration::from_secs(5)).await; }
    "#
    .replace("NAP", "SLEEP");
    let found: Vec<(String, Rule)> = findings(&all_tokens(&fixture)?)
        .into_iter()
        .map(|finding| (finding.function, finding.rule))
        .collect();
    let expected: Vec<(String, Rule)> = [
        ("sleeps", Rule::Sleep),
        ("blocks", Rule::Sleep),
        ("times", Rule::Elapsed),
        ("short", Rule::Timeout),
        ("unread", Rule::Timeout),
        ("receives", Rule::Timeout),
        ("queries", Rule::QuerySleep),
        ("shared", Rule::Sleep),
        ("pauses_itself", Rule::Sleep),
    ]
    .into_iter()
    .map(|(function, rule)| (function.to_owned(), rule))
    .collect();
    assert_eq!(found, expected);
    Ok(())
}
