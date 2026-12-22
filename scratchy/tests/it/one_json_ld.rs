//! JSON-LD is read in one place, `crawl/src/metadata/json_ld.rs`.
//!
//! # Why this file exists
//!
//! A `<script>` is raw text: the HTML parser decodes no entity in it. A
//! page's JSON-LD headline came out as `What&#x27;s happened` while the
//! same page's Open Graph title, an attribute the parser decodes, read
//! `What's happened`. The one reader now decodes every string of a block
//! it parses (`json_ld::decode_entities`); a second reader of
//! `application/ld+json` would not, and the entities would be back.
//!
//! # What the scan sees
//!
//! A string literal naming the media type `application/ld+json` in the
//! code (not a comment, not a test) of any workspace member but the reader.
//! A reader that finds the blocks some other way (a selector built from
//! pieces, say) is not seen.

use crate::source;

use anyhow::ensure;
use source::{NotScanned, Tok, workspace_sources};

/// The one file that reads JSON-LD.
const READER: &str = "scratchy/src/metadata/json_ld.rs";

/// The workspace directories this scan does not read; every other
/// member's is (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Whether the token is a string literal naming the JSON-LD media type.
fn names_json_ld(tok: &Tok) -> bool {
    matches!(tok, Tok::Str(text) if text.to_ascii_lowercase().contains("ld+json"))
}

/// Proves no code but [`READER`] names `application/ld+json`, and that
/// it does, so the scan looks where the reader is.
#[test]
fn json_ld_is_read_in_one_place() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let reader = sources
        .iter()
        .find(|source| source.path == READER)
        .ok_or_else(|| anyhow::anyhow!("the JSON-LD reader is not in {READER} any more"))?;
    ensure!(
        reader.tokens.iter().any(|token| names_json_ld(&token.tok)),
        "{READER} names no `application/ld+json`, so this test is not looking where \
         the reader is"
    );
    let problems: Vec<String> = sources
        .iter()
        .filter(|source| source.path != READER)
        .flat_map(|source| {
            source
                .tokens
                .iter()
                .filter(|token| names_json_ld(&token.tok))
                .map(|token| {
                    format!(
                        "{}:{}: names `application/ld+json`, a second JSON-LD reader. \
                         Read JSON-LD through `scratchy::metadata` (`Page::json_ld`), \
                         which decodes the entities a script's raw text keeps",
                        source.path, token.line
                    )
                })
        })
        .collect();
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
