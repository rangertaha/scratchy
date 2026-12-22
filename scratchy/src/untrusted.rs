//! Work on an untrusted response body, done off the async worker and within
//! a byte cap.
//!
//! # Why this module exists
//!
//! A body is whatever the server chose to send, up to `download_max_bytes`,
//! a gibibyte by default. Parsing one is pure computation with no `await` in
//! it, so parsing it inline holds a tokio worker for as long as the parser
//! takes, and every other request on that worker waits. The crate learnt that
//! one parser at a time:
//!
//! * The meta-refresh middleware parsed every page inline. A 60 KB page of
//!   nested `<div>` held a worker for seven seconds. `markup.rs` fixed that
//!   for HTML, with a depth guard and `spawn_blocking`, but only for HTML.
//! * The `robots.txt` middleware parsed each file inline, with nothing but
//!   `download_max_bytes` to limit it. A 20 MB file of wildcard rules held a
//!   worker for 14.6 seconds in a release build, and every request to that
//!   origin then spent milliseconds of the worker's time checking its URL
//!   against them.
//! * The HTML depth guard itself ran inline, before its `spawn_blocking`: a
//!   1 MB page built to make that scan slow held the worker for 58 ms, where
//!   an ordinary one costs 3 ms.
//!
//! Each was found separately because each parser made its own decision about
//! where to run. The decision lives here now. [`parse`] cuts a body to a cap
//! and runs the work on tokio's blocking pool, which exists for exactly this;
//! [`off_worker`] does the second half for work that has no body, such as
//! checking a URL against parsed rules. **A new place that parses a body calls
//! [`parse`]**, inside whatever guard of its own it needs: `markup.rs` runs
//! its guarded parse, which stops a document too deep or too costly, inside
//! the call. `tests/it/markup_sites.rs` reads the source and fails on a known
//! parser, the guarded parse included, called anywhere but inside a call to
//! `untrusted::parse`, apart from the public primitives it lists, which a
//! spider author calls by hand.
//!
//! # A panic is an error the caller must answer
//!
//! Work that panicked gives [`Panicked`], in a `Result`, not a `None`. An
//! `Option` let a caller fold the panic into a default without saying so,
//! and the `robots.txt` middleware did: `unwrap_or(true)` on its URL check
//! meant a rule set whose check panicked allowed every URL, and a file whose
//! parse panicked allowed the whole origin. A `Result` makes each caller
//! name what a panic means for its work, with `#[must_use]` behind it.

use bytes::Bytes;

/// Work given to the blocking pool that never produced its answer: it
/// panicked, or the runtime shut down before it ran.
///
/// It carries nothing: the panic's message went to the log with the panic,
/// and the caller knows what the work was for, which is what it logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Panicked;

/// A body as the work is given it: cut to the cap, and whether it was cut.
pub(crate) struct Capped<'a> {
    /// The body, or as much of it as the cap allows.
    pub(crate) bytes: &'a [u8],
    /// Whether the body was longer than the cap, so `bytes` ends where the
    /// cap did, perhaps inside a line or a tag. Work that reads the body in
    /// lines or tags decides what to do with the last, partial one.
    pub(crate) truncated: bool,
}

/// The cap for work whose cost something else bounds in proportion to the
/// body, such as the HTML guard's budgets: the whole body is given.
pub(crate) const UNCAPPED: usize = usize::MAX;

/// Runs `work` on at most `cap` bytes of `body`, on the blocking pool.
///
/// [`Panicked`] when the work panicked, or the runtime shut down before it
/// ran; the caller decides what that means for its body and says so in its
/// log.
pub(crate) async fn parse<T, F>(body: &Bytes, cap: usize, work: F) -> Result<T, Panicked>
where
    T: Send + 'static,
    F: FnOnce(Capped<'_>) -> T + Send + 'static,
{
    // A `Bytes` clone shares the buffer: the blocking pool needs an owned
    // handle that outlives this borrow, not a copy of the body.
    let body = body.clone();
    off_worker(move || {
        let truncated = body.len() > cap;
        let bytes = &body[..body.len().min(cap)];
        work(Capped { bytes, truncated })
    })
    .await
}

/// Runs `work` on the blocking pool and waits for it without holding an
/// async worker.
///
/// [`Panicked`] when the work panicked, or the runtime shut down before it
/// ran.
pub(crate) async fn off_worker<T, F>(work: F) -> Result<T, Panicked>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Panicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves the work runs on another thread than the async worker that
    /// asked for it. The test runtime has a single worker thread, the one
    /// running the test, so another thread is the blocking pool.
    #[tokio::test]
    async fn the_work_runs_off_the_async_worker() {
        let worker = std::thread::current().id();
        let body = Bytes::from_static(b"body");
        let parsed = parse(&body, UNCAPPED, |_| std::thread::current().id()).await;
        let checked = off_worker(|| std::thread::current().id()).await;
        assert!(parsed.is_ok_and(|thread| thread != worker));
        assert!(checked.is_ok_and(|thread| thread != worker));
    }

    /// Proves a body is cut to the cap and says it was, and is given whole
    /// otherwise.
    #[tokio::test]
    async fn a_body_past_the_cap_is_cut_and_says_so() {
        let body = Bytes::from_static(b"0123456789");
        let seen = |cap| {
            parse(&body, cap, |capped| {
                (capped.bytes.to_vec(), capped.truncated)
            })
        };
        assert_eq!(seen(4).await, Ok((b"0123".to_vec(), true)));
        assert_eq!(seen(10).await, Ok((b"0123456789".to_vec(), false)));
        assert_eq!(seen(UNCAPPED).await, Ok((b"0123456789".to_vec(), false)));
    }

    /// Proves work that panics is reported as [`Panicked`] and takes nothing
    /// else down with it.
    #[tokio::test]
    async fn work_that_panics_is_an_error() {
        let panicked: Result<(), Panicked> = off_worker(|| panic!("a parser bug")).await;
        assert_eq!(panicked, Err(Panicked));
        assert_eq!(off_worker(|| 1).await, Ok(1));
    }
}
