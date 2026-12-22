//! Every member's integration tests are one binary, `tests/it/main.rs`.
//!
//! # Why this file exists
//!
//! Cargo makes a test binary of every `tests/*.rs` and every
//! `tests/<dir>/main.rs`, and links each against the crate and all its
//! dependencies. The workspace had dozens, so a change to `crawl` relinked
//! each of them, and a run of one test waited for all of them. Each
//! member's tests are now the modules of one binary, `tests/it/main.rs`,
//! and a module path narrows a run (`cargo test -p service --test it
//! store::`).
//!
//! A new `tests/<name>.rs` would quietly be a binary again, and a new
//! `tests/it/<name>.rs` that `main.rs` does not declare is never compiled
//! at all, so neither fails anything by itself. The test here fails on
//! both, for every workspace member (`source::member_roots`):
//!
//! * a `.rs` file at the top of `tests/`, a directory there with a
//!   `main.rs` other than `it`, or a `[[test]]` table in the member's
//!   `Cargo.toml`, unless [`OWN_PROCESS`] lists it with why it needs a
//!   process of its own;
//! * a `tests/it/<name>.rs`, or a `tests/it/<name>/mod.rs`, that
//!   `tests/it/main.rs` does not declare as `mod <name>;`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

use crate::source;
use source::{NotScanned, all_tokens, is_at, member_roots, workspace_root};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// The tests that run in a process of their own, as
/// `<member>/tests/<name>.rs`, each with why: they set an environment
/// variable, change the working directory, or install something
/// process-wide that the other tests must not see. Each is also named, with
/// the same reason, in its member's `tests/it/main.rs`. None needs one yet.
const OWN_PROCESS: &[(&str, &str)] = &[];

/// The one binary's directory under each member's `tests/`.
const BINARY: &str = "it";

/// The names `main` declares as `mod <name>;`.
fn declared_modules(main: &str) -> Result<BTreeSet<String>> {
    let tokens = all_tokens(main)?;
    Ok(tokens
        .iter()
        .enumerate()
        .filter(|&(at, token)| token.is("mod") && is_at(&tokens, at + 2, ";"))
        .filter_map(|(at, _)| tokens.get(at + 1)?.word().map(str::to_owned))
        .collect())
}

/// The problems with one member's `tests/`, `tests` being `<member>/tests`
/// and `dir` that directory on disk.
fn problems_of(tests: &str, dir: &Path) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let own = format!("{tests}/{name}");
        let is_rs = path.is_file() && path.extension().is_some_and(|extension| extension == "rs");
        let is_binary_dir = path.is_dir() && name != BINARY && path.join("main.rs").is_file();
        if (is_rs || is_binary_dir) && !OWN_PROCESS.iter().any(|(named, _)| *named == own) {
            problems.push(format!(
                "{own} is a test binary of its own; make it a module of {tests}/{BINARY}/main.rs, \
                 or list it in OWN_PROCESS with why it needs its own process"
            ));
        }
    }
    let it = dir.join(BINARY);
    let main = it.join("main.rs");
    let text = fs::read_to_string(&main).with_context(|| {
        format!("{tests}/{BINARY}/main.rs: every member's tests are one binary")
    })?;
    let declared = declared_modules(&text)?;
    for entry in fs::read_dir(&it).with_context(|| format!("reading {}", it.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let module = if path.is_file()
            && name != "main.rs"
            && path.extension().is_some_and(|extension| extension == "rs")
        {
            path.file_stem().and_then(|stem| stem.to_str())
        } else if path.is_dir() && path.join("mod.rs").is_file() {
            Some(name)
        } else {
            None
        };
        if let Some(module) = module
            && !declared.contains(module)
        {
            problems.push(format!(
                "{tests}/{BINARY}/{name} is never compiled: {tests}/{BINARY}/main.rs does not \
                 declare `mod {module};`"
            ));
        }
    }
    Ok(problems)
}

/// The `[[test]]` tables of `manifest`, a member's `Cargo.toml`, that
/// [`OWN_PROCESS`] does not list.
fn unlisted_test_tables(member: &str, manifest: &str) -> Result<Vec<String>> {
    let table: toml::Table = manifest
        .parse()
        .with_context(|| format!("parsing {member}/Cargo.toml"))?;
    let mut problems = Vec::new();
    for test in table
        .get("test")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = test
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        let own = format!("{member}/tests/{name}.rs");
        if !OWN_PROCESS.iter().any(|(named, _)| *named == own) {
            problems.push(format!(
                "{member}/Cargo.toml declares [[test]] {name:?}, a test binary of its own; make \
                 it a module of {member}/tests/{BINARY}/main.rs (a `required-features` becomes \
                 `#[cfg(feature = ...)]` on the module), or list {own} in OWN_PROCESS with why"
            ));
        }
    }
    Ok(problems)
}

/// Proves every member's integration tests link as one binary, and every
/// file of it is compiled.
#[test]
fn every_member_links_its_tests_as_one_binary() -> Result<()> {
    let root = workspace_root();
    let mut problems = Vec::new();
    for (own, why) in OWN_PROCESS {
        if !root.join(own).is_file() {
            problems.push(format!(
                "OWN_PROCESS lists {own}, which does not exist; remove it"
            ));
        }
        if why.trim().is_empty() {
            problems.push(format!("OWN_PROCESS lists {own} without saying why"));
        }
    }
    let roots = member_roots(&["tests"], NOT_SCANNED)?;
    ensure!(roots.len() > 1, "read the tests of {} members", roots.len());
    for (tests, dir) in &roots {
        problems.extend(problems_of(tests, dir)?);
        let member = tests.strip_suffix("/tests").unwrap_or(tests);
        let manifest = fs::read_to_string(root.join(member).join("Cargo.toml"))
            .with_context(|| format!("reading {member}/Cargo.toml"))?;
        problems.extend(unlisted_test_tables(member, &manifest)?);
    }
    ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each way a test binary of its own comes back, and a
/// module left out of `main.rs`, on a directory made for it.
#[test]
fn the_layout_scan_finds_each_stray_binary() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let tests = dir.path();
    fs::create_dir_all(tests.join("it/helper"))?;
    fs::create_dir_all(tests.join("other"))?;
    fs::create_dir_all(tests.join("data"))?;
    fs::write(
        tests.join("it/main.rs"),
        "//! Doc.\n\nmod helper;\nmod kept;\n",
    )?;
    fs::write(tests.join("it/kept.rs"), "")?;
    fs::write(tests.join("it/helper/mod.rs"), "")?;
    fs::write(tests.join("it/forgotten.rs"), "")?;
    fs::write(tests.join("stray.rs"), "")?;
    fs::write(tests.join("other/main.rs"), "")?;
    fs::write(tests.join("data/fixture.rs"), "")?;
    let found = problems_of("m/tests", tests)?.join("\n");
    for expected in [
        "m/tests/stray.rs is a test binary",
        "m/tests/other is a test binary",
        "m/tests/it/forgotten.rs is never compiled",
    ] {
        ensure!(found.contains(expected), "missed {expected:?} in:\n{found}");
    }
    ensure!(
        found.lines().count() == 3,
        "found more than the three:\n{found}"
    );

    let tables = unlisted_test_tables("m", "[[test]]\nname = \"alone\"\nharness = false\n")?;
    ensure!(
        tables.len() == 1 && tables[0].contains("[[test]] \"alone\""),
        "missed the [[test]] table: {tables:?}"
    );
    ensure!(unlisted_test_tables("m", "[package]\nname = \"m\"\n")?.is_empty());
    Ok(())
}
