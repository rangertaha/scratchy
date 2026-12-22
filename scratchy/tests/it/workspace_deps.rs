//! No member overrides a workspace dependency's default features.
//!
//! # Why this file exists
//!
//! `rest` asked for `service = { workspace = true, default-features = false }`.
//! Newer Cargo reads that; Cargo 1.95, the MSRV (`rust-version`), refuses
//! the whole workspace ("`default-features = false` cannot override
//! workspace's `default-features`"), so every build on the MSRV failed and
//! only the gate's MSRV step said so. A dependency whose members want it
//! without its defaults is declared `default-features = false` in the root
//! `[workspace.dependencies]`, and each member that wants a feature names it
//! (`features = [...]`). The test here fails on a member's dependency
//! inheriting from the workspace and setting `default-features` itself.

use anyhow::{Context as _, Result, ensure};

use crate::source::{members, workspace_root};

/// The dependency tables of a manifest, target-specific ones included.
fn dependency_tables(manifest: &toml::Table) -> Vec<&toml::Table> {
    let mut owners: Vec<&toml::Table> = vec![manifest];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        owners.extend(targets.values().filter_map(toml::Value::as_table));
    }
    owners
        .into_iter()
        .flat_map(|owner| {
            ["dependencies", "dev-dependencies", "build-dependencies"]
                .into_iter()
                .filter_map(move |key| owner.get(key).and_then(toml::Value::as_table))
        })
        .collect()
}

#[test]
fn no_member_overrides_a_workspace_dependencys_defaults() -> Result<()> {
    let root = workspace_root();
    let mut found = Vec::new();
    for member in members()? {
        let path = root.join(&member).join("Cargo.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let manifest: toml::Table =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        for deps in dependency_tables(&manifest) {
            for (name, spec) in deps {
                let Some(spec) = spec.as_table() else {
                    continue;
                };
                let inherits = spec.get("workspace").and_then(toml::Value::as_bool) == Some(true);
                if inherits && spec.contains_key("default-features") {
                    found.push(format!("{member}/Cargo.toml: {name}"));
                }
            }
        }
    }
    ensure!(
        found.is_empty(),
        "a member sets default-features on a workspace dependency, which the MSRV's \
         Cargo refuses; declare it default-features = false in the root and name the \
         features each member wants:\n{}",
        found.join("\n")
    );
    Ok(())
}
