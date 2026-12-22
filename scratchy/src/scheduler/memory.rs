//! In-process priority scheduler.
//!
//! This is the default `Scheduler` and the simplest one to read. It keeps
//! every pending request in a `BinaryHeap`, a data structure that always
//! hands back its largest element first, and it delegates the duplicate
//! check to a `DupeFilter` (see `dupefilter.rs`).
//!
//! # Ordering
//!
//! Scrapy semantics are "higher priority first; equal priorities in the
//! order they were added". A `BinaryHeap` only knows about "larger" and
//! "smaller", so each request is wrapped in an `Entry` that carries its
//! priority and a monotonically increasing sequence number, and `Ord` is
//! implemented by hand so that:
//!
//! * a higher `priority` compares as larger, and
//! * among equal priorities, a *lower* `sequence` (added earlier) compares
//!   as larger.
//!
//! The heap then pops exactly the request the engine should fetch next.
//!
//! # Where this sits in a crawl
//!
//! The `Crawler` builder installs a `MemoryScheduler` unless the user
//! supplies another one, and the engine calls `enqueue`, `next` and `ack`
//! from several worker tasks at once. Everything lives in this process, so
//! stopping the crawl discards the queue; the `SqliteScheduler` in
//! `sqlite/` exists for crawls that must survive a restart.
//!
//! Read `dupefilter.rs` first if you have not, then `mod.rs` for the trait
//! this file implements, then `sqlite/` for the persistent variant.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::num::NonZeroUsize;
// `Ordering` is imported twice under different names: `std::cmp::Ordering`
// is the Less/Equal/Greater result of a comparison, while
// `std::sync::atomic::Ordering` describes how strongly an atomic operation
// synchronises memory between threads. Renaming the second avoids a clash.
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;

use super::Scheduler;
use super::dupefilter::{DupeFilter, MemoryDupeFilter, Sighting};
use crate::error::Result;
use crate::request::{OFFER_KEY, Request};

/// One queued request together with the two keys the heap orders by.
///
/// Only `priority` and `sequence` take part in comparisons; the `request`
/// itself is payload. That is why `PartialEq`, `Eq`, `PartialOrd` and `Ord`
/// are written by hand below instead of derived: a derived `Ord` would
/// compare every field, including the request, and `Request` does not
/// implement `Ord` anyway.
struct Entry {
    /// Copied from `Request::priority` so the comparison does not have to
    /// reach into the request. Higher values are popped first.
    priority: i32,
    /// Position in insertion order, taken from the scheduler's counter.
    /// Breaks ties between equal priorities so the queue is FIFO.
    sequence: u64,
    /// `Request::fingerprint` of `request`, computed once at enqueue, which
    /// keys the entry's place in `Queue::waiting`.
    fingerprint: blake3::Hash,
    /// The request itself, returned to the engine when the entry is popped.
    request: Request,
}

/// The heap, and what it holds of each URL, behind one lock so the two
/// cannot disagree.
#[derive(Default)]
struct Queue {
    /// The pending requests.
    heap: BinaryHeap<Entry>,
    /// For each fingerprint with an entry in `heap`: how many entries, and
    /// the smallest depth offered for it while they waited.
    ///
    /// A sighting at a smaller depth than the duplicate filter's record
    /// (`Sighting::Shallower`) of a URL still waiting here does not queue a
    /// second copy, which would fetch the page twice: it lowers this depth,
    /// and `next` hands the entry out at it.
    waiting: HashMap<blake3::Hash, Waiting>,
    /// The offer of each exempt request pushed (`OFFER_KEY`), so the same
    /// offer made again pushes nothing (`Scheduler::enqueue`, "An offer is
    /// stored once"). Kept as long as the duplicate filter's record: one id
    /// a retry, a hand-back or a seed polled again, at most as many as the
    /// filter's capacity when it has one ([`MemoryScheduler::bounded`]).
    offers: Offers,
}

/// The offers pushed, the oldest forgotten past `most`.
#[derive(Default)]
struct Offers {
    /// Each offer pushed and not forgotten.
    seen: HashSet<String>,
    /// The same offers, the oldest first.
    order: VecDeque<String>,
    /// The most kept; `None` keeps every one.
    most: Option<NonZeroUsize>,
}

impl Offers {
    /// Records `offer`; `false` when it was recorded already.
    fn insert(&mut self, offer: String) -> bool {
        if !self.seen.insert(offer.clone()) {
            return false;
        }
        if let Some(most) = self.most {
            self.order.push_back(offer);
            while self.order.len() > most.get() {
                if let Some(oldest) = self.order.pop_front() {
                    self.seen.remove(&oldest);
                }
            }
        }
        true
    }
}

/// One URL's entries in the heap.
struct Waiting {
    /// How many entries of the heap have this fingerprint.
    copies: usize,
    /// The smallest depth this URL was offered at while it waited.
    depth: u32,
}

// `Eq` and `Ord` require `PartialEq` and `PartialOrd`. Rust splits the
// comparison traits so that types with values that are not comparable to
// anything (floating-point NaN) can still be "partially" ordered. Ours is a
// total order, so the partial versions simply defer to the total ones.
impl PartialEq for Entry {
    /// Two entries are equal when both keys match; the request is ignored.
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.sequence == other.sequence
    }
}

/// Marker: `eq` is a proper equivalence relation, which `Ord` requires.
impl Eq for Entry {}

impl PartialOrd for Entry {
    /// Defers to `cmp`; clippy insists on this exact shape so that the two
    /// orderings can never disagree.
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Entry {
    /// Higher priority first; among equal priorities, first in first out.
    ///
    /// `BinaryHeap` is a max-heap: `pop` returns the *greatest* element. So
    /// "should be popped first" must translate to "compares as greater".
    fn cmp(&self, other: &Self) -> Ordering {
        // Primary key: priority, in natural order, so 9 beats 0 beats -1.
        self.priority
            .cmp(&other.priority)
            // Secondary key, consulted only on a tie. The operands are
            // swapped (`other` first) so that the entry with the *smaller*
            // sequence number, the one added earlier, compares as greater
            // and therefore pops first. `then_with` takes a closure so the
            // second comparison is only computed when needed.
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

/// A priority queue held in memory, with pluggable duplicate filtering.
pub struct MemoryScheduler {
    /// The pending requests. A `std::sync::Mutex` guards the heap because
    /// pushes and pops are microsecond operations that never wait on I/O,
    /// so holding a blocking lock is fine and cheaper than an async one.
    queue: Mutex<Queue>,
    /// Counter handing out `Entry::sequence` values. An atomic integer can
    /// be incremented from many tasks without a lock.
    sequence: AtomicU64,
    /// The duplicate filter consulted on every `enqueue`.
    ///
    /// `Arc<dyn DupeFilter>` is a reference-counted pointer to *some* type
    /// that implements `DupeFilter`, chosen at run time. `Arc` lets the
    /// caller keep its own handle to the same filter (see `with_filter`)
    /// and inspect it while the crawl runs.
    filter: Arc<dyn DupeFilter>,
}

impl Default for MemoryScheduler {
    /// Same as `new`; provided so the scheduler can be built wherever a
    /// `Default` bound is expected (for example `..Default::default()`).
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryScheduler {
    /// Creates a scheduler backed by a [`MemoryDupeFilter`].
    #[must_use]
    pub fn new() -> Self {
        // `Arc::new(MemoryDupeFilter::new())` has type `Arc<MemoryDupeFilter>`;
        // the compiler coerces it to `Arc<dyn DupeFilter>` at the call
        // ("unsized coercion"), forgetting the concrete type.
        Self::with_filter(Arc::new(MemoryDupeFilter::new()))
    }

    /// Creates a scheduler with a custom duplicate filter.
    ///
    /// The `Arc` is moved in; call `Arc::clone` first if you want to keep
    /// a handle for yourself.
    #[must_use]
    pub fn with_filter(filter: Arc<dyn DupeFilter>) -> Self {
        Self {
            queue: Mutex::new(Queue::default()),
            sequence: AtomicU64::new(0),
            filter,
        }
    }

    /// A scheduler over a [`MemoryDupeFilter`] that keeps at most
    /// `capacity` fingerprints (`0`: every one), and as many offers: what
    /// a `run_forever` crawl, whose set must not grow until the process
    /// dies, is given. The offers of a scheduler over an unbounded filter
    /// grew with every retry, hand-back and seed polled again, past the
    /// filter's bound.
    #[must_use]
    pub fn bounded(capacity: usize) -> Self {
        let offers = Offers {
            most: NonZeroUsize::new(capacity),
            ..Offers::default()
        };
        Self {
            queue: Mutex::new(Queue {
                offers,
                ..Queue::default()
            }),
            ..Self::with_filter(Arc::new(MemoryDupeFilter::with_capacity(capacity)))
        }
    }

    /// The duplicate filter in use.
    ///
    /// Returns a borrow of the `Arc` rather than a clone so the caller
    /// decides whether to bump the reference count.
    #[must_use]
    pub fn filter(&self) -> &Arc<dyn DupeFilter> {
        &self.filter
    }
}

#[async_trait]
impl Scheduler for MemoryScheduler {
    /// Records the fingerprint at the request's depth, then pushes the
    /// request unless it is a duplicate that is not exempt from filtering.
    ///
    /// A sighting shallower than the record (`Sighting::Shallower`) of a URL
    /// still waiting in the heap pushes nothing: it lowers the depth the
    /// waiting entry is handed out at, and counts as accepted. An exempt
    /// request whose offer was pushed before pushes nothing either, and is
    /// answered `false`.
    async fn enqueue(&self, mut request: Request) -> Result<bool> {
        let offer = request
            .meta
            .remove(OFFER_KEY)
            .and_then(|offer| offer.as_str().map(str::to_owned));
        // Ask the filter first, and ask it unconditionally: even a request
        // that is exempt from filtering must be recorded, so that a later
        // ordinary sighting of the same URL is rejected.
        let sighting = self.filter.seen(&request).await;
        if sighting.is_repeat() && !request.dont_filter {
            return Ok(false);
        }
        let fingerprint = request.fingerprint();
        let depth = request.depth();
        // Held from the look-up in `waiting` to the push, so a `next` cannot
        // take the waiting entry in between and leave the lowered depth on
        // nothing.
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if request.dont_filter
            && let Some(offer) = offer
            && !queue.offers.insert(offer)
        {
            return Ok(false);
        }
        if let Some(waiting) = queue.waiting.get_mut(&fingerprint) {
            waiting.depth = waiting.depth.min(depth);
            if sighting == Sighting::Shallower && !request.dont_filter {
                return Ok(true);
            }
            waiting.copies += 1;
        } else {
            queue
                .waiting
                .insert(fingerprint, Waiting { copies: 1, depth });
        }
        let entry = Entry {
            priority: request.priority,
            // `fetch_add` atomically returns the old value and stores
            // old + 1, so every caller gets a distinct number even when many
            // tasks race here. `Relaxed` is the weakest memory ordering: we
            // only need uniqueness, not synchronisation with other memory,
            // and the mutex already orders the pushes.
            sequence: self.sequence.fetch_add(1, AtomicOrdering::Relaxed),
            fingerprint,
            // `request` is moved into the entry; it cannot be used after
            // this line. The fields above were read before the move.
            request,
        };
        // The guard unlocks when `queue` goes out of scope at the end of the
        // function. `PoisonError::into_inner` recovered the heap above if
        // another thread panicked while holding the lock; see `dupefilter.rs`.
        queue.heap.push(entry);
        Ok(true)
    }

    /// Pops the highest-priority, earliest-added request, at the smallest
    /// depth its URL was offered at while it waited. Never fails: the
    /// `Result` exists only because the trait allows storage errors.
    async fn next(&self) -> Result<Option<Request>> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        // An empty heap is `Ok(None)`.
        let Some(Entry {
            fingerprint,
            mut request,
            ..
        }) = queue.heap.pop()
        else {
            return Ok(None);
        };
        if let Some(waiting) = queue.waiting.get_mut(&fingerprint) {
            if waiting.depth < request.depth() {
                request.set_depth(waiting.depth);
            }
            waiting.copies = waiting.copies.saturating_sub(1);
            if waiting.copies == 0 {
                queue.waiting.remove(&fingerprint);
            }
        }
        Ok(Some(request))
    }

    /// Number of requests still in the heap.
    async fn len(&self) -> usize {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .heap
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the in-memory scheduler through the shared `Scheduler` contract.
    ///
    /// Everything the engine relies on lives in `scheduler::conformance`, so
    /// both implementations are held to the same rules and neither can drift
    /// from the other. A new implementation adds a test exactly like this.
    ///
    /// `false`: the heap goes with the process, so a later crawl cannot
    /// resume from it, and the trait's default answer is the right one.
    #[tokio::test]
    async fn meets_the_scheduler_contract() -> Result<()> {
        let scheduler = MemoryScheduler::new();
        crate::scheduler::conformance::assert_contract(&scheduler, false).await
    }

    /// Proves a bounded scheduler keeps at most its capacity of offers,
    /// the oldest forgotten: a `run_forever` crawl's offers once grew with
    /// every seed polled again, past its duplicate filter's bound.
    #[tokio::test]
    async fn a_bounded_scheduler_forgets_its_oldest_offers() -> Result<()> {
        let scheduler = MemoryScheduler::bounded(2);
        let offered = |offer: &str| -> Result<Request> {
            let mut request = Request::get("https://example.com/seed")?;
            request.dont_filter = true;
            request.set_meta(OFFER_KEY, &offer)?;
            Ok(request)
        };
        for offer in ["one", "two", "three"] {
            assert!(scheduler.enqueue(offered(offer)?).await?, "{offer}");
        }
        assert!(
            !scheduler.enqueue(offered("three")?).await?,
            "an offer kept is stored once"
        );
        assert_eq!(
            scheduler
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .offers
                .seen
                .len(),
            2,
            "at most the capacity kept"
        );
        assert!(
            scheduler.enqueue(offered("one")?).await?,
            "the oldest offer is forgotten"
        );
        Ok(())
    }

    /// Proves a crawl cancelled while this scheduler opens closes it
    /// cleanly (`scheduler::conformance::closes_after_a_dropped_open`).
    #[tokio::test]
    async fn closes_after_a_dropped_open() -> Result<()> {
        crate::scheduler::conformance::closes_after_a_dropped_open(&MemoryScheduler::new()).await
    }
}
