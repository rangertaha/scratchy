//! A compiled extractor run against one [`Page`]: each prop's stages tried in
//! priority order, every value each finds refined by its nested stages and
//! transforms, and held to the prop's type. What a value becomes on the
//! way is said in `stage.rs`'s module doc; what is dropped and counted in
//! `mod.rs`'s.

use std::cell::RefCell;

use regex::Regex;
use scraper::ElementRef;
use serde_json::{Map, Value};

use super::Drop;
use super::compile::{
    CompiledProp, CompiledRecords, CompiledStage, Groups, MAX_RECORD_DEPTH, Matcher,
};
use super::page::{
    Budget, MAX_MATCHES, Page, Taken, element_text, floor_char_boundary, select_in_page,
    select_within,
};
use super::transform::{Context, text_of};
use super::types::{PropType, Unfit};

/// The most bytes of a refused value a [`Drop`] keeps.
pub const SAMPLE_BYTES: usize = 120;

/// One value on its way through a stage: an element still to be read, or
/// a value read.
#[derive(Debug, Clone)]
pub(crate) enum Node<'d> {
    /// An element a `css` stage matched, whose text is read when it is
    /// kept.
    Element(ElementRef<'d>),
    /// A value: text, a regular expression's groups, a JSON match.
    Value(Value),
}

/// What a stage reads: the page itself, or one value a stage it is nested
/// in found (or a record's root).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Input<'n, 'd> {
    Page,
    Node(&'n Node<'d>),
}

/// One run of an extractor's props over one page.
pub(crate) struct Run<'p, 'd> {
    page: &'p Page<'d>,
    context: Context<'p>,
    /// What was dropped so far, for the prop being read: its stage, the
    /// value, why.
    dropped: RefCell<Vec<(String, String, &'static str)>>,
}

impl<'p, 'd> Run<'p, 'd> {
    pub(crate) fn new(page: &'p Page<'d>) -> Self {
        Self {
            page,
            context: Context { base: page.base() },
            dropped: RefCell::new(Vec::new()),
        }
    }

    fn budget(&self) -> &'p Budget {
        self.page.budget()
    }

    /// What `stage` finds as text, at most `limit` values, its matches
    /// taken one at a time: what [`super::Trial`] answers.
    pub(crate) fn texts(&self, stage: &CompiledStage, limit: usize) -> Vec<String> {
        let mut texts = Vec::new();
        let granted = self
            .page_matches(&stage.matcher)
            .take(MAX_MATCHES)
            .take_while(|_| self.granted());
        for found in granted {
            let refined = self.chain(stage, found);
            for node in self.transform(stage, refined) {
                if let Some(Value::String(text)) = self
                    .read(node)
                    .and_then(|value| PropType::String.fit(value).ok())
                {
                    texts.push(text);
                }
            }
            if texts.len() >= limit {
                break;
            }
        }
        texts.truncate(limit);
        texts
    }

    /// `prop`'s value in `input`, the page or a record's root, or `None`
    /// when no stage found one, and what was dropped on the way, each
    /// pushed to `drops`.
    pub(crate) fn prop(
        &self,
        prop: &CompiledProp,
        input: Input<'_, 'd>,
        drops: &mut Vec<Drop>,
    ) -> Option<Value> {
        let value = self.value(prop, input, 0);
        self.drain(&prop.name, drops);
        value
    }

    /// The roots `stages` find in `input` (see [`Run::root_nodes`]), and
    /// what was dropped on the way, pushed to `drops` with no prop.
    pub(crate) fn roots(
        &self,
        stages: &[CompiledStage],
        input: Input<'_, 'd>,
        many: bool,
        drops: &mut Vec<Drop>,
    ) -> Vec<Node<'d>> {
        let nodes = self.root_nodes(stages, input, many);
        self.drain("", drops);
        nodes
    }

    /// What was dropped so far, pushed to `drops` as `prop`'s.
    fn drain(&self, prop: &str, drops: &mut Vec<Drop>) {
        drops.extend(
            self.dropped
                .borrow_mut()
                .drain(..)
                .map(|(stage, value, reason)| Drop {
                    prop: prop.to_owned(),
                    stage,
                    value,
                    reason,
                }),
        );
    }

    /// `prop`'s value in `input`, a page prop's on the page, in a record
    /// at `depth` (0 for the schema's own).
    fn value(&self, prop: &CompiledProp, input: Input<'_, 'd>, depth: usize) -> Option<Value> {
        let input = if prop.page { Input::Page } else { input };
        let start = self.dropped.borrow().len();
        let value = if self.budget().values_left() == 0 {
            None
        } else if let Some(records) = &prop.records {
            self.child_records(prop, records, input, depth + 1)
        } else if prop.ty.holds_objects() && !prop.fields.is_empty() {
            self.object(prop, input)
        } else {
            prop.selectors
                .iter()
                .find_map(|stage| self.resolve(stage, &prop.ty, input))
        };
        if !prop.at.is_empty() {
            // A child record's value refused by its type, at its path.
            for entry in &mut self.dropped.borrow_mut()[start..] {
                if entry.0 == "kind" {
                    entry.0 = format!("{}.kind", prop.at);
                }
            }
        }
        if prop.records.is_none()
            && let Some(value) = &value
        {
            self.budget().spend(value.as_array().map_or(1, Vec::len));
        }
        value
    }

    /// The child records `records` of `prop` finds in `input`, records at
    /// `depth`: every one for a list, else the first.
    fn child_records(
        &self,
        prop: &CompiledProp,
        records: &CompiledRecords,
        input: Input<'_, 'd>,
        depth: usize,
    ) -> Option<Value> {
        let list = prop.ty.is_list();
        let mut found = self.records_in(&prop.at, records, input, list, depth);
        if found.is_empty() {
            None
        } else if list {
            Some(Value::Array(found))
        } else {
            Some(found.swap_remove(0))
        }
    }

    /// Each record `records` finds in `input`, at `depth`, its props read
    /// within its root and, for a recursing one, the records within it
    /// under its key; a record nothing was found for left out. `at` is
    /// the path of the prop holding them.
    fn records_in(
        &self,
        at: &str,
        records: &CompiledRecords,
        input: Input<'_, 'd>,
        many: bool,
        depth: usize,
    ) -> Vec<Value> {
        let mut out = Vec::new();
        for root in self.root_nodes(&records.root, input, many) {
            let mut object = Map::new();
            for child in &records.props {
                if let Some(value) = self.value(child, Input::Node(&root), depth) {
                    object.insert(child.name.clone(), value);
                }
            }
            if let Some(key) = &records.recurse {
                if depth < MAX_RECORD_DEPTH {
                    let nested = self.records_in(at, records, Input::Node(&root), true, depth + 1);
                    if !nested.is_empty() {
                        object.insert(key.clone(), Value::Array(nested));
                    }
                } else if !self
                    .root_nodes(&records.root, Input::Node(&root), false)
                    .is_empty()
                {
                    let stage = if at.is_empty() {
                        "records.recurse".to_owned()
                    } else {
                        format!("{at}.records.recurse")
                    };
                    self.dropped.borrow_mut().push((
                        stage,
                        String::new(),
                        "nests records more than sixteen deep",
                    ));
                }
            }
            if !object.is_empty() {
                out.push(Value::Object(object));
            }
        }
        out
    }

    /// The roots the first of `stages` that finds any finds in `input`,
    /// in document order: every one when `many`, else the first. An
    /// element matched within another one kept is not a root of its own.
    fn root_nodes(
        &self,
        stages: &[CompiledStage],
        input: Input<'_, 'd>,
        many: bool,
    ) -> Vec<Node<'d>> {
        for stage in stages {
            let mut nodes = outermost(self.stage(stage, input, false, false));
            if !nodes.is_empty() {
                if !many {
                    nodes.truncate(1);
                }
                return nodes;
            }
        }
        Vec::new()
    }

    /// What `stage` finds of a prop of type `ty` in `input`: every value
    /// that fits, as a list, for a list type; else the first. A scalar
    /// prop's stage takes its matches one at a time until one fits, unless
    /// a transform needs them all.
    fn resolve(&self, stage: &CompiledStage, ty: &PropType, input: Input<'_, 'd>) -> Option<Value> {
        let lazy = matches!(input, Input::Page | Input::Node(Node::Element(_)));
        if lazy && !ty.is_list() && !stage.whole() {
            let granted = self
                .matches_in(&stage.matcher, input)
                .take(MAX_MATCHES)
                .take_while(|_| self.granted());
            for found in granted {
                let refined = self.chain(stage, found);
                for node in self.transform(stage, refined) {
                    if let Some(kept) = self.read(node).and_then(|value| self.fit(ty, value)) {
                        return Some(kept);
                    }
                }
            }
            return None;
        }
        let item = ty.item();
        let room = self.budget().values_left();
        let mut kept = Vec::new();
        for node in self.stage(stage, input, false, false) {
            let Some(value) = self.read(node) else {
                continue;
            };
            match value {
                Value::Array(items) if ty.is_list() && !item.is_list() => {
                    kept.extend(items.into_iter().filter_map(|value| self.fit(item, value)));
                }
                value => kept.extend(self.fit(item, value)),
            }
            if (!ty.is_list() && !kept.is_empty()) || kept.len() >= room {
                break;
            }
        }
        kept.truncate(room);
        if kept.is_empty() {
            None
        } else if ty.is_list() {
            Some(Value::Array(kept))
        } else {
            kept.into_iter().next()
        }
    }

    /// The matches of `matcher` in `input`, lazily on the page.
    fn matches_in<'s>(
        &'s self,
        matcher: &'s Matcher,
        input: Input<'_, 'd>,
    ) -> Box<dyn Iterator<Item = Node<'d>> + 's> {
        match input {
            Input::Page => self.page_matches(matcher),
            Input::Node(node) => {
                Box::new(self.node_matches(matcher, node, MAX_MATCHES).into_iter())
            }
        }
    }

    /// `value` held to `ty`, or `None`, a refusal dropped and counted at
    /// the prop's `kind`.
    fn fit(&self, ty: &PropType, value: Value) -> Option<Value> {
        let sample = sample(&value);
        match ty.fit(value) {
            Ok(kept) => Some(kept),
            Err(Unfit::Empty) => None,
            Err(Unfit::Refused(why)) => {
                self.dropped
                    .borrow_mut()
                    .push(("kind".to_owned(), sample, why));
                None
            }
        }
    }

    /// An `object` prop with field stages: each object its stages without
    /// a field find in `input`, its fields read from within it, or, with
    /// none, each field read across `input` and paired up by position.
    fn object(&self, prop: &CompiledProp, input: Input<'_, 'd>) -> Option<Value> {
        let list = prop.ty.is_list();
        let objects: Vec<Value> = if prop.selectors.is_empty() {
            self.fields_across(prop, list, input)
        } else {
            let mut found = Vec::new();
            for base in &prop.selectors {
                for node in self.stage(base, input, false, false) {
                    if let Some(object) = self.fields_within(&node, &prop.fields) {
                        found.push(object);
                        if !list {
                            break;
                        }
                    }
                }
                if !found.is_empty() {
                    break;
                }
            }
            found
        };
        if objects.is_empty() {
            None
        } else if list {
            Some(Value::Array(objects))
        } else {
            objects.into_iter().next()
        }
    }

    /// The object `fields` make of `node`, each field the first of its
    /// stages that finds something within it: one value, or several as a
    /// list. `None` when no field finds anything.
    fn fields_within(
        &self,
        node: &Node<'d>,
        fields: &[(String, Vec<CompiledStage>)],
    ) -> Option<Value> {
        let mut object = Map::new();
        for (field, stages) in fields {
            let found = stages.iter().find_map(|stage| {
                let values = self.field_values(self.stage(stage, Input::Node(node), false, false));
                (!values.is_empty()).then_some(values)
            });
            if let Some(values) = found {
                object.insert(field.clone(), one_or_all(values));
            }
        }
        (!object.is_empty()).then_some(Value::Object(object))
    }

    /// Each field found across `input`, paired up by position: one
    /// object, or for a `list`, as many as the field found most often.
    fn fields_across(&self, prop: &CompiledProp, list: bool, input: Input<'_, 'd>) -> Vec<Value> {
        let found: Vec<(&str, Vec<Value>)> = prop
            .fields
            .iter()
            .filter_map(|(field, stages)| {
                stages.iter().find_map(|stage| {
                    let values = self.field_values(self.stage(stage, input, false, false));
                    (!values.is_empty()).then_some((field.as_str(), values))
                })
            })
            .collect();
        let count = if list {
            found
                .iter()
                .map(|(_, values)| values.len())
                .max()
                .unwrap_or(0)
        } else {
            usize::from(!found.is_empty())
        };
        (0..count)
            .map(|index| {
                Value::Object(
                    found
                        .iter()
                        .filter_map(|(field, values)| {
                            values
                                .get(index)
                                .map(|value| ((*field).to_owned(), value.clone()))
                        })
                        .collect(),
                )
            })
            .collect()
    }

    /// `nodes` read as a field's values: text trimmed, and what holds
    /// nothing left out.
    fn field_values(&self, nodes: Vec<Node<'d>>) -> Vec<Value> {
        nodes
            .into_iter()
            .filter_map(|node| self.read(node))
            .filter_map(|value| match value {
                Value::Null => None,
                Value::String(text) => {
                    let text = text.trim();
                    (!text.is_empty()).then(|| Value::String(text.to_owned()))
                }
                other => Some(other),
            })
            .collect()
    }

    /// Every value `stage` makes of `input`: its matches, each refined by
    /// its nested stages, then its transforms. A list is read element by
    /// element and an object key by key (but by a `JSONPath` stage, which
    /// queries it), each result written back in place; `keyed` says an
    /// object's key was already chosen. A `nested` stage that finds
    /// nothing in its input drops the input.
    fn stage(
        &self,
        stage: &CompiledStage,
        input: Input<'_, 'd>,
        keyed: bool,
        nested: bool,
    ) -> Vec<Node<'d>> {
        if let Input::Node(Node::Value(value)) = input {
            match value {
                Value::Array(items) => return self.each_element(stage, items),
                Value::Object(map)
                    if !keyed && (!stage.field.is_empty() || !stage.matcher.reads_json()) =>
                {
                    return self.each_key(stage, map);
                }
                _ => {}
            }
        }
        // Every node a stage makes is charged to the page's one allowance,
        // so stages nested in stages stop at it, whatever they multiply.
        let mut room = MAX_MATCHES.min(self.budget().nodes_left());
        if matches!(input, Input::Page) {
            room = room.min(self.budget().values_left());
        }
        if room == 0 {
            self.spent();
            return Vec::new();
        }
        let found: Vec<Node<'d>> = match input {
            Input::Page => self.page_matches(&stage.matcher).take(room).collect(),
            Input::Node(node) => self.node_matches(&stage.matcher, node, room),
        };
        self.budget().spend_nodes(found.len());
        if (found.len() == room && room < MAX_MATCHES) || self.budget().visits_left() == 0 {
            self.spent();
        }
        if nested && found.is_empty() {
            // A transform needing every value, `default`, still runs on
            // none; a value is dropped only when nothing comes of it.
            let made = if stage.whole() {
                self.transform(stage, Vec::new())
            } else {
                Vec::new()
            };
            if made.is_empty()
                && let Input::Node(node) = input
            {
                self.drop_node(&stage.path, node, "matched nothing");
            }
            return made;
        }
        let refined: Vec<Node<'d>> = found
            .into_iter()
            .flat_map(|node| self.chain(stage, node))
            .collect();
        self.transform(stage, refined)
    }

    /// `stage` on each element of a list, the results collected back into
    /// one list in order.
    fn each_element(&self, stage: &CompiledStage, items: &[Value]) -> Vec<Node<'d>> {
        let mut out = Vec::new();
        for item in items {
            let node = Node::Value(item.clone());
            for found in self.stage(stage, Input::Node(&node), false, true) {
                out.extend(self.read(found));
            }
        }
        if out.is_empty() {
            Vec::new()
        } else {
            vec![Node::Value(Value::Array(out))]
        }
    }

    /// `stage` on each value of an object, or only its `field`'s, each
    /// result written back under its key: one value as it is, several as a
    /// list; a key nothing is found for left out.
    fn each_key(&self, stage: &CompiledStage, map: &Map<String, Value>) -> Vec<Node<'d>> {
        let mut out = Map::new();
        for (key, value) in map {
            if !stage.field.is_empty() && *key != stage.field {
                out.insert(key.clone(), value.clone());
                continue;
            }
            let node = Node::Value(value.clone());
            let found: Vec<Value> = self
                .stage(stage, Input::Node(&node), true, true)
                .into_iter()
                .filter_map(|found| self.read(found))
                .collect();
            if !found.is_empty() {
                out.insert(key.clone(), one_or_all(found));
            }
        }
        if out.is_empty() {
            Vec::new()
        } else {
            vec![Node::Value(Value::Object(out))]
        }
    }

    /// `node`, one match of `stage`, through its nested stages in order:
    /// each value one finds feeds the next.
    fn chain(&self, stage: &CompiledStage, node: Node<'d>) -> Vec<Node<'d>> {
        let mut current = vec![node];
        for nested in &stage.then {
            current = current
                .iter()
                .flat_map(|node| self.stage(nested, Input::Node(node), false, true))
                .collect();
            if current.is_empty() {
                break;
            }
        }
        current
    }

    /// `nodes` through `stage`'s transforms in order, each refusal dropped
    /// and counted.
    fn transform(&self, stage: &CompiledStage, nodes: Vec<Node<'d>>) -> Vec<Node<'d>> {
        if stage.transforms.is_empty() {
            return nodes;
        }
        let mut values: Vec<Value> = nodes
            .into_iter()
            .filter_map(|node| self.read(node))
            .collect();
        for step in &stage.transforms {
            let applied = step.transform.apply(values, &self.context);
            for (value, why) in applied.refused {
                self.dropped
                    .borrow_mut()
                    .push((step.path.clone(), sample(&value), why));
            }
            values = applied.values;
        }
        values.into_iter().map(Node::Value).collect()
    }

    /// `node` as a value: an element's text, read within the budget.
    fn read(&self, node: Node<'d>) -> Option<Value> {
        match node {
            Node::Element(element) => self.budget().element_text(element).map(Value::String),
            Node::Value(value) => Some(value),
        }
    }

    /// Takes one node's slot for a match taken lazily, recording the
    /// page's allowance spent when none is left.
    fn granted(&self) -> bool {
        let granted = self.budget().take_node();
        if !granted {
            self.spent();
        }
        granted
    }

    /// Records, once a page, that its node allowance is spent: what was
    /// not read then is dropped and counted once, as `budget`.
    fn spent(&self) {
        if self.budget().first_told() {
            self.dropped.borrow_mut().push((
                "budget".to_owned(),
                String::new(),
                "the page's extraction budget is spent",
            ));
        }
    }

    /// Records `node` dropped at `stage` for `why`.
    fn drop_node(&self, stage: &str, node: &Node<'d>, why: &'static str) {
        let shown = match node {
            Node::Element(element) => element_text(*element, SAMPLE_BYTES),
            Node::Value(value) => sample(value),
        };
        self.dropped
            .borrow_mut()
            .push((stage.to_owned(), shown, why));
    }

    /// The matches of `matcher` on the page, lazily, so a caller's `take`
    /// stops the walk.
    fn page_matches<'s>(&'s self, matcher: &'s Matcher) -> Box<dyn Iterator<Item = Node<'d>> + 's> {
        let budget = self.budget();
        let Some(doc) = self.page.doc() else {
            return match matcher {
                Matcher::JsonLd(path) => json_nodes(path.select(self.page.json_ld()), budget),
                _ => Box::new(std::iter::empty()),
            };
        };
        match matcher {
            Matcher::Css(css) => Box::new(select_in_page(doc, css).map(Node::Element)),
            Matcher::Attr {
                css: Some(css),
                name,
            } => Box::new(
                select_in_page(doc, css)
                    .filter_map(move |element| element.value().attr(name))
                    .map_while(move |value| budget.take_text(value))
                    .map(|text| Node::Value(Value::String(text))),
            ),
            Matcher::Meta { key, value, name } => Box::new(
                self.page
                    .meta(key, value)
                    .iter()
                    .filter_map(move |element| element.value().attr(name))
                    .map_while(move |value| budget.take_text(value))
                    .map(|text| Node::Value(Value::String(text))),
            ),
            Matcher::Regex { re, groups } => captures(re, groups, self.page.haystack(), budget),
            Matcher::JsonLd(path) => json_nodes(path.select(self.page.json_ld()), budget),
            Matcher::Microdata(path) => match self.page.microdata() {
                Some(document) => json_nodes(path.select(document), budget),
                None => Box::new(std::iter::empty()),
            },
            Matcher::Attr { css: None, .. } | Matcher::Never => Box::new(std::iter::empty()),
        }
    }

    /// The matches of `matcher` in `node`, a value a parent stage found.
    fn node_matches(&self, matcher: &Matcher, node: &Node<'d>, limit: usize) -> Vec<Node<'d>> {
        let budget = self.budget();
        match (matcher, node) {
            (Matcher::Css(css), Node::Element(element)) => select_within(*element, css, budget)
                .take(limit)
                .map(Node::Element)
                .collect(),
            (
                Matcher::Attr {
                    css: Some(css),
                    name,
                },
                Node::Element(element),
            ) => select_within(*element, css, budget)
                .filter_map(|element| element.value().attr(name))
                .map_while(|value| budget.take_text(value))
                .take(limit)
                .map(|text| Node::Value(Value::String(text)))
                .collect(),
            (Matcher::Attr { css: None, name }, Node::Element(element)) => element
                .value()
                .attr(name)
                .and_then(|value| budget.take_text(value))
                .map(|text| Node::Value(Value::String(text)))
                .into_iter()
                .collect(),
            (Matcher::Regex { re, groups }, Node::Element(element)) => {
                let Some(text) = budget.element_text(*element) else {
                    return Vec::new();
                };
                captures(re, groups, &text, budget).take(limit).collect()
            }
            (Matcher::Regex { re, groups }, Node::Value(value)) => {
                let Some(text) = text_of(value) else {
                    return Vec::new();
                };
                captures(re, groups, &text, budget).take(limit).collect()
            }
            (Matcher::JsonLd(path) | Matcher::Microdata(path), Node::Value(value)) => {
                json_nodes(path.select(value), budget).take(limit).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// `nodes` without an element matched within another one kept before it:
/// a match inside a record's root is part of that record. In document
/// order an element's descendants follow it directly, so only the last
/// kept element can hold the next.
fn outermost(nodes: Vec<Node<'_>>) -> Vec<Node<'_>> {
    let mut kept: Vec<Node<'_>> = Vec::with_capacity(nodes.len());
    let mut last = None;
    for node in nodes {
        if let Node::Element(element) = &node {
            if let Some(holder) = last
                && element.ancestors().any(|above| above.id() == holder)
            {
                continue;
            }
            last = Some(element.id());
        }
        kept.push(node);
    }
    kept
}

/// One value, or several as a list.
fn one_or_all(mut values: Vec<Value>) -> Value {
    if values.len() == 1 {
        values.swap_remove(0)
    } else {
        Value::Array(values)
    }
}

/// `value` as a [`Drop`] shows it: its text, or its JSON text, cut to
/// [`SAMPLE_BYTES`].
fn sample(value: &Value) -> String {
    let text = text_of(value).unwrap_or_else(|| value.to_string());
    text[..floor_char_boundary(&text, SAMPLE_BYTES)].to_owned()
}

/// What `re` yields over `text`, each match by `groups`, the texts taken
/// within `budget`; a match whose groups all took no part yields nothing.
fn captures<'s, 'd>(
    re: &'s Regex,
    groups: &'s Groups,
    text: &'s str,
    budget: &'s Budget,
) -> Box<dyn Iterator<Item = Node<'d>> + 's> {
    let take = move |found: regex::Match<'_>| budget.take_text(found.as_str()).map(Value::String);
    Box::new(
        re.captures_iter(text)
            .map_while(move |captures| {
                Some(match groups {
                    Groups::Whole => Some(take(captures.get(0)?)?),
                    Groups::One => match captures.get(1) {
                        Some(found) => Some(take(found)?),
                        None => None,
                    },
                    Groups::Several(count) => {
                        let mut list = Vec::new();
                        for group in 1..=*count {
                            if let Some(found) = captures.get(group) {
                                list.push(take(found)?);
                            }
                        }
                        (!list.is_empty()).then_some(Value::Array(list))
                    }
                    Groups::Named(names) => {
                        let mut dict = Map::new();
                        for name in names {
                            if let Some(found) = captures.name(name) {
                                dict.insert(name.clone(), take(found)?);
                            }
                        }
                        (!dict.is_empty()).then_some(Value::Object(dict))
                    }
                })
            })
            .flatten()
            .map(Node::Value),
    )
}

/// `found`, each array standing for its elements, nulls left out, each
/// charged to `budget` and copied only as the caller takes it; none once
/// the budget is spent.
fn json_nodes<'v, 'd>(
    found: Vec<&'v Value>,
    budget: &'v Budget,
) -> Box<dyn Iterator<Item = Node<'d>> + 'v> {
    Box::new(
        found
            .into_iter()
            .flat_map(|node| match node {
                Value::Array(items) => items.as_slice(),
                other => std::slice::from_ref(other),
            })
            .filter(|node| !node.is_null())
            .map_while(move |node| match budget.take_value(node) {
                Taken::Kept(value) => Some(Some(value)),
                Taken::TooLarge => Some(None),
                Taken::Spent => None,
            })
            .flatten()
            .map(Node::Value),
    )
}
