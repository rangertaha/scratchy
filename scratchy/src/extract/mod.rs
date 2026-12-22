//! Declarative extraction: typed props found on a page by stages and
//! transforms, compiled once and run on every page.
//!
//! A [`Schema`] is a named set of props (the service's extractor converts into
//! one). Each [`PropSpec`] has a type expression ([`PropType`]: `string`,
//! `number`, `bool`, `date`, `object`, `dict` or `list(<type>)`) and the
//! [`Stage`]s that find its value, tried highest `priority` first. A stage
//! finds values on the page (a CSS selector, an attribute, a regular
//! expression, a `JSONPath`); each value runs through the stage's nested
//! stages (`then`) in order, then its [transforms](transform) (`date`,
//! `number`, `replace`, ...), and is held to the prop's type. A list prop
//! keeps every value that fits; any other prop the first.
//!
//! An [`Extractor`] is a schema compiled: every selector, pattern and path
//! compiled and every transform built, once, before the first page.
//! [`Extractor::check`] answers what compiling found wrong, each
//! [`Problem`] at a path rooted at the schema
//! (`props[published].selectors[0].transforms[0]`), which is what refuses
//! an extractor when it is written.
//!
//! ```
//! use scratchy::extract::{Extractor, Page, PropSpec, Schema, Stage, StageKind, TransformSpec};
//! # use scratchy::prelude::*;
//! # fn main() -> scratchy::Result<()> {
//! let mut time = Stage::new(StageKind::Css, "time");
//! time.then.push(Stage::new(StageKind::Attr, "datetime"));
//! time.transforms.push(TransformSpec::new("date").with("format", "%Y-%m-%dT%H:%M:%S%z"));
//! let schema = Schema {
//!     name: "article".to_owned(),
//!     root: None,
//!     props: vec![PropSpec::new("published", "date", vec![time])],
//! };
//! let extractor = Extractor::new(&schema);
//!
//! let response = Response::new(
//!     Request::get("https://example.com/")?,
//!     Url::parse("https://example.com/").map_err(|err| scratchy::Error::spider(err.to_string()))?,
//!     http::StatusCode::OK,
//!     http::HeaderMap::new(),
//!     bytes::Bytes::new(),
//! );
//! let doc = scraper::Html::parse_document(r#"<time datetime="2026-10-28T12:00:00+0200">"#);
//! let found = extractor.apply(&Page::html(&response, &doc));
//! assert_eq!(found.records[0].value["published"], "2026-10-28T10:00:00Z");
//! # Ok(())
//! # }
//! ```
//!
//! # Records
//!
//! A schema extracts records. Without a [`Root`] the page is one record.
//! With one, each match of the root's stages is a record's root, and the
//! props are read within it: the first match alone ([`Root::many`] off,
//! one record scoped to it), or every match in document order (a listing,
//! each card a record). A prop marked [`PropSpec::page`] is read from the
//! whole page once and given to every record (a site's name). A prop may
//! hold child records of its own ([`PropSpec::records`]): an `object` the
//! first, a `list(object)` every one, each read within the record it is
//! in; and child records may [recurse](Records::recurse), each holding the
//! records the same root finds within it, to [`MAX_RECORD_DEPTH`] deep: a
//! comment and its replies. A CSS root matching within another of its
//! matches is not a record of its own but part of the one containing it,
//! so `li.comment` finds the top-level comments, and each its replies.
//!
//! # Dropped and counted
//!
//! A value is dropped, and a [`Drop`] says which, where and why, when a
//! nested stage finds nothing in it, when a transform refuses it (text
//! that is no date), or when it does not fit the prop's type. A prop no
//! stage finds anything for is not a drop: the page does not have it.
//! What [`Extracted::dropped`] lists is what a probe or a run reports per
//! prop, so the stage to fix is the one named.

mod compile;
pub mod date;
mod page;
mod readable;
mod run;
mod stage;
pub mod transform;
mod types;

use serde::{Deserialize, Serialize};

pub use compile::{MAX_RECORD_DEPTH, MAX_THEN_DEPTH};
pub use page::{
    Budget, MAX_MATCHES, MAX_NODE_VISITS, MAX_NODES, MAX_PAGE_TEXT_BYTES, MAX_TEXT_BYTES,
    MAX_VALUE_BYTES, MAX_VALUES, Page, element_text, is_template_content,
};
pub use run::SAMPLE_BYTES;
pub use stage::{Stage, StageKind};
pub use transform::{Transform, TransformSpec};
pub use types::{MAX_TYPE_DEPTH, PropType, Shape, TypeError, Unfit};

use compile::{CompiledProp, CompiledSchema, CompiledStage, Matcher};
use run::Run;
use serde_json::{Map, Value};

/// One prop: its name, its type expression and the stages that find it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropSpec {
    /// Its key in the schema's object.
    pub name: String,
    /// Its type expression, parsed by [`PropType::parse`].
    #[serde(default = "string")]
    pub kind: String,
    /// The stages that find it, highest `priority` first.
    #[serde(default)]
    pub selectors: Vec<Stage>,
    /// Whether it is read from the whole page rather than within each
    /// record's root: a site's name, a publisher. Without a [`Root`] the
    /// page is the record, and this changes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    /// The child records it holds, for an `object` (the first) or a
    /// `list(object)` (every one): found by their root's stages within the
    /// record it is in, rather than by `selectors`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records: Option<Box<Records>>,
}

/// `string`, a prop's type when none is written.
fn string() -> String {
    "string".to_owned()
}

impl PropSpec {
    /// A prop named `name`, of the type `kind`, found by `selectors`.
    #[must_use]
    pub fn new(name: impl Into<String>, kind: impl Into<String>, selectors: Vec<Stage>) -> Self {
        Self {
            name: name.into(),
            kind: kind.into(),
            selectors,
            page: false,
            records: None,
        }
    }
}

/// Where a schema's records are: see the module doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Root {
    /// The stages a record's root is a match of, highest `priority` first:
    /// the first that matches anything gives the roots.
    pub selectors: Vec<Stage>,
    /// Whether every match is a record, in document order (a listing), or
    /// the first alone (one record).
    #[serde(default)]
    pub many: bool,
}

/// The child records a prop holds: see the module doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Records {
    /// The stages each child record's root is a match of, within the
    /// record the prop is in, highest `priority` first.
    pub root: Vec<Stage>,
    /// Each child record's props, read within its root.
    pub props: Vec<PropSpec>,
    /// The key under which each child record holds the records the same
    /// root finds within it, and so on to [`MAX_RECORD_DEPTH`]: a
    /// comment's `replies`. `None` nests nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurse: Option<String>,
}

/// A named set of props, extracted together into records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    /// Its name.
    pub name: String,
    /// Where its records are; `None`: the page is one record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<Root>,
    /// Its props.
    pub props: Vec<PropSpec>,
}

impl Schema {
    /// Whether a page may hold several of its records: its root takes
    /// every match.
    #[must_use]
    pub fn many(&self) -> bool {
        self.root.as_ref().is_some_and(|root| root.many)
    }
}

/// How much a [`Problem`] matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The schema cannot run as written.
    Error,
    /// It runs, but likely not as meant: an `xpath` stage never matches.
    Warning,
}

/// One thing compiling a schema found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where, from the schema's root: `props[published].kind`,
    /// `props[published].selectors[0].then[0]`,
    /// `props[published].selectors[0].transforms[0]`.
    pub path: String,
    /// Whether it stops the schema running as written.
    pub level: Level,
    /// What is wrong, in fixed words and the names of what is wrong: never
    /// a page's text.
    pub message: String,
}

/// One value dropped on its way to a prop: see the module doc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Drop {
    /// The prop; empty for the schema's root.
    pub prop: String,
    /// What refused it, from the prop: `selectors[0].then[1]`,
    /// `selectors[0].transforms[0]`, `kind` for a value that does not
    /// fit the prop's type, `records.props[author].kind` within a child
    /// record, `records.recurse` for records nested past
    /// [`MAX_RECORD_DEPTH`]; or, from the schema, `root.selectors[0]`.
    pub stage: String,
    /// The value as found, cut to [`SAMPLE_BYTES`].
    pub value: String,
    /// Why, in fixed words.
    pub reason: &'static str,
}

/// How many of a schema's props a page filled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fill {
    /// Props that got a value.
    pub filled: usize,
    /// Props the schema declares.
    pub declared: usize,
}

/// One record a schema found on a page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    /// Each prop that got a value, by name, in the schema's order.
    pub value: Map<String, Value>,
    /// How many props got one.
    pub fill: Fill,
}

/// What one schema found on one page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extracted {
    /// Each record that got a value of its own, in document order: at
    /// most one for a schema without a root or whose root takes the first
    /// match. A record whose only values are its page props is none.
    pub records: Vec<Record>,
    /// Every value dropped on the way, in the order found.
    pub dropped: Vec<Drop>,
}

impl Extracted {
    /// The first record's values, or none: what a schema reading one
    /// record per page found.
    #[must_use]
    pub fn into_first(self) -> Map<String, Value> {
        self.records
            .into_iter()
            .next()
            .map(|record| record.value)
            .unwrap_or_default()
    }
}

/// A [`Schema`] compiled: see the module doc.
#[derive(Debug)]
pub struct Extractor {
    name: String,
    schema: CompiledSchema,
    sources: Sources,
}

/// The sources an extractor's stages on the page read, as [`Extractor::apply`]
/// checks them before running any: an extractor that reads only `<meta>`
/// elements, JSON-LD and microdata finds nothing on a page with none of
/// those it reads, so it is not run there. One `css`, `attr` or `regex`
/// stage on the page reads the document itself, and one with a `default`
/// yields whatever the page holds, and with either the extractor always
/// runs.
#[derive(Debug, Default)]
struct Sources {
    /// A stage reads the document itself.
    document: bool,
    /// The `<meta>` elements stages look up, by naming attribute and value.
    meta: Vec<(String, String)>,
    /// A stage reads the page's JSON-LD.
    json_ld: bool,
    /// A stage reads the page's microdata or `RDFa`.
    microdata: bool,
}

/// The stages of `prop` that read what it reads in: its own, its fields',
/// and its child records' root's.
fn own(prop: &CompiledProp) -> Vec<&CompiledStage> {
    let records = prop.records.iter().flat_map(|records| &records.root);
    prop.selectors
        .iter()
        .chain(prop.fields.iter().flat_map(|(_, stages)| stages))
        .chain(records)
        .collect()
}

impl Sources {
    /// What the stages of `schema` that read the page read: its root's,
    /// or, with none, every prop's; and its page props'.
    fn of(schema: &CompiledSchema) -> Self {
        let mut sources = Self::default();
        let mut stages: Vec<&CompiledStage> = Vec::new();
        match &schema.root {
            Some(root) => {
                stages.extend(&root.stages);
                for prop in schema.props.iter().filter(|prop| prop.page) {
                    stages.extend(own(prop));
                }
            }
            None => {
                for prop in &schema.props {
                    stages.extend(own(prop));
                }
            }
        }
        for stage in stages {
            // A stage that makes a value of none yields on any page.
            if stage.makes_from_nothing() {
                sources.document = true;
            }
            match &stage.matcher {
                Matcher::Meta { key, value, .. } => {
                    sources.meta.push((key.clone(), value.clone()));
                }
                Matcher::JsonLd(_) => sources.json_ld = true,
                Matcher::Microdata(_) => sources.microdata = true,
                Matcher::Never => {}
                Matcher::Css(_) | Matcher::Attr { .. } | Matcher::Regex { .. } => {
                    sources.document = true;
                }
            }
        }
        sources
    }

    /// Whether `page` has anything the stages read.
    fn on(&self, page: &Page<'_>) -> bool {
        self.document
            || self
                .meta
                .iter()
                .any(|(key, value)| !page.meta(key, value).is_empty())
            || (self.json_ld && page.has_json_ld())
            || (self.microdata && page.has_microdata())
    }
}

impl Extractor {
    /// `schema` compiled. A stage that does not compile never matches,
    /// and a type expression that does not parse reads as `string`, each
    /// logged: [`Extractor::check`] says what, before a crawl.
    #[must_use]
    pub fn new(schema: &Schema) -> Self {
        let mut problems = Vec::new();
        let compiled = compile::schema(schema, &mut problems);
        for problem in problems
            .iter()
            .filter(|problem| problem.level == Level::Error)
        {
            tracing::warn!(
                schema = %schema.name,
                path = %problem.path,
                message = %problem.message,
                "a schema does not compile as written; what does not never matches"
            );
        }
        let sources = Sources::of(&compiled);
        Self {
            name: schema.name.clone(),
            schema: compiled,
            sources,
        }
    }

    /// Every problem compiling `schema` finds, its root's first, then in
    /// the order its props and stages are written.
    #[must_use]
    pub fn check(schema: &Schema) -> Vec<Problem> {
        let mut problems = Vec::new();
        compile::schema(schema, &mut problems);
        problems
    }

    /// The schema's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether a page may hold several of its records
    /// ([`Schema::many`]).
    #[must_use]
    pub fn many(&self) -> bool {
        self.schema.root.as_ref().is_some_and(|root| root.many)
    }

    /// Every way the top-level prop `prop` reads a date, once each, in
    /// the order written: each `date` transform of its stages (their
    /// nested stages' among them), and the `date` type's own reading
    /// ([`date::Reading::default`]) for a stage that holds none. Its value
    /// was made by one of them, so a check holding another reading of
    /// the page to it reads that reading by these. None for a prop the
    /// schema does not hold.
    #[must_use]
    pub fn date_readings(&self, prop: &str) -> Vec<date::Reading> {
        /// The readings of `stage` and its nested stages, into `found`;
        /// whether it holds one.
        fn of(stage: &CompiledStage, found: &mut Vec<date::Reading>) -> bool {
            let mut holds = false;
            for nested in &stage.then {
                holds |= of(nested, found);
            }
            for reading in stage
                .transforms
                .iter()
                .filter_map(|step| step.transform.reads_dates())
            {
                holds = true;
                if !found.contains(reading) {
                    found.push(reading.clone());
                }
            }
            holds
        }
        let mut found = Vec::new();
        for prop in self.schema.props.iter().filter(|each| each.name == prop) {
            let fields = prop.fields.iter().flat_map(|(_, stages)| stages);
            for stage in prop.selectors.iter().chain(fields) {
                let typed = date::Reading::default();
                if !of(stage, &mut found) && !found.contains(&typed) {
                    found.push(typed);
                }
            }
        }
        found
    }

    /// What the schema finds on `page`, within the page's budget: see the
    /// module doc.
    #[must_use]
    pub fn apply(&self, page: &Page<'_>) -> Extracted {
        let mut extracted = Extracted::default();
        if !self.sources.on(page) {
            return extracted;
        }
        let run = Run::new(page);
        let declared = self.schema.props.len();
        let Some(root) = &self.schema.root else {
            let mut record = Record {
                fill: Fill {
                    filled: 0,
                    declared,
                },
                ..Record::default()
            };
            for prop in &self.schema.props {
                if let Some(value) = run.prop(prop, run::Input::Page, &mut extracted.dropped) {
                    record.value.insert(prop.name.clone(), value);
                    record.fill.filled += 1;
                }
            }
            if !record.value.is_empty() {
                extracted.records.push(record);
            }
            return extracted;
        };
        // The page props once, for every record.
        let mut shared = Map::new();
        for prop in self.schema.props.iter().filter(|prop| prop.page) {
            if let Some(value) = run.prop(prop, run::Input::Page, &mut extracted.dropped) {
                shared.insert(prop.name.clone(), value);
            }
        }
        for node in run.roots(
            &root.stages,
            run::Input::Page,
            root.many,
            &mut extracted.dropped,
        ) {
            let mut record = Record {
                fill: Fill {
                    filled: 0,
                    declared,
                },
                ..Record::default()
            };
            for prop in &self.schema.props {
                let value = if prop.page {
                    shared.get(&prop.name).cloned()
                } else {
                    run.prop(prop, run::Input::Node(&node), &mut extracted.dropped)
                };
                if let Some(value) = value {
                    record.value.insert(prop.name.clone(), value);
                    record.fill.filled += 1;
                }
            }
            if record.fill.filled > shared.len() {
                extracted.records.push(record);
            }
        }
        extracted
    }
}

/// One stage compiled on its own, to see what it finds on page after page
/// as a crawl would ([`Page::trial`]): what proposes a selector checks it
/// with.
#[derive(Debug)]
pub struct Trial(CompiledStage);

impl Trial {
    /// `stage` compiled; one that does not compile finds nothing.
    #[must_use]
    pub fn new(stage: &Stage) -> Self {
        let spec = PropSpec::new("trial", "list(string)", vec![stage.clone()]);
        let mut compiled = compile::prop(&spec, compile::Parent::Page, 0, &mut Vec::new());
        Self(compiled.selectors.remove(0))
    }
}

impl Page<'_> {
    /// What `trial` finds on this page as text, first first, at most
    /// `limit` of them, with a whole page's budget.
    #[must_use]
    pub fn trial(&self, trial: &Trial, limit: usize) -> Vec<String> {
        self.budget().reset();
        Run::new(self).texts(&trial.0, limit)
    }
}
