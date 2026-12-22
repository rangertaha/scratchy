//! Request queues and duplicate filters.
//!
//! The [`Scheduler`] decides which request is downloaded next. The default
//! [`MemoryScheduler`] keeps a priority queue in process.
//! `SqliteScheduler` (feature `sqlite`) keeps the queue and the duplicate
//! set in SQLite so an interrupted crawl resumes where it stopped; over one
//! database, several crawls share its tables, each its own queue.
//!
//! A request enqueued with `dont_filter` is never rejected, but its
//! fingerprint is still recorded, so a start URL seen later through a link
//! is fetched once.
//!
//! Implementations must be cancellation-safe: a pending [`Scheduler::next`]
//! future may be dropped. The engine drops one that outlasts
//! `engine::PLUGIN_CALL_LIMIT`, and once a call to the scheduler has, waits
//! for none at all; any other caller may drop one too, under a timeout. A
//! dropped call must not take a request out of the queue with nobody to hand
//! it to.
//!
//! # Where this sits in a crawl
//!
//! The engine (`engine.rs`) drives this trait; `CrawlerBuilder` also asks
//! `persistent` whether a crawl may resume. The engine's loop is, in
//! outline: take the spider's start requests and `enqueue` them; call
//! `next` to get one request; hand it to the downloader; give the response
//! to the spider; `enqueue` every request the spider yields; and finally
//! report the original request through `ack_outcome` once the engine is done
//! with it, or through `unhandled` when the spider has no code for it.
//!
//! Two jobs are bundled here because they are inseparable in practice:
//!
//! * **Ordering**: which of the pending requests goes next. Both built-in
//!   schedulers order by `Request::priority` (higher first) and then by
//!   insertion order, so equal priorities behave as a FIFO queue.
//! * **Deduplication**: a request whose fingerprint was seen before, at its
//!   depth or a smaller one, is rejected so a page linked from a thousand
//!   places is fetched once. The fingerprint is computed by
//!   `Request::fingerprint` (in `request.rs`) from the method, the
//!   normalised URL and the body, so `?a=1&b=2` and `?b=2&a=1` count as the
//!   same page. The record keeps the smallest depth a URL was offered at, and
//!   a sighting at a smaller one is accepted, so a page is crawled at the
//!   depth of its shortest path whichever path reaches it first; see
//!   [`Sighting`].
//!
//! # Files in this directory, in reading order
//!
//! 1. `dupefilter.rs`: the `DupeFilter` trait, the `Sighting` it answers,
//!    and its in-memory `HashMap` implementation. Small, and it introduces the fingerprint idea.
//! 2. `memory.rs`: `MemoryScheduler`, a `BinaryHeap` behind a `Mutex`. This
//!    is the simplest complete scheduler and the one to read to learn the
//!    trait.
//! 3. `sqlite/`: `SqliteScheduler`, the persistent variant (feature
//!    `sqlite`). It does the same two jobs in SQLite transactions, plus
//!    claiming and leasing so a crash does not lose work; its tables are
//!    `SeaORM` entities and every claim a plain transaction on the
//!    database's one writer.
//!
//! # Rust notes for newcomers
//!
//! The trait below is marked `#[async_trait]`. Plain Rust traits could not
//! have `async fn` methods that are also usable through `dyn Scheduler`
//! (a "trait object", a value whose concrete type is only known at run
//! time), so the `async-trait` macro rewrites each `async fn` into a normal
//! method returning a boxed future. You write and call the methods as if
//! they were ordinary `async fn`s; the macro hides the boxing.
//!
//! `Send + Sync` after the trait name are "supertraits": every type that
//! implements `Scheduler` must also be safe to move to another thread
//! (`Send`) and safe to share by reference between threads (`Sync`). The
//! engine runs on a multi-threaded tokio runtime and holds the scheduler in
//! an `Arc`, so both are required for the code to compile at all.

/// The `DupeFilter` trait, `Sighting`, and the in-memory `HashMap`
/// implementation.
pub mod dupefilter;
/// `MemoryScheduler`, a `BinaryHeap` priority queue held in this process.
pub mod memory;

use async_trait::async_trait;

// `pub use` re-exports: callers can write `scheduler::MemoryScheduler`
// instead of the longer `scheduler::memory::MemoryScheduler`.
pub use dupefilter::{DupeFilter, MemoryDupeFilter, Sighting};
pub use memory::MemoryScheduler;

use crate::error::Result;
use crate::request::Request;

/// A queue of pending requests.
///
/// Methods with a body here are "default methods": an implementor may leave
/// them out and inherit the no-op behaviour. `enqueue`, `next` and `len`
/// have no default, so every scheduler must provide them.
///
/// Every method takes `&self`, a shared borrow, not `&mut self`. The engine
/// shares one scheduler between many worker tasks, and a `&mut` borrow
/// would allow only one user at a time, so implementations keep their
/// mutable state behind a lock or an atomic ("interior mutability").
///
/// # A conflict is asked again
///
/// A method that answers `Error::SchedulerConflict` did nothing, and may
/// succeed when asked again: the store lost a write conflict for as long
/// as it retries. The engine asks every call but `open` and `close` again
/// after one, waiting a little longer each time, until it answers anything
/// else or has answered only conflicts for
/// `engine::SCHEDULER_CONFLICT_LIMIT`. An implementation answers a
/// conflict only for a call it can be asked again for with the same
/// arguments: `enqueue_many` with the same offer ids stores nothing twice.
#[async_trait]
pub trait Scheduler: Send + Sync {
    /// Called once before the crawl starts.
    ///
    /// A persistent scheduler creates its tables and recovers unfinished
    /// work here; the in-memory one has nothing to do and keeps the default.
    ///
    /// A scheduler several crawls share through one `Arc` is opened once by
    /// each of them.
    async fn open(&self) -> Result<()> {
        Ok(())
    }

    /// Called once after the crawl stops, and only by a crawl that began to
    /// call `open`, however that ended: a crawl whose opening stopped before
    /// it reached the scheduler, because an extension failed to open or the
    /// crawl was cancelled, does not close it. A scheduler shared by several
    /// crawls can therefore count each `close` against an `open` of the same
    /// crawl.
    async fn close(&self) -> Result<()> {
        Ok(())
    }

    /// Adds a request. Returns `false` if it was rejected as a duplicate.
    ///
    /// A duplicate is a URL recorded at the request's depth or a smaller one
    /// ([`Sighting::Repeat`]). One recorded only deeper is accepted: the
    /// record takes the smaller depth, and the request is queued, or, if a
    /// request for the URL is still queued, that one is handed out at the
    /// smaller depth instead and nothing more is queued.
    ///
    /// # An offer is stored once
    ///
    /// A request carrying an offer id
    /// ([`OFFER_KEY`](crate::request::OFFER_KEY)) that this queue has
    /// stored a request of before stores nothing, and is answered `false`,
    /// even when it is `dont_filter`: it is the engine offering again a call
    /// it gave up on, which may have stored it already. The id is
    /// remembered for an exempt request alone, the duplicate set already
    /// refusing an ordinary request's second offer, and for as long as the
    /// queue's duplicate set lasts, since a stored request may be handed out
    /// and acknowledged before its offer comes again. The key is taken out
    /// of the request stored, so a request handed out carries none.
    ///
    /// The request is passed by value (moved), because the scheduler keeps
    /// it: after this call the caller no longer owns it and cannot use it.
    /// If the caller still needs a copy it must `clone()` beforehand.
    async fn enqueue(&self, request: Request) -> Result<bool>;

    /// Adds `requests`, in order, each as [`Scheduler::enqueue`] would, and
    /// answers what `enqueue` would have answered for each, in the same
    /// order. The engine offers a settled page's links through this, so a
    /// queue that can store several requests at once (one transaction, one
    /// round trip) saves a call per link; `SqliteScheduler` does.
    ///
    /// # The default
    ///
    /// Calls `enqueue` for each request, offering every one even when an
    /// earlier one failed, and answers the first error. A scheduler that
    /// wraps another delegates this method as well as `enqueue`, or the one
    /// it wraps is offered the requests one at a time.
    async fn enqueue_many(&self, requests: Vec<Request>) -> Result<Vec<bool>> {
        let mut answers = Vec::with_capacity(requests.len());
        let mut first_error = None;
        for request in requests {
            match self.enqueue(request).await {
                Ok(answer) => answers.push(answer),
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        first_error.map_or(Ok(answers), Err)
    }

    /// Removes and returns the next request, or `None` if the queue is empty.
    ///
    /// The return type nests two "maybe" types: the outer `Result` reports a
    /// storage failure (a database error, say), the inner `Option` reports
    /// the ordinary case of an empty queue. Keeping them apart lets the
    /// engine treat "empty" as normal and "failed" as fatal.
    ///
    /// `None` may also mean "nothing to hand out now": a queue may hold a
    /// request back, until one it handed out is settled, as a per-host
    /// budget does while its own crawl holds a host's permits, or while it
    /// waits on something outside the crawl, saying so in
    /// [`Scheduler::len`]. The engine asks again each time a request it
    /// handed out is settled; with nothing in flight it asks `len`, and
    /// while `len` is above 0 it waits `idle_poll_interval_ms` and asks
    /// `next` again rather than finish. It ends a crawl as drained only
    /// when nothing is in flight, `next` answers `None` and `len` answers
    /// 0. So a scheduler whose `len` stays above 0 and whose `next` never
    /// hands anything out keeps its crawl waiting until it is stopped.
    /// What it holds for a request settled without an acknowledgement it
    /// gives up in [`Scheduler::ack_deferred`].
    async fn next(&self) -> Result<Option<Request>>;

    /// Called when the engine is done with a request [`Scheduler::next`]
    /// handed out but does not acknowledge it now: its acknowledgement
    /// waits for the exporters to close, or the row is left claimed for a
    /// resumed crawl (what it produced could not be stored). The request is
    /// settled as far as the crawl is concerned; only its row waits.
    ///
    /// A scheduler that holds something for each request in flight, such
    /// as a permit, gives it back here rather than at the acknowledgement,
    /// which may come only at close or never. The engine watches the call
    /// as it watches `ack`, and a failure is logged, not fatal. The default
    /// does nothing.
    async fn ack_deferred(&self, _request: &Request) -> Result<()> {
        Ok(())
    }

    /// Called once the engine has finished with a request returned by
    /// [`Scheduler::next`]: it was downloaded and processed, dropped, or
    /// failed for good. A persistent scheduler that keeps popped requests
    /// claimed until this point can forget them here. Requests that come
    /// back through `enqueue` (retries, cancellations) are not acknowledged.
    ///
    /// The parameter name starts with an underscore so the compiler does not
    /// warn about it being unused in this default body.
    async fn ack(&self, _request: &Request) -> Result<()> {
        Ok(())
    }

    /// Does what [`Scheduler::ack`] does, and says whether this scheduler
    /// still held the request. The engine acknowledges through this.
    ///
    /// # Why the engine asks
    ///
    /// A persistent queue claims a row when `next` hands it out, and a claim
    /// can lapse before the acknowledgement arrives: its lease expired, the
    /// row was released, and another holder was handed the same request.
    /// `ack` then deletes nothing, which is right, because the row is the
    /// other holder's. But it answered `Ok(())` all the same, so the engine
    /// counted the page as settled, and nothing in the crawl's report showed
    /// that the page was fetched, and its items exported, more than once.
    /// [`AckOutcome::NotHeld`] says so, and the engine counts it in
    /// `scheduler/acks_not_held`.
    ///
    /// # The default
    ///
    /// Calls `ack` and answers [`AckOutcome::Forgotten`] when it succeeds, which is
    /// what the engine assumed of every scheduler before this method existed,
    /// and is true of a queue that forgets a request as it hands it out, such
    /// as [`MemoryScheduler`]. A scheduler that can lose a claim implements
    /// this and has `ack` call it, as `SqliteScheduler` does. A scheduler
    /// that wraps another delegates this method as well as `ack`, or the
    /// answer of the one it wraps is lost.
    async fn ack_outcome(&self, request: &Request) -> Result<AckOutcome> {
        self.ack(request).await.map(|()| AckOutcome::Forgotten)
    }

    /// [`Scheduler::ack_outcome`] of each of `requests`, answering their
    /// outcomes in the same order. The engine acknowledges through this the
    /// pages whose items landed in one batch
    /// ([`Durability::Pending`](crate::export::Durability::Pending)).
    ///
    /// # Why one call
    ///
    /// A persistent queue pays for each statement it sends its store: one
    /// statement for a batch of rows costs about what one costs for a
    /// single row.
    ///
    /// # The default
    ///
    /// Calls `ack_outcome` for each request, in order, and stops at the first
    /// error: the requests not reached stay as they were, which for a
    /// persistent queue is claimed, for a later holder to fetch again. A
    /// scheduler that wraps another and does more than delegate on an
    /// acknowledgement (releasing a budget's permits, say) implements this as
    /// well, or the batch goes through its `ack_outcome` one request at a
    /// time.
    async fn ack_many(&self, requests: &[Request]) -> Result<Vec<AckOutcome>> {
        let mut outcomes = Vec::with_capacity(requests.len());
        for request in requests {
            outcomes.push(self.ack_outcome(request).await?);
        }
        Ok(outcomes)
    }

    /// Called in place of [`Scheduler::ack`] when the spider returned
    /// [`Error::Unhandled`](crate::error::Error::Unhandled) for a request
    /// [`Scheduler::next`] handed out: nothing in the running code can parse
    /// it, and a later build might.
    ///
    /// The engine does not acknowledge such a request, so a persistent queue
    /// keeps its row aside for the rest of the run, whatever else opens the
    /// queue meanwhile, and releases it for the next run, where a build that
    /// handles the request again will fetch it. This method is where the
    /// queue counts that attempt, and it answers what it did.
    ///
    /// # Why the queue counts, and gives up
    ///
    /// Keeping the row is only right while some later build may handle it. A
    /// request built with a misspelt callback name never will: the row keeps
    /// the typo, a corrected request shares its fingerprint and is dropped as
    /// a duplicate, and every resume fetched the row, failed on it and closed
    /// the crawl with an error, for ever. So a scheduler that persists should
    /// count the runs that could not handle a row and, after a few, set it
    /// aside where `next` will not hand it out, returning
    /// [`Disposition::Quarantined`]. The engine then counts it in
    /// `engine/requests_quarantined` and logs its URL once.
    ///
    /// The default does nothing and answers [`Disposition::Kept`]. That is
    /// right for a queue that forgets a request when it hands it out, such as
    /// [`MemoryScheduler`]: there is no row to count against and no later run
    /// to hand it to.
    async fn unhandled(&self, _request: &Request) -> Result<Disposition> {
        Ok(Disposition::Kept)
    }

    /// Number of queued requests.
    ///
    /// The engine asks it when `next` answers `None` with nothing in
    /// flight: above 0, the crawl waits and asks `next` again rather than
    /// finish (see [`Scheduler::next`]). A plain `usize` rather than a
    /// `Result`, so a failing backend reports zero.
    async fn len(&self) -> usize;

    /// Whether the queue is empty.
    ///
    /// Clippy's `len_without_is_empty` lint expects any type with `len` to
    /// offer `is_empty` too, so the default is provided once here.
    async fn is_empty(&self) -> bool {
        self.len().await == 0
    }

    /// Whether this scheduler's queued work and seen set outlive the process,
    /// so that a later crawl over the same store picks up where this one
    /// stopped.
    ///
    /// # Who reads it, and why the answer matters
    ///
    /// [`CrawlerBuilder::build`](crate::crawler::CrawlerBuilder::build) reads
    /// it to decide how every feed is opened. A crawl that resumes will not
    /// fetch the pages an earlier run finished, so emptying a `file:` feed at
    /// open would destroy those items for good: a persistent scheduler gets
    /// its files appended to, and a `gs:` feed refused, because an object is
    /// replaced whole and cannot be appended to. A scheduler that forgets
    /// everything when the process ends gets its files emptied, as a fresh
    /// crawl should.
    ///
    /// The builder cannot work this out for itself. It holds the scheduler
    /// as `Arc<dyn Scheduler>`, a trait object whose concrete type has been
    /// erased, so the scheduler has to say. Until this method existed the
    /// builder guessed that any scheduler it was handed might persist, which
    /// appended to and refused feeds for in-memory schedulers too.
    ///
    /// Answer `true` only if a later process really can resume from the same
    /// store. Saying `false` for one that can is the dangerous mistake:
    /// the first run's items are truncated away. The builder asks before
    /// [`Scheduler::open`] is called, so the answer must not depend on it.
    ///
    /// # A defaulted method
    ///
    /// This method has a body in the trait, so it is a *default method*: an
    /// implementation that does not write its own `persistent` gets this one.
    /// That is what makes adding it harmless to every `Scheduler` already
    /// written, in this crate or outside it: they keep compiling unchanged
    /// and answer `false`, which is true of anything that keeps its queue in
    /// memory. It is a plain `fn`, not `async`, because the answer is a fact
    /// about the type or how it was built, not something to go and fetch.
    fn persistent(&self) -> bool {
        false
    }
}

/// What acknowledging a request did; the answer of
/// [`Scheduler::ack_outcome`].
///
/// `#[non_exhaustive]` asks code outside this crate to match with a wildcard
/// arm, so a variant can be added later without breaking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AckOutcome {
    /// The scheduler is done with the request: a persistent queue deleted
    /// the row it held for it, and a queue that forgot the request when it
    /// handed it out had nothing left to do.
    Forgotten,
    /// The scheduler no longer held the request, so nothing was deleted: its
    /// row was gone, or claimed again by another holder, which was handed the
    /// same request and fetches it again.
    NotHeld,
}

/// What a scheduler did with a request the spider could not handle; the
/// answer of [`Scheduler::unhandled`].
///
/// `#[non_exhaustive]` asks code outside this crate to match with a wildcard
/// arm, so a variant can be added later without breaking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Disposition {
    /// The request stays where it is, for a later run to try again.
    Kept,
    /// The request was set aside for good: it stays in the store for
    /// inspection, and `next` will not hand it out again.
    Quarantined,
}

/// The `Scheduler` contract, as a test any implementation can be run through.
///
/// # Why this exists
///
/// The invariants the engine depends on were written only in the doc
/// comments above and in commit messages, and nothing executed them. Six
/// confirmed defects came from that: `len` counting rows the queue could
/// never hand out, running out of a skip budget reported as "queue empty"
/// so a crawl exited successfully with a thousand requests still stored, a
/// start-up path that died on one bad row, and a pop that walked the whole
/// table. Every one of those breaks a sentence someone had written down and
/// nothing checked.
///
/// The two behaviours that *were* tested for both implementations were
/// written out twice and had already drifted: only the persistent copy
/// asserted `len` around the drain, and only the persistent copy used
/// query-order-normalised URLs. One shared body cannot drift.
///
/// **A new `Scheduler` implementation calls this from one test**, saying
/// whether it persists. Anything the engine and the builder rely on belongs
/// here rather than in that implementation's own tests, so the next
/// implementation inherits it instead of rediscovering it.
#[cfg(test)]
pub(crate) mod conformance {
    use super::{AckOutcome, Scheduler};
    use crate::error::{Error, Result};
    use crate::request::Request;

    /// Runs every contract check against `scheduler`, which must be empty.
    ///
    /// `persistent` is the answer the implementation is meant to give to
    /// [`Scheduler::persistent`]. The contract cannot find out for itself
    /// whether a store outlives the process, so the caller states it, and a
    /// scheduler that says otherwise fails.
    ///
    /// # Errors
    ///
    /// Propagates whatever the scheduler returns; a contract violation is a
    /// panic with a message naming the rule, because that is what a test
    /// failure should read like.
    pub(crate) async fn assert_contract(scheduler: &dyn Scheduler, persistent: bool) -> Result<()> {
        says_whether_it_persists(scheduler, persistent, "before open");
        scheduler.open().await?;
        assert_eq!(scheduler.len().await, 0, "a fresh scheduler is empty");
        assert!(scheduler.is_empty().await);
        assert!(
            scheduler.next().await?.is_none(),
            "an empty queue hands out nothing"
        );

        counts_what_it_can_hand_out(scheduler).await?;
        orders_by_priority_then_first_in(scheduler).await?;
        rejects_a_duplicate_unless_it_asks_not_to_be(scheduler).await?;
        stores_an_offer_once(scheduler).await?;
        keeps_the_smallest_depth_a_url_was_offered_at(scheduler).await?;
        hands_each_request_out_once_to_callers_asking_at_once(scheduler).await?;
        // Last among the checks that use the queue: it leaves a request held,
        // which a persistent store keeps.
        does_not_hand_out_an_unhandled_request_again(scheduler).await?;
        says_whether_it_persists(scheduler, persistent, "after open and use");
        Ok(())
    }

    /// A scheduler whose open was dropped part way, the first poll and no
    /// more, still closes cleanly: the engine closes a crawl's scheduler once
    /// its open has begun, however the open ended, and a crawl cancelled
    /// while its scheduler opened is cancelled, not failed. `scheduler` has
    /// never been opened. A durable queue's close once reaped tables its
    /// dropped open had not yet defined, and the run ended as an error.
    ///
    /// # Errors
    ///
    /// What the close returns: the failure this check exists to catch.
    pub(crate) async fn closes_after_a_dropped_open(scheduler: &dyn Scheduler) -> Result<()> {
        {
            let mut open = std::pin::pin!(scheduler.open());
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            // An open that finishes on its first poll is a whole open, which
            // the close after it must take back as any other.
            let _ = open.as_mut().poll(&mut cx);
        }
        scheduler.close().await
    }

    /// Callers draining the queue at the same moment are handed each request
    /// once between them.
    ///
    /// One engine asks for one request at a time, but two crawls sharing a
    /// scheduler ask at once, and a request handed to both is fetched twice
    /// and its items exported twice. A durable queue once handed some requests
    /// to both of two schedulers sharing its database, with no error. That
    /// case needs two instances over one store, which this body cannot build
    /// for an arbitrary implementation, so `sqlite/tests.rs` tests it; this is the
    /// part every scheduler can be held to.
    async fn hands_each_request_out_once_to_callers_asking_at_once(
        scheduler: &dyn Scheduler,
    ) -> Result<()> {
        const REQUESTS: usize = 60;
        for index in 0..REQUESTS {
            scheduler
                .enqueue(Request::get(&format!(
                    "https://contract.test/once/{index}"
                ))?)
                .await?;
        }
        let drain = || async {
            let mut served = Vec::new();
            while let Some(request) = again(|| scheduler.next()).await? {
                served.push(request.url.path().to_owned());
                again(|| scheduler.ack(&request)).await?;
            }
            Ok::<_, Error>(served)
        };
        let (first, second, third) = tokio::join!(drain(), drain(), drain());
        let mut served: Vec<String> = first?.into_iter().chain(second?).chain(third?).collect();
        let handed_out = served.len();
        served.sort();
        served.dedup();
        assert_eq!(
            (handed_out, served.len()),
            (REQUESTS, REQUESTS),
            "callers asking at once must be handed each request exactly once between them \
             (handed out, distinct)"
        );
        Ok(())
    }

    /// How many conflicts in a row [`again`] asks through before it gives
    /// the last one back.
    const CONFLICTS_IN_A_ROW: u32 = 100;

    /// `call`'s answer, asked again after each `Error::SchedulerConflict`,
    /// as the engine does: a conflict is a call that did nothing and may
    /// succeed when asked again, which callers asking at once on a loaded
    /// machine meet past a store's own retries. Gives back the conflict
    /// that ends [`CONFLICTS_IN_A_ROW`] in a row.
    async fn again<T, F, Fut>(mut call: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let mut conflicts = 0;
        loop {
            match call().await {
                Err(Error::SchedulerConflict(_)) if conflicts < CONFLICTS_IN_A_ROW => {
                    conflicts += 1;
                    tokio::task::yield_now().await;
                }
                answer => return answer,
            }
        }
    }

    /// A request reported through `unhandled` is neither handed out again
    /// nor counted by `len` for the rest of the run, whatever the scheduler
    /// decided about later runs.
    ///
    /// The engine does not acknowledge it, so a scheduler that put it back in
    /// the queue would hand the same request to the same code, which fails the
    /// same way, and the crawl would never go idle.
    ///
    /// # What this does not check, and why
    ///
    /// Whether a persistent scheduler quarantines a request after enough runs
    /// could not handle it. That needs the store closed and opened again,
    /// which this body cannot do for an arbitrary implementation, so
    /// `sqlite/tests.rs` tests it for `SqliteScheduler`. `MemoryScheduler` has no
    /// attempts to count at all: `next` removes the request from the heap and
    /// the process holds the only run there will ever be, so it keeps the
    /// trait's default, which does nothing and answers `Kept`.
    async fn does_not_hand_out_an_unhandled_request_again(scheduler: &dyn Scheduler) -> Result<()> {
        scheduler
            .enqueue(Request::get("https://contract.test/unhandled")?)
            .await?;
        let Some(request) = scheduler.next().await? else {
            return Err(Error::other("the request just enqueued must be handed out"));
        };
        scheduler.unhandled(&request).await?;
        assert_eq!(
            scheduler.len().await,
            0,
            "an unhandled request is not queued work for this run"
        );
        assert!(
            scheduler.next().await?.is_none(),
            "an unhandled request must not be handed out again in the same run"
        );
        Ok(())
    }

    /// `persistent` gives the stated answer, and gives it before `open` as
    /// well as after.
    ///
    /// The builder asks once, before the crawl opens the scheduler, and opens
    /// every feed on that answer: an implementation that only knew after
    /// `open`, or whose answer drifted with what it held, would have its file
    /// feeds emptied at the start of a crawl that then resumes.
    fn says_whether_it_persists(scheduler: &dyn Scheduler, expected: bool, when: &str) {
        assert_eq!(
            scheduler.persistent(),
            expected,
            "persistent() must answer {expected} {when}: the builder appends to or empties \
             every file feed on it"
        );
    }

    /// `len` must agree with what `next` can produce, or the engine cannot
    /// tell "nothing left to do" from "waiting on downloads", and a caller
    /// looping while the queue is not empty never stops.
    async fn counts_what_it_can_hand_out(scheduler: &dyn Scheduler) -> Result<()> {
        let before = scheduler.len().await;
        for index in 0..5 {
            scheduler
                .enqueue(Request::get(&format!(
                    "https://contract.test/count/{index}"
                ))?)
                .await?;
        }
        assert_eq!(
            scheduler.len().await,
            before + 5,
            "len must count every accepted request"
        );

        let mut handed_out = 0;
        while let Some(request) = scheduler.next().await? {
            handed_out += 1;
            assert_eq!(
                scheduler.ack_outcome(&request).await?,
                AckOutcome::Forgotten,
                "acknowledging a request just handed out, which nobody else holds, must forget it"
            );
            assert!(
                handed_out <= 5 + before,
                "next handed out more than it was given"
            );
        }
        assert_eq!(
            handed_out,
            before + 5,
            "draining must yield exactly what was enqueued"
        );
        assert_eq!(
            scheduler.len().await,
            0,
            "and len must be zero once next says the queue is empty"
        );
        Ok(())
    }

    /// Higher priority first, and first in first out within one priority.
    /// The inputs arrive scrambled so insertion order alone cannot pass.
    async fn orders_by_priority_then_first_in(scheduler: &dyn Scheduler) -> Result<()> {
        for (path, priority) in [("low", -1), ("first", 0), ("second", 0), ("high", 9)] {
            scheduler
                .enqueue(
                    Request::get(&format!("https://contract.test/order/{path}"))?
                        .with_priority(priority),
                )
                .await?;
        }
        let mut order = Vec::new();
        while let Some(request) = scheduler.next().await? {
            order.push(
                request
                    .url
                    .path()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            );
            scheduler.ack(&request).await?;
        }
        assert_eq!(
            order,
            ["high", "first", "second", "low"],
            "priority first, then first in first out"
        );
        Ok(())
    }

    /// The duplicate record keeps the smallest depth a URL was offered at.
    ///
    /// A sighting at the same or a greater depth is a duplicate; one at a
    /// strictly smaller depth is accepted. While the URL still waits in the
    /// queue, that lowers the depth the waiting request is handed out at and
    /// queues no second copy, which would fetch the page twice; once it has
    /// been handed out, it queues the URL again at the new depth.
    ///
    /// When the record held no depth, the first path to reach a page fixed
    /// its depth. A page reached first through a longer path (its shorter
    /// parent slow, or failed and retried behind deeper work) kept the longer
    /// path's depth, and under a depth limit the links the shortest path
    /// reaches were cut.
    async fn keeps_the_smallest_depth_a_url_was_offered_at(
        scheduler: &dyn Scheduler,
    ) -> Result<()> {
        let at = |depth: u32| -> Result<Request> {
            let mut request = Request::get("https://contract.test/depth")?;
            request.set_depth(depth);
            Ok(request)
        };
        assert!(scheduler.enqueue(at(3)?).await?, "the first sighting");
        assert!(
            !scheduler.enqueue(at(3)?).await?,
            "the same depth is a duplicate"
        );
        assert!(!scheduler.enqueue(at(4)?).await?, "so is a deeper one");
        assert!(
            scheduler.enqueue(at(2)?).await?,
            "a shallower sighting is accepted"
        );
        assert_eq!(
            scheduler.len().await,
            1,
            "a shallower sighting of a URL still queued queues no second copy"
        );
        let Some(request) = scheduler.next().await? else {
            return Err(Error::other("the request just enqueued must be handed out"));
        };
        assert_eq!(
            request.depth(),
            2,
            "the waiting request is handed out at the smallest depth offered"
        );
        assert!(
            scheduler.next().await?.is_none(),
            "and only once while it was queued"
        );
        scheduler.ack(&request).await?;
        assert!(
            !scheduler.enqueue(at(2)?).await?,
            "the record holds the lowered depth"
        );
        assert!(
            scheduler.enqueue(at(1)?).await?,
            "a shallower sighting of a URL already handed out queues it again"
        );
        let Some(request) = scheduler.next().await? else {
            return Err(Error::other("the shallower sighting must be handed out"));
        };
        assert_eq!(request.depth(), 1);
        scheduler.ack(&request).await?;
        assert!(scheduler.next().await?.is_none());
        Ok(())
    }

    /// The same offer made again stores nothing, `dont_filter` or not, and
    /// even once what the first stored has been handed out and acknowledged:
    /// the engine offers again a call it gave up on, which may have stored
    /// it. Over a hundred requests, so a queue storing a call in chunks
    /// (`SqliteScheduler`'s) is offered several again.
    async fn stores_an_offer_once(scheduler: &dyn Scheduler) -> Result<()> {
        let offered = |at: usize| -> Result<Request> {
            let mut request =
                Request::get(&format!("https://contract.test/offer/{at}"))?.without_filter();
            request.set_meta(crate::request::OFFER_KEY, &format!("contract-offer-{at}"))?;
            Ok(request)
        };
        let requests = (0..100).map(offered).collect::<Result<Vec<_>>>()?;
        let answers = scheduler.enqueue_many(requests.clone()).await?;
        assert!(
            answers.iter().all(|accepted| *accepted),
            "the first offer is stored"
        );
        // Some of what it stored is handed out and acknowledged before the
        // offer comes again.
        let mut handed = 0;
        for _ in 0..10 {
            let Some(request) = scheduler.next().await? else {
                break;
            };
            assert!(
                !request.meta.contains_key(crate::request::OFFER_KEY),
                "a request handed out carries no offer"
            );
            scheduler.ack(&request).await?;
            handed += 1;
        }
        let again = scheduler.enqueue_many(requests).await?;
        assert!(
            again.iter().all(|accepted| !accepted),
            "the same offer again stores nothing"
        );
        while let Some(request) = scheduler.next().await? {
            scheduler.ack(&request).await?;
            handed += 1;
        }
        assert_eq!(handed, 100, "each request of an offer is handed out once");
        // Another offer of an exempt request is stored as before.
        let mut fresh = offered(0)?;
        fresh.set_meta(crate::request::OFFER_KEY, &"contract-offer-other")?;
        assert!(scheduler.enqueue(fresh).await?, "another offer is stored");
        while let Some(request) = scheduler.next().await? {
            scheduler.ack(&request).await?;
        }
        Ok(())
    }

    /// A URL already seen is rejected, unless the request is marked
    /// `dont_filter`, which is what makes retries and re-seeds possible.
    async fn rejects_a_duplicate_unless_it_asks_not_to_be(scheduler: &dyn Scheduler) -> Result<()> {
        let url = "https://contract.test/dupe";
        assert!(
            scheduler.enqueue(Request::get(url)?).await?,
            "the first sighting is accepted"
        );
        assert!(
            !scheduler.enqueue(Request::get(url)?).await?,
            "the second is rejected as a duplicate"
        );
        assert!(
            scheduler
                .enqueue(Request::get(url)?.without_filter())
                .await?,
            "unless it asks not to be filtered"
        );
        while let Some(request) = scheduler.next().await? {
            scheduler.ack(&request).await?;
        }
        Ok(())
    }
}
