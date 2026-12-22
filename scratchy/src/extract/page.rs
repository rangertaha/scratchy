//! One page as extraction reads it ([`Page`]), and the [`Budget`] every
//! read from it is charged to.
//!
//! # `<template>` contents are left out
//!
//! A browser keeps what a `<template>` holds out of the document until a
//! script copies it in, and extraction reads the page a browser shows: an
//! element reached only by descending into a template is skipped
//! ([`is_template_content`]), and text is read through
//! `markup::subtree_nodes` and `markup::page_nodes`, which do not descend
//! into one. A selector a spider author runs in code still sees template
//! contents (`crawl/tests/it/inert_templates.rs`); one an extractor names is
//! configuration, and reads the rendered page.
//!
//! # Bounded by the budget, not by the page
//!
//! Everything read here is the page's to decide: a million elements a
//! selector matches, a megabyte of text under one element, a JSON array of
//! a million entries, five hundred nested `<div>`s a `div` stage nested in
//! a `div` stage matches again and again. So every match is taken through
//! the page's one [`Budget`]: at most [`MAX_MATCHES`] per stage,
//! [`MAX_NODES`] nodes made by every stage of the page together, nested
//! ones included, [`MAX_VALUES`] values and
//! [`MAX_TEXT_BYTES`] bytes of text for the page's whole item (a JSON match
//! charged its JSON text's length before it is copied), and at most
//! [`MAX_NODE_VISITS`] nodes walked to read text or to match a nested
//! stage's selector within a value, so matches that read to nothing, and
//! nested walks that overlap on a deeply nested page, cost the budget too.

use std::cell::{Cell, OnceCell};
use std::collections::HashMap;

use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use crate::metadata::Metadata;
use crate::response::Response;

/// Matches one stage may take on one input.
pub const MAX_MATCHES: usize = 1_000;

/// Nodes (elements, texts, JSON matches) every stage of one page may make
/// together, a page's own and the nested ones alike: what bounds a nested
/// stage's fan-out, each value it reads making as many as it matches.
pub const MAX_NODES: usize = 10_000;

/// Values one page's item may hold, over all its props.
pub const MAX_VALUES: usize = 10_000;

/// Bytes of text one page's item may copy out of the page, over all its
/// props.
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// Bytes of text one value may hold: a whole article's body fits.
pub const MAX_VALUE_BYTES: usize = 256 * 1024;

/// Bytes of the page's text a `regex` stage on the page searches.
pub const MAX_PAGE_TEXT_BYTES: usize = 1024 * 1024;

/// Nodes one page's item may walk to read text or to match a nested
/// stage's selector, over all its props.
pub const MAX_NODE_VISITS: usize = 4_000_000;

/// What one page's extraction may still take: see the module doc.
#[derive(Debug)]
pub struct Budget {
    values: Cell<usize>,
    nodes: Cell<usize>,
    /// Whether running out of `nodes` was recorded yet: it is, once a page.
    told: Cell<bool>,
    bytes: Cell<usize>,
    visits: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            values: Cell::new(MAX_VALUES),
            nodes: Cell::new(MAX_NODES),
            told: Cell::new(false),
            bytes: Cell::new(MAX_TEXT_BYTES),
            visits: Cell::new(MAX_NODE_VISITS),
        }
    }
}

impl Budget {
    /// Every allowance back to its full size.
    pub fn reset(&self) {
        self.values.set(MAX_VALUES);
        self.nodes.set(MAX_NODES);
        self.told.set(false);
        self.bytes.set(MAX_TEXT_BYTES);
        self.visits.set(MAX_NODE_VISITS);
    }

    /// How many nodes the page's stages may still make.
    #[must_use]
    pub fn nodes_left(&self) -> usize {
        self.nodes.get()
    }

    /// How many nodes the page's item may still walk, to read text or to
    /// match a nested stage's selector within a value.
    #[must_use]
    pub fn visits_left(&self) -> usize {
        self.visits.get()
    }

    /// Takes one node of a walk: whether one was left.
    pub(crate) fn take_visit(&self) -> bool {
        let left = self.visits.get();
        self.visits.set(left.saturating_sub(1));
        left > 0
    }

    /// Counts `count` nodes a stage made.
    pub(crate) fn spend_nodes(&self, count: usize) {
        self.nodes.set(self.nodes.get().saturating_sub(count));
    }

    /// Whether this is the first time the page's nodes ran out: what is
    /// dropped then is counted once, not once per value it would have read.
    pub(crate) fn first_told(&self) -> bool {
        !self.told.replace(true)
    }

    /// Takes one node's slot: whether one was left.
    pub(crate) fn take_node(&self) -> bool {
        let left = self.nodes.get();
        self.nodes.set(left.saturating_sub(1));
        left > 0
    }

    /// How many values are left.
    #[must_use]
    pub fn values_left(&self) -> usize {
        self.values.get()
    }

    /// Counts `count` values kept.
    pub fn spend(&self, count: usize) {
        self.values.set(self.values.get().saturating_sub(count));
    }

    /// Takes one value's slot, for a reader that makes its values itself
    /// (a feed's entries): whether one was left.
    pub fn take_value_slot(&self) -> bool {
        let left = self.values.get();
        self.values.set(left.saturating_sub(1));
        left > 0
    }

    /// The most bytes the next piece of text may hold, or `None` when the
    /// page's text budget is spent.
    fn text_room(&self) -> Option<usize> {
        let left = self.bytes.get();
        (left > 0).then(|| left.min(MAX_VALUE_BYTES))
    }

    /// `text`, cut to what the budget allows and charged to it, or `None`
    /// when the budget is spent.
    pub fn take_text(&self, text: &str) -> Option<String> {
        let room = self.text_room()?;
        let cut = &text[..floor_char_boundary(text, room)];
        self.bytes.set(self.bytes.get() - cut.len());
        Some(cut.to_owned())
    }

    /// `element`'s text, within the budget and charged to it (the bytes
    /// kept and every node walked to find them), or `None` when the budget
    /// is spent.
    pub(crate) fn element_text(&self, element: ElementRef<'_>) -> Option<String> {
        let room = self.text_room()?;
        let visits = self.visits.get();
        if visits == 0 {
            return None;
        }
        let (text, walked) = read_text(element, room, visits);
        self.visits.set(visits - walked);
        self.bytes.set(self.bytes.get().saturating_sub(text.len()));
        Some(text)
    }

    /// `value`, a match out of a JSON document, charged to the budget
    /// before it is copied: a string cut as [`Budget::take_text`] cuts one,
    /// anything else whole when its JSON text fits the room one value may
    /// take.
    pub(crate) fn take_value(&self, value: &Value) -> Taken {
        if let Value::String(text) = value {
            return self
                .take_text(text)
                .map_or(Taken::Spent, |text| Taken::Kept(Value::String(text)));
        }
        let Some(room) = self.text_room() else {
            return Taken::Spent;
        };
        match json_size_within(value, room) {
            Some(size) => {
                self.bytes.set(self.bytes.get().saturating_sub(size));
                Taken::Kept(value.clone())
            }
            None => Taken::TooLarge,
        }
    }
}

/// What [`Budget::take_value`] made of a match.
pub(crate) enum Taken {
    /// The match, copied and charged.
    Kept(Value),
    /// Too large for the room one value may take: skipped.
    TooLarge,
    /// The budget is spent: no match after this one is taken either.
    Spent,
}

/// The length of `value`'s JSON text, or `None` once it passes `max`,
/// counted without writing the text out.
fn json_size_within(value: &Value, max: usize) -> Option<usize> {
    let mut size = 0usize;
    let mut stack = vec![value];
    while let Some(value) = stack.pop() {
        size = size.saturating_add(match value {
            Value::Null | Value::Bool(_) => 5,
            Value::Number(_) => 24,
            Value::String(text) => text.len() + 2,
            Value::Array(items) => {
                stack.extend(items);
                items.len() + 2
            }
            Value::Object(map) => {
                for (key, item) in map {
                    size = size.saturating_add(key.len() + 4);
                    stack.push(item);
                }
                2
            }
        });
        if size > max {
            return None;
        }
    }
    Some(size)
}

/// The largest index at most `index` that is a char boundary of `text`.
pub(crate) fn floor_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    (0..=index)
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(0)
}

/// Whether `element` is an HTML `<template>`; one in SVG or `MathML` is an
/// ordinary element.
fn is_html_template(element: ElementRef<'_>) -> bool {
    let name = &element.value().name;
    &*name.local == "template" && &*name.ns == "http://www.w3.org/1999/xhtml"
}

/// Whether `element` was reached only by descending into a `<template>`:
/// not the template element itself, but anything below it.
#[must_use]
pub fn is_template_content(element: ElementRef<'_>) -> bool {
    // `ego_tree::NodeRef::parent`, clippy's suggested path form, needs
    // `ego-tree` as a direct dependency to name; it reaches this crate only
    // through `scraper`, which does not re-export it.
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "ego_tree::NodeRef::parent is not nameable without adding ego-tree as a direct \
                   dependency for this one call"
    )]
    std::iter::successors(element.parent(), |node| node.parent())
        .filter_map(ElementRef::wrap)
        .any(is_html_template)
}

/// `element`'s own text and every descendant's, but what a `<template>`
/// holds, trimmed, at most `max_bytes` long: what a `css` stage reads.
#[must_use]
pub fn element_text(element: ElementRef<'_>, max_bytes: usize) -> String {
    read_text(element, max_bytes, usize::MAX).0
}

/// [`element_text`], stopping too once `max_visits` nodes are walked, and
/// how many were.
fn read_text(element: ElementRef<'_>, max_bytes: usize, max_visits: usize) -> (String, usize) {
    let mut text = String::new();
    let mut visits = 0usize;
    for node in crate::markup::subtree_nodes(element) {
        if visits == max_visits {
            break;
        }
        visits += 1;
        if let Some(fragment) = node.value().as_text() {
            let left = max_bytes - text.len();
            if fragment.len() >= left {
                text.push_str(&fragment[..floor_char_boundary(fragment, left)]);
                break;
            }
            text.push_str(fragment);
        }
    }
    (text.trim().to_owned(), visits)
}

/// The page's text, every tree the parser built but what a `<template>`
/// holds, trimmed, at most `max_bytes` long: what a `regex` stage on the
/// page searches.
fn page_text(doc: &Html, max_bytes: usize) -> String {
    let mut text = String::new();
    for node in crate::markup::page_nodes(doc) {
        if let Some(fragment) = node.value().as_text() {
            let left = max_bytes - text.len();
            if fragment.len() >= left {
                text.push_str(&fragment[..floor_char_boundary(fragment, left)]);
                break;
            }
            text.push_str(fragment);
        }
    }
    text.trim().to_owned()
}

/// Every element `css` matches in `doc`, its root element included
/// (`html@lang` reads `<html lang>`), but those inside a `<template>`, in
/// document order.
pub(crate) fn select_in_page<'d: 's, 's>(
    doc: &'d Html,
    css: &'s Selector,
) -> impl Iterator<Item = ElementRef<'d>> + 's {
    doc.select(css).filter(|found| !is_template_content(*found))
}

/// Every element `css` matches below `element`, but those inside a
/// `<template>`, in document order, each node walked to find them
/// charged to `budget`'s walk allowance: the walk ends, the matches with
/// it, once that is spent. A nested stage walks the subtree of each value
/// its parent found, so on a page of deep nesting the walks overlap, each
/// element walked once for every match above it; charged, they cost the
/// page's allowance, not the page's size times its depth.
pub(crate) fn select_within<'d: 's, 's>(
    element: ElementRef<'d>,
    css: &'s Selector,
    budget: &'s Budget,
) -> impl Iterator<Item = ElementRef<'d>> + 's {
    crate::markup::subtree_nodes(element)
        .skip(1)
        .map_while(|node| budget.take_visit().then_some(node))
        .filter_map(ElementRef::wrap)
        .filter(move |found| css.matches_with_scope(found, Some(element)))
}

/// What a page's stages read: an HTML document, or a JSON body.
#[derive(Debug, Clone, Copy)]
enum Body<'a> {
    Html(&'a Html),
    Json(&'a Value),
}

/// A page's structured data, read out of its document once.
struct Structured {
    /// Its JSON-LD blocks, as one array.
    json_ld: Value,
    /// Its microdata and `RDFa` entities, concatenated, as one array.
    microdata: Value,
}

/// One fetched page as extraction reads it: what its stages need derived
/// lazily, at most once, and its [`Budget`], shared by every extractor
/// extracted from it.
pub struct Page<'a> {
    response: &'a Response,
    body: Body<'a>,
    budget: Budget,
    structured: OnceCell<Structured>,
    text: OnceCell<String>,
    meta: OnceCell<MetaIndex<'a>>,
    main_text: OnceCell<Option<Vec<String>>>,
    base: OnceCell<url::Url>,
}

/// The attributes a `<meta>` element is named by, which [`MetaIndex`]
/// keys: what a `meta[<attribute>='<value>']@…` stage compiles to a lookup
/// in it (`compile::Matcher::Meta`).
pub(crate) const META_KEYS: [&str; 4] = ["name", "property", "itemprop", "http-equiv"];

/// `value` of a `<meta>` element's attribute `key` as [`MetaIndex`] keys
/// it: as written, but an `http-equiv`'s in lower case, since HTML reads
/// that attribute's value in any case and a CSS selector on it matches so.
fn meta_value(key: &str, value: &str) -> String {
    if key == "http-equiv" {
        value.to_ascii_lowercase()
    } else {
        value.to_owned()
    }
}

/// A page's `<meta>` elements, read in one walk of the document, by the
/// attribute that names each ([`META_KEYS`]) and its value ([`meta_value`]), in
/// document order and without a template's: what a `meta[…]@…` stage
/// read with a walk of its own per stage before, some 30 walks a page for
/// the Open Graph, Twitter and site extractors of one article.
type MetaIndex<'a> = HashMap<(&'static str, String), Vec<ElementRef<'a>>>;

impl<'a> Page<'a> {
    /// `response`, its body parsed as the HTML `doc`: every stage kind but
    /// `xpath` reads it.
    #[must_use]
    pub fn html(response: &'a Response, doc: &'a Html) -> Self {
        Self::new(response, Body::Html(doc))
    }

    /// `response`, its body parsed as the JSON `body`: only a `jsonld`
    /// stage reads it, its `JSONPath` over the whole body.
    #[must_use]
    pub fn json(response: &'a Response, body: &'a Value) -> Self {
        Self::new(response, Body::Json(body))
    }

    fn new(response: &'a Response, body: Body<'a>) -> Self {
        Self {
            response,
            body,
            budget: Budget::default(),
            structured: OnceCell::new(),
            text: OnceCell::new(),
            meta: OnceCell::new(),
            main_text: OnceCell::new(),
            base: OnceCell::new(),
        }
    }

    /// What reads from this page may still take.
    #[must_use]
    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    /// The page's URL.
    #[must_use]
    pub fn url(&self) -> &url::Url {
        &self.response.url
    }

    /// The base a relative URL on the page resolves against: for an HTML
    /// page its `<base href>` when it declares one, else its URL
    /// ([`Response::base_in`]); for a JSON body its URL. Found once a page.
    ///
    /// [`Response::base_in`]: crate::response::Response::base_in
    #[must_use]
    pub fn base(&self) -> &url::Url {
        self.base.get_or_init(|| match self.body {
            Body::Html(doc) => self.response.base_in(doc),
            Body::Json(_) => self.response.url.clone(),
        })
    }

    /// The document, for an HTML page.
    pub(crate) fn doc(&self) -> Option<&'a Html> {
        match self.body {
            Body::Html(doc) => Some(doc),
            Body::Json(_) => None,
        }
    }

    fn structured(&self, doc: &Html) -> &Structured {
        self.structured.get_or_init(|| {
            let metadata = Metadata::extract_in(self.response, doc);
            Structured {
                json_ld: Value::Array(metadata.json_ld),
                microdata: Value::Array(
                    metadata
                        .microdata
                        .into_iter()
                        .chain(metadata.rdfa)
                        .filter_map(|entity| serde_json::to_value(entity).ok())
                        .collect(),
                ),
            }
        })
    }

    /// What a `jsonld` stage on the page queries: the page's JSON-LD
    /// blocks as one array, or the whole body of a JSON page.
    #[must_use]
    pub fn json_ld(&self) -> &Value {
        match self.body {
            Body::Json(value) => value,
            Body::Html(doc) => &self.structured(doc).json_ld,
        }
    }

    /// What a `microdata` stage on the page queries: its microdata and
    /// `RDFa` entities as one array; `None` for a JSON page.
    #[must_use]
    pub fn microdata(&self) -> Option<&Value> {
        match self.body {
            Body::Json(_) => None,
            Body::Html(doc) => Some(&self.structured(doc).microdata),
        }
    }

    /// The `<meta>` elements whose `attribute` ([`META_KEYS`]) is `value`
    /// exactly, in document order, as `meta[attribute='value']` selects
    /// them; none on a JSON page.
    pub(crate) fn meta(&self, attribute: &str, value: &str) -> &[ElementRef<'a>] {
        let Some(doc) = self.doc() else {
            return &[];
        };
        let index = self.meta.get_or_init(|| {
            let mut index: MetaIndex<'a> = HashMap::new();
            let elements = crate::markup::page_nodes(doc)
                .filter_map(ElementRef::wrap)
                .filter(|element| element.value().name() == "meta");
            for element in elements {
                for key in META_KEYS {
                    if let Some(named) = element.value().attr(key) {
                        index
                            .entry((key, meta_value(key, named)))
                            .or_default()
                            .push(element);
                    }
                }
            }
            index
        });
        let Some(key) = META_KEYS.into_iter().find(|key| *key == attribute) else {
            return &[];
        };
        index
            .get(&(key, meta_value(key, value)))
            .map_or(&[], Vec::as_slice)
    }

    /// The `content` of the first `<meta>` element whose `attribute`
    /// (`name`, `property`, `itemprop` or `http-equiv`) is `value` and that
    /// has one, trimmed: the site's
    /// name of `og:site_name`, say. `None` on a JSON page.
    #[must_use]
    pub fn meta_content(&self, attribute: &str, value: &str) -> Option<String> {
        self.meta(attribute, value)
            .iter()
            .find_map(|element| element.value().attr("content"))
            .map(str::trim)
            .filter(|content| !content.is_empty())
            .map(str::to_owned)
    }

    /// The page's main text, as paragraphs: the paragraph blocks (`p`, `li`,
    /// `blockquote`, `pre`, the innermost of nested ones) of the block
    /// Mozilla's Readability keeps as the article, not its headings,
    /// captions or the page around it, each read as [`element_text`] reads
    /// (a template's contents left out), its words joined by single spaces.
    /// `None` for a JSON page, or when Readability finds no article or it
    /// has no paragraph. Computed once, when first asked: Readability
    /// works on a copy of the page's tree in a DOM of its own
    /// (`readable.rs`), so only a caller that needs it pays for it.
    #[must_use]
    pub fn main_text(&self) -> Option<&[String]> {
        self.main_text
            .get_or_init(|| super::readable::main_text_of(self.doc()?, self.response.url.as_str()))
            .as_deref()
    }

    /// The language the page declares, `<html lang>` as written; `None`
    /// for a JSON page or one declaring none.
    #[must_use]
    pub fn lang(&self) -> Option<&'a str> {
        self.doc()?
            .root_element()
            .value()
            .attr("lang")
            .filter(|lang| !lang.trim().is_empty())
    }

    /// Whether the page has any JSON-LD node: an HTML page's blocks, or a
    /// JSON page's body.
    pub(crate) fn has_json_ld(&self) -> bool {
        match self.json_ld() {
            Value::Array(nodes) => !nodes.is_empty(),
            Value::Null => false,
            _ => true,
        }
    }

    /// Whether the page has any microdata or `RDFa` entity.
    pub(crate) fn has_microdata(&self) -> bool {
        self.microdata()
            .and_then(Value::as_array)
            .is_some_and(|entities| !entities.is_empty())
    }

    /// The page's text a `regex` stage on the page searches: every text
    /// but a template's, within [`MAX_PAGE_TEXT_BYTES`]; empty for a JSON
    /// page.
    pub(crate) fn haystack(&self) -> &str {
        self.text.get_or_init(|| {
            self.doc()
                .map(|doc| page_text(doc, MAX_PAGE_TEXT_BYTES))
                .unwrap_or_default()
        })
    }
}
