//! A field that can be cleared, `Option<Option<T>>`, is read by a
//! deserializer that keeps `null` apart from absent, and never sent while
//! it is `None`.
//!
//! # Why this file exists
//!
//! A `PATCH` body's clearable field has three states: left out (leave
//! it), `null` (clear it) and a value. `model::patch::present` reads them,
//! and `skip_serializing_if = "Option::is_none"` writes "left out" as
//! nothing. `TrackPatch.entity` had the reader but not the skip, so the
//! client sent every `gns track tie` with `"entity": null`, and setting a
//! track's label silently untied its entity, over REST and gRPC alike.
//! Without the reader the other way round, `null` and absent both read
//! `None` and a clear is lost.
//!
//! # The rule
//!
//! In a scanned member's `src`, every field typed `Option<Option<..>>` of a
//! type deriving `Serialize` carries `skip_serializing_if`, and of one
//! deriving `Deserialize` carries `deserialize_with` and `default`.
//! `rest`'s `openapi` test `every_patch_body_sent_empty_is_empty` holds
//! the same of every `PATCH` body by what it sends.
//!
//! # What the scan cannot see
//!
//! A type alias of `Option<Option<T>>`, a `derive` behind `cfg_attr`, or a
//! `serde` attribute on the type that changes how its fields are written.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Token, closing, derives, is_at, tokens, workspace_sources};

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Each field of `body` typed `Option<Option<..>>`: its name, its line and
/// the words of its `serde` attributes.
fn clearable_fields(body: &[Token]) -> Vec<(String, usize, Vec<String>)> {
    let mut found = Vec::new();
    for at in 2..body.len() {
        if !(body[at].is("Option")
            && is_at(body, at + 1, "<")
            && is_at(body, at + 2, "Option")
            && is_at(body, at + 3, "<")
            && body[at - 1].is(":"))
        {
            continue;
        }
        let Some(name) = body[at - 2].word() else {
            continue;
        };
        // Back past the visibility to the field's attributes.
        let mut start = at - 2;
        if start > 0 && body[start - 1].is("pub") {
            start -= 1;
        } else if start > 3 && body[start - 1].is(")") && body[start - 4].is("pub") {
            start -= 4;
        }
        let mut words = Vec::new();
        while start >= 2 && body[start - 1].is("]") {
            let Some(open) = (0..start - 1).rev().find(|&open| {
                body[open].is("[")
                    && open > 0
                    && body[open - 1].is("#")
                    && closing(body, open) == start
            }) else {
                break;
            };
            if is_at(body, open + 1, "serde") {
                words.extend(
                    body[open + 2..start - 1]
                        .iter()
                        .filter_map(Token::word)
                        .map(str::to_owned),
                );
            }
            start = open - 1;
        }
        found.push((name.to_owned(), body[at].line, words));
    }
    found
}

/// What `fields`, of a type deriving `Serialize` (`serialize`) and
/// `Deserialize` (`deserialize`), lack: `(field, line, missing)`.
fn lacking(
    fields: &[(String, usize, Vec<String>)],
    serialize: bool,
    deserialize: bool,
) -> Vec<(String, usize, &'static str)> {
    let mut problems = Vec::new();
    for (name, line, words) in fields {
        let has = |word: &str| words.iter().any(|w| w == word);
        if serialize && !has("skip_serializing_if") {
            problems.push((name.clone(), *line, "skip_serializing_if"));
        }
        if deserialize && !(has("deserialize_with") && has("default")) {
            problems.push((name.clone(), *line, "default, deserialize_with"));
        }
    }
    problems
}

/// Each `Option<Option<..>>` field of `tokens` and what it lacks.
fn problems_in(tokens: &[Token]) -> Vec<(String, usize, &'static str)> {
    let serialized: Vec<usize> = derives(tokens, "Serialize")
        .iter()
        .map(|item| item.line)
        .collect();
    let deserialized: Vec<usize> = derives(tokens, "Deserialize")
        .iter()
        .map(|item| item.line)
        .collect();
    let mut problems = Vec::new();
    for item in derives(tokens, "Serialize")
        .into_iter()
        .chain(derives(tokens, "Deserialize"))
    {
        let serialize = serialized.contains(&item.line);
        let deserialize = deserialized.contains(&item.line);
        for problem in lacking(&clearable_fields(item.body), serialize, deserialize) {
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    problems
}

/// Every clearable field is read three ways and sent only when given.
#[test]
fn every_clearable_field_is_read_by_present_and_skipped_when_none() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    let mut seen = 0;
    for source in &sources {
        seen += derives(&source.tokens, "Deserialize")
            .iter()
            .map(|item| clearable_fields(item.body).len())
            .sum::<usize>();
        for (field, line, missing) in problems_in(&source.tokens) {
            problems.push(format!("{}:{line}: `{field}` lacks {missing}", source.path));
        }
    }
    ensure!(
        seen >= 20,
        "found only {seen} clearable fields; the scan is out of date"
    );
    ensure!(
        problems.is_empty(),
        "an `Option<Option<..>>` field sent `null` while `None` clears what the \
         caller left out, and one read without `deserialize_with` loses a clear: \
         give it `#[serde(default, deserialize_with = \"present\", \
         skip_serializing_if = \"Option::is_none\")]` (model::patch::present):\n{}",
        problems.join("\n")
    );
    Ok(())
}

/// The scan finds a clearable field lacking the skip, and passes one with
/// both attributes.
#[test]
fn the_scan_finds_a_field_sent_null() -> anyhow::Result<()> {
    let fixture = r#"
        #[derive(Debug, Serialize, Deserialize)]
        struct Patch {
            /// Kept.
            #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
            pub kept: Option<Option<String>>,
            /// Sent null.
            #[serde(default, deserialize_with = "present")]
            #[schemars(with = "Option<String>")]
            pub(crate) sent: Option<Option<String>>,
            plain: Option<Option<u8>>,
        }
    "#;
    let found = problems_in(&tokens(fixture)?);
    let named: Vec<(&str, &str)> = found
        .iter()
        .map(|(field, _, missing)| (field.as_str(), *missing))
        .collect();
    ensure!(
        named
            == [
                ("sent", "skip_serializing_if"),
                ("plain", "skip_serializing_if"),
                ("plain", "default, deserialize_with"),
            ],
        "{named:?}"
    );
    Ok(())
}
