//! [`Stage`]: one step of finding a prop's value, with the stages that
//! refine what it finds ([`Stage::then`]) and the transforms run on the
//! result ([`Stage::transforms`]).
//!
//! # What a stage reads
//!
//! A prop's own stages read the page. A nested stage reads each value its
//! parent found, and what that means follows what the value is:
//!
//! * an element (a `css` stage that has nested stages keeps the elements it
//!   matched): a nested `css` selects within it, a nested `attr` reads one
//!   of its attributes (`datetime`, or `img@src` for an element within), a
//!   nested `regex` searches its text;
//! * text: a nested `regex` searches it;
//! * a list (a regular expression's unnamed groups): every nested stage
//!   runs on each element, and the results are collected back into the
//!   list in order;
//! * an object: a nested `jsonld` or `microdata` stage queries it with its
//!   `JSONPath` (`$.name` below a JSON-LD node), and any other stage runs on
//!   each of its values, key by key, writing each result back under its
//!   key. A nested stage's `field` narrows it to that one key.
//!
//! A value a nested stage finds nothing in is dropped and counted.

use serde::{Deserialize, Serialize};

use super::transform::TransformSpec;

/// How a [`Stage`]'s `value` is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StageKind {
    /// A CSS selector: the text of each element it matches, or, under a
    /// stage that has nested stages, the elements themselves.
    Css,
    /// An attribute: `css@attribute` on the page (`a.author@href`); on an
    /// element a nested stage reads, the attribute's name alone
    /// (`datetime`) or `css@attribute` for an element within it.
    Attr,
    /// A regular expression. Its shape follows its pattern: named groups
    /// yield one dict per match, one unnamed group its text, no group the
    /// whole match, and several unnamed groups a list of their texts.
    Regex,
    /// A `JSONPath` over the page's JSON-LD blocks as one array (or a JSON
    /// body), or over the object a parent stage found.
    Jsonld,
    /// A `JSONPath` over the page's microdata and `RDFa` entities as one
    /// array, or over the object a parent stage found.
    Microdata,
    /// An `XPath` expression, which extraction never matches.
    Xpath,
}

/// One step of finding a prop's value: see the module doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    /// On an `object` prop's own stage, the key it fills (empty: the stage
    /// finds whole objects); on a nested stage, the one key of an object
    /// it runs on (empty: every key).
    #[serde(default)]
    pub field: String,
    /// How `value` is read.
    pub kind: StageKind,
    /// The selector, attribute, pattern or path, by `kind`.
    pub value: String,
    /// Among a prop's stages, the highest is tried first.
    #[serde(default)]
    pub priority: i64,
    /// The stages each value this one finds runs through, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<Stage>,
    /// The transforms run, in order, on what this stage and its nested
    /// stages found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transforms: Vec<TransformSpec>,
}

impl Stage {
    /// A stage reading `value` as `kind`, at default priority, with
    /// nothing nested.
    #[must_use]
    pub fn new(kind: StageKind, value: impl Into<String>) -> Self {
        Self {
            field: String::new(),
            kind,
            value: value.into(),
            priority: 0,
            then: Vec::new(),
            transforms: Vec::new(),
        }
    }
}
