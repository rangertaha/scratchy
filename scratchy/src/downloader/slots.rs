//! Per-domain concurrency limits and politeness delays.
//!
//! A crawler that opens a hundred connections to one small website is
//! indistinguishable from an attack. Scrapy solves this with "download
//! slots": one slot per host, each allowing a bounded number of concurrent
//! requests and a minimum gap between them. `SlotManager` is that idea.
//!
//! # How it works
//!
//! Each host gets a `Slot` on first sight. A slot counts the downloads to
//! the host in flight, at most `per_domain`, and keeps the time of the last
//! one released, so the next waits until the delay has passed: the
//! manager's, or the request's own when that is longer (its origin's
//! `robots.txt` `Crawl-delay`, which the robots middleware fills in).
//! `acquire` returns a [`SlotPermit`]; the caller holds it for the
//! duration of the download and drops it when done, which gives the place
//! back.
//!
//! # In the order the queue handed them out
//!
//! The engine numbers each request as the queue hands it out
//! (`request::HANDED_OUT_KEY`), and a slot lets its waiters go lowest number
//! first, not in the order they reached it: with no delay owed, the first
//! `per_domain` less those in flight, and owed one, the first of the queue
//! once the delay has passed. A crawl hands out many requests
//! at once, and each passes the downloader middlewares on a task of its own:
//! every one waits there for its origin's `robots.txt`, and the runtime
//! wakes them in no fixed order. A slot that served them as they came
//! fetched a spider's start URLs in that order, not the one listed, so a
//! feed listed first could be fetched last. A request with no number (the
//! `robots.txt` fetch itself) goes before any numbered one.
//!
//! The engine reserves each request's place as it hands it out
//! (`Downloader::reserve_place`, [`SlotManager::hold_place`]), before its task
//! runs, so with no delay owed a request that reaches a free slot still
//! waits for one handed out before it and not yet arrived, when that one
//! would take the last free place. Owed a delay, the first of the queue
//! goes, a place reserved ahead waited for one delay from the waiter's
//! arrival and no longer: one slower than that is a request stuck in a
//! middleware, and the host is not held up behind it. A request with no
//! number counts the delay from when it completes, not from when it went
//! out: the start requests waiting on the `robots.txt` fetch arrive only
//! once it is done, and a delay counted from its send could have passed by
//! then. The engine gives a place up when the request's download is over,
//! whatever came of it: refused by `robots.txt`, served from the cache,
//! failed.
//!
//! # Where this sits in a crawl
//!
//! `HttpDownloader::fetch` in `http.rs` calls `acquire` before sending and
//! keeps the permit alive until the body has been read. Nothing else calls
//! into this file. The limits come from `Settings`
//! (`concurrent_requests_per_domain` and `download_delay`).
//!
//! # Rust notes for newcomers
//!
//! A slot's state is behind a `std::sync::Mutex`, held only to read or
//! change it, never across an `.await`: a blocking mutex held across one
//! would stall the whole thread. A waiter that cannot go yet waits outside
//! the lock, on the slot's `Notify` (woken when the state changes) or on a
//! timer (when the delay will have passed), and looks again.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
// `tokio::time::Instant` rather than `std::time::Instant`: it derefs to the
// standard one but also obeys tokio's paused test clock, and it is the type
// `tokio::time::sleep_until` expects.
use tokio::time::Instant;

use crate::error::Result;

/// What a slot knows of its host, behind the slot's lock.
#[derive(Default)]
struct Gate {
    /// Downloads to the host in flight: permits handed out and not dropped.
    in_use: usize,
    /// The requests waiting, by their hand-out number and then their
    /// arrival here; the first goes next.
    waiting: BTreeSet<(u64, u64)>,
    /// When the last request to this host was released to go, or `None`
    /// before the first one.
    last_request: Option<Instant>,
}

/// The throttling state for one host.
struct Slot {
    /// In flight, waiting and last released; see [`Gate`].
    gate: Mutex<Gate>,
    /// Woken whenever the gate changes: a permit given back, a waiter gone.
    changed: Notify,
    /// How many requests have reached the slot, which orders two of one
    /// hand-out number.
    arrivals: AtomicU64,
    /// When the slot was created.
    ///
    /// The sweep needs an age even for a slot that has never released a
    /// request. Without this, such a slot looks brand new for ever and is
    /// never collected.
    created_at: Instant,
    /// The longest delay, in milliseconds, a request to this host has asked
    /// for on top of the manager's (a `robots.txt` `Crawl-delay`), which the
    /// sweep owes the host as it owes it the manager's own.
    longest_ms: AtomicU64,
}

impl Slot {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One download's place in its host's slot, given back when dropped.
///
/// An RAII guard: the caller does not call any "release" method; letting
/// the permit go out of scope is the release. Forgetting to keep it alive
/// (`let _ = ...` instead of `let _permit = ...`) would release it
/// immediately and defeat the limit.
pub struct SlotPermit {
    slot: Arc<Slot>,
    /// Whether the request has no hand-out number: one no scheduler handed
    /// out, the `robots.txt` fetch among them, whose delay runs from when
    /// it completes (see `Drop`).
    unnumbered: bool,
    /// How much longer the request waited than the manager's own delay
    /// would have kept it: the wait its own delay (a `Crawl-delay`) cost.
    crawl_delayed: Duration,
}

impl SlotPermit {
    /// How much longer the request waited for its slot than the manager's
    /// own delay would have kept it: the time its origin's `Crawl-delay`
    /// cost it.
    #[must_use]
    pub fn crawl_delayed(&self) -> Duration {
        self.crawl_delayed
    }
}

impl Drop for SlotPermit {
    /// Gives the place back. A request no scheduler handed out stamps the
    /// host's last request here, at its completion: the requests waiting
    /// on it (every one waiting for its origin's `robots.txt`) cannot
    /// arrive before it is done, so a delay counted from its send could
    /// have passed by then and let them go in the order the runtime woke
    /// them.
    fn drop(&mut self) {
        let mut gate = self.slot.gate();
        gate.in_use -= 1;
        if self.unnumbered {
            gate.last_request = Some(Instant::now());
        }
        drop(gate);
        self.slot.changed.notify_waiters();
    }
}

/// A request's place among its slot's waiters, taken out when dropped: when
/// it goes, and when its `acquire` is cancelled while it waits.
struct Waiter<'a> {
    slot: &'a Slot,
    key: (u64, u64),
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        if self.slot.gate().waiting.remove(&self.key) {
            self.slot.changed.notify_waiters();
        }
    }
}

/// A place kept among a slot's waiters for a request handed out and not yet
/// at the slot ([`SlotManager::hold_place`]), taken out when dropped if the
/// request's `acquire` has not already taken it.
pub struct SlotReservation {
    slot: Arc<Slot>,
    key: (u64, u64),
}

impl Drop for SlotReservation {
    fn drop(&mut self) {
        if self.slot.gate().waiting.remove(&self.key) {
            self.slot.changed.notify_waiters();
        }
    }
}

/// Hands out permits so that no domain sees more than the configured number
/// of concurrent requests, and at least `delay` passes between two requests
/// to the same domain, in the order the queue handed them out.
pub struct SlotManager {
    /// Permits per host, at least 1.
    per_domain: usize,
    /// Minimum gap between two requests to the same host; zero for none
    /// unless a request asks for one.
    delay: Duration,
    /// One slot per host, created on first use. `Arc<Slot>` so that a slot
    /// can be handed out and used after the map lock is released.
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// How long an unused slot is kept, or `None` to keep every slot for the
    /// life of the crawl.
    ///
    /// A crawl that wanders across hosts creates one slot per host it ever
    /// touches. For a crawl that ends, that is nothing. For one that runs
    /// for days it is a leak that grows with the web rather than with the
    /// work.
    idle_lifetime: Option<Duration>,
    /// Slots created since the last sweep, so sweeping is amortised rather
    /// than done on every request.
    since_sweep: Mutex<usize>,
}

/// How many new slots may be created before the map is swept for idle ones.
///
/// Sweeping walks the map, so doing it per request would make a cheap
/// lookup linear in the number of hosts. Doing it every so often keeps the
/// map bounded without putting a walk on the hot path.
const SWEEP_EVERY: usize = 64;

impl SlotManager {
    /// Creates a manager allowing `per_domain` concurrent requests per host
    /// with `delay` between consecutive requests.
    #[must_use]
    pub fn new(per_domain: usize, delay: Duration) -> Self {
        Self::with_idle_lifetime(per_domain, delay, None)
    }

    /// Creates a manager that also drops a host's slot once it has been
    /// unused for `idle_lifetime`.
    ///
    /// A slot is only dropped when nothing holds it and its host has been
    /// quiet for longer than both this lifetime and the politeness delay.
    /// The delay has to come into it: dropping a slot forgets when that host
    /// was last spoken to, so the replacement lets the next request go
    /// immediately, and with a delay longer than the lifetime that would be
    /// the crawler breaking its own promise to the site rather than merely
    /// rebuilding a structure.
    #[must_use]
    pub fn with_idle_lifetime(
        per_domain: usize,
        delay: Duration,
        idle_lifetime: Option<Duration>,
    ) -> Self {
        Self {
            // A limit of zero would block every fetch forever, so a
            // misconfigured 0 is bumped to 1 rather than hanging the crawl
            // silently.
            per_domain: per_domain.max(1),
            delay,
            slots: Mutex::new(HashMap::new()),
            idle_lifetime,
            since_sweep: Mutex::new(0),
        }
    }

    /// Drops slots that nothing is using and that have been quiet for longer
    /// than the idle lifetime.
    ///
    /// "Nothing is using it" is two tests, and both are needed. The strong
    /// count tells us no request is holding or waiting on the slot right
    /// now; the gate tells us no download is in flight on it. A slot that
    /// fails either test is left alone, so an in-flight request can never
    /// have its throttling forgotten underneath it.
    fn sweep(&self, now: Instant) {
        let Some(lifetime) = self.idle_lifetime else {
            return;
        };
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|_, slot| {
            if Arc::strong_count(slot) > 1 {
                return true;
            }
            let gate = slot.gate();
            if gate.in_use > 0 || !gate.waiting.is_empty() {
                return true;
            }
            // A slot that never released a request is aged from its
            // creation, not treated as new for ever.
            //
            // The threshold is the longest of the idle lifetime, the
            // politeness delay and the longest delay a request asked for,
            // because dropping a slot forgets when that host was last spoken
            // to: the replacement starts with no timestamp and lets the next
            // request go at once. With a delay longer than the lifetime that
            // is not a rebuild, it is the crawler quietly breaking its own
            // promise to the site.
            let asked = Duration::from_millis(slot.longest_ms.load(Ordering::Relaxed));
            let threshold = lifetime.max(self.delay).max(asked);
            now.duration_since(gate.last_request.unwrap_or(slot.created_at)) < threshold
        });
    }

    /// Returns the slot for `domain`, creating it on first sight.
    fn slot(&self, domain: &str) -> Arc<Slot> {
        // Lock the map. `PoisonError::into_inner` recovers the map if a
        // thread panicked while holding the lock; the map is still valid.
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        // `entry(key).or_insert_with(closure)` is the idiomatic "get or
        // create": it looks the key up once and only runs the closure if the
        // key is absent. `Arc::clone` returns a second handle to the same
        // slot, so the map lock can be released while the caller uses it.
        let mut created = false;
        let slot = Arc::clone(slots.entry(domain.to_owned()).or_insert_with(|| {
            created = true;
            Arc::new(Slot {
                gate: Mutex::new(Gate::default()),
                changed: Notify::new(),
                arrivals: AtomicU64::new(0),
                created_at: Instant::now(),
                longest_ms: AtomicU64::new(0),
            })
        }));
        // Release the map lock before sweeping, which takes it again.
        drop(slots);
        if created && self.idle_lifetime.is_some() {
            let mut since = self
                .since_sweep
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *since += 1;
            if *since >= SWEEP_EVERY {
                *since = 0;
                drop(since);
                self.sweep(Instant::now());
            }
        }
        slot
    }

    /// Keeps a place in `domain`'s slot for the request handed out as number
    /// `handed_out`, from now until its `acquire` takes it or the
    /// reservation is dropped: no request handed out after it goes before
    /// it meanwhile. `None` for a request with no number (0), which waits
    /// for no one.
    #[must_use]
    pub fn hold_place(&self, domain: &str, handed_out: u64) -> Option<SlotReservation> {
        if handed_out == 0 {
            return None;
        }
        let slot = self.slot(domain);
        let key = (handed_out, 0);
        slot.gate().waiting.insert(key);
        Some(SlotReservation { slot, key })
    }

    /// Waits for a place in `domain`'s slot, and gives it: once fewer than
    /// `per_domain` downloads to the host are in flight, the delay has passed
    /// since the last one went (the manager's, or `at_least` when that is
    /// longer: a request's own, the `Crawl-delay` of its origin's
    /// `robots.txt`), and no waiter handed out before this one, by
    /// `handed_out`, is still waiting. The permit is given back when dropped.
    ///
    /// # Errors
    ///
    /// None today; the signature keeps the downloader's `?`.
    pub async fn acquire(
        &self,
        domain: &str,
        at_least: Duration,
        handed_out: u64,
    ) -> Result<SlotPermit> {
        let slot = self.slot(domain);
        let delay = self.delay.max(at_least);
        if !at_least.is_zero() {
            let asked = u64::try_from(at_least.as_millis()).unwrap_or(u64::MAX);
            slot.longest_ms.fetch_max(asked, Ordering::Relaxed);
        }
        // Its place among the waiters, by its number and its arrival here
        // (counted from 1): the one reserved for it when it was handed out,
        // `(handed_out, 0)`, is taken over, keeping its rank.
        let key = (
            handed_out,
            slot.arrivals.fetch_add(1, Ordering::Relaxed) + 1,
        );
        {
            let mut gate = slot.gate();
            gate.waiting.remove(&(handed_out, 0));
            gate.waiting.insert(key);
        }
        let waiter = Waiter { slot: &slot, key };
        let arrived = Instant::now();
        loop {
            // Registered before the gate is read, so a change made between
            // the read and the wait still wakes this one.
            let changed = slot.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let ready_at = {
                let mut gate = slot.gate();
                let free = self.per_domain.saturating_sub(gate.in_use);
                let now = Instant::now();
                let ready = gate.last_request.map_or(now, |last| last + delay).max(now);
                let mut ahead = gate.waiting.range(..key);
                // With no delay owed, the first `free` of the host's queue
                // go, a request handed out before this one and still on its
                // way counted. Owed one, the first of the queue goes once it
                // has passed, its place reserved in the order handed out; a
                // request ahead still on its way is waited for one delay
                // from this one's arrival, and no longer, so a request stuck
                // in a middleware does not hold up its host.
                let (turn, at) = if delay.is_zero() {
                    (ahead.count() < free, ready)
                } else if free == 0 || ahead.any(|(_, arrival)| *arrival > 0) {
                    (false, ready)
                } else if gate.waiting.first() == Some(&key) {
                    (true, ready)
                } else {
                    (true, ready.max(arrived + delay))
                };
                if turn && at <= now {
                    // Past when the manager's own delay would have let it
                    // go, the wait was the request's own.
                    let own = gate
                        .last_request
                        .map_or(arrived, |last| last + self.delay)
                        .max(arrived);
                    let crawl_delayed = if at_least > self.delay {
                        now.saturating_duration_since(own)
                    } else {
                        Duration::ZERO
                    };
                    gate.in_use += 1;
                    // Stamp the release time, so the delay is measured from
                    // when the previous request actually went out.
                    gate.last_request = Some(now);
                    drop(gate);
                    // Its place among the waiters goes with the guard, which
                    // wakes the next.
                    drop(waiter);
                    return Ok(SlotPermit {
                        slot: Arc::clone(&slot),
                        unnumbered: handed_out == 0,
                        crawl_delayed,
                    });
                }
                turn.then_some(at)
            };
            match ready_at {
                Some(ready) => {
                    tokio::select! {
                        () = tokio::time::sleep_until(ready) => {}
                        () = &mut changed => {}
                    }
                }
                None => changed.await,
            }
        }
    }

    /// Number of domains seen so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether no domain has been seen yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves an idle host's slot is dropped, and a busy one is not.
    ///
    /// One slot per host ever touched is a leak that grows with the web
    /// rather than with the work: a crawl that wanders across hosts for days
    /// accumulates a semaphore, a mutex and a host name for each. Dropping
    /// one that nothing is using costs only the politeness delay it had
    /// already served, but dropping one that is in use would forget a host's
    /// throttling underneath a live download, which is why the sweep tests
    /// both the handle count and the permits.
    #[tokio::test]
    async fn an_idle_slot_is_dropped_and_a_busy_one_is_not() -> Result<()> {
        let manager =
            SlotManager::with_idle_lifetime(2, Duration::ZERO, Some(Duration::from_mins(1)));

        // One host used and finished with.
        drop(manager.acquire("quiet.test", Duration::ZERO, 0).await?);
        // One host with a download still in flight, so its permit is out.
        let busy = manager.acquire("busy.test", Duration::ZERO, 0).await?;
        assert_eq!(manager.len(), 2);

        // Sweeping now changes nothing: neither has been quiet long enough.
        manager.sweep(Instant::now());
        assert_eq!(manager.len(), 2, "a slot used a moment ago is not idle");

        // An hour later the quiet one goes and the busy one stays.
        manager.sweep(Instant::now() + Duration::from_hours(1));
        assert_eq!(
            manager.len(),
            1,
            "the idle slot must be dropped and the in-flight one kept"
        );
        drop(busy);

        // With the permit back, the busy host's slot is collectable too.
        manager.sweep(Instant::now() + Duration::from_hours(1));
        assert_eq!(manager.len(), 0);
        Ok(())
    }

    /// Proves a slot is not dropped while its politeness delay is still
    /// running, even when the idle lifetime has passed.
    ///
    /// Dropping a slot forgets when its host was last spoken to, and the
    /// replacement lets the next request go at once. With a delay longer
    /// than the lifetime, an eager sweep therefore sends a request sooner
    /// than the configured delay allows: the crawler breaking its own
    /// promise to the site, silently.
    #[tokio::test]
    async fn a_slot_is_kept_while_its_delay_is_still_running() -> Result<()> {
        // Ten-minute delay, five-minute idle lifetime: the pair that makes
        // the sweep and the promise disagree.
        let manager = SlotManager::with_idle_lifetime(
            1,
            Duration::from_mins(10),
            Some(Duration::from_mins(5)),
        );
        drop(manager.acquire("slow.test", Duration::ZERO, 0).await?);

        // Past the lifetime but inside the delay: the slot must stay, or the
        // next request to this host goes out early.
        manager.sweep(Instant::now() + Duration::from_secs(400));
        assert_eq!(
            manager.len(),
            1,
            "the slot still owes this host the rest of its delay"
        );

        // Past both: now it is genuinely idle.
        manager.sweep(Instant::now() + Duration::from_secs(700));
        assert_eq!(manager.len(), 0);
        Ok(())
    }

    /// Proves a request's own least delay, a `robots.txt` `Crawl-delay`,
    /// spaces it from the request before it when it is longer than the
    /// manager's delay, and the manager's delay when it is shorter.
    #[tokio::test(start_paused = true)]
    async fn a_requests_own_delay_is_kept_when_it_is_longer() -> Result<()> {
        let manager = SlotManager::new(4, Duration::from_millis(40));
        let start = Instant::now();
        drop(
            manager
                .acquire("a.test", Duration::from_millis(100), 0)
                .await?,
        );
        drop(
            manager
                .acquire("a.test", Duration::from_millis(100), 0)
                .await?,
        );
        let first = start.elapsed();
        assert!(first >= Duration::from_millis(100), "{first:?}");
        drop(
            manager
                .acquire("a.test", Duration::from_millis(10), 0)
                .await?,
        );
        let second = start.elapsed().saturating_sub(first);
        assert!(
            second >= Duration::from_millis(40) && second < Duration::from_millis(100),
            "the manager's delay, not the shorter one asked: {second:?}"
        );

        // With no delay of its own, the manager keeps the request's, and
        // says what it cost.
        let manager = SlotManager::new(4, Duration::ZERO);
        let start = Instant::now();
        let first = manager
            .acquire("b.test", Duration::from_millis(70), 0)
            .await?;
        assert_eq!(first.crawl_delayed(), Duration::ZERO, "nothing before it");
        drop(first);
        let second = manager
            .acquire("b.test", Duration::from_millis(70), 0)
            .await?;
        assert!(start.elapsed() >= Duration::from_millis(70));
        assert!(
            second.crawl_delayed() >= Duration::from_millis(70),
            "{:?}",
            second.crawl_delayed()
        );
        Ok(())
    }

    /// Proves a slot is kept while the longest delay a request asked of it
    /// is still running, as it is for the manager's own delay.
    #[tokio::test]
    async fn a_slot_is_kept_while_a_requests_own_delay_runs() -> Result<()> {
        let manager =
            SlotManager::with_idle_lifetime(1, Duration::ZERO, Some(Duration::from_mins(5)));
        drop(
            manager
                .acquire("slow.test", Duration::from_mins(10), 0)
                .await?,
        );
        manager.sweep(Instant::now() + Duration::from_secs(400));
        assert_eq!(manager.len(), 1, "the slot still owes this host its delay");
        manager.sweep(Instant::now() + Duration::from_secs(700));
        assert_eq!(manager.len(), 0);
        Ok(())
    }

    /// Proves a slot lets its waiters go in the order they were handed out,
    /// not the order they reached it, and a request with no number first:
    /// requests reaching a busy slot, the last handed out first, go lowest
    /// number first once it frees.
    #[tokio::test(start_paused = true)]
    async fn waiters_go_in_the_order_they_were_handed_out() -> Result<()> {
        let manager = Arc::new(SlotManager::new(1, Duration::from_millis(10)));
        let busy = manager.acquire("a.test", Duration::ZERO, 1).await?;
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for handed_out in [6, 5, 4, 3, 2, 0] {
            let (manager, order) = (Arc::clone(&manager), Arc::clone(&order));
            tasks.push(tokio::spawn(async move {
                let permit = manager
                    .acquire("a.test", Duration::ZERO, handed_out)
                    .await?;
                order
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(handed_out);
                drop(permit);
                Ok::<(), crate::error::Error>(())
            }));
            // Each reaches the slot before the next is spawned.
            tokio::task::yield_now().await;
        }
        drop(busy);
        for task in tasks {
            task.await
                .map_err(|err| crate::error::Error::other(err.to_string()))??;
        }
        assert_eq!(
            *order.lock().unwrap_or_else(PoisonError::into_inner),
            [0, 2, 3, 4, 5, 6]
        );
        Ok(())
    }

    /// Proves a place reserved for a request handed out earlier holds a free
    /// slot for it: a request handed out after it that reaches the slot
    /// first waits until the reserved one has gone, or its reservation is
    /// given up unused.
    #[tokio::test(start_paused = true)]
    async fn a_reserved_place_goes_first_however_late_it_arrives() -> Result<()> {
        let manager = Arc::new(SlotManager::new(1, Duration::ZERO));
        let first = manager.hold_place("a.test", 1);
        let second = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.acquire("a.test", Duration::ZERO, 2).await.map(drop) }
        });
        tokio::task::yield_now().await;
        assert!(!second.is_finished(), "number 2 must wait for number 1");
        let permit = manager.acquire("a.test", Duration::ZERO, 1).await?;
        drop(first);
        tokio::task::yield_now().await;
        assert!(
            !second.is_finished(),
            "the slot is number 1's until it is done"
        );
        drop(permit);
        second
            .await
            .map_err(|err| crate::error::Error::other(err.to_string()))??;

        // A reservation given up unused lets the next go.
        let unused = manager.hold_place("a.test", 3);
        let fourth = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.acquire("a.test", Duration::ZERO, 4).await.map(drop) }
        });
        tokio::task::yield_now().await;
        assert!(!fourth.is_finished());
        drop(unused);
        fourth
            .await
            .map_err(|err| crate::error::Error::other(err.to_string()))??;
        assert!(manager.hold_place("a.test", 0).is_none());
        Ok(())
    }

    /// Proves that, owed a delay, a place reserved ahead is waited for, and
    /// for one delay from the waiter's arrival only: a request stuck on its
    /// way does not hold up its host; and that an unnumbered request (the
    /// `robots.txt` fetch) starts the delay when it completes.
    #[tokio::test(start_paused = true)]
    async fn owed_a_delay_a_reservation_ahead_is_waited_for_one_delay() -> Result<()> {
        let delay = Duration::from_millis(100);
        let manager = Arc::new(SlotManager::new(1, delay));
        let robots = manager.acquire("a.test", Duration::ZERO, 0).await?;
        let start = Instant::now();
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(robots);
        let first = manager.acquire("a.test", Duration::ZERO, 1).await?;
        let waited = start.elapsed();
        assert!(
            waited >= Duration::from_millis(400),
            "counted from the robots fetch's completion at 300 ms: {waited:?}"
        );
        drop(first);
        // Number 2 never arrives; number 3 goes one delay after it came.
        let stuck = manager.hold_place("a.test", 2);
        let third = manager.acquire("a.test", Duration::ZERO, 3).await?;
        drop((third, stuck));
        Ok(())
    }

    /// Proves a waiter whose `acquire` is dropped while it waits leaves the
    /// slot's waiters, so the one after it is not held behind it.
    #[tokio::test(start_paused = true)]
    async fn a_cancelled_waiter_holds_up_no_one() -> Result<()> {
        let manager = Arc::new(SlotManager::new(1, Duration::ZERO));
        let busy = manager.acquire("a.test", Duration::ZERO, 1).await?;
        let first = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.acquire("a.test", Duration::ZERO, 2).await.map(drop) }
        });
        tokio::task::yield_now().await;
        let second = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.acquire("a.test", Duration::ZERO, 3).await.map(drop) }
        });
        tokio::task::yield_now().await;
        first.abort();
        drop(busy);
        second
            .await
            .map_err(|err| crate::error::Error::other(err.to_string()))??;
        Ok(())
    }

    /// Proves a manager with no lifetime keeps every slot, so the default
    /// for a crawl that ends is unchanged.
    #[tokio::test]
    async fn without_a_lifetime_no_slot_is_dropped() -> Result<()> {
        let manager = SlotManager::with_idle_lifetime(2, Duration::ZERO, None);
        drop(manager.acquire("quiet.test", Duration::ZERO, 0).await?);
        manager.sweep(Instant::now() + Duration::from_hours(24));
        assert_eq!(manager.len(), 1);
        Ok(())
    }

    /// Proves that the limit is per host and that dropping the permit is
    /// what frees the slot. With one permit per domain, a second `acquire`
    /// for `a.test` must not complete while the first permit is alive, but
    /// `b.test` is unaffected. The 50 ms `timeout` turns "blocks forever"
    /// into an observable `Err` so the test can assert on it without
    /// hanging. On paused time it fires only once every task is waiting, so
    /// an `acquire` still able to finish always has.
    #[tokio::test(start_paused = true)]
    async fn limits_concurrency_per_domain() -> Result<()> {
        let manager = SlotManager::new(1, Duration::ZERO);
        let first = manager.acquire("a.test", Duration::ZERO, 0).await?;
        let other_domain = manager.acquire("b.test", Duration::ZERO, 0).await?;
        let blocked = tokio::time::timeout(
            Duration::from_millis(50),
            manager.acquire("a.test", Duration::ZERO, 0),
        )
        .await;
        assert!(
            blocked.is_err(),
            "second permit for the same domain must wait"
        );
        // Releasing the first permit unblocks the host.
        drop(first);
        let second = manager.acquire("a.test", Duration::ZERO, 0).await?;
        drop(second);
        drop(other_domain);
        // Two distinct hosts were seen, so two slots exist.
        assert_eq!(manager.len(), 2);
        Ok(())
    }

    /// Proves the politeness delay: even with plenty of permits (4), two
    /// back-to-back requests to the same host are spaced at least 40 ms
    /// apart. The first permit is dropped before the second `acquire` so
    /// that the delay, not the concurrency limit, is what causes the wait.
    /// The slots keep time with tokio, so the test runs on paused time and the
    /// delay is measured exactly, however busy the machine.
    #[tokio::test(start_paused = true)]
    async fn enforces_delay() -> Result<()> {
        let manager = SlotManager::new(4, Duration::from_millis(40));
        let start = Instant::now();
        let first = manager.acquire("a.test", Duration::ZERO, 0).await?;
        drop(first);
        let second = manager.acquire("a.test", Duration::ZERO, 0).await?;
        drop(second);
        assert!(start.elapsed() >= Duration::from_millis(40));
        Ok(())
    }
}
