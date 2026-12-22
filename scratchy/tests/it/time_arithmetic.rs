//! No time arithmetic in any crate can panic, and a time is offset in one
//! place.
//!
//! # Why this file exists
//!
//! `jiff`'s `SignedDuration::from_hours`/`from_mins` constructors panic
//! past their range, and so do `Timestamp + SignedDuration` and `-` (as
//! `chrono`'s did, which gns used before). The counts they were given came
//! from the config file — the manual-run cooldown, the backoff — so
//! `manual_run_cooldown_mins = 9223372036854775807` killed every manual-run
//! request. In `service`, minutes are added through `cron::plus_minutes`,
//! spans through `cron::later`/`cron::earlier`, which hold the result to a
//! `Datetime`'s range; a crate without `service` uses `jiff`'s `checked_*`
//! and `try_*`.
//!
//! These scans once lived in the service's scheduling tests and read only
//! `service/src`, so a filtered run of the service's tests and the crawl
//! class scans both missed them, and unchecked arithmetic reached the full
//! gate. They read every workspace member's `src` now, with the other class
//! scans.
//!
//! # The rules
//!
//! Outside `#[cfg(test)]` code (the text after a file's first
//! `#[cfg(test)]` line), in every member's `src` but those [`NOT_SCANNED`]
//! names:
//!
//! * no panicking constructor given anything but a literal, no `+`/`-` of a
//!   duration's constructor, and no `+`/`-` on an instant just read
//!   (`Timestamp::now()`, `time::instant(..)`)
//!   ([`no_time_arithmetic_panics`]);
//! * no `SignedDuration::try_from(` (a standard library `Duration` made a
//!   `jiff` one, `None` past its range) outside [`OFFSETTER`]
//!   ([`no_time_offset_falls_back_to_none`]).
//!
//! # What the scan cannot see
//!
//! The operator rule reads text, so it also refuses `+ Duration::from_secs`
//! of a standard library `Duration`; write `checked_add` there. Arithmetic
//! on a time through a variable holding a duration, through `AddAssign`, or
//! a `Span` built with a unit method (`span.days(n)`), is not seen.

use crate::source;

use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use source::{NotScanned, member_roots};

/// The one file that offsets a time and holds it to its range.
const OFFSETTER: &str = "model/src/cron.rs";

/// The directories these scans do not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// Each scanned file, as its path from the workspace root and its code
/// before the first `#[cfg(test)]` line.
fn scanned_code() -> anyhow::Result<Vec<(String, String)>> {
    let mut code = Vec::new();
    for (prefix, root) in member_roots(&["src"], NOT_SCANNED)? {
        let mut files = Vec::new();
        rust_files(&root, &mut files)?;
        for file in files {
            let relative = file
                .strip_prefix(&root)?
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let before_tests = text.split("\n#[cfg(test)]").next().unwrap_or_default();
            code.push((format!("{prefix}/{relative}"), before_tests.to_owned()));
        }
    }
    ensure!(code.len() > 40, "the scan read only {} files", code.len());
    Ok(code)
}

/// No time arithmetic in a scanned crate can panic: a panicking
/// constructor given anything but a literal, `+`/`-` of a duration's
/// constructor, or `+`/`-` on an instant just read.
#[test]
fn no_time_arithmetic_panics() -> anyhow::Result<()> {
    let constructor = regex::Regex::new(r"SignedDuration::(?:from_hours|from_mins)\(([^)]*)\)")?;
    let operator = regex::Regex::new(r"[+-]\s*(?:jiff::)?(?:Duration|SignedDuration|Span)::")?;
    let shifted = regex::Regex::new(r"(?:Timestamp::now\(\)|time::instant\([^()]*\))\s*[+-][^=>]")?;
    let mut offenders = Vec::new();
    for (path, code) in scanned_code()? {
        for found in constructor.captures_iter(&code) {
            if found[1].trim().parse::<i64>().is_err() {
                offenders.push(format!("{path}: {}", &found[0]));
            }
        }
        for found in operator.find_iter(&code) {
            offenders.push(format!("{path}: {}", found.as_str()));
        }
        for found in shifted.find_iter(&code) {
            offenders.push(format!("{path}: {}", found.as_str()));
        }
    }
    ensure!(
        offenders.is_empty(),
        "time arithmetic that panics past its range: {offenders:?}; in service, add minutes \
         with `cron::plus_minutes` and a span with `cron::later`/`cron::earlier`; elsewhere, \
         and for anything else, use `jiff`'s `checked_*` and `try_*`"
    );
    Ok(())
}

/// A time is offset in one place, [`OFFSETTER`], and never falls back to
/// no offset at all: every offset goes through `cron::plus_minutes`,
/// `cron::later` or `cron::earlier`, which hold the result to the bound in
/// the offset's direction.
#[test]
fn no_time_offset_falls_back_to_none() -> anyhow::Result<()> {
    let offset = regex::Regex::new(r"SignedDuration::try_from\(")?;
    let mut offenders = Vec::new();
    for (path, code) in scanned_code()? {
        if path == OFFSETTER {
            continue;
        }
        for found in offset.find_iter(&code) {
            let line = code[..found.start()].lines().count();
            offenders.push(format!("{path}:{line}: {}", found.as_str()));
        }
    }
    ensure!(
        offenders.is_empty(),
        "a time offset outside `{OFFSETTER}`: {offenders:?}; in service, or a crate that \
         depends on it, use `cron::plus_minutes`, `cron::later` or `cron::earlier`"
    );
    Ok(())
}
