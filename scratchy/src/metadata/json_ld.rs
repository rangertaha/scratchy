//! JSON-LD: the JSON documents in `<script type="application/ld+json">`.
//!
//! # What is kept
//!
//! The parsed JSON, not a flattened list of key and value pairs, because
//! JSON-LD nests: an article's `author` is a `Person` with a `name` of its
//! own, and flattening loses which `name` belonged to whom.
//!
//! What is normalised is only the outer layer, so that the result is always
//! a list of node objects. A document may carry several blocks, a block may
//! be an array of nodes, and a block may be an object wrapping a `@graph` of
//! nodes. Arrays and such wrappers are unwrapped one level, and the
//! wrapper's `@context` is copied into each node that lacks one, because a
//! node without its context has terms nobody can interpret. A wrapper that
//! says anything besides `@context` and `@graph` (a named graph with its own
//! `@id`, say) is kept whole, since unwrapping it would lose what it said.
//!
//! # What real pages get wrong, and what is forgiven
//!
//! Each block is parsed on its own, so one malformed block is recorded as
//! skipped and the blocks beside it are still read. Three mistakes are common
//! enough in published pages to forgive, because the page's intent is not in
//! doubt:
//!
//! - a block wrapped in an HTML comment, `<!-- ... -->` or
//!   `<!-- ... //-->`;
//! - a block wrapped for XHTML, `//<![CDATA[ ... //]]>`,
//!   `/* <![CDATA[ */ ... /* ]]> */` or `<![CDATA[ ... ]]>`, or in Drupal's
//!   `<!--//--><![CDATA[//><!-- ... //--><!]]>`, which is both;
//! - a raw line break or tab inside a string, which JSON forbids and every
//!   content management system that pastes a description in produces.
//!
//! Anything else, such as a trailing comma, is malformed: guessing what a
//! broken document meant is how an extractor starts inventing data.
//!
//! # Entities
//!
//! A `<script>` is raw text, so the HTML parser decodes no entity in it,
//! and templates escape what they paste in all the same: a headline reads
//! `What&#x27;s happened`. Every string of a parsed block is
//! entity-decoded once, here ([`decode_entities`]), the one place JSON-LD
//! is read; the guard `crawl/tests/it/one_json_ld.rs` refuses another
//! reader of `application/ld+json`.
//!
//! # Bounds
//!
//! Before a block is read into a string, its length is checked against what
//! the page has left. Before it is parsed, one pass over its bytes counts its
//! nesting depth and its values. That pass allocates nothing, so a block
//! nested ten thousand levels deep or holding a million values is refused for
//! the cost of reading it once, and never reaches the parser. See the module
//! documentation of `metadata` for the limits and why they are what they are.

use std::borrow::Cow;
use std::fmt::Write as _;

use scraper::{ElementRef, Html};
use serde_json::{Map, Value};

use super::{
    Budget, MAX_BYTES, MAX_JSON_DEPTH, MAX_JSON_LD_BLOCKS, MAX_JSON_TOKENS, OrRecord as _,
    SkipReason, Skipped, Syntax, record,
};
use crate::selector::css;
use crate::shown::shown;

/// Reads every JSON-LD block in the document, returning its node objects in
/// page order.
pub(super) fn extract(doc: &Html, budget: &mut Budget, skipped: &mut Vec<Skipped>) -> Vec<Value> {
    let Ok(scripts) = css("script[type]") else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    // A block inside a `<template>` is not part of the page; see
    // `markup::page_nodes`.
    let blocks = crate::markup::page_nodes(doc)
        .filter_map(ElementRef::wrap)
        .filter(|element| scripts.matches(element))
        .filter(|script| is_json_ld(script.value().attr("type")));
    // `enumerate` pairs each block with its index, so a skipped block can be
    // named in the detail by its position on the page.
    for (index, script) in blocks.enumerate() {
        let number = index + 1;
        if !budget.take_entry().or_record(skipped, || {
            format!(
                "block {number} and every block after it: a page may carry {MAX_JSON_LD_BLOCKS}"
            )
        }) {
            continue;
        }
        // Measured before collecting: summing the lengths of the text nodes
        // allocates nothing, so an oversized block is refused without being
        // copied into a string first. The text is read as every other
        // element's is, through `markup::subtree_nodes`.
        let texts = || {
            crate::markup::subtree_nodes(script)
                .filter_map(|node| node.value().as_text().map(|text| &**text))
        };
        let length: usize = texts().map(str::len).sum();
        if !budget.take_bytes(length).or_record(skipped, || {
            format!(
                "block {number} is {length} bytes, more than the page had left of its \
                 {MAX_BYTES}-byte allowance"
            )
        }) {
            continue;
        }
        let text: String = texts().collect();
        match parse(&text, number, budget, skipped) {
            Some(Value::Array(items)) => {
                for item in items {
                    push_node(item, number, budget, &mut nodes, skipped);
                }
            }
            Some(value) => push_node(value, number, budget, &mut nodes, skipped),
            None => {}
        }
    }
    nodes
}

/// Whether a `type` attribute names JSON-LD.
///
/// Compared on the media type alone and without regard to case, so
/// `application/ld+json; charset=utf-8` counts and `application/json`, which
/// frameworks use for their own page state, does not.
fn is_json_ld(type_attribute: Option<&str>) -> bool {
    type_attribute
        .and_then(|value| value.split(';').next())
        .is_some_and(|media_type| {
            media_type
                .trim()
                .eq_ignore_ascii_case("application/ld+json")
        })
}

/// Parses block `number`, after forgiving the wrappers and line breaks
/// described in the module documentation, or records why it could not and
/// answers `None`.
///
/// A bad block is recorded rather than returned as a crate `Error`, because
/// it is a fact about the page, not a failure of the crawl.
fn parse(
    text: &str,
    number: usize,
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Option<Value> {
    let body = strip_wrappers(text);
    let scan = match scan(body) {
        Ok(scan) => scan,
        Err((reason, detail)) => {
            record(skipped, Syntax::JsonLd, reason, || {
                format!("block {number}: {detail}")
            });
            return None;
        }
    };
    if !budget.take_work(scan.values).or_record(skipped, || {
        format!(
            "block {number}: {} JSON values, more than the page had left of its \
             {MAX_JSON_TOKENS}-value allowance",
            scan.values
        )
    }) {
        return None;
    }
    // `Cow` holds either the borrowed original or an owned, repaired copy,
    // so the common case of a block needing no repair copies nothing.
    let json: Cow<'_, str> = if scan.raw_control_characters {
        Cow::Owned(escape_control_characters(body))
    } else {
        Cow::Borrowed(body)
    };
    match serde_json::from_str(&json) {
        Ok(mut value) => {
            decode_entities(&mut value);
            Some(value)
        }
        Err(err) => {
            record(skipped, Syntax::JsonLd, SkipReason::Malformed, || {
                format!("block {number}: {}", shown(&err))
            });
            None
        }
    }
}

/// Decodes the HTML entities in every string of `value`, its keys left as
/// they are: see the module doc's "Entities". A string with no `&` is not
/// copied.
fn decode_entities(value: &mut Value) {
    match value {
        Value::String(text) => {
            if text.contains('&')
                && let Cow::Owned(decoded) = html_escape::decode_html_entities(text)
            {
                *text = decoded;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(decode_entities),
        Value::Object(map) => map.values_mut().for_each(decode_entities),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The comment and CDATA wrappers old templates put around scripts, each an
/// opening and a closing form written as pieces that may have whitespace
/// between them, so the spaced `/* <![CDATA[ */` many themes write matches the
/// same entry as `/*<![CDATA[*/`.
///
/// Where one entry's closing form ends another's, the longer comes first:
/// `//-->` before `-->`, or `<!-- … //-->` would be read as `<!-- … -->`
/// with a stray `//` left in the JSON.
const WRAPPERS: &[(&[&str], &[&str])] = &[
    // Drupal's, which hides the block from HTML and XHTML parsers at once.
    (&["<!--//--><![CDATA[//><!--"], &["//--><!]]>"]),
    // The classic comment, with the closing `-->` hidden from script
    // engines behind `//`.
    (&["<!--"], &["//", "-->"]),
    (&["<!--"], &["-->"]),
    (&["//", "<![CDATA["], &["//", "]]>"]),
    (&["/*", "<![CDATA[", "*/"], &["/*", "]]>", "*/"]),
    (&["<![CDATA["], &["]]>"]),
];

/// Removes the wrappers in [`WRAPPERS`] from around a block.
fn strip_wrappers(text: &str) -> &str {
    let mut body = text.trim();
    // A loop, because a comment inside a CDATA section, or the other way
    // round, is also seen. Each pass removes a non-empty prefix, so it ends.
    loop {
        // `find_map` stops at the first wrapper that matches both ends. The
        // `?` inside the closure makes it return `None` as soon as one end
        // does not match, which moves on to the next wrapper.
        let Some(inner) = WRAPPERS.iter().find_map(|&(open, close)| {
            let rest = open
                .iter()
                .try_fold(body, |rest, piece| rest.trim_start().strip_prefix(piece))?;
            close
                .iter()
                .rev()
                .try_fold(rest, |rest, piece| rest.trim_end().strip_suffix(piece))
        }) else {
            return body;
        };
        body = inner.trim();
    }
}

/// What one pass over a block's bytes found out before parsing it.
struct Scan {
    /// An upper bound on the values the block will parse into: every string,
    /// array and object, and every comma separating two values.
    values: usize,
    /// Whether a string contains a raw control character that must be
    /// escaped before `serde_json` will accept it.
    raw_control_characters: bool,
}

/// Measures a block's depth and size without allocating.
///
/// # Why this runs before the parser
///
/// `serde_json` already refuses JSON nested deeper than 128 levels, so it
/// cannot be made to overflow the stack. It still builds everything up to
/// that point, and 128 levels is more than an exported item can hold and
/// still be read back (see the `metadata` module documentation). Counting
/// here refuses a block at the stricter limit for the price of one pass, and
/// counts the values it would allocate while it is at it.
///
/// Bytes rather than characters are safe: every byte this looks for is
/// ASCII, and no byte of a multi-byte UTF-8 character is.
fn scan(body: &str) -> Result<Scan, (SkipReason, String)> {
    let mut depth = 0usize;
    let mut values = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut raw_control_characters = false;
    for &byte in body.as_bytes() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            } else if byte < 0x20 {
                raw_control_characters = true;
            }
            continue;
        }
        match byte {
            b'"' => {
                in_string = true;
                values += 1;
            }
            b'[' | b'{' => {
                depth += 1;
                values += 1;
                if depth > MAX_JSON_DEPTH {
                    return Err((
                        SkipReason::TooDeep,
                        format!("nested more than {MAX_JSON_DEPTH} levels deep"),
                    ));
                }
            }
            // `saturating_sub` because a stray closing bracket is a syntax
            // error for the parser to report, not a reason to wrap round.
            b']' | b'}' => depth = depth.saturating_sub(1),
            b',' => values += 1,
            _ => {}
        }
    }
    Ok(Scan {
        values,
        raw_control_characters,
    })
}

/// Escapes raw control characters inside JSON strings, leaving everything
/// else as it was.
///
/// The same string-tracking as [`scan`], over characters rather than bytes
/// because this one builds a new `String` and must copy whole characters.
fn escape_control_characters(body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 16);
    let mut in_string = false;
    let mut escaped = false;
    for c in body.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            } else if c < ' ' {
                match c {
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    // `write!` into a `String` cannot fail; the `Result` it
                    // returns exists for writers that can.
                    other => {
                        let _ = write!(out, "\\u{:04x}", u32::from(other));
                    }
                }
                continue;
            }
        } else if c == '"' {
            in_string = true;
        }
        out.push(c);
    }
    out
}

/// Adds one top-level value to `nodes`, unwrapping a `@graph` wrapper.
fn push_node(
    value: Value,
    number: usize,
    budget: &mut Budget,
    nodes: &mut Vec<Value>,
    skipped: &mut Vec<Skipped>,
) {
    let Value::Object(object) = value else {
        record(skipped, Syntax::JsonLd, SkipReason::Malformed, || {
            format!(
                "block {number}: {} where a node object belongs",
                kind(&value)
            )
        });
        return;
    };
    let is_graph_wrapper = object.contains_key("@graph")
        && object
            .keys()
            .all(|key| key == "@context" || key == "@graph");
    if !is_graph_wrapper {
        nodes.push(Value::Object(object));
        return;
    }
    unwrap_graph(object, number, budget, nodes, skipped);
}

/// Adds each node of a `@graph` wrapper, carrying the wrapper's context.
///
/// # Why copying the context is charged
///
/// The context may be a large inline object rather than a URL, and copying
/// it into each of a thousand nodes allocates it a thousand times. Charging
/// every copy against the page's allowance, as though the page had written
/// it out again, is what keeps a small block from expanding into a large
/// item.
fn unwrap_graph(
    mut object: Map<String, Value>,
    number: usize,
    budget: &mut Budget,
    nodes: &mut Vec<Value>,
    skipped: &mut Vec<Skipped>,
) {
    let context = object.remove("@context");
    let graph = match object.remove("@graph") {
        Some(Value::Array(graph)) => graph,
        Some(single) => vec![single],
        None => Vec::new(),
    };
    let (context_values, context_bytes) = context.as_ref().map_or((0, 0), weight);
    for node in graph {
        let Value::Object(node) = node else {
            record(skipped, Syntax::JsonLd, SkipReason::Malformed, || {
                format!(
                    "block {number}: {} inside @graph where a node object belongs",
                    kind(&node)
                )
            });
            continue;
        };
        let Some(context) = context.as_ref().filter(|_| !node.contains_key("@context")) else {
            nodes.push(Value::Object(node));
            continue;
        };
        if !budget
            .take_work_and_bytes(context_values, context_bytes)
            .or_record(skipped, || {
                format!("block {number}: copying @context into every @graph node costs too much")
            })
        {
            continue;
        }
        // A new map with `@context` inserted first, so the copied context
        // reads where a page author would have written it.
        let mut with_context = Map::new();
        with_context.insert("@context".to_owned(), context.clone());
        with_context.extend(node);
        nodes.push(Value::Object(with_context));
    }
}

/// How many values and bytes of text a JSON value holds.
///
/// A loop over an explicit stack rather than recursion, so a deeply nested
/// value cannot overflow the call stack while being measured.
fn weight(value: &Value) -> (usize, usize) {
    let mut values = 0;
    let mut bytes = 0;
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        values += 1;
        match value {
            Value::String(text) => bytes += text.len(),
            Value::Array(items) => pending.extend(items),
            Value::Object(object) => {
                for (key, child) in object {
                    bytes += key.len();
                    pending.push(child);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    (values, bytes)
}

/// A value's kind, with an article, for error messages.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "a null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A news article with a `NewsArticle` block, an array block and a
    /// `@graph` block, beside an `application/json` framework blob.
    const NEWS_ARTICLE: &str = include_str!("testdata/news-article.html");
    /// A recipe page whose recipe block has a trailing comma, beside blocks
    /// in each comment and CDATA wrapper templates write.
    const MALFORMED: &str = include_str!("testdata/malformed-json-ld.html");

    /// Runs the extractor with the real limits.
    fn extract_nodes(html: &str) -> (Vec<Value>, Vec<Skipped>) {
        let mut skipped = Vec::new();
        let nodes = extract(
            &crate::markup::parse_html(html),
            &mut Budget::new(Syntax::JsonLd, MAX_JSON_LD_BLOCKS, MAX_JSON_TOKENS),
            &mut skipped,
        );
        (nodes, skipped)
    }

    /// The `@type` of each node, for comparing lists at a glance.
    fn types(nodes: &[Value]) -> Vec<&str> {
        nodes
            .iter()
            .map(|node| node["@type"].as_str().unwrap_or("<none>"))
            .collect()
    }

    /// Proves every string of a block, nested or in an array, is
    /// entity-decoded once, and a string with none is kept as written: a
    /// script's text is raw, so `&#x27;` reached a headline as written.
    #[test]
    fn every_string_of_a_block_is_entity_decoded_once() {
        let (nodes, skipped) = extract_nodes(
            r#"<script type="application/ld+json">{"@type": "NewsArticle",
            "headline": "Agrifish &#x27;milestone&#x27; &quot;deal&quot;",
            "author": [{"@type": "Person", "name": "Ana &amp; Bo"}],
            "about": "AT&amp;amp;T", "url": "https://a.example/?x=1&y=2"}</script>"#,
        );
        assert!(skipped.is_empty(), "{skipped:?}");
        let node = &nodes[0];
        assert_eq!(node["headline"], "Agrifish 'milestone' \"deal\"");
        assert_eq!(node["author"][0]["name"], "Ana & Bo");
        assert_eq!(node["about"], "AT&amp;T", "decoded once, not twice");
        assert_eq!(node["url"], "https://a.example/?x=1&y=2");
    }

    /// Proves a block inside a `<template>`, or inside a template inside one,
    /// is not read, and the blocks around the template are.
    ///
    /// A browser keeps a template's contents out of the document: a page
    /// keeps markup there for its scripts to copy in, so a block in a row
    /// template says nothing about the page. It was reported as if it did.
    #[test]
    fn a_block_inside_a_template_is_not_read() {
        let (nodes, skipped) = extract_nodes(
            r#"<html><head>
            <script type="application/ld+json">{"@type": "WebPage"}</script>
            </head><body>
            <template id="row">
              <script type="application/ld+json">{"@type": "Product"}</script>
              <template><script type="application/ld+json">{"@type": "Offer"}</script></template>
            </template>
            <script type="application/ld+json">{"@type": "Organization"}</script>
            </body></html>"#,
        );
        assert_eq!(
            types(&nodes),
            ["WebPage", "Organization"],
            "only the blocks outside the template are the page's"
        );
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
    }

    /// Proves every block on the page is read, that array and `@graph`
    /// blocks are unwrapped into node objects, that the graph's `@context`
    /// travels with each node, and that `application/json` is not JSON-LD.
    ///
    /// Reading only the first block loses the breadcrumbs and the site's
    /// organisation; not unwrapping leaves consumers to discover three
    /// different shapes; not copying the context leaves `WebSite` a word
    /// with no vocabulary.
    #[test]
    fn every_block_is_read_and_unwrapped_into_node_objects() {
        let (nodes, skipped) = extract_nodes(NEWS_ARTICLE);
        assert_eq!(
            types(&nodes),
            vec!["NewsArticle", "BreadcrumbList", "WebSite", "Organization"],
            "all three blocks, with the array and the @graph unwrapped, in page order"
        );
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        assert_eq!(
            nodes[0]["author"][0]["name"], "Amina Okafor",
            "the parsed JSON must be kept nested, not flattened"
        );
        assert_eq!(
            nodes[2]["@context"], "https://schema.org",
            "a @graph node must carry the context of the block it came from"
        );
        assert!(
            !nodes.iter().any(|node| node.get("props").is_some()),
            "a framework's application/json page state is not JSON-LD"
        );
    }

    /// Proves a malformed block is recorded as skipped while the blocks
    /// beside it are kept, including the comment-wrapped block with a raw
    /// line break and one block in each other wrapper of [`WRAPPERS`].
    ///
    /// Parsing the page's blocks as one unit, or giving up at the first
    /// error, loses the good blocks for a fault in the bad one. The
    /// `<!-- … //-->` block was reported malformed while `//<![CDATA[ …
    /// //]]>` was forgiven: only a bare `-->` closed a comment.
    #[test]
    fn a_malformed_block_does_not_lose_the_others() -> crate::Result<()> {
        let (nodes, skipped) = extract_nodes(MALFORMED);
        assert_eq!(
            types(&nodes),
            vec![
                "WebPage",
                "Organization",
                "WebSite",
                "Person",
                "ImageObject"
            ],
            "the readable blocks, each in a wrapper a real template writes, must survive the \
             malformed one before them"
        );
        assert_eq!(
            nodes[0]["description"], "A classic bake.\nReady in an hour.",
            "a raw line break inside a string must be read as the line break it is"
        );
        // A slice pattern: matches only a slice of exactly one element and
        // binds it, so "exactly one entry" is checked and unpacked at once.
        let [malformed] = skipped.as_slice() else {
            return Err(crate::Error::other(format!(
                "exactly one skip entry expected: {skipped:?}"
            )));
        };
        assert_eq!(
            (malformed.syntax, malformed.reason, malformed.count),
            (Syntax::JsonLd, SkipReason::Malformed, 1),
            "the trailing-comma block must be counted as malformed"
        );
        assert!(
            malformed.detail.starts_with("block 1:"),
            "the detail must say which block: {}",
            malformed.detail
        );
        Ok(())
    }

    /// Proves every entry of [`WRAPPERS`] is removed whole, written tight or
    /// spaced, and that an earlier entry never takes a later one's block
    /// and leaves part of its closing form behind.
    ///
    /// `<!-- … //-->` once came out as `{…} //`, because `-->` matched first.
    #[test]
    fn every_wrapper_is_removed_whole() {
        let body = r#"{"@type": "Thing"}"#;
        for (open, close) in WRAPPERS {
            for gap in ["", " ", "\n"] {
                let block = format!("{}\n{body}\n{}", open.join(gap), close.join(gap));
                assert_eq!(
                    strip_wrappers(&block),
                    body,
                    "{open:?} … {close:?} written with {gap:?} between its pieces"
                );
            }
        }
    }

    /// Proves the `type` attribute is matched on its media type, ignoring
    /// case and parameters.
    #[test]
    fn the_type_attribute_is_matched_on_its_media_type() {
        let (nodes, _) = extract_nodes(
            r#"<script type="Application/LD+JSON; charset=utf-8">{"@type": "Thing"}</script>
               <script type="application/json">{"@type": "NotThis"}</script>"#,
        );
        assert_eq!(
            types(&nodes),
            vec!["Thing"],
            "a charset parameter or capital letters must not hide a block"
        );
    }

    /// Proves the hostile shapes each cost a bounded amount and do not take
    /// the good blocks down with them: ten thousand blocks, a block larger
    /// than the page's allowance, a block nested far too deep, and a block
    /// of too many tiny values.
    ///
    /// Each of these is a few bytes of markup to write and, unchecked, tens
    /// of megabytes or a stack overflow to read. The deep block is the one a
    /// recursive parser without a limit dies on.
    #[test]
    fn hostile_blocks_cost_a_bounded_amount() {
        let block = r#"<script type="application/ld+json">{"@type": "Thing"}</script>"#;
        let (nodes, skipped) = extract_nodes(&block.repeat(10_000));
        assert_eq!(
            nodes.len(),
            MAX_JSON_LD_BLOCKS,
            "only the allowance is parsed"
        );
        assert_eq!(
            skipped
                .iter()
                .map(|skip| (skip.reason, skip.count))
                .collect::<Vec<_>>(),
            vec![(SkipReason::TooMany, 10_000 - MAX_JSON_LD_BLOCKS)],
            "the rest must be counted in one entry"
        );

        let huge = format!(
            r#"<script type="application/ld+json">{{"@type": "Huge", "text": "{}"}}</script>{block}"#,
            "x".repeat(MAX_BYTES)
        );
        let (nodes, skipped) = extract_nodes(&huge);
        assert_eq!(
            (types(&nodes), skipped.first().map(|skip| skip.reason)),
            (vec!["Thing"], Some(SkipReason::TooLarge)),
            "an oversized block must be refused and the small one after it still read"
        );

        let deep = format!(
            r#"<script type="application/ld+json">{}</script>{block}"#,
            "[".repeat(100_000)
        );
        let (nodes, skipped) = extract_nodes(&deep);
        assert_eq!(
            (types(&nodes), skipped.first().map(|skip| skip.reason)),
            (vec!["Thing"], Some(SkipReason::TooDeep)),
            "a block nested past the limit must be refused before it is parsed"
        );

        let at_limit = format!(
            r#"<script type="application/ld+json">{}{{"@type": "Deep"}}{}</script>"#,
            "[".repeat(MAX_JSON_DEPTH - 1),
            "]".repeat(MAX_JSON_DEPTH - 1)
        );
        let (_, skipped) = extract_nodes(&at_limit);
        assert!(
            skipped
                .iter()
                .all(|skip| skip.reason != SkipReason::TooDeep),
            "a block exactly at the depth limit must not be refused as too deep: {skipped:?}"
        );

        let values = format!(
            r#"<script type="application/ld+json">[{}0]</script>{block}"#,
            "0,".repeat(MAX_JSON_TOKENS)
        );
        let (nodes, skipped) = extract_nodes(&values);
        assert_eq!(
            (types(&nodes), skipped.first().map(|skip| skip.reason)),
            (vec!["Thing"], Some(SkipReason::TooLarge)),
            "a block of more values than the allowance must be refused before it is parsed"
        );
    }

    /// Proves copying a large inline `@context` into many `@graph` nodes is
    /// charged, so a small block cannot expand into an enormous item.
    #[test]
    fn copying_a_context_into_graph_nodes_is_charged() {
        let context = format!(r#"{{"note": "{}"}}"#, "c".repeat(20_000));
        let graph = vec![r#"{"@type": "Thing"}"#; 90].join(",");
        let page = format!(
            r#"<script type="application/ld+json">{{"@context": {context}, "@graph": [{graph}]}}</script>"#
        );
        let (nodes, skipped) = extract_nodes(&page);
        assert!(
            nodes.len() < 90,
            "ninety copies of a 20 KB context exceed a megabyte and must not all be made"
        );
        assert_eq!(
            skipped.first().map(|skip| skip.reason),
            Some(SkipReason::TooLarge),
            "the refused copies must be recorded: {skipped:?}"
        );
    }
}
