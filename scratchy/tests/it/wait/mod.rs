//! Waiting in a test for something to happen, rather than for time to pass.
//!
//! # Why this module exists
//!
//! The merge gate runs every test binary at once on a loaded machine with
//! little memory. A test that sleeps and then acts guesses how long the thing
//! it needs takes to happen, and there the guess is wrong: a crawl cancelled
//! 300 ms after it started had not always begun its download. A test that
//! bounds how long something took fails a working crawler that was merely
//! descheduled. Each such failure cost a whole gate run.
//!
//! So a test waits for the thing itself: a signal, a request the server has
//! received, a statistic, a line in a file. [`until`] asks a condition again
//! until it holds, and [`within`] bounds one future. Their only clock is
//! [`DEADLINE`], which ends a test that would otherwise hang and is never what
//! a test asserts, so a slow machine makes a test slower and nothing else.
//!
//! `crawl/src/wait.rs` holds the same two functions for unit tests,
//! `cli/tests/it/support` for the tests of the binary, and
//! `service/tests/it/support/wait.rs` for the tests of the service; a unit
//! test, an integration test, a test of the binary and a test of the service
//! cannot share a module. `tests/it/wall_clock.rs` fails on a test that waits
//! on the clock another way, and on a `DEADLINE` that differs between the
//! four.

use std::time::Duration;

/// How long any wait in a test lasts before the test fails instead of
/// hanging.
///
/// Generous on purpose: a test waits for it only when what it waits for never
/// happens, so its length costs a passing test nothing.
pub(crate) const DEADLINE: Duration = Duration::from_mins(1);

/// How long [`until`] waits between two looks at its condition.
const POLL: Duration = Duration::from_millis(10);

/// Asks `condition` until it answers `Some`, and returns that answer.
///
/// `what` names what is awaited, for the error: "the server to receive
/// `/slow`". A condition that never holds, or one call of it that never
/// returns, fails after [`DEADLINE`] with that name.
///
/// # Errors
///
/// A `TimedOut` error naming `what` once [`DEADLINE`] has passed.
pub(crate) async fn until<T>(
    what: &str,
    mut condition: impl AsyncFnMut() -> Option<T>,
) -> std::io::Result<T> {
    within(what, async {
        loop {
            if let Some(answer) = condition().await {
                return answer;
            }
            tokio::time::sleep(POLL).await;
        }
    })
    .await
}

/// Waits for `future`, for at most [`DEADLINE`].
///
/// # Errors
///
/// A `TimedOut` error naming `what` once [`DEADLINE`] has passed.
pub(crate) async fn within<T>(what: &str, future: impl Future<Output = T>) -> std::io::Result<T> {
    tokio::time::timeout(DEADLINE, future).await.map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("gave up after {DEADLINE:?} waiting for {what}"),
        )
    })
}
