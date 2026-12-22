//! A wiremock server a test may drop anywhere: [`MockSite`].
//!
//! # Why
//!
//! Dropping a `wiremock::MockServer` checks the expectations of its mocks
//! with `futures::executor::block_on`, on the dropping thread, and the check
//! takes a tokio `RwLock`. A test drops its servers as its async body ends,
//! on the thread polling that body, inside tokio's cooperative budget for the
//! poll. When the body has spent that budget in the same poll, every tokio
//! lock answers `Pending` and wakes its waker at once, so the next poll can
//! start with a fresh budget; but `block_on` is not tokio, the budget is
//! never refilled, and it polls the lock again, forever. The test hangs
//! after its last assertion, its thread at full CPU in the server's `drop`,
//! with no timer of its own able to end it: the timers are polled by that
//! same body (the thread of a multi-thread runtime's `block_on`). On a
//! thread that runs a scheduler of the runtime, a worker or a
//! current-thread runtime's own, the wake is deferred until the task
//! yields, which it never does, and the thread parks for good instead.
//! A service test hung so for hours inside `make test CI=1`, every other
//! test long done.
//!
//! # How
//!
//! A [`MockSite`] is the server, reached through `Deref` wherever a test
//! uses a `MockServer` (`Mock::mount(&site)`, `site.uri()`), and dropped on
//! a thread of its own, outside every runtime, where no budget applies. A
//! mock's expectation that fails still fails the test that dropped it.
//! Tests start their servers with [`MockSite::start`]: a test that names
//! `MockServer` fails `crawl/tests/it/mock_sites.rs`.

use std::ops::Deref;

use wiremock::MockServer;

/// A wiremock server whose drop never hangs the test dropping it: see the
/// module doc.
#[derive(Debug)]
pub struct MockSite {
    /// The server, taken only by [`Drop`].
    server: Option<MockServer>,
}

impl MockSite {
    /// A server on a free port of the loopback interface, as
    /// `MockServer::start` starts one.
    pub async fn start() -> Self {
        Self {
            server: Some(MockServer::start().await),
        }
    }
}

impl Deref for MockSite {
    type Target = MockServer;

    fn deref(&self) -> &MockServer {
        self.server
            .as_ref()
            .unwrap_or_else(|| panic!("a mock site's server is taken only as it is dropped"))
    }
}

impl Drop for MockSite {
    fn drop(&mut self) {
        let Some(server) = self.server.take() else {
            return;
        };
        let checked = std::thread::Builder::new()
            .name("mock-site-drop".to_owned())
            .spawn(move || drop(server))
            .map(std::thread::JoinHandle::join);
        match checked {
            // A mock's expectation failed: the test fails with it, unless
            // it is failing already.
            Ok(Err(failed)) if !std::thread::panicking() => std::panic::resume_unwind(failed),
            Err(err) if !std::thread::panicking() => {
                panic!(
                    "a thread to drop a mock site on: {}",
                    crate::shown::shown(&err)
                );
            }
            Ok(_) | Err(_) => {}
        }
    }
}
