//! Structured metadata: what a page publishes about itself, in whichever
//! syntax it chose to publish it.
//!
//! # Why this module exists
//!
//! A page that wants to be displayed well when it is shared or searched says
//! what it is in markup meant for machines: its title and picture for a link
//! preview, its author and date for a search result, its price and stock for
//! a shopping comparison. A crawl that wants those facts could scrape them
//! out of each site's visible layout, but that layout is different on every
//! site and changes with every redesign. The machine-readable copy is the
//! same shape everywhere it is published, which is the whole reason it
//! exists.
//!
//! # Four syntaxes, not four vendors
//!
//! Requests for this arrive named after vendors: Facebook's tags, Google's
//! structured data, schema.org, Twitter cards. Those are not four formats,
//! and one parser per vendor would be mostly the same parser four times:
//!
//! - Open Graph (Facebook), Twitter Cards and Dublin Core are all flat
//!   `<meta>` tags whose names carry a prefix: `og:title`, `twitter:card`,
//!   `DC.creator`. One extractor, told which prefixes to look for, reads all
//!   of them (`meta_tags.rs`).
//! - schema.org is a *vocabulary*, a dictionary of types such as
//!   `NewsArticle` and properties such as `headline`. Three different
//!   *syntaxes* carry it, and "Google structured data" means schema.org in
//!   any of the three:
//!   - JSON-LD, a JSON document in `<script type="application/ld+json">`
//!     (`json_ld.rs`);
//!   - microdata, the `itemscope` and `itemprop` attributes on the visible
//!     markup (`microdata.rs`);
//!   - `RDFa` Lite, the `vocab`, `typeof` and `property` attributes
//!     (`rdfa.rs`).
//!
//! So there are four extractors, each a walk over the parsed document, all
//! filling in one [`Metadata`].
//!
//! # The item shape
//!
//! [`Metadata`] is what [`MetaSpider`](crate::spiders::MetaSpider) emits, one
//! per page. Exporters write it out and other systems read it, so its JSON is
//! an outward contract and is kept deliberately plain: every key is always
//! present, a list with nothing in it is `[]` rather than missing, and maps
//! are sorted by key, so two runs over the same page produce the same bytes.
//!
//! ```json
//! {
//!   "url": "https://news.example.com/2026/09/rivers-running-dry",
//!   "meta": [
//!     {"vocabulary": "opengraph", "property": "og:title",
//!      "content": "Rivers are running dry", "structured": {}},
//!     {"vocabulary": "opengraph", "property": "og:image",
//!      "content": "https://cdn.news.example.com/images/rivers-1200.jpg",
//!      "structured": {"height": ["630"], "width": ["1200"]}},
//!     {"vocabulary": "twitter", "property": "twitter:card",
//!      "content": "summary_large_image", "structured": {}}
//!   ],
//!   "json_ld": [
//!     {"@context": "https://schema.org", "@type": "NewsArticle",
//!      "headline": "Rivers are running dry"}
//!   ],
//!   "microdata": [
//!     {"type": ["https://schema.org/Product"], "id": null,
//!      "properties": {
//!        "name": ["Trailhead 40L Hiking Backpack"],
//!        "offers": [{"type": ["https://schema.org/Offer"], "id": null,
//!                    "properties": {"price": ["89.00"]}}]}}
//!   ],
//!   "rdfa": [],
//!   "skipped": [
//!     {"syntax": "json_ld", "reason": "malformed", "count": 1,
//!      "detail": "block 1: trailing comma at line 9 column 5"}
//!   ]
//! }
//! ```
//!
//! The decisions behind it, each of which a consumer can rely on:
//!
//! - **The syntax is the key a value sits under.** An `og:title` is in
//!   `meta` and a schema.org `name` is in `json_ld`, `microdata` or `rdfa`,
//!   so the two can never be mistaken for each other. One flat list with a
//!   `syntax` tag on every value was the alternative, and it would make every
//!   consumer filter that list before doing anything, since a consumer almost
//!   always wants one syntax at a time.
//! - **`meta` keeps the property as the page wrote it**, with a `vocabulary`
//!   label (`opengraph`, `facebook`, `twitter`, `dublin_core`) worked out
//!   from its prefix, so `DC.creator` and `dc.creator` group together without
//!   the original spelling being lost. Repeats are separate entries in page
//!   order; sub-properties such as `og:image:width` are in the `structured`
//!   map of the value they describe, each field a *list* of every value
//!   written for it, because some, such as `og:locale:alternate`, repeat by
//!   definition (`meta_tags.rs` has the reasoning).
//! - **`json_ld` is the parsed JSON, one node object per entry.** A block
//!   that is an array, or an object that only wraps a `@graph`, is unwrapped
//!   one level so that the list is always of node objects, and the wrapper's
//!   `@context` is copied into each node so that no node loses the context
//!   that gives its terms meaning. Nothing inside a node is rewritten.
//!   JSON-LD's own expansion algorithm is not run, because it needs the
//!   `@context` document, which is a network fetch per page.
//! - **`microdata` and `rdfa` share one shape**, [`Entity`]: `type` is a list
//!   of absolute IRIs, `id` a string or `null`, and `properties` maps each
//!   property name to a *list* of values, because any property may repeat.
//!   A value is a string or a nested entity. This is the JSON the WHATWG
//!   microdata specification itself defines, with `type` and `id` always
//!   present. `RDFa` types are expanded against `vocab` and `prefix` so that
//!   they compare equal to microdata's `itemtype`; property names are kept as
//!   written in both.
//! - **`skipped` says what was found and not kept**, one entry per syntax and
//!   reason with a count and the first occurrence's detail. Without it a
//!   consumer could not tell "this page has no JSON-LD" from "this page's
//!   JSON-LD was malformed", which are different problems for whoever owns
//!   the page.
//!
//! # A page with no metadata
//!
//! It yields no item. [`Metadata::is_empty`] is how the spider asks. What a
//! metadata crawl produces is what pages said about themselves, and on a
//! broad crawl most pages say nothing, so an item per page would be mostly
//! empty records that every consumer then filters out. A record of every page
//! fetched is what `LinkSpider` is for, and the crawl's statistics already
//! count responses. A page whose metadata was all skipped is not empty: it
//! said something, and the `skipped` entries are worth reporting.
//!
//! # Bounds against hostile pages
//!
//! The default body cap is a gigabyte, and markup is cheap to repeat, so what
//! one page can make the extractors allocate is capped per syntax, and a
//! syntax that hits its cap does not stop the others:
//!
//! | Syntax             | Kept, at most                                   | Beyond it       |
//! |--------------------|-------------------------------------------------|-----------------|
//! | every syntax       | 1 MiB of text copied out of the page            | `too_large`     |
//! | meta tags          | 1,000 tags                                      | `too_many`      |
//! | JSON-LD            | 100 blocks; 100,000 JSON values over all blocks | `too_many`, `too_large` |
//! | JSON-LD            | 64 levels of nesting in one block               | `too_deep`      |
//! | microdata, `RDFa`  | 10,000 entities and values                      | `too_many`      |
//! | microdata, `RDFa`  | entities nested 16 deep                         | `too_deep`      |
//! | microdata, `RDFa`  | 1,000,000 element visits beyond the walk itself | `too_large`     |
//!
//! Each block, tag or value is checked against what is left *before* it is
//! copied, so a five-megabyte JSON-LD block is skipped without being read
//! into a string, and ten thousand blocks cost a hundred parses and one
//! `skipped` entry, not ten thousand of either.
//!
//! Every refusal is recorded, down to one part of an entity: its type, its
//! id, a property's name, an `RDFa` `vocab` or `prefix` declaration. The text
//! allowance is charged through `Budget`, whose every refusal is a
//! `Refused` that can only be spent by recording it, so an entity with no
//! `type` and no `too_large` entry beside it had none on the page.
//!
//! The depth limits are also what keep the item readable. `serde_json`
//! refuses to parse JSON nested more than 128 levels deep, which protects a
//! reader from a stack overflow, and an item holding a block that was
//! accepted at 127 levels would sit two levels deeper again inside the item,
//! so every exported line carrying it would be unreadable by the next
//! program in the pipeline. Sixty-four levels of JSON-LD, or sixteen nested
//! entities at three JSON levels each, leave the item well inside that limit.
//!
//! # What it does not do
//!
//! It extracts; it does not validate. Whether a `Product` has a `price` is a
//! question for a pipeline. It does not read plain `<meta name="description">`
//! or `<title>`, which have no vocabulary to name. `RDFa` support is `RDFa` Lite,
//! described in `rdfa.rs`, not the full `RDFa` 1.1 processing model.
//!
//! # Read next
//!
//! `spiders/meta.rs` for the spider that runs this on every page it visits,
//! `linkextractor.rs` for how that spider decides what to follow, and
//! `item.rs` for how a [`Metadata`] becomes an exported item.

use std::collections::BTreeMap;

use scraper::{ElementRef, Html};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::request::RedactedUrl;
use crate::response::Response;

mod json_ld;
mod meta_tags;
mod microdata;
mod rdfa;

/// Bytes of text any one syntax may copy out of a single page.
///
/// A megabyte is far more than any real page's metadata. News sites with
/// every tag and a full `@graph` come to a few tens of kilobytes.
const MAX_BYTES: usize = 1024 * 1024;

/// Prefixed `<meta>` tags kept from a single page.
///
/// Real pages carry a few dozen; a thousand is a template stuck in a loop.
const MAX_META_TAGS: usize = 1_000;

/// JSON-LD blocks read from a single page.
///
/// A product listing that writes one block per product is the most there is
/// a reason for, and a hundred covers it.
const MAX_JSON_LD_BLOCKS: usize = 100;

/// JSON values, counted before parsing, over all of a page's JSON-LD blocks.
///
/// Bytes alone do not bound what parsing allocates: `[0,0,0,...]` is two
/// bytes of text per value, and each value is several tens of bytes once
/// parsed, so a megabyte of it becomes tens of megabytes of tree.
const MAX_JSON_TOKENS: usize = 100_000;

/// Levels of nesting accepted in one JSON-LD block.
///
/// See "Bounds against hostile pages" above for why this is well under
/// `serde_json`'s own 128.
const MAX_JSON_DEPTH: usize = 64;

/// Entities and property values kept from a single page, per syntax.
const MAX_ENTRIES: usize = 10_000;

/// How deeply entities may nest inside one another.
///
/// Product, offer, seller, address is four; sixteen is past anything written
/// on purpose.
const MAX_ENTITY_DEPTH: usize = 16;

/// Element visits the microdata and `RDFa` extractors may make on one page
/// beyond walking the document once.
///
/// Reading a property's text visits every element under it, and one element
/// can be read many times: a thousand items that each `itemref` the same
/// large block read that block a thousand times. Counting visits is what
/// keeps that from costing the page size times the number of references.
const MAX_VISITS: usize = 1_000_000;

/// Most tokens read from one space-separated attribute such as `itemprop`
/// or `typeof`.
///
/// Real markup names one or two; the cap exists because de-duplicating the
/// tokens compares each against those already kept.
const MAX_TOKENS: usize = 32;

/// Everything a page publishes about itself, grouped by the syntax it used.
///
/// The JSON shape and the reasoning behind it are in the module
/// documentation, because the shape is a contract with whatever reads the
/// exported items, and a consumer should be able to read it in one place.
///
/// ```
/// use scratchy::metadata::Metadata;
/// use scratchy::prelude::*;
/// use scratchy::reexports::bytes::Bytes;
/// use scratchy::reexports::http::{HeaderMap, StatusCode};
///
/// # fn main() -> scratchy::Result<()> {
/// let page = r#"<html><head>
///   <meta property="og:title" content="Rivers are running dry">
///   <meta name="twitter:card" content="summary_large_image">
///   <script type="application/ld+json">
///     {"@context": "https://schema.org", "@type": "NewsArticle",
///      "headline": "Rivers are running dry"}
///   </script>
/// </head></html>"#;
/// let request = Request::get("https://news.example.com/rivers")?;
/// let response = Response::new(
///     request.clone(),
///     request.url.clone(),
///     StatusCode::OK,
///     HeaderMap::new(),
///     Bytes::from_static(page.as_bytes()),
/// );
///
/// let metadata = Metadata::extract(&response);
///
/// // The same headline twice, and each copy says where it came from.
/// assert_eq!(metadata.meta[0].vocabulary, "opengraph");
/// assert_eq!(metadata.meta[0].property, "og:title");
/// assert_eq!(metadata.json_ld[0]["@type"], "NewsArticle");
/// assert_eq!(metadata.json_ld[0]["headline"], "Rivers are running dry");
/// assert_eq!(metadata.meta[1].vocabulary, "twitter");
/// # Ok(())
/// # }
/// ```
///
/// `Default` is the empty value, which is what [`Metadata::is_empty`]
/// compares against in spirit: no field holds anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    /// The page's URL, after redirects, and without a user name or password,
    /// which an exported item would hand to everyone who reads the feed.
    ///
    /// Recorded because an exported item otherwise has no way back to the
    /// page it describes, and a page's own `og:url` or canonical URL is not
    /// always the URL that was crawled.
    pub url: String,
    /// Prefixed `<meta>` tags, in page order.
    pub meta: Vec<MetaTag>,
    /// JSON-LD node objects, in page order.
    ///
    /// Plain `serde_json::Value`s rather than typed structs, because JSON-LD
    /// can say anything schema.org can, and a struct would keep only the
    /// fields someone thought to declare.
    pub json_ld: Vec<Value>,
    /// Top-level microdata items, in page order.
    pub microdata: Vec<Entity>,
    /// Top-level `RDFa` Lite resources, in page order.
    pub rdfa: Vec<Entity>,
    /// What was found but not kept, and why.
    pub skipped: Vec<Skipped>,
}

impl Metadata {
    /// Extracts everything from `response`, parsing its body.
    ///
    /// Parsing is the expensive half, so a spider that also scrapes the page
    /// should parse once and call [`Metadata::extract_in`]. This also parses
    /// inline, with no guard against a document built to be slow to parse; a
    /// caller facing arbitrary pages should check
    /// [`markup_depth`](crate::response::markup_depth) first. The crate's
    /// [`MetaSpider`](crate::spiders::MetaSpider) parses through the shared
    /// routine that does, and calls [`Metadata::extract_in`].
    #[must_use]
    pub fn extract(response: &Response) -> Self {
        Self::extract_in(response, &response.html())
    }

    /// [`Metadata::extract`] over an already parsed document.
    ///
    /// The response is still needed for two things the document does not
    /// carry: the URL to record, and the URL that relative references such
    /// as `<img itemprop="image" src="front.jpg">` resolve against when the
    /// page declares no `<base href>`.
    ///
    /// ```
    /// use scratchy::metadata::Metadata;
    /// use scratchy::prelude::*;
    ///
    /// #[derive(serde::Serialize)]
    /// struct Headline {
    ///     url: String,
    ///     headline: String,
    /// }
    ///
    /// # fn parse(response: Response) -> scratchy::Result<Vec<Output>> {
    /// // Inside a spider's `parse`: one parse, shared with whatever else
    /// // the spider reads from the page.
    /// let doc = response.html();
    /// let metadata = Metadata::extract_in(&response, &doc);
    ///
    /// let mut outputs = Vec::new();
    /// for node in &metadata.json_ld {
    ///     if node["@type"] != "NewsArticle" {
    ///         continue;
    ///     }
    ///     // Indexing a missing key gives `Value::Null` rather than panicking,
    ///     // and `as_str` on that is `None`, so a node without a headline is
    ///     // passed over.
    ///     let Some(headline) = node["headline"].as_str() else {
    ///         continue;
    ///     };
    ///     outputs.push(Output::item(&Headline {
    ///         url: metadata.url.clone(),
    ///         headline: headline.to_owned(),
    ///     })?);
    /// }
    /// # Ok(outputs)
    /// # }
    /// ```
    #[must_use]
    pub fn extract_in(response: &Response, doc: &Html) -> Self {
        let base = response.base_in(doc);
        let mut skipped = Vec::new();
        // Each syntax gets its own budget, so a page stuffed with microdata
        // cannot use up the allowance its JSON-LD would have been read with.
        let meta = meta_tags::extract(
            doc,
            meta_tags::PREFIXES,
            &mut Budget::new(Syntax::Meta, MAX_META_TAGS, 0),
            &mut skipped,
        );
        let json_ld = json_ld::extract(
            doc,
            &mut Budget::new(Syntax::JsonLd, MAX_JSON_LD_BLOCKS, MAX_JSON_TOKENS),
            &mut skipped,
        );
        let microdata = microdata::extract(
            doc,
            &base,
            &mut Budget::new(Syntax::Microdata, MAX_ENTRIES, MAX_VISITS),
            &mut skipped,
        );
        let rdfa = rdfa::extract(
            doc,
            &base,
            &mut Budget::new(Syntax::Rdfa, MAX_ENTRIES, MAX_VISITS),
            &mut skipped,
        );
        Self {
            url: RedactedUrl(&response.url).to_string(),
            meta,
            json_ld,
            microdata,
            rdfa,
            skipped,
        }
    }

    /// Whether the page published nothing at all, not even something that
    /// had to be skipped.
    ///
    /// The URL is not considered: every value has one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.meta.is_empty()
            && self.json_ld.is_empty()
            && self.microdata.is_empty()
            && self.rdfa.is_empty()
            && self.skipped.is_empty()
    }
}

/// One prefixed `<meta>` tag, such as `og:image` or `twitter:card`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaTag {
    /// Which vocabulary the prefix belongs to: `opengraph`, `facebook`,
    /// `twitter` or `dublin_core`.
    ///
    /// Worked out from the prefix without regard to case, so a consumer
    /// grouping Dublin Core tags need not know every spelling templates use
    /// (`DC.`, `dc.`, `dcterms.`).
    pub vocabulary: String,
    /// The property exactly as the page wrote it, prefix included.
    pub property: String,
    /// The `content` attribute, with surrounding whitespace trimmed.
    pub content: String,
    /// Sub-properties describing this value, keyed by the part after the
    /// property's own name, in lower case, each holding every value written
    /// for it in page order: `og:image:width` on an `og:image` is
    /// `"width": ["1200"]` here.
    ///
    /// A list even for one value, so that three `og:locale:alternate` tags
    /// and one `og:image:width` are read the same way; a string for one value
    /// and a list for several would be two shapes for one key.
    ///
    /// A `BTreeMap` rather than a `HashMap` because it iterates, and so
    /// serialises, in sorted key order: the same page always exports the same
    /// JSON, which a `HashMap`'s randomised order would not.
    pub structured: BTreeMap<String, Vec<String>>,
}

/// A microdata item or an `RDFa` resource: something with types and
/// properties.
///
/// # Why microdata and `RDFa` share it
///
/// Both syntaxes say the same thing, "this part of the page is a thing of
/// this type with these properties", and a consumer looking for a schema.org
/// `Product` should not need two readers depending on which syntax a site's
/// template happened to use. The shape is the JSON the WHATWG microdata
/// specification defines, so a consumer who knows that format already knows
/// this one.
///
/// `#[serde(rename = "type")]` is needed because `type` is a Rust keyword and
/// cannot be a field name; the field is `types` in Rust and `type` in JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    /// Absolute type IRIs, such as `https://schema.org/Product`. Empty for an
    /// untyped item.
    #[serde(rename = "type")]
    pub types: Vec<String>,
    /// The entity's own IRI (`itemid` or `resource`), resolved against the
    /// page, or `None` when it has none.
    pub id: Option<String>,
    /// Property name, as written in the page, to every value it was given, in
    /// page order.
    pub properties: BTreeMap<String, Vec<PropertyValue>>,
}

impl Entity {
    /// How many entries and bytes a copy of this entity costs.
    ///
    /// Recursive, which is safe only because the extractors never build an
    /// entity nested deeper than [`MAX_ENTITY_DEPTH`].
    fn weight(&self) -> (usize, usize) {
        let mut entries = 1;
        let mut bytes = self.types.iter().map(String::len).sum::<usize>()
            + self.id.as_ref().map_or(0, String::len);
        for (name, values) in &self.properties {
            bytes += name.len();
            for value in values {
                let (value_entries, value_bytes) = value.weight();
                entries += value_entries;
                bytes += value_bytes;
            }
        }
        (entries, bytes)
    }
}

/// One value of a microdata or `RDFa` property.
///
/// `#[serde(untagged)]` writes each variant as its bare contents, a JSON
/// string or a JSON object, with no `{"Text": ...}` wrapper around it. That
/// is the WHATWG microdata JSON shape, and reading it back works because a
/// string and an object can never be confused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropertyValue {
    /// A text or URL value.
    Text(String),
    /// A nested entity, such as the `Offer` inside a `Product`.
    Entity(Entity),
}

impl PropertyValue {
    /// How many entries and bytes a copy of this value costs.
    fn weight(&self) -> (usize, usize) {
        match self {
            Self::Text(text) => (1, text.len()),
            Self::Entity(entity) => entity.weight(),
        }
    }
}

/// The syntaxes this module reads, as they are named in [`Skipped`].
///
/// `#[non_exhaustive]` so that a syntax added later, such as microformats,
/// does not break a `match` written against this list today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Syntax {
    /// Prefixed `<meta>` tags.
    Meta,
    /// `<script type="application/ld+json">`.
    JsonLd,
    /// `itemscope` and `itemprop`.
    Microdata,
    /// `RDFa` Lite.
    Rdfa,
}

/// Why something on the page was not kept.
///
/// The reasons are a fixed vocabulary, rather than free text, so a consumer
/// can count them across a crawl; [`Skipped::detail`] carries the human
/// explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkipReason {
    /// It could not be parsed, such as JSON-LD with a trailing comma.
    Malformed,
    /// The page had more of these than one page is allowed.
    TooMany,
    /// It was bigger, or cost more to read, than the page had left.
    TooLarge,
    /// It was nested deeper than is allowed.
    TooDeep,
    /// A microdata item refers back to an item that contains it, so reading
    /// it would never end.
    Cycle,
}

/// A count of things skipped for one reason in one syntax.
///
/// One entry per syntax and reason, not one per occurrence: a page with ten
/// thousand oversized blocks must not be able to make the list recording
/// them ten thousand entries long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// The syntax the skipped markup was in.
    pub syntax: Syntax,
    /// Why it was skipped.
    pub reason: SkipReason,
    /// How many times this happened on the page.
    pub count: usize,
    /// What happened the first time, for a person reading the item.
    ///
    /// Not a stable format: it quotes parser messages, which change between
    /// versions. Match on `syntax` and `reason` instead.
    pub detail: String,
}

/// Records one skip, merging it into the entry for its syntax and reason.
///
/// `detail` is a closure so that the message, which allocates, is only built
/// the first time; every later occurrence only bumps the count.
fn record(
    skipped: &mut Vec<Skipped>,
    syntax: Syntax,
    reason: SkipReason,
    detail: impl FnOnce() -> String,
) {
    if let Some(entry) = skipped
        .iter_mut()
        .find(|entry| entry.syntax == syntax && entry.reason == reason)
    {
        entry.count += 1;
    } else {
        skipped.push(Skipped {
            syntax,
            reason,
            count: 1,
            detail: detail(),
        });
    }
}

/// What one syntax may still spend on one page.
///
/// Every allocation an extractor makes on behalf of the page is taken from
/// here first, and refused when there is not enough left. Counting down
/// rather than up means the check and the charge are one call, which is what
/// keeps a new code path from allocating first and checking afterwards.
///
/// # Why every charge answers a [`Charge`]
///
/// `skipped` is how a consumer tells "the page has none" from "the page had
/// some and it was not kept". The charges once answered `bool`, and recording
/// a refusal was a second call beside each one, which six of them left out:
/// a microdata item came out typed `[]` or without its `itemid`, a property
/// whose value had been paid for lost it to its name, an `RDFa` resource lost
/// its id, a `prefix` declaration vanished, and a refused `vocab` switched off
/// the one around it. Nothing said why.
///
/// A refusal is now a [`Refused`], which is spent only by recording it:
/// [`Refused::record`], or [`OrRecord::or_record`] on the charge. Ignoring a
/// charge is an unused-`must_use` error under `-D warnings`; dropping a
/// refusal some other way (`.is_err()`, `let _ =`) panics in this crate's
/// tests; and `crawl/tests/it/metadata_skips.rs` fails on a charge consumed any
/// way but those, so the ones no test reaches are caught too.
#[derive(Debug)]
struct Budget {
    /// The syntax this budget is spent on, which is what a refusal is
    /// recorded under.
    syntax: Syntax,
    /// Tags, blocks, entities or values still allowed.
    entries: usize,
    /// Bytes of text still allowed.
    bytes: usize,
    /// Element visits, or JSON values, still allowed.
    work: usize,
}

/// What a charge against a [`Budget`] answers: `Ok` when it was taken.
type Charge = Result<(), Refused>;

/// A charge the budget refused, which must be recorded in `skipped`.
///
/// Its only way out is [`Refused::record`]; see [`Budget`] for why.
#[must_use = "a refusal must be recorded in `skipped`: call `record` or `or_record`"]
#[derive(Debug)]
struct Refused {
    /// The syntax whose budget refused.
    syntax: Syntax,
    /// Why, as `skipped` reports it.
    reason: SkipReason,
}

impl Refused {
    /// Records the refusal, merging it into the entry for its syntax and
    /// reason; `detail` is built only for the first.
    fn record(self, skipped: &mut Vec<Skipped>, detail: impl FnOnce() -> String) {
        record(skipped, self.syntax, self.reason, detail);
        // Recorded, so the test-only drop check below must not fire.
        #[cfg(test)]
        std::mem::forget(self);
    }
}

/// A refusal dropped without being recorded fails the test that dropped it.
///
/// Test builds only: on a crawl it would be a panic on a hostile page, and
/// the `must_use` lint and the scan in `crawl/tests/it/metadata_skips.rs`
/// already hold every build.
#[cfg(test)]
impl Drop for Refused {
    fn drop(&mut self) {
        assert!(
            std::thread::panicking(),
            "a {:?} refusal of the {:?} budget was dropped without being recorded in `skipped`",
            self.reason,
            self.syntax
        );
    }
}

/// Records a refused [`Charge`] and says whether it was taken, for the sites
/// that only need to know.
trait OrRecord {
    /// `true` if the charge was taken; otherwise records the refusal with
    /// `detail` and answers `false`.
    #[must_use = "a refused charge must also stop what it would have paid for"]
    fn or_record(self, skipped: &mut Vec<Skipped>, detail: impl FnOnce() -> String) -> bool;
}

impl OrRecord for Charge {
    fn or_record(self, skipped: &mut Vec<Skipped>, detail: impl FnOnce() -> String) -> bool {
        match self {
            Ok(()) => true,
            Err(refused) => {
                refused.record(skipped, detail);
                false
            }
        }
    }
}

impl Budget {
    /// A fresh budget for `syntax` with the shared byte allowance.
    const fn new(syntax: Syntax, entries: usize, work: usize) -> Self {
        Self {
            syntax,
            entries,
            bytes: MAX_BYTES,
            work,
        }
    }

    /// The refusal for `reason` under this budget's syntax, or `Ok` when
    /// `taken`.
    const fn charge(&self, taken: bool, reason: SkipReason) -> Charge {
        if taken {
            Ok(())
        } else {
            Err(Refused {
                syntax: self.syntax,
                reason,
            })
        }
    }

    /// Takes one entry; refused as `too_many` when none are left.
    fn take_entry(&mut self) -> Charge {
        let taken = take(&mut self.entries, 1);
        self.charge(taken, SkipReason::TooMany)
    }

    /// Takes `bytes` bytes of text, all or nothing; refused as `too_large`.
    ///
    /// All or nothing so that one oversized value is refused without using up
    /// the allowance the smaller values after it would have fitted in.
    fn take_bytes(&mut self, bytes: usize) -> Charge {
        let taken = take(&mut self.bytes, bytes);
        self.charge(taken, SkipReason::TooLarge)
    }

    /// Whether `bytes` bytes of text would be taken, without taking them;
    /// refused as `too_large`. For text measured as it is read.
    const fn check_bytes(&self, bytes: usize) -> Charge {
        self.charge(bytes <= self.bytes, SkipReason::TooLarge)
    }

    /// Takes `work` units of work, all or nothing; refused as `too_large`.
    fn take_work(&mut self, work: usize) -> Charge {
        let taken = take(&mut self.work, work);
        self.charge(taken, SkipReason::TooLarge)
    }

    /// Takes what a copy of a value costs, `(entries, bytes)` from its
    /// `weight`, all or nothing; refused as `too_many`.
    ///
    /// Charged so that a value listed under several property names costs
    /// what writing it out again would. Without it, `itemprop="a b c d"` on
    /// an element holding a large nested item copies it four times for the
    /// price of one, and nesting such elements multiplies the copies at every
    /// level.
    fn take_copy(&mut self, (entries, bytes): (usize, usize)) -> Charge {
        let taken = entries <= self.entries && bytes <= self.bytes;
        if taken {
            self.entries -= entries;
            self.bytes -= bytes;
        }
        self.charge(taken, SkipReason::TooMany)
    }

    /// Takes work and bytes together, all or nothing; refused as
    /// `too_large`.
    fn take_work_and_bytes(&mut self, work: usize, bytes: usize) -> Charge {
        let taken = work <= self.work && bytes <= self.bytes;
        if taken {
            self.work -= work;
            self.bytes -= bytes;
        }
        self.charge(taken, SkipReason::TooLarge)
    }
}

/// Subtracts `amount` from `left` if there is that much, and says whether
/// there was.
///
/// `checked_sub` returns `None` instead of wrapping below zero, which turns
/// "is there enough" and "take it" into a single step.
fn take(left: &mut usize, amount: usize) -> bool {
    match left.checked_sub(amount) {
        Some(remaining) => {
            *left = remaining;
            true
        }
        None => false,
    }
}

/// The text inside `element`, trimmed, or `None`, with a `too_large` skip
/// recorded, if reading it would exceed the budget.
///
/// This is the DOM's `textContent`: every text node below the element,
/// concatenated. Each node visited is counted, and the text is checked
/// against the byte allowance before it is appended rather than after, so an
/// oversized property costs its own size at most.
fn text_content(
    element: ElementRef<'_>,
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Option<String> {
    let detail = || "a property's text cost more to read than the page had left".to_owned();
    let mut text = String::new();
    // `ElementRef` dereferences to its tree node, which is what the walk
    // starts from. It walks with a loop rather than recursion, so a deeply
    // nested element cannot overflow the stack here, and it leaves out what a
    // `<template>` holds, which `textContent` does not include either.
    for node in crate::markup::subtree_nodes(element) {
        if !budget.take_work(1).or_record(skipped, detail) {
            return None;
        }
        if let Some(fragment) = node.value().as_text() {
            if !budget
                .check_bytes(text.len() + fragment.len())
                .or_record(skipped, detail)
            {
                return None;
            }
            text.push_str(fragment);
        }
    }
    // Trimmed in place: `truncate` drops the trailing whitespace and `drain`
    // the leading, which avoids copying the text into a second string.
    let end = text.trim_end().len();
    text.truncate(end);
    let start = text.len() - text.trim_start().len();
    text.drain(..start);
    budget
        .take_bytes(text.len())
        .or_record(skipped, detail)
        .then_some(text)
}

/// Resolves a URL attribute against the page's base.
///
/// A value that does not resolve becomes the empty string, which is what the
/// WHATWG microdata specification says a URL property's value is in that
/// case. So does a blank one: a blank value is no value, and resolved it
/// would be the page's own URL, which `<img itemprop="image" src="">` would
/// then give as the item's image (the rule `absolute_url` keeps,
/// `docs/crawler/extraction.rst`). An id that comes to the empty string is
/// no id.
fn resolve(base: &Url, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    crate::host::join(base, value)
        .map(String::from)
        .unwrap_or_default()
}

/// The distinct tokens of a space-separated attribute, in order, at most
/// [`MAX_TOKENS`] of them.
fn unique_tokens(value: &str) -> Vec<&str> {
    let mut tokens: Vec<&str> = Vec::new();
    for token in value.split_ascii_whitespace().take(MAX_TOKENS) {
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Item;
    use crate::middleware::builtin::testing::html_response;

    /// A news article carrying Open Graph, a Twitter Card, Dublin Core and
    /// three JSON-LD blocks, as a real publishing template writes them.
    const NEWS_ARTICLE: &str = include_str!("testdata/news-article.html");
    /// A product page described with microdata.
    const PRODUCT: &str = include_str!("testdata/product.html");

    /// Proves the outward shape: exactly these top-level keys, each syntax
    /// under its own, so a consumer can tell Open Graph's `og:title` from
    /// schema.org's `headline` by where it sits.
    ///
    /// The key set is compared whole because adding, renaming or dropping a
    /// key is a breaking change for every system reading the export, and it
    /// should fail a test rather than ship.
    #[test]
    fn a_news_article_yields_every_syntax_under_its_own_key() -> crate::Result<()> {
        let response = html_response(
            "https://news.example.com/2026/09/rivers-running-dry",
            NEWS_ARTICLE,
        )?;
        let metadata = Metadata::extract(&response);
        let json = serde_json::to_value(&metadata)?;

        let keys: Vec<&str> = json
            .as_object()
            .map(|object| object.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            ["json_ld", "meta", "microdata", "rdfa", "skipped", "url"],
            "the item's top-level keys are a contract with its consumers: {keys:?}"
        );
        assert_eq!(
            json["url"], "https://news.example.com/2026/09/rivers-running-dry",
            "the item must say which page it describes"
        );
        assert_eq!(
            json["meta"][2],
            serde_json::json!({
                "vocabulary": "opengraph",
                "property": "og:title",
                "content": "Rivers are running dry across the south",
                "structured": {},
            }),
            "a meta tag must carry its vocabulary, its property as written, and \
             an always-present structured map"
        );
        assert_eq!(
            json["json_ld"][0]["@type"], "NewsArticle",
            "the article's schema.org description must be under json_ld"
        );
        assert_eq!(
            json["microdata"],
            serde_json::json!([]),
            "a syntax the page does not use must be an empty list, not missing"
        );
        assert!(
            metadata.skipped.is_empty(),
            "nothing on a well-formed page is skipped: {:?}",
            metadata.skipped
        );
        Ok(())
    }

    /// Proves an extracted value survives the trip through `Item` and back.
    ///
    /// Items reach pipelines as JSON and a pipeline reads them back with
    /// `Item::deserialize`. The untagged `PropertyValue` is the part that
    /// could fail to: were a nested entity read back as something else, or
    /// refused, every pipeline that wanted the typed value would lose it.
    #[test]
    fn metadata_round_trips_through_an_item() -> crate::Result<()> {
        let response = html_response("https://shop.example.com/products/trailhead-40", PRODUCT)?;
        let metadata = Metadata::extract(&response);
        assert!(
            !metadata.microdata.is_empty(),
            "the product fixture must yield microdata for this test to mean anything"
        );
        let item = Item::new(&metadata)?;
        assert_eq!(
            item.deserialize::<Metadata>()?,
            metadata,
            "reading the item back must give the value that was written"
        );
        Ok(())
    }

    /// Proves a page with no metadata is empty and a page whose only
    /// metadata was skipped is not.
    ///
    /// The spider emits nothing for an empty page. Treating a page whose
    /// JSON-LD was all malformed as empty too would hide exactly the pages a
    /// site owner most needs to hear about.
    #[test]
    fn only_a_page_that_said_nothing_is_empty() -> crate::Result<()> {
        let plain = html_response(
            "https://example.com/",
            "<html><head><title>Hi</title><meta name=\"description\" content=\"x\"></head></html>",
        )?;
        assert!(
            Metadata::extract(&plain).is_empty(),
            "a title and a plain description are not structured metadata"
        );

        let broken = html_response(
            "https://example.com/",
            r#"<script type="application/ld+json">{"@type": </script>"#,
        )?;
        let metadata = Metadata::extract(&broken);
        assert!(
            !metadata.is_empty(),
            "a page whose only metadata was malformed must still be reported: {metadata:?}"
        );
        Ok(())
    }

    /// Proves the skip record counts repeats in one entry and keeps the
    /// first detail.
    ///
    /// One entry per occurrence would let a page with ten thousand broken
    /// blocks make its item ten thousand entries long, which is the
    /// allocation the limits exist to prevent.
    #[test]
    fn repeated_skips_share_one_entry() {
        let mut skipped = Vec::new();
        for n in 0..3 {
            record(&mut skipped, Syntax::JsonLd, SkipReason::Malformed, || {
                format!("block {n}")
            });
        }
        record(&mut skipped, Syntax::Rdfa, SkipReason::TooDeep, || {
            "deep".to_owned()
        });
        assert_eq!(
            skipped,
            vec![
                Skipped {
                    syntax: Syntax::JsonLd,
                    reason: SkipReason::Malformed,
                    count: 3,
                    detail: "block 0".to_owned(),
                },
                Skipped {
                    syntax: Syntax::Rdfa,
                    reason: SkipReason::TooDeep,
                    count: 1,
                    detail: "deep".to_owned(),
                },
            ],
            "repeats must merge into one counted entry that keeps the first detail"
        );
    }
}
