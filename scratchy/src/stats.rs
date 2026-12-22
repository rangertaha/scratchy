//! Thread-safe crawl statistics, mirroring Scrapy's stats collector.
//!
//! # Where this fits in the crawl
//!
//! One `Stats` instance is created per crawl and shared through the
//! `CrawlContext` as an `Arc<Stats>`. Middlewares, pipelines, and above all
//! the engine (through `CrawlContext::emit`, see `context.rs`) increment named counters
//! as the crawl runs; the `LogStats` extension prints a few of them on each
//! heartbeat and the final `CrawlReport` includes the full snapshot.
//!
//! # Concurrency model
//!
//! Workers run on many tokio tasks at once, so the map of values lives
//! behind a `std::sync::Mutex`. Every public method takes `&self`, not
//! `&mut self`, which is what allows a shared `Arc<Stats>` to be updated
//! from anywhere; the mutex provides the exclusive access internally. Each
//! operation holds the lock for a few instructions only, so contention is
//! negligible and a plain (non-async) mutex is the right tool.
//!
//! # Value types
//!
//! Statistics are usually integers, but a few are floats (durations) or
//! text (start time, finish reason), hence the small `StatValue` enum.
//!
//! # Read next
//!
//! `context.rs` for where the engine's signals become most statistics,
//! `engine.rs` for where the snapshot ends up (`CrawlReport`).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

/// A single statistic value.
///
/// `#[serde(untagged)]` serialises each variant as its bare payload, so a
/// snapshot looks like `{"item_scraped_count": 12, "elapsed": 1.5}` rather
/// than `{"item_scraped_count": {"Int": 12}}`. On deserialisation serde tries
/// the variants in order until one fits, which is why `Int` comes before
/// `Float`: `12` should stay an integer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StatValue {
    /// A counter or gauge.
    Int(i64),
    /// A measurement, such as a duration in seconds.
    Float(f64),
    /// A label, such as a timestamp or reason.
    Text(String),
}

/// Human-readable rendering used by log lines and the crawl report.
/// Implementing `Display` also provides `to_string()` for free.
impl fmt::Display for StatValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(value) => write!(f, "{value}"),
            // Three decimals keeps durations readable without noise.
            Self::Float(value) => write!(f, "{value:.3}"),
            Self::Text(value) => f.write_str(value),
        }
    }
}

/// Lets `stats.set("k", 5_i64)` work: the `impl Into<StatValue>` bound on
/// `set` accepts any type with a `From` impl into `StatValue`.
impl From<i64> for StatValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

/// Converts a float measurement into a `StatValue`.
impl From<f64> for StatValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

/// Converts an owned string label into a `StatValue`.
impl From<String> for StatValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// Converts a string literal into a `StatValue`, copying it into a `String`.
impl From<&str> for StatValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

/// A snapshot of every statistic, keyed by name.
///
/// A `BTreeMap` keeps keys sorted, so a printed or serialised snapshot is
/// in a stable, readable order. A `HashMap` would be marginally faster but
/// would print in a different order on every run.
pub type StatsSnapshot = BTreeMap<String, StatValue>;

/// Collects counters and gauges from every component of a crawl.
///
/// `#[derive(Default)]` works because `Mutex<T>` is `Default` when `T` is,
/// giving an empty map.
#[derive(Debug, Default)]
pub struct Stats {
    /// The live values. Private so that every access goes through `with`,
    /// which is the only place the lock is taken.
    values: Mutex<StatsSnapshot>,
}

impl Stats {
    /// Creates an empty collector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `f` with the lock held and returns its result.
    ///
    /// Centralising the lock here means no public method can forget to
    /// take it or hold it too long. `impl FnOnce(&mut StatsSnapshot) -> R`
    /// accepts any closure that is called at most once and is given
    /// mutable access to the map; `R` is whatever the closure returns.
    fn with<R>(&self, f: impl FnOnce(&mut StatsSnapshot) -> R) -> R {
        // `lock()` returns `Err` if another thread panicked while holding
        // the lock ("poisoning"). The data is still there and a counter map
        // cannot be left in a harmful half-state, so recover it with
        // `PoisonError::into_inner` instead of propagating a panic into the
        // crawl. The guard unlocks automatically when it goes out of scope.
        let mut guard = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut guard)
    }

    /// Adds one to the integer statistic `key`.
    pub fn inc(&self, key: &str) {
        self.add(key, 1);
    }

    /// Adds `delta` to the integer statistic `key`, creating it at zero.
    ///
    /// If the key currently holds a float or text value it is replaced by
    /// `delta`, since adding to a label makes no sense.
    pub fn add(&self, key: &str, delta: i64) {
        self.with(|values| {
            // The entry API finds or inserts in one lookup. `key.to_owned()`
            // allocates the `String` key only when inserting a new entry.
            let entry = values.entry(key.to_owned()).or_insert(StatValue::Int(0));
            // `if let` with a mutable binding: `current` is a `&mut i64`
            // pointing into the enum, so it is updated in place. Saturating,
            // because callers pass counts clamped to `i64::MAX` and a byte
            // total can grow for the life of a crawl: a plain `+=` panicked
            // in a debug build and wrapped negative in a release one.
            if let StatValue::Int(current) = entry {
                *current = current.saturating_add(delta);
            } else {
                *entry = StatValue::Int(delta);
            }
        });
    }

    /// Sets `key` to `value`.
    pub fn set(&self, key: &str, value: impl Into<StatValue>) {
        // Convert before taking the lock so the critical section stays short.
        let value = value.into();
        self.with(|values| {
            values.insert(key.to_owned(), value);
        });
    }

    /// Sets `key` to `value` if it is larger than the current integer value.
    ///
    /// Useful for high-water marks such as the deepest depth reached.
    pub fn max(&self, key: &str, value: i64) {
        self.with(|values| {
            let entry = values
                .entry(key.to_owned())
                .or_insert(StatValue::Int(value));
            // A `match` with guards: the first arm only matches when the
            // stored value is smaller, the second covers the remaining
            // integer case, and `other` handles non-integer values.
            match entry {
                StatValue::Int(current) if *current < value => *current = value,
                StatValue::Int(_) => {}
                other => *other = StatValue::Int(value),
            }
        });
    }

    /// Reads a statistic.
    ///
    /// Returns an owned clone rather than a reference because a reference
    /// would have to outlive the lock, which the borrow checker forbids.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<StatValue> {
        self.with(|values| values.get(key).cloned())
    }

    /// Reads an integer statistic, defaulting to zero.
    ///
    /// Missing keys and non-integer values both read as `0`, which keeps
    /// log-line code free of `Option` handling.
    #[must_use]
    pub fn get_int(&self, key: &str) -> i64 {
        match self.get(key) {
            Some(StatValue::Int(value)) => value,
            _ => 0,
        }
    }

    /// Copies every statistic.
    ///
    /// Used for the final report and for periodic dumps. Cloning the whole
    /// map under the lock is cheap at the scale of a few hundred entries.
    #[must_use]
    pub fn snapshot(&self) -> StatsSnapshot {
        self.with(|values| values.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves that `inc` and `add` accumulate, `max` keeps the larger value
    /// and ignores a smaller one, `set` stores text, and unknown keys read
    /// as zero.
    #[test]
    fn counters_and_max() {
        let stats = Stats::new();
        stats.inc("a");
        stats.add("a", 4);
        stats.max("b", 3);
        stats.max("b", 1);
        stats.set("c", "x");
        assert_eq!(stats.get_int("a"), 5);
        assert_eq!(stats.get_int("b"), 3);
        assert_eq!(stats.get("c"), Some(StatValue::Text("x".into())));
        assert_eq!(stats.get_int("missing"), 0);
    }

    /// Proves a counter stops at `i64::MAX` rather than panicking or
    /// wrapping negative: callers clamp a count that does not fit to
    /// `i64::MAX`, and two of those used to overflow.
    #[test]
    fn a_counter_saturates() {
        let stats = Stats::new();
        stats.add("a", i64::MAX);
        stats.add("a", i64::MAX);
        stats.inc("a");
        assert_eq!(stats.get_int("a"), i64::MAX);
    }
}
