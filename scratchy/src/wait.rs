//! Waiting in a unit test for something to happen, rather than for time to
//! pass.
//!
//! This file is compiled only under `cargo test` (see the `#[cfg(test)]` on
//! its `mod` line in `lib.rs`). The reasons are in
//! `crawl/tests/it/wait/mod.rs`, which holds the same two functions for the
//! integration tests: a test that sleeps and then acts, or bounds how long
//! something took, fails a working crawler on a loaded machine, so a test
//! waits for the thing it needs, and the only clock in the wait is
//! [`DEADLINE`], which ends a test that would otherwise hang.
//! `tests/it/wall_clock.rs` fails on a test that waits on the clock another way.

use std::time::Duration;

use crate::error::{Error, Result};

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
/// `what` names what is awaited, for the error. A condition that never holds,
/// or one call of it that never returns, fails after [`DEADLINE`] with that
/// name.
pub(crate) async fn until<T>(
    what: &str,
    mut condition: impl AsyncFnMut() -> Option<T>,
) -> Result<T> {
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
pub(crate) async fn within<T>(what: &str, future: impl Future<Output = T>) -> Result<T> {
    tokio::time::timeout(DEADLINE, future)
        .await
        .map_err(|_| Error::other(format!("gave up after {DEADLINE:?} waiting for {what}")))
}
