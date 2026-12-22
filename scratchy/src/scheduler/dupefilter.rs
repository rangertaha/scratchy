//! Duplicate request detection.
//!
//! A crawl discovers the same URL over and over: a site's home page is
//! linked from every article, and a category page from every product. The
//! `DupeFilter` remembers a compact "fingerprint" of every request it has
//! been shown, with the smallest depth it was shown at, and answers one
//! question, "have I seen this before, at this depth or shallower?", so the
//! scheduler can throw the repeats away instead of fetching them again.
//!
//! The fingerprint is not the URL string. `Request::fingerprint` (see
//! `request.rs`) hashes the method, the URL with its query parameters
//! sorted but not decoded (the rule is in `canonical.rs`), and the body, so
//! two spellings of the same page collapse to one 32-byte `blake3::Hash`
//! while two different pages never do. Storing hashes instead of full
//! requests keeps the memory cost of a long crawl small and fixed per
//! request.
//!
//! Nothing here outlives the process, so a release that changes how
//! fingerprints are computed costs this filter nothing. The persistent
//! duplicate set in `sqlite/` is the one that has to cope with that.
//!
//! # Where this sits in a crawl
//!
//! Only schedulers call this trait, from inside `enqueue`. The
//! `MemoryScheduler` in `memory.rs` holds a `MemoryDupeFilter` (or any other
//! implementation) behind an `Arc<dyn DupeFilter>`. The `SqliteScheduler`
//! in `sqlite/` does not use this trait at all: its duplicate set lives in
//! a database table so that it survives restarts, and the check runs inside
//! the same transaction as the insert. Both apply one rule, [`Sighting::of`].
//!
//! Read `memory.rs` next to see the filter being consulted.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;

use crate::request::Request;

/// What a [`DupeFilter`] made of one sighting of a request.
///
/// # Why a sighting has three outcomes, not two
///
/// The filter keeps, for every URL, the smallest depth it was offered at.
/// A crawl reaches a page by several paths, and the one it happens to take
/// first need not be the shortest: a slow page, or one that failed and was
/// retried behind deeper work, lets a longer path get there first. When the
/// record held no depth, that first sighting fixed the page's depth for good,
/// and under a depth limit the links the shortest path reaches were cut. So
/// a sighting at a strictly smaller depth than the record is not a
/// duplicate: the record takes the new depth, and the scheduler queues the
/// request again, or lowers the depth of the copy it still has queued. The
/// depth only ever goes down, and never below zero, so a URL is scheduled
/// again at most once per level it improves by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sighting {
    /// Never recorded, or forgotten by a bounded filter: the request is new.
    New,
    /// Recorded, but only at a greater depth. The record now holds this
    /// request's depth, and the request is worth scheduling.
    Shallower,
    /// Recorded at this depth or a smaller one: a duplicate.
    Repeat,
}

impl Sighting {
    /// The verdict for a request at `depth` against a record holding
    /// `recorded`, or no record at all.
    ///
    /// The one rule both duplicate sets apply: [`MemoryDupeFilter`] here,
    /// and the `queue_seen` table's conditional update in `sqlite/`,
    /// whose depth comparison is this one.
    #[must_use]
    pub fn of(recorded: Option<u32>, depth: u32) -> Self {
        match recorded {
            None => Self::New,
            Some(recorded) if depth < recorded => Self::Shallower,
            Some(_) => Self::Repeat,
        }
    }

    /// Whether this sighting is a duplicate, one a scheduler rejects unless
    /// the request is marked `dont_filter`.
    #[must_use]
    pub fn is_repeat(self) -> bool {
        self == Self::Repeat
    }
}

/// Remembers which requests have been seen, and at what depth, so each is
/// fetched at the smallest depth the crawl reaches it by, and otherwise
/// once.
///
/// Schedulers call [`DupeFilter::seen`] for every request, including those
/// marked `dont_filter`, so the record is complete even when the verdict is
/// ignored.
///
/// The trait is `async` (via `#[async_trait]`, explained in `mod.rs`) even
/// though the in-memory implementation never waits on anything, so that a
/// filter backed by a network service, a Redis set for instance, fits the
/// same interface without changing the scheduler.
#[async_trait]
pub trait DupeFilter: Send + Sync {
    /// Records `request` at its depth and says what the sighting was; see
    /// [`Sighting`].
    ///
    /// Note the two jobs in one call: it both records and tests. Doing them
    /// separately would open a window in which two workers each see "not
    /// yet" and both enqueue the same request. A filter over a shared store
    /// lowers a recorded depth with one conditional write (`WHERE depth >
    /// $depth`) for the same reason, never a read and then a write.
    async fn seen(&self, request: &Request) -> Sighting;

    /// Number of distinct requests recorded.
    async fn len(&self) -> usize;

    /// Whether nothing has been recorded yet.
    async fn is_empty(&self) -> bool {
        self.len().await == 0
    }
}

/// In-process duplicate filter keyed by [`Request::fingerprint`].
///
/// `#[derive(Debug, Default)]` asks the compiler to generate two trait
/// implementations: `Debug` (so the value prints with `{:?}`) and `Default`
/// (a constructor giving an empty set). Both work because every field's
/// type already implements them.
#[derive(Debug, Default)]
pub struct MemoryDupeFilter {
    /// The fingerprints recorded so far, the depth of each, and the order
    /// they arrived in.
    ///
    /// A `std::sync::Mutex` is used rather than `tokio::sync::Mutex` because
    /// the lock is held for a single insert, which never blocks on I/O and
    /// never crosses an `.await`; the standard mutex is cheaper and does not
    /// require the caller to be inside an async task.
    seen: Mutex<Recent>,
    /// How many fingerprints to keep, or `None` for unlimited.
    capacity: Option<NonZeroUsize>,
}

/// The fingerprints with their smallest depths, plus the order they were
/// added in.
///
/// The map answers "have I seen this, and how deep"; the queue answers
/// "which is oldest", which is what a bounded filter needs in order to forget
/// something. Both hold the same keys, so they are kept in one struct and
/// changed together: adding to one without the other is the bug this shape
/// exists to prevent.
#[derive(Debug, Default)]
struct Recent {
    /// Membership, and the smallest depth each fingerprint was offered at.
    depths: HashMap<blake3::Hash, u32>,
    /// Arrival order, oldest first.
    order: VecDeque<blake3::Hash>,
}

impl MemoryDupeFilter {
    /// Creates an unbounded filter.
    ///
    /// Fine for a crawl that ends. A crawl that does not should use
    /// [`MemoryDupeFilter::with_capacity`], because this one grows by an
    /// entry for every distinct URL and never gives one back.
    ///
    /// `#[must_use]` makes the compiler warn if a caller builds a filter and
    /// then ignores it, which is almost always a bug.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a filter that remembers at most `capacity` fingerprints.
    ///
    /// Past the limit the oldest is forgotten, so a URL seen long ago may be
    /// fetched once more. That is the right trade for a crawl that runs for
    /// days: a little repeated work rather than memory that only grows. A
    /// capacity of zero means unlimited.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            seen: Mutex::new(Recent::default()),
            capacity: NonZeroUsize::new(capacity),
        }
    }
}

#[async_trait]
impl DupeFilter for MemoryDupeFilter {
    /// Records the request's fingerprint at its depth, keeping the smaller
    /// of that and any depth already recorded, and says which it was.
    async fn seen(&self, request: &Request) -> Sighting {
        // Compute the hash before taking the lock so the critical section is
        // as short as possible; other workers are waiting on it.
        let fingerprint = request.fingerprint();
        let depth = request.depth();
        // `lock()` returns a `Result` that is `Err` only if another thread
        // panicked while holding the lock (the mutex is then "poisoned").
        // A poisoned map is still a valid map, so we recover it with
        // `PoisonError::into_inner` instead of propagating a panic.
        // `unwrap_or_else` calls that function only in the error case.
        //
        // `seen` is a `MutexGuard`, a smart pointer that unlocks the mutex
        // automatically when it goes out of scope at the end of the function.
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let sighting = Sighting::of(seen.depths.get(&fingerprint).copied(), depth);
        match sighting {
            // The record is as shallow as this sighting, or more: keep it.
            Sighting::Repeat => return sighting,
            // Lower it. The URL keeps its place in the arrival order.
            Sighting::Shallower => {
                seen.depths.insert(fingerprint, depth);
                return sighting;
            }
            Sighting::New => {
                seen.depths.insert(fingerprint, depth);
                seen.order.push_back(fingerprint);
            }
        }
        // Forget the oldest while over the limit. A `while` rather than an
        // `if` so a filter built around a smaller limit than it already holds
        // settles to the limit rather than shrinking by one per insert.
        if let Some(capacity) = self.capacity {
            while seen.order.len() > capacity.get() {
                if let Some(oldest) = seen.order.pop_front() {
                    seen.depths.remove(&oldest);
                }
            }
        }
        sighting
    }

    /// Number of fingerprints stored.
    async fn len(&self) -> usize {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .depths
            .len()
    }
}

#[cfg(test)]
mod tests {

    /// Proves the bounded filter forgets the oldest fingerprint rather than
    /// growing for ever.
    ///
    /// Unbounded is right for a crawl that ends and wrong for one that does
    /// not: the set grows by an entry for every distinct URL and never gives
    /// one back, so a `run_forever` poller dies of it eventually. Past the
    /// limit the oldest is forgotten, which means a URL seen long ago may be
    /// fetched once more. That is the trade, and this test pins both halves.
    #[tokio::test]
    async fn a_bounded_filter_forgets_the_oldest() -> crate::Result<()> {
        let filter = MemoryDupeFilter::with_capacity(2);
        let first = Request::get("https://example.com/1")?;
        let second = Request::get("https://example.com/2")?;
        let third = Request::get("https://example.com/3")?;

        assert_eq!(filter.seen(&first).await, Sighting::New, "the first is new");
        assert_eq!(filter.seen(&second).await, Sighting::New);
        assert_eq!(
            filter.seen(&first).await,
            Sighting::Repeat,
            "and is remembered while it fits"
        );

        // The third pushes the oldest out. `first` was touched again above,
        // but the queue records arrival, not use, so `first` is still oldest.
        assert_eq!(filter.seen(&third).await, Sighting::New);
        assert_eq!(filter.len().await, 2, "the filter stays at its capacity");
        assert_eq!(
            filter.seen(&first).await,
            Sighting::New,
            "the oldest is forgotten, so its URL may be fetched once more"
        );
        Ok(())
    }

    /// Proves an unbounded filter still remembers everything, so the default
    /// for a crawl that ends is unchanged.
    #[tokio::test]
    async fn an_unbounded_filter_keeps_everything() -> crate::Result<()> {
        let filter = MemoryDupeFilter::with_capacity(0);
        for index in 0..100 {
            let request = Request::get(&format!("https://example.com/{index}"))?;
            assert_eq!(filter.seen(&request).await, Sighting::New);
        }
        assert_eq!(filter.len().await, 100);
        let first = Request::get("https://example.com/0")?;
        assert_eq!(filter.seen(&first).await, Sighting::Repeat);
        Ok(())
    }

    use super::*;
    use crate::error::Result;

    /// Proves that the filter is keyed by the normalised fingerprint, not
    /// the raw URL text: two URLs whose only difference is query-parameter
    /// order are treated as one request, the first sighting is reported as
    /// new, the second as a repeat, and only one entry is stored.
    #[tokio::test]
    async fn reports_second_sighting() -> Result<()> {
        let filter = MemoryDupeFilter::new();
        // Same page, parameters spelled in a different order.
        let request = Request::get("https://example.com/?a=1&b=2")?;
        let same = Request::get("https://example.com/?b=2&a=1")?;
        assert_eq!(filter.seen(&request).await, Sighting::New);
        assert_eq!(filter.seen(&same).await, Sighting::Repeat);
        assert_eq!(filter.len().await, 1);
        Ok(())
    }

    /// Proves the record keeps the smallest depth a URL was offered at: a
    /// sighting at a strictly smaller depth is accepted and lowers the
    /// record, while one at the same or a greater depth, before or after
    /// that, is a duplicate.
    ///
    /// When the record held no depth, the first sighting fixed it, and a page
    /// a longer path reached first kept that path's depth; under a depth
    /// limit its links were cut although the shortest path reached them.
    #[tokio::test]
    async fn a_shallower_sighting_lowers_the_record() -> Result<()> {
        let filter = MemoryDupeFilter::new();
        let at = |depth: u32| -> Result<Request> {
            let mut request = Request::get("https://example.com/c")?;
            request.set_depth(depth);
            Ok(request)
        };
        assert_eq!(filter.seen(&at(3)?).await, Sighting::New);
        assert_eq!(filter.seen(&at(3)?).await, Sighting::Repeat, "same depth");
        assert_eq!(filter.seen(&at(4)?).await, Sighting::Repeat, "deeper");
        assert_eq!(filter.seen(&at(2)?).await, Sighting::Shallower);
        assert_eq!(
            filter.seen(&at(2)?).await,
            Sighting::Repeat,
            "the record now holds 2, so 2 again is a duplicate"
        );
        assert_eq!(filter.seen(&at(3)?).await, Sighting::Repeat);
        assert_eq!(filter.len().await, 1, "still one URL");
        Ok(())
    }
}
