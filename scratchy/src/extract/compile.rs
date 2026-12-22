//! An extractor's props compiled once, before the first page is read: each
//! stage's CSS, regular expression or `JSONPath`, each transform looked up
//! and built from its parameters, and the type each prop's value is held
//! to. Compiling is also validating: [`prop`] answers every [`Problem`] it
//! met, at a path rooted at the extractor, and `Extractor::check` is those
//! problems alone, so an extractor's write is refused by the compiler a crawl
//! uses.
//!
//! **This is the one file of `extract/` that compiles a pattern.**
//! `crawl/tests/it/spider_source.rs` reads the source and fails on
//! `Regex::new`, `css(`, `parse_json_path(` or a `JSONPath` `.query(`
//! anywhere else in the directory.
//!
//! A stage that does not compile never matches, rather than failing the
//! crawl over one bad value someone wrote; an extractor's write refuses one
//! first.

use jsonpath_rust::parser::model::JpQuery;
use jsonpath_rust::parser::parse_json_path;
use jsonpath_rust::query::js_path_process;
use regex::Regex;
use scraper::Selector as CssSelector;
use serde_json::Value;

use super::stage::{Stage, StageKind};
use super::transform::{self, Transform};
use super::types::{PropType, Shape};
use super::{Level, Problem, PropSpec, Records, Schema};

/// How deeply `then` stages may nest in one stage: a nested stage runs on
/// every value the one it is nested in found, so each level multiplies
/// what a page can make it do. A deeper extractor is a problem at the stage
/// past the limit.
pub const MAX_THEN_DEPTH: usize = 4;

/// How deeply records may nest: child records within records, or a
/// recursing record's own (a comment's replies' replies). A schema nesting
/// `records` deeper is a problem at the prop past the limit, and a page
/// nesting a recursing record deeper is read to this depth, what lies
/// below dropped and counted at `records.recurse`.
pub const MAX_RECORD_DEPTH: usize = 16;

/// A compiled `JSONPath` query.
#[derive(Debug, Clone)]
pub(crate) struct Path(JpQuery);

impl Path {
    /// Every node the query selects in `document`, by reference.
    pub(crate) fn select<'a>(&self, document: &'a Value) -> Vec<&'a Value> {
        js_path_process(&self.0, document)
            .map(|found| found.into_iter().map(|node| node.val).collect())
            .unwrap_or_default()
    }
}

/// `pattern` compiled as a regular expression, or why it is not one: the
/// one way a regular expression is compiled in `extract/`, a `regex`
/// stage's and the `replace` transform's alike.
///
/// # Errors
///
/// Fixed words, when it does not compile.
pub(crate) fn regex(pattern: &str) -> Result<Regex, &'static str> {
    Regex::new(pattern).map_err(|_| "is not a regular expression")
}

/// What a `regex` stage yields per match, from its pattern's groups.
#[derive(Debug, Clone)]
pub(crate) enum Groups {
    /// No group: the whole match.
    Whole,
    /// One unnamed group: its text.
    One,
    /// This many unnamed groups: a list of their texts.
    Several(usize),
    /// Named groups: a dict of them, by name.
    Named(Vec<String>),
}

impl Groups {
    /// What a stage with these groups yields.
    fn shape(&self) -> Shape {
        match self {
            Self::Whole | Self::One => Shape::Text,
            Self::Several(_) => Shape::List(Box::new(Shape::Text)),
            Self::Named(_) => Shape::Dict,
        }
    }
}

/// What one stage does, compiled.
#[derive(Debug, Clone)]
pub(crate) enum Matcher {
    /// Each element a CSS selector matches.
    Css(CssSelector),
    /// One attribute of each element: of those `css` matches, or, for a
    /// nested stage without one, of the element it reads.
    Attr {
        /// The elements, when the stage selects them.
        css: Option<CssSelector>,
        /// The attribute's name.
        name: String,
    },
    /// A regular expression, and what each match yields.
    Regex {
        /// The expression.
        re: Regex,
        /// What a match yields.
        groups: Groups,
    },
    /// One attribute (`name`) of the `<meta>` elements whose `key`
    /// attribute (one of `page::META_KEYS`) is `value`: an `attr` stage on
    /// the page written `meta[key='value']@name`, read from the page's
    /// meta index instead of a walk of the document. It finds what the
    /// CSS selector would, in the same order.
    Meta {
        /// The attribute that names the element.
        key: String,
        /// Its exact value.
        value: String,
        /// The attribute read.
        name: String,
    },
    /// A `JSONPath` over the page's JSON-LD, a JSON body, or an object.
    JsonLd(Path),
    /// A `JSONPath` over the page's microdata and `RDFa`, or an object.
    Microdata(Path),
    /// Nothing: an `xpath` stage, or one that did not compile.
    Never,
}

impl Matcher {
    /// Whether it queries JSON: a `JSONPath` stage, which queries an object
    /// it is given rather than running on each of its values.
    pub(crate) fn reads_json(&self) -> bool {
        matches!(self, Self::JsonLd(_) | Self::Microdata(_))
    }

    /// What it yields: elements for `css`, text, a regular expression's
    /// shape, anything for a `JSONPath`.
    fn shape(&self) -> Shape {
        match self {
            Self::Css(_) => Shape::Element,
            Self::Attr { .. } | Self::Meta { .. } => Shape::Text,
            Self::Regex { groups, .. } => groups.shape(),
            Self::JsonLd(_) | Self::Microdata(_) | Self::Never => Shape::Any,
        }
    }
}

/// One transform of a stage, built, with its path.
#[derive(Debug)]
pub(crate) struct CompiledTransform {
    /// Its path from the prop: `selectors[0].transforms[1]`.
    pub(crate) path: String,
    /// What it does.
    pub(crate) transform: Box<dyn Transform>,
}

/// One stage, compiled.
#[derive(Debug)]
pub(crate) struct CompiledStage {
    /// Its path from the prop: `selectors[0]`, `selectors[0].then[1]`.
    pub(crate) path: String,
    /// The key it fills on an object prop, or narrows a nested stage to.
    pub(crate) field: String,
    /// Among its prop's stages, the highest is tried first.
    pub(crate) priority: i64,
    /// What it matches.
    pub(crate) matcher: Matcher,
    /// Its nested stages, in order.
    pub(crate) then: Vec<CompiledStage>,
    /// Its transforms, in order.
    pub(crate) transforms: Vec<CompiledTransform>,
}

impl CompiledStage {
    /// Whether one of its transforms needs every value at once.
    pub(crate) fn whole(&self) -> bool {
        self.transforms.iter().any(|step| step.transform.whole())
    }

    /// Whether one of its transforms makes a value of none.
    pub(crate) fn makes_from_nothing(&self) -> bool {
        self.transforms
            .iter()
            .any(|step| step.transform.makes_from_nothing())
    }
}

/// The child records a prop holds, compiled.
#[derive(Debug)]
pub(crate) struct CompiledRecords {
    /// The stages each record's root is a match of, in the order tried.
    pub(crate) root: Vec<CompiledStage>,
    /// Each record's props.
    pub(crate) props: Vec<CompiledProp>,
    /// The key each record holds the records within it under.
    pub(crate) recurse: Option<String>,
}

/// A schema's root, compiled.
#[derive(Debug)]
pub(crate) struct CompiledRoot {
    /// The stages a record's root is a match of, in the order tried.
    pub(crate) stages: Vec<CompiledStage>,
    /// Whether every match is a record.
    pub(crate) many: bool,
}

/// A schema, compiled.
#[derive(Debug)]
pub(crate) struct CompiledSchema {
    /// Its root, if it has one.
    pub(crate) root: Option<CompiledRoot>,
    /// Its props.
    pub(crate) props: Vec<CompiledProp>,
}

/// One prop, compiled.
#[derive(Debug)]
pub(crate) struct CompiledProp {
    /// Its name in the extractor's object.
    pub(crate) name: String,
    /// Its path from the top-level prop it is in, for a child record's
    /// (`records.props[author]`); empty for a top-level prop.
    pub(crate) at: String,
    /// Whether it reads the whole page rather than its record's root.
    pub(crate) page: bool,
    /// The child records it holds.
    pub(crate) records: Option<Box<CompiledRecords>>,
    /// The type its value is held to.
    pub(crate) ty: PropType,
    /// Its stages in the order they are tried; for an `object` prop, those
    /// finding whole objects, with an empty `field`.
    pub(crate) selectors: Vec<CompiledStage>,
    /// For an `object` prop, its field stages by field, each in the order
    /// they are tried.
    pub(crate) fields: Vec<(String, Vec<CompiledStage>)>,
}

/// What a stage reads: the page, or what the stage it is nested in (or
/// its record's root) yields.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Parent<'a> {
    Page,
    Nested(&'a Shape),
}

/// Records problems at paths below one prop.
struct Problems<'a> {
    /// The prop's own path: `props[published]`.
    at: String,
    found: &'a mut Vec<Problem>,
}

impl Problems<'_> {
    fn error(&mut self, path: &str, message: impl Into<String>) {
        self.push(path, Level::Error, message.into());
    }

    fn warning(&mut self, path: &str, message: impl Into<String>) {
        self.push(path, Level::Warning, message.into());
    }

    fn push(&mut self, path: &str, level: Level, message: String) {
        let path = if path.is_empty() {
            self.at.clone()
        } else if self.at.is_empty() {
            path.to_owned()
        } else {
            format!("{}.{path}", self.at)
        };
        self.found.push(Problem {
            path,
            level,
            message,
        });
    }
}

/// `schema` compiled, and every problem met doing so pushed to `found`:
/// its root's stages read the page, and each prop that is not a page prop
/// reads what they yield.
pub(crate) fn schema(schema: &Schema, found: &mut Vec<Problem>) -> CompiledSchema {
    let mut problems = Problems {
        at: String::new(),
        found,
    };
    let root = schema.root.as_ref().map(|root| {
        let (stages, shape) = roots(
            &root.selectors,
            "root.selectors",
            Parent::Page,
            &mut problems,
        );
        (
            CompiledRoot {
                stages,
                many: root.many,
            },
            shape,
        )
    });
    let props = schema
        .props
        .iter()
        .map(|prop| {
            let parent = match &root {
                Some((_, shape)) => Parent::Nested(shape),
                None => Parent::Page,
            };
            self::prop(prop, parent, 0, problems.found)
        })
        .collect();
    CompiledSchema {
        root: root.map(|(root, _)| root),
        props,
    }
}

/// `written`, the stages a record's root is a match of, at `path[N]`,
/// reading what `parent` yields, compiled in the order tried, and the
/// shape a record's props read: what every one yields, or any value when
/// they differ.
fn roots(
    written: &[Stage],
    path: &str,
    parent: Parent<'_>,
    problems: &mut Problems<'_>,
) -> (Vec<CompiledStage>, Shape) {
    let mut stages = Vec::new();
    let mut shapes = Vec::new();
    for (index, stage) in written.iter().enumerate() {
        let (stage, shape, _) =
            compile_stage(stage, format!("{path}[{index}]"), parent, 0, problems);
        shapes.push(shape);
        stages.push(stage);
    }
    by_priority(&mut stages);
    let shape = match shapes.split_first() {
        Some((first, rest)) if rest.iter().all(|shape| shape == first) => first.clone(),
        _ => Shape::Any,
    };
    (stages, shape)
}

/// `spec`, a prop of a record at `depth` (0 for the schema's own) whose
/// stages read what `parent` yields, compiled, and every problem met
/// doing so pushed to `found`.
pub(crate) fn prop(
    spec: &PropSpec,
    parent: Parent<'_>,
    depth: usize,
    found: &mut Vec<Problem>,
) -> CompiledProp {
    prop_at(spec, format!("props[{}]", spec.name), parent, depth, found)
}

/// [`prop`], its problems at paths below `at`.
fn prop_at(
    spec: &PropSpec,
    at: String,
    parent: Parent<'_>,
    depth: usize,
    found: &mut Vec<Problem>,
) -> CompiledProp {
    let parent = if spec.page { Parent::Page } else { parent };
    let mut problems = Problems { at, found };
    let ty = PropType::parse(&spec.kind).unwrap_or_else(|refused| {
        problems.error("kind", refused.words());
        PropType::String
    });
    let objects = ty.holds_objects();
    let is_field = |written: &Stage| objects && !written.field.is_empty();
    let has_fields = spec.selectors.iter().any(is_field);
    let mut base = Vec::new();
    let mut base_shapes = Vec::new();
    for (index, written) in spec.selectors.iter().enumerate() {
        if is_field(written) {
            continue;
        }
        let path = format!("selectors[{index}]");
        let (mut stage, shape, origin) = compile_stage(written, path, parent, 0, &mut problems);
        // A prop's own stage narrows no key.
        stage.field.clear();
        base_shapes.push(shape.clone());
        let shape = shape.as_text();
        if !has_fields && !shape.fits(&ty) {
            problems.error(
                &origin,
                format!("yields {}, which a `{ty}` prop cannot hold", shape.named()),
            );
        }
        base.push(stage);
    }
    // A field stage reads each value its prop's own stages found, so it is
    // compiled against what they yield; with none, or several yielding
    // different shapes, against the page.
    let within = match base_shapes.split_first() {
        Some((first, rest)) if rest.iter().all(|shape| shape == first) => Some(first.clone()),
        _ => None,
    };
    let mut fields: Vec<(String, Vec<CompiledStage>)> = Vec::new();
    for (index, written) in spec.selectors.iter().enumerate() {
        if !is_field(written) {
            continue;
        }
        let path = format!("selectors[{index}]");
        let (mut stage, _, _) = match &within {
            Some(shape) => nested_stage(written, path, shape, 0, &mut problems),
            None => compile_stage(written, path, parent, 0, &mut problems),
        };
        // The key it fills, which `fields` holds: it narrows nothing.
        stage.field.clear();
        match fields.iter_mut().find(|(field, _)| *field == written.field) {
            Some((_, stages)) => stages.push(stage),
            None => fields.push((written.field.clone(), vec![stage])),
        }
    }
    by_priority(&mut base);
    for (_, stages) in &mut fields {
        by_priority(stages);
    }
    let records = spec.records.as_ref().map(|records| {
        if !spec.selectors.is_empty() {
            problems.error(
                "selectors",
                "holds records, which their root finds: a prop holding records has no selectors",
            );
        }
        if !ty.holds_objects() {
            problems.error(
                "records",
                format!("holds records, which a `{ty}` prop cannot: an `object` or a `list(object)` does"),
            );
        }
        Box::new(compile_records(records, parent, depth, &mut problems))
    });
    CompiledProp {
        name: spec.name.clone(),
        at: String::new(),
        page: spec.page,
        records,
        ty,
        selectors: base,
        fields,
    }
}

/// `written`, the child records of the prop `problems` is at, in a record
/// at `depth` whose props read what `parent` yields, compiled.
fn compile_records(
    written: &Records,
    parent: Parent<'_>,
    depth: usize,
    problems: &mut Problems<'_>,
) -> CompiledRecords {
    if depth + 1 > MAX_RECORD_DEPTH {
        problems.error("records", "nests records more than sixteen deep");
        return CompiledRecords {
            root: Vec::new(),
            props: Vec::new(),
            recurse: None,
        };
    }
    if written.root.is_empty() {
        problems.error(
            "records.root",
            "names no stage: a record is a match of its root",
        );
    }
    let (root, shape) = roots(&written.root, "records.root", parent, problems);
    let mut props = Vec::new();
    for spec in &written.props {
        let name = &spec.name;
        let at = format!("{}.records.props[{name}]", problems.at);
        let mut child = prop_at(spec, at, Parent::Nested(&shape), depth + 1, problems.found);
        within(&mut child, &format!("records.props[{name}]"));
        props.push(child);
    }
    if let Some(key) = &written.recurse
        && (key.is_empty() || written.props.iter().any(|prop| prop.name == *key))
    {
        problems.error(
            "records.recurse",
            "names no key of its own: the key a record's nested records go under is none of its props",
        );
    }
    CompiledRecords {
        root,
        props,
        recurse: written.recurse.clone().filter(|key| !key.is_empty()),
    }
}

/// `prop`, a child record's, its stages' paths and its own made paths
/// from the top-level prop it is in, below `prefix`.
fn within(prop: &mut CompiledProp, prefix: &str) {
    prop.at = if prop.at.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}.{}", prop.at)
    };
    let stages = prop.selectors.iter_mut().chain(
        prop.fields
            .iter_mut()
            .flat_map(|(_, stages)| stages.iter_mut()),
    );
    for stage in stages {
        stage_within(stage, prefix);
    }
    if let Some(records) = &mut prop.records {
        for stage in &mut records.root {
            stage_within(stage, prefix);
        }
        for child in &mut records.props {
            within(child, prefix);
        }
    }
}

/// `stage`'s path, its nested stages' and its transforms', below
/// `prefix`.
fn stage_within(stage: &mut CompiledStage, prefix: &str) {
    stage.path = format!("{prefix}.{}", stage.path);
    for step in &mut stage.transforms {
        step.path = format!("{prefix}.{}", step.path);
    }
    for nested in &mut stage.then {
        stage_within(nested, prefix);
    }
}

/// `stages` highest `priority` first, those of equal priority in their
/// written order: the order they are tried in.
fn by_priority(stages: &mut [CompiledStage]) {
    stages.sort_by_key(|stage| std::cmp::Reverse(stage.priority));
}

/// `written`, at `path` below its prop, reading what `parent` yields,
/// compiled: the stage, the shape of what it yields, and the path of what
/// decided that shape (its last transform, the last nested stage, or
/// itself).
fn compile_stage(
    written: &Stage,
    path: String,
    parent: Parent<'_>,
    depth: usize,
    problems: &mut Problems<'_>,
) -> (CompiledStage, Shape, String) {
    let matcher = match matcher(written, parent) {
        Ok(matcher) => matcher,
        Err(why) => {
            problems.error(&path, why);
            Matcher::Never
        }
    };
    if written.kind == StageKind::Xpath {
        problems.warning(
            &path,
            "is an XPath selector, which extraction never matches",
        );
    }
    let mut shape = matcher.shape();
    let mut origin = path.clone();
    let mut then = Vec::new();
    for (index, nested) in written.then.iter().enumerate() {
        let nested_path = format!("{path}.then[{index}]");
        if depth + 1 > MAX_THEN_DEPTH {
            problems.error(&nested_path, "nests stages more than four deep");
            then.push(CompiledStage {
                path: nested_path,
                field: String::new(),
                priority: 0,
                matcher: Matcher::Never,
                then: Vec::new(),
                transforms: Vec::new(),
            });
            shape = Shape::Any;
            continue;
        }
        let (stage, made, from) = nested_stage(nested, nested_path, &shape, depth + 1, problems);
        shape = made;
        origin = from;
        then.push(stage);
    }
    let mut transforms = Vec::new();
    for (index, spec) in written.transforms.iter().enumerate() {
        let step_path = format!("{path}.transforms[{index}]");
        match transform::build(spec) {
            Ok(step) => {
                match step.output(&shape.clone().as_text()) {
                    Ok(made) => shape = made,
                    Err(why) => {
                        problems.error(&step_path, why);
                        shape = Shape::Any;
                    }
                }
                origin.clone_from(&step_path);
                transforms.push(CompiledTransform {
                    path: step_path,
                    transform: step,
                });
            }
            Err(why) => {
                let why = if transform::catalogue().any(|entry| entry.name == spec.name) {
                    why
                } else {
                    format!("{why}: one of {}", names())
                };
                problems.error(&step_path, why);
                shape = Shape::Any;
            }
        }
    }
    let stage = CompiledStage {
        path,
        field: written.field.clone(),
        priority: written.priority,
        matcher,
        then,
        transforms,
    };
    (stage, shape, origin)
}

/// Every transform's name, for a finding naming one that is none.
fn names() -> String {
    transform::catalogue()
        .map(|entry| entry.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `nested` compiled to read what a stage yielding `parent` yields, and
/// the shape that makes: a list's elements each, an object's values each
/// unless `nested` queries JSON (see `stage.rs`'s module doc).
fn nested_stage(
    nested: &Stage,
    path: String,
    parent: &Shape,
    depth: usize,
    problems: &mut Problems<'_>,
) -> (CompiledStage, Shape, String) {
    let queries = matches!(nested.kind, StageKind::Jsonld | StageKind::Microdata);
    match parent {
        Shape::List(inner) => {
            let (stage, made, origin) = nested_stage(nested, path, inner, depth, problems);
            (stage, Shape::List(Box::new(made)), origin)
        }
        Shape::Dict if !queries || !nested.field.is_empty() => {
            let (stage, made, origin) =
                compile_stage(nested, path, Parent::Nested(&Shape::Text), depth, problems);
            let made = if matches!(made, Shape::Text | Shape::Element) {
                Shape::Dict
            } else {
                Shape::Any
            };
            (stage, made, origin)
        }
        shape => compile_stage(nested, path, Parent::Nested(shape), depth, problems),
    }
}

/// What `written` matches, reading what `parent` yields, or why it
/// cannot.
fn matcher(written: &Stage, parent: Parent<'_>) -> Result<Matcher, String> {
    let element_parent = matches!(parent, Parent::Page | Parent::Nested(Shape::Element));
    let yields = |parent: Parent<'_>| match parent {
        Parent::Page => String::new(),
        Parent::Nested(shape) => shape.named(),
    };
    match written.kind {
        StageKind::Css => {
            if !element_parent {
                return Err(format!(
                    "reads elements, and the stage it is nested in yields {}",
                    yields(parent)
                ));
            }
            css(&written.value)
                .map(Matcher::Css)
                .ok_or_else(|| "is not a CSS selector".to_owned())
        }
        StageKind::Attr => {
            if !element_parent {
                return Err(format!(
                    "reads an element's attribute, and the stage it is nested in yields {}",
                    yields(parent)
                ));
            }
            attr(&written.value, matches!(parent, Parent::Nested(_)))
        }
        StageKind::Regex => regex(&written.value)
            .map(|re| {
                let names: Vec<String> = re.capture_names().flatten().map(str::to_owned).collect();
                let unnamed = re.captures_len() - 1 - names.len();
                let groups = match (names.is_empty(), unnamed) {
                    (false, _) => Groups::Named(names),
                    (true, 0) => Groups::Whole,
                    (true, 1) => Groups::One,
                    (true, count) => Groups::Several(count),
                };
                Matcher::Regex { re, groups }
            })
            .map_err(|_| "is not a regular expression".to_owned()),
        StageKind::Jsonld | StageKind::Microdata => {
            if let Parent::Nested(
                shape @ (Shape::Element | Shape::Text | Shape::Number | Shape::Bool | Shape::Date),
            ) = parent
            {
                return Err(format!(
                    "queries JSON, and the stage it is nested in yields {}",
                    shape.named()
                ));
            }
            let path = parse_json_path(&written.value)
                .map(Path)
                .map_err(|_| "is not a JSONPath".to_owned())?;
            Ok(if written.kind == StageKind::Jsonld {
                Matcher::JsonLd(path)
            } else {
                Matcher::Microdata(path)
            })
        }
        StageKind::Xpath => Ok(Matcher::Never),
    }
}

/// An `attr` stage's value compiled: `css@attribute`, or, `nested` in a
/// stage yielding elements, the attribute's name alone.
fn attr(value: &str, nested: bool) -> Result<Matcher, String> {
    let Some((css_part, name)) = value.rsplit_once('@') else {
        if nested && !value.trim().is_empty() {
            return Ok(Matcher::Attr {
                css: None,
                name: value.trim().to_owned(),
            });
        }
        return Err(
            "is not `css@attribute`: an attr selector names the attribute after an `@`".to_owned(),
        );
    };
    if name.trim().is_empty() {
        return Err("names no attribute after its `@`".to_owned());
    }
    let name = name.to_owned();
    if css_part.trim().is_empty() && nested {
        return Ok(Matcher::Attr { css: None, name });
    }
    if !nested && let Some((key, value)) = meta_lookup(css_part) {
        return Ok(Matcher::Meta { key, value, name });
    }
    css(css_part)
        .map(|css| Matcher::Attr {
            css: Some(css),
            name,
        })
        .ok_or_else(|| "is not `css@attribute`: the part before the `@` is not CSS".to_owned())
}

/// The attribute and value of `css` when it is exactly one `<meta>`
/// element named by an attribute the page's meta index keys
/// (`meta[property='og:title']`, quoted or not), which a lookup in that
/// index answers as the selector would; `None` for any other selector,
/// left to CSS.
fn meta_lookup(css: &str) -> Option<(String, String)> {
    let inner = css.trim().strip_prefix("meta[")?.strip_suffix(']')?;
    let (key, value) = inner.split_once('=')?;
    let key = key.trim().to_ascii_lowercase();
    if !super::page::META_KEYS.contains(&key.as_str()) {
        return None;
    }
    let value = value.trim();
    let unquoted = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or(value);
    // A flag (`i`), an operator (`~=`, `^=`), a second attribute or a
    // quote left over is not this plain form.
    let plain = !unquoted.is_empty()
        && !key.ends_with(['~', '|', '^', '$', '*'])
        && !unquoted.contains(['\'', '"', '[', ']', '\\'])
        && (unquoted.len() < value.len() || !unquoted.contains(char::is_whitespace));
    plain.then(|| (key, unquoted.to_owned()))
}

/// `text` compiled as a CSS selector, through the crate's one compiler.
fn css(text: &str) -> Option<CssSelector> {
    crate::selector::css(text).ok()
}
