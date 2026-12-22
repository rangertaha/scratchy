//! Transforms: what a stage does to the values it found before they are
//! held to the prop's type. Each is one [`Transform`] impl, built from its
//! parameters by a factory registered by name in the [`catalogue`]: a
//! stage's transforms are looked up there once, when the extractor is
//! compiled, and nothing else names one.
//!
//! | Transform | Parameters | Does |
//! |---|---|---|
//! | `date` | `format`?, `timezone`? | text to an RFC 3339 instant |
//! | `number` | `decimal`?, `thousands`? | text to a number |
//! | `bool` | | `true`/`yes`/`on`/`1` and `false`/`no`/`off`/`0` |
//! | `trim`, `lower`, `upper` | | the text's ends trimmed, its case |
//! | `strip_html` | | markup taken out of text |
//! | `absolute_url` | | a URL resolved against the page's base |
//! | `replace` | `pattern`, `with` | a regular expression's matches |
//! | `split` | `on` | text into its parts, each a value |
//! | `join` | `with` | every value into one text |
//! | `first`, `last` | | one value of them all |
//! | `truncate` | `chars` | text cut to so many characters |
//! | `default` | `value` | a value when the stage found none |
//!
//! # Values, one at a time or all at once
//!
//! Most transforms take one value at a time, through [`PerValue`]: a value
//! one refuses is dropped and counted, a list value (a regular
//! expression's unnamed groups) is taken element by element, and a dict
//! (its named groups) value by value. `split`, `join`, `first`, `last` and
//! `default` take the stage's values all at once.
//!
//! # A blank value stays blank
//!
//! Empty or whitespace text is no value (`PropType::fit` drops it), and
//! no transform makes one of it: [`PerValue`] hands a blank value on
//! untouched rather than to its transform, so `absolute_url` never makes
//! the page's own URL of `content=""`, nor `replace` a word of nothing,
//! and the prop's next selector is tried. `default` alone makes a value
//! of none ([`Transform::makes_from_nothing`]); `crawl`'s test
//! `no_transform_makes_a_value_of_a_blank_one` holds every transform the
//! catalogue lists to this.

pub(crate) mod date;
mod sequence;
mod text;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use super::types::Shape;

/// A transform as an extractor names it: which, and its parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransformSpec {
    /// Its name in the [`catalogue`].
    pub name: String,
    /// Its parameters, by name.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub params: Map<String, Value>,
}

impl TransformSpec {
    /// The transform `name` with no parameters.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            params: Map::new(),
        }
    }

    /// This transform with `param` set to `value`.
    #[must_use]
    pub fn with(mut self, param: &str, value: impl Into<Value>) -> Self {
        self.params.insert(param.to_owned(), value.into());
        self
    }
}

/// What a transform may read beyond the values: the page they came from.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// The page's base, which `absolute_url` resolves against: its
    /// `<base href>` when it declares one, else its URL (`Page::base`).
    pub base: &'a Url,
}

/// Every field as a derived `Debug` would print it, with the URL through
/// `RedactedUrl`.
impl fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context")
            .field("base", &crate::request::RedactedUrl(self.base))
            .finish()
    }
}

/// What a transform made of a stage's values: those it kept or made, in
/// order, and each it refused with why.
#[derive(Debug, Default)]
pub struct Applied {
    /// The values after it.
    pub values: Vec<Value>,
    /// Each value refused, and why, in fixed words.
    pub refused: Vec<(Value, &'static str)>,
}

/// One transform, built from its parameters: see the module doc.
pub trait Transform: fmt::Debug + Send + Sync {
    /// The shape of what it makes of values of shape `input`, or why it
    /// cannot take them: what an extractor's validation reads.
    ///
    /// # Errors
    ///
    /// Fixed words saying what it takes, when `input` is not that.
    fn output(&self, input: &Shape) -> Result<Shape, &'static str>;

    /// Whether it needs every value a stage found at once (`join`, `last`,
    /// `default`), rather than taking them as they come.
    fn whole(&self) -> bool {
        false
    }

    /// Whether it makes a value of none (`default`): a stage holding it
    /// yields on any page, whatever the page holds.
    fn makes_from_nothing(&self) -> bool {
        false
    }

    /// How it reads a date, when it reads text to one (`date`): what a
    /// check holding another reading of the page to what it made reads
    /// that reading with ([`crate::extract::Extractor::date_readings`]).
    fn reads_dates(&self) -> Option<&crate::extract::date::Reading> {
        None
    }

    /// What it makes of `values`, found on the page `context` names.
    fn apply(&self, values: Vec<Value>, context: &Context<'_>) -> Applied;
}

/// A transform of one value at a time: what [`PerValue`] makes a
/// [`Transform`] of.
pub trait Each: fmt::Debug + Send + Sync {
    /// The shape it makes of one value of shape `input`; see
    /// [`Transform::output`].
    ///
    /// # Errors
    ///
    /// Fixed words saying what it takes.
    fn output(&self, input: &Shape) -> Result<Shape, &'static str>;

    /// What it makes of `value`, or why it refuses it.
    ///
    /// # Errors
    ///
    /// Fixed words saying why `value` is refused.
    fn each(&self, value: Value, context: &Context<'_>) -> Result<Value, &'static str>;

    /// How it reads a date; see [`Transform::reads_dates`].
    fn reads_dates(&self) -> Option<&crate::extract::date::Reading> {
        None
    }
}

/// An [`Each`] as a [`Transform`] (the adapter pattern): every value in
/// turn, a list value element by element and a dict value key by key,
/// a blank one handed on untouched (see the module doc).
#[derive(Debug)]
pub struct PerValue<T>(pub T);

impl<T: Each> PerValue<T> {
    /// What the transform makes of one value: a blank one as it is.
    fn one(&self, value: Value, context: Context<'_>) -> Result<Value, &'static str> {
        if blank(&value) {
            Ok(value)
        } else {
            self.0.each(value, &context)
        }
    }
}

/// Whether `value` is text holding nothing but whitespace: no value.
fn blank(value: &Value) -> bool {
    matches!(value, Value::String(text) if text.trim().is_empty())
}

impl<T: Each> Transform for PerValue<T> {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        match input {
            Shape::List(inner) => Ok(Shape::List(Box::new(self.0.output(inner)?))),
            Shape::Dict => self.0.output(&Shape::Text).map(|_| Shape::Dict),
            other => self.0.output(&other.clone().as_text()),
        }
    }

    fn reads_dates(&self) -> Option<&crate::extract::date::Reading> {
        self.0.reads_dates()
    }

    fn apply(&self, values: Vec<Value>, context: &Context<'_>) -> Applied {
        let mut applied = Applied::default();
        for value in values {
            match value {
                Value::Array(items) => {
                    let mut kept = Vec::with_capacity(items.len());
                    for item in items {
                        match self.one(item.clone(), *context) {
                            Ok(done) => kept.push(done),
                            Err(why) => applied.refused.push((item, why)),
                        }
                    }
                    if !kept.is_empty() {
                        applied.values.push(Value::Array(kept));
                    }
                }
                Value::Object(map) => {
                    let mut kept = Map::new();
                    for (key, item) in map {
                        match self.one(item.clone(), *context) {
                            Ok(done) => {
                                kept.insert(key, done);
                            }
                            Err(why) => applied.refused.push((item, why)),
                        }
                    }
                    if !kept.is_empty() {
                        applied.values.push(Value::Object(kept));
                    }
                }
                value => match self.one(value.clone(), *context) {
                    Ok(done) => applied.values.push(done),
                    Err(why) => applied.refused.push((value, why)),
                },
            }
        }
        applied
    }
}

/// A transform's parameters, read as its factory asks for them: each name
/// is one the catalogue lists for it, each required one is given.
#[derive(Debug, Clone, Copy)]
pub struct Params<'a> {
    given: &'a Map<String, Value>,
}

impl<'a> Params<'a> {
    /// The parameter `name` as text, if given.
    ///
    /// # Errors
    ///
    /// Words naming the parameter, when it is not text.
    pub fn text(&self, name: &str) -> Result<Option<&'a str>, String> {
        match self.given.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.as_str())),
            Some(_) => Err(format!("its `{name}` must be text")),
        }
    }

    /// The required parameter `name` as text.
    ///
    /// # Errors
    ///
    /// Words naming the parameter, when it is missing or not text.
    pub fn required_text(&self, name: &str) -> Result<&'a str, String> {
        self.text(name)?
            .ok_or_else(|| format!("needs its `{name}`"))
    }

    /// The parameter `name` as one character, if given.
    ///
    /// # Errors
    ///
    /// Words naming the parameter, when it is not one character.
    pub fn character(&self, name: &str) -> Result<Option<char>, String> {
        let Some(text) = self.text(name)? else {
            return Ok(None);
        };
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(Some(c)),
            _ => Err(format!("its `{name}` must be one character")),
        }
    }

    /// The required parameter `name` as a whole number from 1 to `max`.
    ///
    /// # Errors
    ///
    /// Words naming the parameter, when it is missing or out of range.
    pub fn count(&self, name: &str, max: u64) -> Result<usize, String> {
        let value = self
            .given
            .get(name)
            .ok_or_else(|| format!("needs its `{name}`"))?;
        value
            .as_u64()
            .filter(|count| (1..=max).contains(count))
            .and_then(|count| usize::try_from(count).ok())
            .ok_or_else(|| format!("its `{name}` must be a whole number from 1 to {max}"))
    }

    /// The required parameter `name`, any value but `null`.
    ///
    /// # Errors
    ///
    /// Words naming the parameter, when it is missing.
    pub fn value(&self, name: &str) -> Result<&'a Value, String> {
        self.given
            .get(name)
            .filter(|value| !value.is_null())
            .ok_or_else(|| format!("needs its `{name}`"))
    }
}

/// What builds one transform from its parameters, or says why it cannot.
pub type Factory = fn(Params<'_>) -> Result<Box<dyn Transform>, String>;

/// One transform the [`catalogue`] holds.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// Its name, as an extractor writes it.
    pub name: &'static str,
    /// The parameters it takes, each with whether it is required.
    pub params: &'static [(&'static str, bool)],
    /// What it does, in a few words.
    pub does: &'static str,
    /// What builds it.
    factory: Factory,
}

impl Entry {
    /// The transform `spec` names, built from its parameters.
    ///
    /// # Errors
    ///
    /// Words saying which parameter is unknown, missing or wrong.
    pub fn build(&self, spec: &TransformSpec) -> Result<Box<dyn Transform>, String> {
        for key in spec.params.keys() {
            if !self.params.iter().any(|(name, _)| name == key) {
                return Err(format!("takes no `{key}`"));
            }
        }
        for (name, required) in self.params {
            if *required && !spec.params.contains_key(*name) {
                return Err(format!("needs its `{name}`"));
            }
        }
        (self.factory)(Params {
            given: &spec.params,
        })
    }
}

/// Every transform, by name: the one table a stage's transforms are
/// looked up in.
static CATALOGUE: LazyLock<BTreeMap<&'static str, Entry>> = LazyLock::new(|| {
    let entries = [
        date::ENTRY,
        text::NUMBER,
        text::BOOL,
        text::TRIM,
        text::LOWER,
        text::UPPER,
        text::STRIP_HTML,
        text::ABSOLUTE_URL,
        text::REPLACE,
        text::TRUNCATE,
        sequence::SPLIT,
        sequence::JOIN,
        sequence::FIRST,
        sequence::LAST,
        sequence::DEFAULT,
    ];
    entries
        .into_iter()
        .map(|entry| (entry.name, entry))
        .collect()
});

/// Every transform there is, by name.
pub fn catalogue() -> impl Iterator<Item = &'static Entry> {
    CATALOGUE.values()
}

/// The transform `spec` names, built.
///
/// # Errors
///
/// Words saying the name is unknown, or what is wrong with a parameter.
pub fn build(spec: &TransformSpec) -> Result<Box<dyn Transform>, String> {
    CATALOGUE
        .get(spec.name.as_str())
        .ok_or_else(|| "is not a transform the catalogue holds".to_owned())?
        .build(spec)
}

/// A per-value transform's input refused: what text transforms take.
pub(crate) fn takes_text(input: &Shape) -> Result<(), &'static str> {
    match input {
        Shape::Dict => Err("takes text, and is given a dict"),
        Shape::List(_) => Err("takes text, and is given a list"),
        _ => Ok(()),
    }
}

/// `value` as text a transform reads: a string as it is, a number or bool
/// as its JSON text.
pub(crate) fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}
