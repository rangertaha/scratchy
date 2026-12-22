//! `RDFa` Lite: the `vocab`, `typeof`, `property`, `resource` and `prefix`
//! attributes.
//!
//! # Why Lite, and what that leaves out
//!
//! `RDFa` Lite is the five-attribute subset the W3C defines for exactly the
//! use schema.org puts it to: saying that part of a page is a thing of some
//! type, with some properties. Full `RDFa` 1.1 adds chaining through `rel` and
//! `rev`, `about`, typed literals and ordered lists, and turns a page into a
//! graph of triples. Nobody consuming a crawl for "the `Person` on this page
//! and their `name`" wants triples, and the processing model for them is
//! several times the size of this file.
//!
//! So the rules here are these, and a page written to the full model may
//! read differently:
//!
//! - `typeof` makes the element a new resource (an [`Entity`]), and the
//!   properties inside it describe it. If the element also has `property`,
//!   the new resource is that property's value on the resource around it;
//!   otherwise it is listed on its own. Its `id` is the element's
//!   `resource`, else its `href`, else its `src`, resolved against the page,
//!   so `<a property="item" typeof="WebPage" href="…">` in a breadcrumb
//!   names the page it links to.
//! - `property` without `typeof` gives the resource around it a value: its
//!   `content` attribute, else its `resource`, `href` or `src` resolved
//!   against the page, else a `<time>`'s `datetime`, else its text. The URL
//!   attributes count on whatever element carries them, as they do for the
//!   `id` above; see [`url_attribute`] for why that is not microdata's rule.
//! - Only `typeof` starts a new resource. In full `RDFa` a `resource` or `href`
//!   on a property also makes the elements inside it describe that URL; here
//!   they go on describing the enclosing typed resource.
//! - A `property` outside every `typeof` describes the page itself. Those are
//!   the Open Graph tags, which `meta_tags.rs` already reports, so they are
//!   not repeated here.
//!
//! # Names and types
//!
//! Types are expanded to absolute IRIs, against `vocab` for a bare term and
//! against a declared or well-known prefix for `prefix:term`, so that
//! `typeof="Person"` under `vocab="https://schema.org/"` compares equal to
//! microdata's `itemtype="https://schema.org/Person"`. Property names are
//! kept as written, as microdata's are, so `property="name"` is `name` in
//! either syntax.
//!
//! # Why it walks with a stack
//!
//! Scope, meaning which `vocab`, which prefixes and which resource are in
//! force, is inherited from ancestors, which is naturally a recursive walk.
//! Recursion depth would then be the document's nesting depth, and a public
//! function taking any parsed document cannot assume that is small, so the
//! walk keeps the path to the current node in a stack of its own instead.
//! Resources are collected flat and assembled into a tree afterwards,
//! children first.

use std::collections::BTreeMap;

use scraper::{ElementRef, Html};
use url::Url;

use super::{
    Budget, Entity, MAX_ENTITY_DEPTH, OrRecord as _, PropertyValue, Refused, SkipReason, Skipped,
    Syntax, record, resolve, text_content, unique_tokens,
};

/// The prefixes a page may use without declaring, from the `RDFa` initial
/// context.
///
/// A page writing `typeof="schema:Person"` with no `prefix` attribute is
/// relying on these, and the initial context is what every `RDFa` processor
/// consults, so a page is right to.
const INITIAL_CONTEXT: &[(&str, &str)] = &[
    ("schema", "http://schema.org/"),
    ("og", "http://ogp.me/ns#"),
    ("dc", "http://purl.org/dc/terms/"),
    ("dcterms", "http://purl.org/dc/terms/"),
    ("foaf", "http://xmlns.com/foaf/0.1/"),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("skos", "http://www.w3.org/2004/02/skos/core#"),
    ("sioc", "http://rdfs.org/sioc/ns#"),
];

/// Reads every typed `RDFa` Lite resource in the document, top-level ones in
/// page order.
pub(super) fn extract(
    doc: &Html,
    base: &Url,
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Vec<Entity> {
    let mut walker = Walker {
        base,
        budget,
        skipped,
        scopes: vec![Scope::default()],
        drafts: Vec::new(),
        exhausted: false,
    };
    // The nodes from the root down to the one visited last, each with the
    // scope its children are read in. The walk is in tree order, so a node's
    // parent is on this path: whatever is above it on the path is a finished
    // subtree, popped before the node is read. A tree's root is the document
    // node, or the `<body>` a `<frameset>` replaced; neither has a parent, so
    // the whole path is popped before it and it is read in the document's
    // scope. What a `<template>` holds is not part of the page and is not
    // walked; see `markup::page_nodes`.
    let mut path: Vec<(crate::markup::TreeNode<'_>, usize)> = Vec::new();
    for node in crate::markup::page_nodes(doc) {
        let parent = node.parent();
        while path.last().is_some_and(|&(open, _)| Some(open) != parent) {
            path.pop();
        }
        let above = path.last().map_or(0, |&(_, scope)| scope);
        let scope = match ElementRef::wrap(node) {
            Some(element) => walker.visit(element, above),
            None => above,
        };
        if walker.exhausted {
            break;
        }
        path.push((node, scope));
    }
    walker.assemble()
}

/// What is in force for an element and everything inside it.
///
/// Stored once per element that changes something, and referred to by index,
/// so an element that changes nothing costs nothing.
#[derive(Debug, Default)]
struct Scope {
    /// The vocabulary this scope declared, if it declared one. `None` with
    /// `vocab_from` pointing here means `vocab=""`, which switches it off.
    vocab: Option<String>,
    /// The scope whose `vocab` is in force, or `None` if no ancestor set one.
    vocab_from: Option<usize>,
    /// The prefixes this scope declared, lower-cased.
    prefixes: Vec<(String, String)>,
    /// The nearest scope, this one or above, that declared prefixes.
    prefixes_from: Option<usize>,
    /// For a scope that declared prefixes, the nearest one above it that
    /// did too, so a lookup can walk only the scopes that declared any.
    prefixes_parent: Option<usize>,
    /// The resource that properties in this scope describe.
    subject: Subject,
}

/// Which resource a `property` in scope describes.
#[derive(Debug, Clone, Copy, Default)]
enum Subject {
    /// None: the property describes the page, which is not reported here.
    #[default]
    Page,
    /// The draft at this index.
    Entity(usize),
    /// A resource that was skipped, whose properties are skipped with it.
    Discarded,
}

/// A resource being collected, before it is assembled into an [`Entity`].
#[derive(Debug, Default)]
struct Draft {
    /// Expanded type IRIs.
    types: Vec<String>,
    /// The resolved `resource`, `href` or `src` attribute; see
    /// [`url_attribute`].
    id: Option<String>,
    /// Property values, some of which refer to other drafts.
    properties: BTreeMap<String, Vec<DraftValue>>,
    /// How many resources this one sits inside.
    depth: usize,
    /// How many property values refer to it. Zero means it is top-level.
    references: usize,
}

/// A property value that may still be a reference to another draft.
#[derive(Debug)]
enum DraftValue {
    /// A finished text value.
    Text(String),
    /// The draft at this index.
    Entity(usize),
}

/// Where an IRI a term expands against is held, so it is read in place.
#[derive(Clone, Copy)]
enum Iri {
    /// A `prefix` declaration: the scope, and the entry in its `prefixes`.
    Declared {
        /// The index of the scope that declares it.
        scope: usize,
        /// The index of the declaration in that scope's `prefixes`.
        entry: usize,
    },
    /// The `vocab` of the scope at this index.
    Vocab(usize),
    /// An entry of the initial context.
    Initial(&'static str),
}

/// The walk's state, held in one place so its steps can be methods.
struct Walker<'a> {
    /// What relative URLs resolve against.
    base: &'a Url,
    /// What the page may still cost.
    budget: &'a mut Budget,
    /// Where skips are recorded.
    skipped: &'a mut Vec<Skipped>,
    /// Every scope created so far; index 0 is the document's.
    scopes: Vec<Scope>,
    /// Every resource found so far, in page order.
    drafts: Vec<Draft>,
    /// Set when the work allowance runs out, which ends the walk.
    exhausted: bool,
}

impl Walker<'_> {
    /// Reads one element's `RDFa` attributes, returning the scope its children
    /// are read in.
    fn visit(&mut self, element: ElementRef<'_>, scope: usize) -> usize {
        let attributes = element.value();
        let vocab = attributes.attr("vocab");
        let prefix = attributes.attr("prefix");
        let type_of = attributes.attr("typeof");
        let property = attributes.attr("property");
        if vocab.is_none() && prefix.is_none() && type_of.is_none() && property.is_none() {
            return scope;
        }
        if let Err(refused) = self.budget.take_work(1) {
            self.exhaust(refused);
            return scope;
        }
        let around = self.scopes[scope].subject;
        let mut current = scope;
        if vocab.is_some() || prefix.is_some() || type_of.is_some() {
            let Some(pushed) = self.push_scope(scope, vocab, prefix) else {
                return scope;
            };
            current = pushed;
        }
        if let Some(type_of) = type_of {
            // Linked when this resource is the value of a property on the one
            // around it, which is what decides whether it nests or stands
            // alone.
            let linked = property.is_some() && !matches!(around, Subject::Page);
            let subject = self.new_entity(element, current, type_of, around, linked);
            self.scopes[current].subject = subject;
            if let (true, Some(property), Subject::Entity(child)) = (linked, property, subject) {
                self.attach_entity(around, property, child);
            }
        } else if let Some(property) = property {
            self.attach_value(element, around, property);
        }
        current
    }

    /// Creates the scope for an element that declares something, or `None`
    /// when the page has used its allowance.
    fn push_scope(
        &mut self,
        parent: usize,
        vocab: Option<&str>,
        prefix: Option<&str>,
    ) -> Option<usize> {
        // Charged as an entry: a page of a million `<div vocab>` elements
        // would otherwise be a million scopes.
        if !self.budget.take_entry().or_record(self.skipped, || {
            "an element declaring vocab, prefix or typeof after the page's allowance ran out"
                .to_owned()
        }) {
            return None;
        }
        let index = self.scopes.len();
        let above = &self.scopes[parent];
        let mut scope = Scope {
            vocab: None,
            vocab_from: above.vocab_from,
            prefixes: Vec::new(),
            prefixes_from: above.prefixes_from,
            prefixes_parent: None,
            subject: above.subject,
        };
        if let Some(vocab) = vocab.map(str::trim) {
            if vocab.is_empty() {
                // `vocab=""` switches the inherited vocabulary off.
                scope.vocab_from = Some(index);
            } else if self
                .budget
                .take_bytes(vocab.len())
                .or_record(self.skipped, || {
                    format!(
                        "a {}-byte vocab, more than the page's text allowance had left; the one \
                     around it stays in force",
                        vocab.len()
                    )
                })
            {
                scope.vocab = Some(vocab.to_owned());
                scope.vocab_from = Some(index);
            }
            // A refused vocab changes nothing: the element's terms expand
            // against the vocab around it, as they would have had it not
            // been written. Pointing `vocab_from` here with no vocab would
            // mean `vocab=""`, and a cheap `typeof="Person"` after an
            // oversized vocab would lose the vocabulary it was written in.
        }
        if let Some(prefix) = prefix {
            scope.prefixes = self.parse_prefixes(prefix);
            scope.prefixes_parent = scope.prefixes_from;
            scope.prefixes_from = Some(index);
        }
        self.scopes.push(scope);
        Some(index)
    }

    /// Reads `prefix="name: iri name: iri"` into lower-cased pairs.
    ///
    /// Lower-cased because `RDFa` prefix names are matched without regard to
    /// case. A name with no IRI after it is dropped, as a processor would.
    fn parse_prefixes(&mut self, value: &str) -> Vec<(String, String)> {
        let mut tokens = value.split_ascii_whitespace().take(2 * super::MAX_TOKENS);
        let mut prefixes = Vec::new();
        while let Some(token) = tokens.next() {
            let Some(name) = token.strip_suffix(':').filter(|name| !name.is_empty()) else {
                continue;
            };
            let Some(iri) = tokens.next() else {
                break;
            };
            if self
                .budget
                .take_bytes(name.len() + iri.len())
                .or_record(self.skipped, || {
                    format!(
                        "a {}-byte prefix declaration, more than the page's text allowance had \
                         left; terms using it are not expanded",
                        name.len() + iri.len()
                    )
                })
            {
                prefixes.push((name.to_ascii_lowercase(), iri.to_owned()));
            }
        }
        prefixes
    }

    /// Creates a draft for an element with `typeof`, returning the subject its
    /// contents describe.
    fn new_entity(
        &mut self,
        element: ElementRef<'_>,
        scope: usize,
        type_of: &str,
        around: Subject,
        linked: bool,
    ) -> Subject {
        let depth = match (linked, around) {
            // The value of a skipped resource's property is skipped with it.
            (true, Subject::Discarded) => return Subject::Discarded,
            (true, Subject::Entity(parent)) => self.drafts[parent].depth + 1,
            _ => 0,
        };
        if depth >= MAX_ENTITY_DEPTH {
            record(self.skipped, Syntax::Rdfa, SkipReason::TooDeep, || {
                format!("a {type_of} nested more than {MAX_ENTITY_DEPTH} resources deep")
            });
            return Subject::Discarded;
        }
        if !self.budget.take_entry().or_record(self.skipped, || {
            format!("a {type_of} after the page's allowance of entries ran out")
        }) {
            return Subject::Discarded;
        }
        let mut types = Vec::new();
        for term in unique_tokens(type_of) {
            if let Some(expanded) = self.expand(scope, term) {
                types.push(expanded);
            }
        }
        let id = url_attribute(element.value())
            .map(|url| resolve(self.base, url))
            .filter(|id| {
                !id.is_empty()
                    && self.budget.take_bytes(id.len()).or_record(self.skipped, || {
                    format!(
                        "a {}-byte resource id, more than the page's text allowance had left",
                        id.len()
                    )
                })
            });
        self.drafts.push(Draft {
            types,
            id,
            properties: BTreeMap::new(),
            depth,
            references: 0,
        });
        Subject::Entity(self.drafts.len() - 1)
    }

    /// Records `child` as the value of each name in `property` on `around`.
    fn attach_entity(&mut self, around: Subject, property: &str, child: usize) {
        let Subject::Entity(parent) = around else {
            return;
        };
        for name in unique_tokens(property) {
            if !self
                .budget
                .take_bytes(name.len())
                .or_record(self.skipped, || {
                    format!("property {name}: the page's text allowance ran out")
                })
            {
                continue;
            }
            self.drafts[child].references += 1;
            self.drafts[parent]
                .properties
                .entry(name.to_owned())
                .or_default()
                .push(DraftValue::Entity(child));
        }
    }

    /// Records an element's value under each name in `property` on `around`.
    fn attach_value(&mut self, element: ElementRef<'_>, around: Subject, property: &str) {
        // Outside every typed resource the property describes the page, and
        // inside a skipped one it describes nothing that is kept.
        let Subject::Entity(subject) = around else {
            return;
        };
        let Some(value) = self.value(element) else {
            return;
        };
        for (position, name) in unique_tokens(property).into_iter().enumerate() {
            // The first name uses the copy `value` already paid for; each
            // further name is another copy and is charged as one.
            let copy_bytes = if position == 0 { 0 } else { value.len() };
            if !self.budget.take_entry().or_record(self.skipped, || {
                format!("property {name} after the page's allowance of values ran out")
            }) {
                continue;
            }
            if !self
                .budget
                .take_bytes(name.len() + copy_bytes)
                .or_record(self.skipped, || {
                    format!("property {name}: the page's text allowance ran out")
                })
            {
                continue;
            }
            self.drafts[subject]
                .properties
                .entry(name.to_owned())
                .or_default()
                .push(DraftValue::Text(value.clone()));
        }
    }

    /// The value a `property` element gives, charged against the budget.
    fn value(&mut self, element: ElementRef<'_>) -> Option<String> {
        let attributes = element.value();
        let copied = if let Some(content) = attributes.attr("content") {
            Some(content.trim().to_owned())
        } else if let Some(url) = url_attribute(attributes) {
            Some(resolve(self.base, url))
        } else if let (true, Some(datetime)) =
            (attributes.name() == "time", attributes.attr("datetime"))
        {
            Some(datetime.trim().to_owned())
        } else {
            // `text_content` charges its own bytes as it reads, so it returns
            // directly rather than falling through to the charge below.
            return text_content(element, self.budget, self.skipped);
        };
        // Attribute values are already in memory as part of the document, so
        // the copy is made and then charged; what the charge prevents is the
        // item keeping it.
        copied.filter(|value| {
            self.budget
                .take_bytes(value.len())
                .or_record(self.skipped, || {
                    format!(
                        "a {}-byte value, more than the page's text allowance had left",
                        value.len()
                    )
                })
        })
    }

    /// Expands a type term to an absolute IRI where the page says how, and
    /// charges its length to the page's text allowance: `None`, with the
    /// refusal recorded, when the allowance cannot pay for it.
    ///
    /// # Why the charge comes first
    ///
    /// A page chooses both halves of an expansion, a `vocab` or `prefix` IRI
    /// and the terms after it, and the IRI is copied into every term. Built
    /// and then charged, a 1 MB `vocab` and 5,000 elements of 32 terms each,
    /// a 1.4 MB page, copied 160 GB after the allowance had run out, every
    /// copy refused only once it was made. The length is known before the
    /// copy, so it is charged before it.
    fn expand(&mut self, scope: usize, term: &str) -> Option<String> {
        let (head, tail) = match term.split_once(':') {
            // An absolute IRI is already expanded. `urn:` and `mailto:` fall
            // through the prefix lookup below and are kept as written too.
            Some((prefix, reference))
                if !(reference.starts_with("//")
                    || prefix.eq_ignore_ascii_case("http")
                    || prefix.eq_ignore_ascii_case("https")) =>
            {
                (self.prefix_iri(scope, prefix), reference)
            }
            Some(_) => (None, term),
            None => {
                let vocab = self.scopes[scope]
                    .vocab_from
                    .filter(|&index| self.scopes[index].vocab.is_some())
                    .map(Iri::Vocab);
                (vocab, term)
            }
        };
        let (head, tail) = match head {
            Some(head) => (Some(head), tail),
            None => (None, term),
        };
        let head_len = head.map_or(0, |head| self.iri(head).len());
        if !self
            .budget
            .take_bytes(head_len.saturating_add(tail.len()))
            .or_record(self.skipped, || {
                "a type: the page's text allowance ran out".to_owned()
            })
        {
            return None;
        }
        let head = head.map_or("", |head| self.iri(head));
        Some(format!("{head}{tail}"))
    }

    /// The text an [`Iri`] found by [`Walker::prefix_iri`] or a `vocab` names.
    fn iri(&self, at: Iri) -> &str {
        match at {
            Iri::Declared { scope, entry } => &self.scopes[scope].prefixes[entry].1,
            Iri::Vocab(scope) => self.scopes[scope].vocab.as_deref().unwrap_or_default(),
            Iri::Initial(iri) => iri,
        }
    }

    /// Where the IRI a prefix stands for in `scope` is: the nearest
    /// declaration, else the initial context. A place rather than a copy, so
    /// finding it costs nothing in proportion to the IRI's length.
    fn prefix_iri(&mut self, scope: usize, prefix: &str) -> Option<Iri> {
        let mut at = self.scopes[scope].prefixes_from;
        while let Some(index) = at {
            // Charged per step: an element deep inside a thousand nested
            // `prefix` declarations would otherwise cost a thousand steps
            // for every term, and a page can have many terms.
            if let Err(refused) = self.budget.take_work(1) {
                self.exhaust(refused);
                return None;
            }
            let declared = &self.scopes[index];
            if let Some(entry) = declared
                .prefixes
                .iter()
                .position(|(name, _)| name.eq_ignore_ascii_case(prefix))
            {
                return Some(Iri::Declared {
                    scope: index,
                    entry,
                });
            }
            at = declared.prefixes_parent;
        }
        INITIAL_CONTEXT
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(prefix))
            .map(|(_, iri)| Iri::Initial(iri))
    }

    /// Records that the work allowance ran out, which ends the walk.
    fn exhaust(&mut self, refused: Refused) {
        self.exhausted = true;
        refused.record(self.skipped, || {
            format!(
                "reading the page's RDFa took more than {} steps",
                super::MAX_VISITS
            )
        });
    }

    /// Turns the drafts into a tree of entities and returns the top-level
    /// ones.
    ///
    /// # Why children first
    ///
    /// A resource nested inside another is found later in the walk, so its
    /// draft always has a higher index than its parent's. Assembling from the
    /// last index to the first therefore finishes every child before the
    /// parent that holds it, with no recursion. A child referred to by
    /// several property names is copied for all but the last, and each copy
    /// is charged, since a copy is as large as the original.
    fn assemble(self) -> Vec<Entity> {
        // Destructuring moves the fields out of `self` one by one, so the
        // drafts can be consumed while the budget is still borrowed mutably.
        let Walker {
            budget,
            skipped,
            mut drafts,
            ..
        } = self;
        let top_level: Vec<bool> = drafts.iter().map(|draft| draft.references == 0).collect();
        let mut remaining: Vec<usize> = drafts.iter().map(|draft| draft.references).collect();
        let mut built: Vec<Option<Entity>> = vec![None; drafts.len()];
        for index in (0..drafts.len()).rev() {
            // `mem::take` swaps an empty draft in, so the original can be
            // consumed without cloning it.
            let draft = std::mem::take(&mut drafts[index]);
            let mut properties = BTreeMap::new();
            for (name, values) in draft.properties {
                let mut kept = Vec::with_capacity(values.len());
                for value in values {
                    match value {
                        DraftValue::Text(text) => kept.push(PropertyValue::Text(text)),
                        DraftValue::Entity(child) => {
                            remaining[child] -= 1;
                            let entity = if remaining[child] == 0 {
                                built[child].take()
                            } else {
                                copy_charged(built[child].as_ref(), budget, skipped)
                            };
                            if let Some(entity) = entity {
                                kept.push(PropertyValue::Entity(entity));
                            }
                        }
                    }
                }
                if !kept.is_empty() {
                    properties.insert(name, kept);
                }
            }
            built[index] = Some(Entity {
                types: draft.types,
                id: draft.id,
                properties,
            });
        }
        built
            .into_iter()
            .zip(top_level)
            .filter_map(|(entity, top_level)| entity.filter(|_| top_level))
            .collect()
    }
}

/// The URL an element names for `RDFa`: its `resource`, else its `href`,
/// else its `src`.
///
/// # Why this order, and why one function
///
/// `RDFa` Core 1.1 (Third Edition, 17 March 2015), section 7.5, gives the
/// same precedence in the two places this extractor needs a URL. Step 5
/// establishes the resource a `typeof` creates, the typed resource, from
/// `@about`, then `@resource`, then `@href`, then `@src`; step 11 establishes
/// a property's value, when there is no `@content`, from `@resource`, then
/// `@href`, then `@src`. `@about` is not part of `RDFa` Lite, so both reduce
/// to the order here. Reading the id from `resource` alone lost the URL of
/// every breadcrumb written the way Google documents it, with `href` on the
/// `<a>` that carries `typeof="WebPage"`, and of every `<img typeof=
/// "ImageObject" src="…">`. One function for both places is what keeps a
/// fix to one from missing the other.
///
/// # Why the element's name does not matter
///
/// Microdata picks the attribute by element: `href` only on `a`, `area` and
/// `link`. `RDFa` processing does not. HTML+RDFa 1.1, section 4, allows
/// `href` and `src` only where HTML's content model does, but that rule is
/// about what an author may write, not what a processor reads, and step 11
/// reads the attribute wherever it is. So `<span property="url" href="…">`,
/// which is invalid HTML that real templates emit, has the URL as its value
/// rather than the span's text, as any `RDFa` processor would read it.
///
/// `scraper::node::Element` is the parsed element's tag name and attributes,
/// which is all this needs, so it takes that rather than the tree node.
fn url_attribute(attributes: &scraper::node::Element) -> Option<&str> {
    attributes
        .attr("resource")
        .or_else(|| attributes.attr("href"))
        .or_else(|| attributes.attr("src"))
}

/// Copies an entity for one more reference to it, if the budget allows.
fn copy_charged(
    entity: Option<&Entity>,
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Option<Entity> {
    let entity = entity?;
    if !budget.take_copy(entity.weight()).or_record(skipped, || {
        "a resource listed under several properties costs more to copy than the page had left"
            .to_owned()
    }) {
        return None;
    }
    Some(entity.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{MAX_ENTRIES, MAX_VISITS};

    /// A university staff page: a `Person` with a nested address and
    /// employer, and an article typed with a declared prefix and a
    /// well-known one.
    const RDFA_LITE: &str = include_str!("testdata/rdfa-lite.html");
    /// Where the staff page lives, for resolving its relative URLs.
    const PAGE: &str = "https://uni.example.ac.uk/staff/hannah-lee";

    /// Runs the extractor with the real limits.
    fn resources(html: &str) -> crate::Result<(Vec<Entity>, Vec<Skipped>)> {
        let mut skipped = Vec::new();
        let entities = extract(
            &crate::markup::parse_html(html),
            &Url::parse(PAGE)?,
            &mut Budget::new(Syntax::Rdfa, MAX_ENTRIES, MAX_VISITS),
            &mut skipped,
        );
        Ok((entities, skipped))
    }

    /// Runs the extractor with `bytes` left of the page's text allowance, as
    /// if everything before `html` had spent the rest.
    fn resources_near_the_allowance(
        html: &str,
        bytes: usize,
    ) -> crate::Result<(Vec<Entity>, Vec<Skipped>)> {
        let mut budget = Budget::new(Syntax::Rdfa, MAX_ENTRIES, MAX_VISITS);
        budget.bytes = bytes;
        let mut skipped = Vec::new();
        let entities = extract(
            &crate::markup::parse_html(html),
            &Url::parse(PAGE)?,
            &mut budget,
            &mut skipped,
        );
        Ok((entities, skipped))
    }

    /// Checks the page's `too_large` entry names `what`: the detail is the
    /// first refusal's, so naming it proves which charge was refused and
    /// recorded.
    fn assert_refused(skipped: &[Skipped], what: &str) {
        let entry = skipped
            .iter()
            .find(|skip| skip.syntax == Syntax::Rdfa && skip.reason == SkipReason::TooLarge);
        assert!(
            entry.is_some_and(|entry| entry.detail.contains(what)),
            "the refused {what} must be the first too_large entry: {skipped:?}"
        );
    }

    /// Proves a `vocab` the text allowance cannot pay for is recorded and
    /// leaves the vocab around it in force.
    ///
    /// A refused `vocab` was taken for `vocab=""`: it switched the inherited
    /// vocab off without a word, so a cheap `typeof="Person"` inside it came
    /// out as the bare term `Person`, which no consumer matching
    /// `https://schema.org/Person` finds.
    #[test]
    fn a_refused_vocab_is_recorded_and_keeps_the_one_around_it() -> crate::Result<()> {
        // The outer vocab, 19 bytes, and the expanded type, 25, fit; the
        // inner vocab, 37, does not fit in what the outer one leaves.
        let (entities, skipped) = resources_near_the_allowance(
            r#"<div vocab="https://schema.org/">
                 <div vocab="https://vocab.example.org/terms/long/">
                   <span typeof="Person"></span>
                 </div>
               </div>"#,
            19 + 25 + 5,
        )?;
        let types: Vec<&[String]> = entities.iter().map(|entity| &entity.types[..]).collect();
        assert_eq!(
            types,
            [["https://schema.org/Person".to_owned()]],
            "the type expands against the vocab still in force"
        );
        assert_refused(&skipped, "vocab");
        Ok(())
    }

    /// Proves a `prefix` declaration and a resource id the text allowance
    /// cannot pay for are each recorded as `too_large`.
    ///
    /// Both were dropped without a word: every later term using the prefix
    /// stayed unexpanded, and a resource lost its id, with `skipped` saying
    /// the page had nothing more.
    #[test]
    fn a_refused_prefix_or_id_is_recorded() -> crate::Result<()> {
        let (entities, skipped) = resources_near_the_allowance(
            r#"<div prefix="ex: https://example.org/ns/long/path/">
                 <span typeof="ex:Widget"></span>
               </div>"#,
            20,
        )?;
        assert_eq!(
            entities.len(),
            1,
            "the resource is still read: {entities:?}"
        );
        assert_refused(&skipped, "prefix");

        // The type, 24 bytes, fits; the id, 27, does not.
        let (entities, skipped) = resources_near_the_allowance(
            r#"<span typeof="https://schema.org/Thing" resource="https://example.org/things/1"></span>"#,
            30,
        )?;
        assert!(
            entities.first().is_some_and(|entity| entity.id.is_none()),
            "the id does not fit: {entities:?}"
        );
        assert_refused(&skipped, "resource id");
        Ok(())
    }

    /// The text values of one property, for comparing at a glance.
    fn texts<'a>(entity: &'a Entity, name: &str) -> Vec<&'a str> {
        entity
            .properties
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|value| match value {
                PropertyValue::Text(text) => Some(text.as_str()),
                PropertyValue::Entity(_) => None,
            })
            .collect()
    }

    /// The first nested entity under one property.
    fn nested<'a>(entity: &'a Entity, name: &str) -> Option<&'a Entity> {
        entity
            .properties
            .get(name)?
            .iter()
            .find_map(|value| match value {
                PropertyValue::Entity(entity) => Some(entity),
                PropertyValue::Text(_) => None,
            })
    }

    /// Proves an expansion is charged before it is built: a 1 MB `vocab`
    /// copied into 160,000 terms costs what the allowance holds, and the rest
    /// are refused before any copy.
    ///
    /// Built and then charged, this page copied 160 GB on the async worker.
    #[test]
    fn an_expansion_is_charged_before_it_is_built() -> crate::Result<()> {
        // Just inside the page's text allowance, so the declaration is kept.
        let iri = "a".repeat((1 << 20) - 4096);
        let terms = (0..32)
            .map(|n| format!("t{n} "))
            .collect::<Vec<_>>()
            .concat();
        let spans = format!("<span typeof=\"{terms}\"></span>").repeat(5000);
        let page = format!("<div vocab=\"{iri}\">{spans}</div>");
        // Built and then charged, this call ran for minutes.
        let (_, skipped) = resources(&page)?;
        assert!(
            skipped
                .iter()
                .any(|skip| skip.reason == SkipReason::TooLarge),
            "the refusal is recorded: {skipped:?}"
        );
        Ok(())
    }

    /// Proves a staff page reads as `RDFa` Lite is meant: a `Person` typed
    /// against `vocab`, with values from `content`, `href`, `src`, `resource`
    /// and text, an address and an employer nested through `property` plus
    /// `typeof`, and a separate article typed through a declared prefix and
    /// a well-known one.
    ///
    /// Types left unexpanded would not compare equal to microdata's; nested
    /// resources listed flat would lose whose address is whose.
    #[test]
    fn a_staff_page_reads_as_typed_nested_resources() -> crate::Result<()> {
        let (entities, skipped) = resources(RDFA_LITE)?;
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        let [person, article] = entities.as_slice() else {
            return Err(crate::Error::other(format!(
                "a person and an article, and nothing else at top level: {entities:#?}"
            )));
        };

        assert_eq!(
            (person.types.as_slice(), person.id.as_deref()),
            (
                ["https://schema.org/Person".to_owned()].as_slice(),
                Some("https://uni.example.ac.uk/staff/hannah-lee#hannah-lee")
            ),
            "the type must expand against vocab and the resource resolve against the page"
        );
        assert_eq!(texts(person, "name"), vec!["Dr Hannah Lee"]);
        assert_eq!(
            texts(person, "image"),
            vec!["https://uni.example.ac.uk/people/hannah-lee.jpg"],
            "an img's value is its resolved src, not its alt text"
        );
        assert_eq!(
            texts(person, "email"),
            vec!["mailto:h.lee@uni.example.ac.uk"],
            "an anchor's value is its href"
        );
        assert_eq!(
            texts(person, "knowsAbout"),
            vec!["Chalk streams", "Groundwater"],
            "a repeated property keeps every value, in page order"
        );
        assert_eq!(
            nested(person, "address")
                .map(|address| (address.types.clone(), texts(address, "postalCode"))),
            Some((
                vec!["https://schema.org/PostalAddress".to_owned()],
                vec!["EX1 2AB"]
            )),
            "property plus typeof must nest the address inside the person"
        );
        assert!(
            !person.properties.contains_key("postalCode"),
            "the address's own properties must not leak onto the person"
        );
        assert_eq!(
            nested(person, "worksFor").map(|employer| texts(employer, "name")),
            Some(vec!["University of Example"]),
            "the employer's name belongs to the employer"
        );
        assert_eq!(
            texts(person, "name").len(),
            1,
            "and not to the person as well"
        );

        assert_eq!(
            article.types,
            vec![
                "http://purl.org/ontology/bibo/AcademicArticle".to_owned(),
                "http://schema.org/ScholarlyArticle".to_owned(),
            ],
            "a declared prefix and a prefix from the initial context must both expand"
        );
        assert_eq!(
            texts(article, "datePublished"),
            vec!["2025-03-14"],
            "a time's value is its datetime, not its display text"
        );
        Ok(())
    }

    /// Proves a property outside every typed resource is not reported.
    ///
    /// The fixture's head carries `<meta property="og:title">` under a
    /// `prefix` declaration, which is `RDFa` describing the page. The meta tag
    /// extractor already reports it; reporting it here as well would list
    /// every Open Graph tag twice.
    #[test]
    fn properties_describing_the_page_itself_are_left_to_meta_tags() -> crate::Result<()> {
        let (entities, _) = resources(RDFA_LITE)?;
        assert!(
            entities
                .iter()
                .all(|entity| !entity.properties.contains_key("og:title")),
            "og:title describes the page and must not appear on any resource: {entities:#?}"
        );
        Ok(())
    }

    /// Proves a typed resource takes its `id` from `href` or `src` when it has
    /// no `resource`, resolved against the page, and that `resource` still
    /// comes first when both are present.
    ///
    /// Google documents `RDFa` breadcrumbs with `href` on the `<a>` that
    /// carries `typeof="WebPage"`. The id used to come from `resource` alone,
    /// so that item read `"id": null` and the breadcrumb's URL appeared nowhere
    /// in it, and an `ImageObject` written on an `<img>` lost its image the
    /// same way.
    #[test]
    fn a_typed_resource_takes_its_id_from_href_or_src() -> crate::Result<()> {
        let page = r#"<body vocab="https://schema.org/">
            <ol typeof="BreadcrumbList">
              <li property="itemListElement" typeof="ListItem">
                <a property="item" typeof="WebPage" href="/books">
                  <span property="name">Books</span></a>
              </li>
            </ol>
            <div typeof="Person">
              <img property="image" typeof="ImageObject" src="portrait.jpg">
              <a property="sameAs" typeof="WebPage" resource="https://example.org/me"
                 href="/not-this">me</a>
            </div>
          </body>"#;
        let (entities, skipped) = resources(page)?;
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        let [breadcrumbs, person] = entities.as_slice() else {
            return Err(crate::Error::other(format!(
                "a breadcrumb list and a person at top level: {entities:#?}"
            )));
        };
        let crumb = nested(breadcrumbs, "itemListElement").and_then(|item| nested(item, "item"));
        assert_eq!(
            crumb.map(|linked| (linked.id.as_deref(), texts(linked, "name"))),
            Some((Some("https://uni.example.ac.uk/books"), vec!["Books"])),
            "a breadcrumb's WebPage must take its id from the href beside its typeof, \
             resolved against the page"
        );
        assert_eq!(
            nested(person, "image").and_then(|image| image.id.as_deref()),
            Some("https://uni.example.ac.uk/staff/portrait.jpg"),
            "an ImageObject on an img must take its id from src"
        );
        assert_eq!(
            nested(person, "sameAs").and_then(|linked| linked.id.as_deref()),
            Some("https://example.org/me"),
            "resource must come before href, the order RDFa Core 7.5 step 5 gives"
        );
        Ok(())
    }

    /// Proves `href` and `src` give a property its value on whatever element
    /// carries them, in the same order as a typed resource's id.
    ///
    /// The value used to read `href` only on `a`, `area` and `link` and `src`
    /// only on media elements, which is microdata's rule. `RDFa` Core 7.5 step
    /// 11 reads the attribute wherever it is, so `<span property="url"
    /// href="…">` has the URL as its value, and the extractor reported the
    /// span's text instead.
    #[test]
    fn href_and_src_give_a_property_its_value_on_any_element() -> crate::Result<()> {
        let page = r#"<body vocab="https://schema.org/"><div typeof="Organization">
            <span property="url" href="/about">About us</span>
            <span property="logo" src="logo.png">Our logo</span>
            <a property="sameAs" resource="https://example.org/org" href="/not-this">Org</a>
          </div></body>"#;
        let (entities, _) = resources(page)?;
        let Some(organization) = entities.first() else {
            return Err(crate::Error::other("the organization must be read"));
        };
        assert_eq!(
            (
                texts(organization, "url"),
                texts(organization, "logo"),
                texts(organization, "sameAs"),
            ),
            (
                vec!["https://uni.example.ac.uk/about"],
                vec!["https://uni.example.ac.uk/staff/logo.png"],
                vec!["https://example.org/org"],
            ),
            "href and src must be the value on any element, resolved, with resource first"
        );
        Ok(())
    }

    /// Proves nothing inside a `<template>` is read: not a resource, not a
    /// property, and not the text of a property's value.
    ///
    /// A browser keeps a template's contents out of the document, and a page
    /// keeps markup there for its scripts to copy in, so an event row
    /// template is not an event on the page. The person's name read `AnnRow`.
    #[test]
    fn markup_inside_a_template_is_not_read() -> crate::Result<()> {
        let page = r#"<body vocab="https://schema.org/">
            <div typeof="Person">
              <span property="name">Ann<template>Row</template></span>
              <template><span property="jobTitle">Templated</span></template>
            </div>
            <template><div typeof="Event"><span property="name">Row</span></div></template>
          </body>"#;
        let (entities, skipped) = resources(page)?;
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        let read: Vec<(Vec<String>, Vec<&str>, Vec<&str>)> = entities
            .iter()
            .map(|entity| {
                (
                    entity.types.clone(),
                    texts(entity, "name"),
                    texts(entity, "jobTitle"),
                )
            })
            .collect();
        assert_eq!(
            read,
            vec![(
                vec!["https://schema.org/Person".to_owned()],
                vec!["Ann"],
                vec![]
            )],
            "one resource, the person, with its name read from the document only"
        );
        Ok(())
    }

    /// Proves resources nested past the depth limit are skipped along with
    /// their properties, and the shallower ones kept.
    ///
    /// Without the limit, nesting as deep as the markup allows produces an
    /// item that `serde_json` refuses to read back.
    #[test]
    fn nesting_past_the_limit_is_skipped() -> crate::Result<()> {
        let levels = MAX_ENTITY_DEPTH + 4;
        let open = r#"<div property="part" typeof="Thing"><span property="name">x</span>"#;
        let page = format!(
            r#"<body vocab="https://schema.org/"><div typeof="Thing">{}{}</div></body>"#,
            open.repeat(levels),
            "</div>".repeat(levels)
        );
        let (entities, skipped) = resources(&page)?;
        let mut depth = 0;
        let mut at = entities.first();
        while let Some(entity) = at {
            depth += 1;
            at = nested(entity, "part");
        }
        assert_eq!(
            depth, MAX_ENTITY_DEPTH,
            "exactly the allowed depth must be kept"
        );
        assert_eq!(
            skipped
                .iter()
                .map(|skip| (skip.reason, skip.count))
                .collect::<Vec<_>>(),
            vec![(SkipReason::TooDeep, 1)],
            "only the first resource past the limit is counted; those inside it go with it"
        );
        Ok(())
    }
}
