//! Microdata: the `itemscope`, `itemtype`, `itemid`, `itemprop` and `itemref`
//! attributes.
//!
//! # Why this follows the specification step by step
//!
//! Microdata looks simple enough to read with a CSS selector, and each of the
//! obvious shortcuts gets real pages wrong:
//!
//! - Selecting `[itemprop]` under an item also finds the properties of every
//!   item nested inside it, so an `Offer`'s `price` turns up on the `Product`
//!   as well.
//! - `itemref` lets an item take properties from anywhere on the page by id,
//!   such as a brand panel in the site header, which no selector rooted at
//!   the item reaches.
//! - A property's value is not always its text. An `<img>`'s is its `src`,
//!   an `<a>`'s its `href`, a `<meta>`'s its `content`, a `<time>`'s its
//!   `datetime` and a `<data>`'s its `value`, and URL values are resolved
//!   against the page.
//!
//! So this is the WHATWG HTML specification's own algorithm: "the properties
//! of an item" for which elements belong to which item, and "the property
//! value" for what each one's value is. The output is the JSON form the same
//! specification defines, which is why [`Entity`] has the shape it has.
//! Attribute and text values are trimmed, which the specification does not
//! do, because surrounding whitespace in markup is layout rather than data.
//!
//! # Cycles
//!
//! `itemref` can name an element that contains the item doing the naming,
//! directly or through a chain of other items. The specification keeps a
//! memory of the elements it has visited so that reading an item's
//! properties terminates, and this does the same. An item that turns up as a
//! property of itself is recorded as a `cycle` skip rather than expanded
//! until the depth limit cuts it off.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use scraper::{ElementRef, Html};
use url::Url;

use super::{
    Budget, Entity, MAX_ENTITY_DEPTH, OrRecord as _, PropertyValue, SkipReason, Skipped, Syntax,
    record, resolve, text_content, unique_tokens,
};

/// Reads every top-level microdata item in the document, in page order.
pub(super) fn extract(
    doc: &Html,
    base: &Url,
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Vec<Entity> {
    // A top-level item is one with `itemscope` that is not itself a property
    // of another item. One walk finds them all, and notes whether anything
    // uses `itemref`, which is the only case that needs the index below. An
    // item inside a `<template>` is not part of the page, so the walk leaves
    // template contents out, and an item in a `<body>` a `<frameset>`
    // replaced is; see `markup::page_nodes`.
    let mut top_level = Vec::new();
    let mut uses_itemref = false;
    for node in crate::markup::page_nodes(doc) {
        let Some(element) = ElementRef::wrap(node) else {
            continue;
        };
        let attributes = element.value();
        if attributes.attr("itemscope").is_some() && attributes.attr("itemprop").is_none() {
            top_level.push(element);
        }
        uses_itemref |= attributes.attr("itemref").is_some();
    }
    if top_level.is_empty() {
        return Vec::new();
    }
    let mut reader = Reader {
        base,
        budget,
        skipped,
        // `then` runs the closure only when the condition holds, so a page
        // with no `itemref` never pays for indexing every element.
        index: uses_itemref.then(|| Index::new(doc)),
    };
    let mut items = Vec::new();
    for element in top_level {
        if !reader.budget.take_entry().or_record(reader.skipped, || {
            "an item after the page's allowance of entries ran out".to_owned()
        }) {
            continue;
        }
        let mut ancestors = vec![Key(element)];
        items.push(reader.item(element, &mut ancestors, 0));
    }
    items
}

/// An element that can be put in a `HashSet` or used as a `HashMap` key.
///
/// # Why a wrapper is needed
///
/// `ElementRef` can be compared for equality but does not implement `Hash`.
/// The node id inside it does, but its type belongs to `ego_tree`, a crate
/// this one does not depend on and therefore cannot name. Implementing
/// `Hash` for a type of our own gets round that: `self.0.id().hash(state)`
/// calls a method on the id without this file ever writing its type down,
/// because the compiler already knows it.
///
/// Equality is the derived one, which compares the underlying `ElementRef`s,
/// and two equal elements always have the same id, so equal keys hash
/// equally, as `HashMap` requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key<'a>(ElementRef<'a>);

impl Hash for Key<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.id().hash(state);
    }
}

/// What `itemref` needs: elements by id, and every element's position.
struct Index<'a> {
    /// The first element carrying each id, as `getElementById` finds it.
    ids: HashMap<&'a str, ElementRef<'a>>,
    /// Each element's position in page order.
    positions: HashMap<Key<'a>, usize>,
}

impl<'a> Index<'a> {
    /// Indexes the whole document in one walk.
    ///
    /// The page only: `itemref` looks ids up in the page, as
    /// `getElementById` does, and an element inside a `<template>` is not in
    /// it. The page is the one the items were found in, `markup::page_nodes`,
    /// so an item and the element its `itemref` names are read alike.
    fn new(doc: &'a Html) -> Self {
        let mut ids = HashMap::new();
        // `Key` holds an `ElementRef`, whose element caches its id and classes
        // in cells, so clippy sees a key with interior mutability. The hash
        // reads only the node id, which never changes, so the lint does not
        // apply here.
        #[allow(clippy::mutable_key_type)]
        let mut positions = HashMap::new();
        let elements = crate::markup::page_nodes(doc).filter_map(ElementRef::wrap);
        for (position, element) in elements.enumerate() {
            positions.insert(Key(element), position);
            if let Some(id) = element.value().id() {
                // `or_insert` keeps an existing entry, so the first element
                // with a duplicated id wins.
                ids.entry(id).or_insert(element);
            }
        }
        Self { ids, positions }
    }
}

/// The state shared by every step of reading one page's items.
///
/// Two lifetimes: `'a` is how long the document lives, which the elements
/// and the index borrow from, and `'b` is how long this reader borrows the
/// budget and the skip list from its caller.
struct Reader<'a, 'b> {
    /// What relative URLs resolve against.
    base: &'b Url,
    /// What the page may still cost.
    budget: &'b mut Budget,
    /// Where skips are recorded.
    skipped: &'b mut Vec<Skipped>,
    /// Present only when the page uses `itemref`.
    index: Option<Index<'a>>,
}

impl<'a> Reader<'a, '_> {
    /// Reads the item rooted at `element`.
    ///
    /// Recursive through [`Reader::value`], which is safe because it refuses
    /// to go deeper than [`MAX_ENTITY_DEPTH`]: the stack depth is bounded by
    /// that constant, not by how deeply the page nests.
    fn item(
        &mut self,
        element: ElementRef<'a>,
        ancestors: &mut Vec<Key<'a>>,
        depth: usize,
    ) -> Entity {
        let attributes = element.value();
        let mut types = Vec::new();
        for token in attributes
            .attr("itemtype")
            .map(unique_tokens)
            .unwrap_or_default()
        {
            if self
                .budget
                .take_bytes(token.len())
                .or_record(self.skipped, || {
                    format!(
                        "a {}-byte itemtype, more than the page's text allowance had left",
                        token.len()
                    )
                })
            {
                types.push(token.to_owned());
            }
        }
        let id = attributes
            .attr("itemid")
            .map(|id| resolve(self.base, id))
            .filter(|id| {
                !id.is_empty()
                    && self
                        .budget
                        .take_bytes(id.len())
                        .or_record(self.skipped, || {
                            format!(
                                "a {}-byte itemid, more than the page's text allowance had left",
                                id.len()
                            )
                        })
            });
        let mut properties: BTreeMap<String, Vec<PropertyValue>> = BTreeMap::new();
        for property in self.properties(element) {
            let names = property
                .value()
                .attr("itemprop")
                .map(unique_tokens)
                .unwrap_or_default();
            // `split_last` gives the last name and the rest, or `None` for an
            // `itemprop` with no names at all, which is not a property.
            let Some((last, rest)) = names.split_last() else {
                continue;
            };
            let Some(value) = self.value(property, ancestors, depth) else {
                continue;
            };
            // Every name but the last gets a copy, each charged as one; the
            // last gets the original, so nothing is copied for one name.
            for name in rest {
                if !self
                    .budget
                    .take_copy(value.weight())
                    .or_record(self.skipped, || {
                        format!(
                            "property {name}: copying its value costs more than the page had left"
                        )
                    })
                {
                    continue;
                }
                if !self
                    .budget
                    .take_bytes(name.len())
                    .or_record(self.skipped, || property_name_refused(name))
                {
                    continue;
                }
                properties
                    .entry((*name).to_owned())
                    .or_default()
                    .push(value.clone());
            }
            if self
                .budget
                .take_bytes(last.len())
                .or_record(self.skipped, || property_name_refused(last))
            {
                properties
                    .entry((*last).to_owned())
                    .or_default()
                    .push(value);
            }
        }
        Entity {
            types,
            id,
            properties,
        }
    }

    /// The elements that are properties of the item at `root`, in page
    /// order: the specification's "crawl the properties" algorithm.
    fn properties(&mut self, root: ElementRef<'a>) -> Vec<ElementRef<'a>> {
        let mut results = Vec::new();
        // "Memory": every element seen so far, starting with the item itself.
        // See `Index::new` for why a `Key` is a sound set member.
        #[allow(clippy::mutable_key_type)]
        let mut memory = HashSet::from([Key(root)]);
        // "Pending": the item's children and the elements its `itemref`
        // names. A `Vec` used as a stack pops from the end, so each batch is
        // pushed reversed to come off in page order.
        let mut pending: Vec<ElementRef<'a>> = root.child_elements().collect();
        pending.reverse();
        let referenced = root
            .value()
            .attr("itemref")
            .map(unique_tokens)
            .unwrap_or_default();
        if let Some(index) = &self.index {
            for id in referenced.iter().rev() {
                if let Some(element) = index.ids.get(id) {
                    pending.push(*element);
                }
            }
        }
        while let Some(current) = pending.pop() {
            if !self.budget.take_work(1).or_record(self.skipped, || {
                format!(
                    "reading items' properties took more than {} element visits",
                    super::MAX_VISITS
                )
            }) {
                break;
            }
            // Seen before: an `itemref` naming an element twice, or naming an
            // element that is also a child. The specification calls this a
            // microdata error and moves on, which is what makes the loop end.
            if !memory.insert(Key(current)) {
                continue;
            }
            let attributes = current.value();
            // An element that starts its own item keeps its children to
            // itself; that is what stops a nested item's properties landing
            // on this one.
            if attributes.attr("itemscope").is_none() {
                let start = pending.len();
                pending.extend(current.child_elements());
                pending[start..].reverse();
            }
            if attributes.attr("itemprop").is_some() {
                results.push(current);
            }
        }
        // Without `itemref` the walk already visited in page order. With it,
        // referenced elements came first, so sort by recorded position.
        if let (false, Some(index)) = (referenced.is_empty(), &self.index) {
            results.sort_by_key(|element| {
                index
                    .positions
                    .get(&Key(*element))
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        results
    }

    /// A property element's value: a nested item, or text taken from the
    /// attribute the element's type names.
    fn value(
        &mut self,
        element: ElementRef<'a>,
        ancestors: &mut Vec<Key<'a>>,
        depth: usize,
    ) -> Option<PropertyValue> {
        let attributes = element.value();
        if attributes.attr("itemscope").is_some() {
            if ancestors.contains(&Key(element)) {
                record(self.skipped, Syntax::Microdata, SkipReason::Cycle, || {
                    "an item that is, through itemref, a property of itself".to_owned()
                });
                return None;
            }
            if depth + 1 >= MAX_ENTITY_DEPTH {
                record(self.skipped, Syntax::Microdata, SkipReason::TooDeep, || {
                    format!("an item nested more than {MAX_ENTITY_DEPTH} items deep")
                });
                return None;
            }
            if !self.budget.take_entry().or_record(self.skipped, || {
                "an item after the page's allowance of entries ran out".to_owned()
            }) {
                return None;
            }
            ancestors.push(Key(element));
            let item = self.item(element, ancestors, depth + 1);
            ancestors.pop();
            return Some(PropertyValue::Entity(item));
        }
        if !self.budget.take_entry().or_record(self.skipped, || {
            "a property after the page's allowance of values ran out".to_owned()
        }) {
            return None;
        }
        // The specification's table of which attribute holds the value.
        let url = |name: &str| {
            attributes
                .attr(name)
                .map(|value| resolve(self.base, value))
                .unwrap_or_default()
        };
        let text = |name: &str| attributes.attr(name).unwrap_or_default().trim().to_owned();
        let value = match attributes.name() {
            "meta" => text("content"),
            "audio" | "embed" | "iframe" | "img" | "source" | "track" | "video" => url("src"),
            "a" | "area" | "link" => url("href"),
            "object" => url("data"),
            "data" | "meter" => text("value"),
            "time" if attributes.attr("datetime").is_some() => text("datetime"),
            _ => {
                // Text is charged as it is read, so it returns from here.
                return text_content(element, self.budget, self.skipped).map(PropertyValue::Text);
            }
        };
        if !self
            .budget
            .take_bytes(value.len())
            .or_record(self.skipped, || {
                format!(
                    "a {}-byte value, more than the page's text allowance had left",
                    value.len()
                )
            })
        {
            return None;
        }
        Some(PropertyValue::Text(value))
    }
}

/// The detail for a property name the text allowance could not pay for.
///
/// By length rather than quoting the name, which the page chose and may have
/// made as long as the allowance.
fn property_name_refused(name: &str) -> String {
    format!(
        "a {}-byte property name, more than the page's text allowance had left; its value is \
         not kept",
        name.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{MAX_ENTRIES, MAX_VISITS};

    /// A shop's product page: a `Product` with nested offer, rating and
    /// review, a brand panel in the header joined by `itemref`, and a
    /// `<base href>` that relative URLs must resolve against.
    const PRODUCT: &str = include_str!("testdata/product.html");
    /// Where the product page lives. Its `<base>` points elsewhere, which is
    /// the point: resolving against this instead gives the wrong image URLs.
    const PAGE: &str = "https://shop.example.com/products/trailhead-40";

    /// Runs the extractor against the page's own base, as `Metadata` does.
    fn items(html: &str) -> crate::Result<(Vec<Entity>, Vec<Skipped>)> {
        let doc = crate::markup::parse_html(html);
        let response = crate::middleware::builtin::testing::html_response(PAGE, html)?;
        let mut skipped = Vec::new();
        let items = extract(
            &doc,
            &response.base_in(&doc),
            &mut Budget::new(Syntax::Microdata, MAX_ENTRIES, MAX_VISITS),
            &mut skipped,
        );
        Ok((items, skipped))
    }

    /// Runs the extractor with `bytes` left of the page's text allowance, as
    /// if everything before `html` had spent the rest.
    fn items_near_the_allowance(
        html: &str,
        bytes: usize,
    ) -> crate::Result<(Vec<Entity>, Vec<Skipped>)> {
        let doc = crate::markup::parse_html(html);
        let mut budget = Budget::new(Syntax::Microdata, MAX_ENTRIES, MAX_VISITS);
        budget.bytes = bytes;
        let mut skipped = Vec::new();
        let items = extract(&doc, &Url::parse(PAGE)?, &mut budget, &mut skipped);
        Ok((items, skipped))
    }

    /// The one `too_large` entry, which must name `what` in its detail: the
    /// detail is the first refusal's, so naming it proves which charge was
    /// refused and recorded.
    fn refused<'a>(skipped: &'a [Skipped], what: &str) -> Result<&'a Skipped, String> {
        let entry = skipped
            .iter()
            .find(|skip| skip.syntax == Syntax::Microdata && skip.reason == SkipReason::TooLarge)
            .ok_or_else(|| format!("the refusal must be recorded as too_large: {skipped:?}"))?;
        if entry.detail.contains(what) {
            Ok(entry)
        } else {
            Err(format!(
                "the first refusal must be the {what}: {}",
                entry.detail
            ))
        }
    }

    /// Proves an `itemtype`, an `itemid` and a property name the text
    /// allowance cannot pay for are each recorded as `too_large`.
    ///
    /// All three were dropped without a word: an item came out typed `[]`
    /// with no id, or without a property whose value had already been paid
    /// for, and `skipped` said the page had nothing more, so a consumer read
    /// an untyped item as the page's own mistake.
    #[test]
    fn a_refused_type_id_or_name_is_recorded() -> crate::Result<()> {
        let (items, skipped) = items_near_the_allowance(
            r#"<div itemscope itemtype="https://schema.org/Product"></div>"#,
            5,
        )?;
        assert!(
            items.first().is_some_and(|item| item.types.is_empty()),
            "the type does not fit: {items:?}"
        );
        refused(&skipped, "itemtype").map_err(crate::Error::other)?;

        let (items, skipped) =
            items_near_the_allowance(r#"<div itemscope itemid="urn:isbn:0000000000"></div>"#, 5)?;
        assert!(
            items.first().is_some_and(|item| item.id.is_none()),
            "the id does not fit: {items:?}"
        );
        refused(&skipped, "itemid").map_err(crate::Error::other)?;

        // The value, two bytes, fits; the name after it, eight, does not.
        let (items, skipped) = items_near_the_allowance(
            r#"<div itemscope><meta itemprop="headline" content="ok"></div>"#,
            5,
        )?;
        assert!(
            items.first().is_some_and(|item| item.properties.is_empty()),
            "the name does not fit: {items:?}"
        );
        refused(&skipped, "property name").map_err(crate::Error::other)?;
        Ok(())
    }

    /// Proves a blank URL attribute is no value and a blank itemid no id:
    /// resolved, either would be the page's own URL, the item's image a
    /// page.
    #[test]
    fn a_blank_url_is_no_value() -> crate::Result<()> {
        let (items, _) = items(
            r#"<div itemscope itemid=" "><img itemprop="image" src="">
               <a itemprop="url" href="  ">x</a></div>"#,
        )?;
        let [item] = <[Entity; 1]>::try_from(items)
            .map_err(|items| crate::Error::other(format!("one item: {items:?}")))?;
        assert_eq!(item.id, None, "a blank itemid is no id");
        assert_eq!(texts(&item, "image"), [""], "a blank src is not the page");
        assert_eq!(texts(&item, "url"), [""], "a blank href is not the page");
        Ok(())
    }

    /// The text values of one property.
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

    /// The first nested item under one property.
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

    /// The product fixture's one top-level item.
    fn product() -> crate::Result<(Entity, Vec<Skipped>)> {
        let (items, skipped) = items(PRODUCT)?;
        match <[Entity; 1]>::try_from(items) {
            Ok([product]) => Ok((product, skipped)),
            Err(items) => Err(crate::Error::other(format!(
                "exactly one top-level item expected; the brand panel has itemprop \
                 and must not be one: {items:#?}"
            ))),
        }
    }

    /// Proves each element type's value comes from the attribute the
    /// specification names for it, with URLs resolved against `<base href>`.
    ///
    /// Taking the text everywhere records an image's value as nothing, a
    /// price as "£89" instead of "89.00", and a sale end as "31 December"
    /// with no year.
    #[test]
    fn values_come_from_the_attribute_each_element_type_names() -> crate::Result<()> {
        let (product, skipped) = product()?;
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        assert_eq!(
            texts(&product, "image"),
            vec![
                "https://shop.example.com/images/trailhead-40-front.jpg",
                "https://shop.example.com/images/trailhead-40-side.jpg",
            ],
            "an img's value is its src, resolved against <base href>, and repeats are kept"
        );
        assert_eq!(
            product.id.as_deref(),
            Some("https://shop.example.com/products/trailhead-40#product"),
            "itemid is resolved like any URL"
        );
        assert_eq!(
            texts(&product, "gtin13"),
            vec!["5012345678900"],
            "a meta's value is its content"
        );
        assert_eq!(
            texts(&product, "description"),
            vec!["A 40 litre pack with a ventilated back panel and a rain cover."],
            "text values are trimmed of the layout's whitespace"
        );
        assert_eq!(
            (texts(&product, "sku"), texts(&product, "mpn")),
            (vec!["TH-40-GRN"], vec!["TH-40-GRN"]),
            "an itemprop naming two properties gives the value to both"
        );

        let offer = nested(&product, "offers")
            .ok_or_else(|| crate::Error::other("the offer must be nested under offers"))?;
        let values: Vec<(&str, Vec<&str>)> = [
            "price",
            "priceCurrency",
            "availability",
            "url",
            "priceValidUntil",
            "inventoryLevel",
        ]
        .into_iter()
        .map(|name| (name, texts(offer, name)))
        .collect();
        assert_eq!(
            values,
            vec![
                ("price", vec!["89.00"]),
                ("priceCurrency", vec!["GBP"]),
                ("availability", vec!["https://schema.org/InStock"]),
                (
                    "url",
                    vec!["https://shop.example.com/products/trailhead-40?colour=green"]
                ),
                ("priceValidUntil", vec!["2026-12-31"]),
                ("inventoryLevel", vec!["12"]),
            ],
            "data and meter give value, link and a give href, time gives datetime"
        );

        let review = nested(&product, "review")
            .ok_or_else(|| crate::Error::other("the review must be nested under review"))?;
        assert_eq!(
            texts(review, "datePublished"),
            vec!["2026-08-02"],
            "a time with no datetime attribute falls back to its text"
        );
        Ok(())
    }

    /// Proves a nested item keeps its own properties: the offer's price is
    /// on the offer and not on the product, and the reviewer's name is on
    /// the reviewer.
    ///
    /// This is what selecting `[itemprop]` under the product gets wrong,
    /// and a product that appears to have a `name` of "Priya" and a `price`
    /// is a real consequence of it.
    #[test]
    fn a_nested_item_keeps_its_properties_to_itself() -> crate::Result<()> {
        let (product, _) = product()?;
        for leaked in ["price", "priceCurrency", "ratingValue", "reviewBody"] {
            assert!(
                !product.properties.contains_key(leaked),
                "{leaked} belongs to a nested item and must not appear on the product"
            );
        }
        assert_eq!(
            texts(&product, "name"),
            vec!["Trailhead 40L Hiking Backpack"],
            "the product's name must not gain the reviewer's or the brand's"
        );
        let reviewer = nested(&product, "review").and_then(|review| nested(review, "author"));
        assert_eq!(
            reviewer.map(|person| (person.types.clone(), texts(person, "name"))),
            Some((vec!["https://schema.org/Person".to_owned()], vec!["Priya"])),
            "an item two levels down keeps its type and its own properties"
        );
        Ok(())
    }

    /// Proves `itemref` brings in a property from elsewhere on the page.
    ///
    /// The fixture's brand panel sits in the site header, outside the
    /// product's markup, which is the reason `itemref` exists. Only walking
    /// the item's own subtree loses the brand entirely.
    #[test]
    fn itemref_brings_in_properties_from_elsewhere_on_the_page() -> crate::Result<()> {
        let (product, _) = product()?;
        let brand = nested(&product, "brand");
        assert_eq!(
            brand.map(|brand| (brand.types.clone(), texts(brand, "name"))),
            Some((
                vec!["https://schema.org/Brand".to_owned()],
                vec!["Northfield"]
            )),
            "the header's brand panel must be the product's brand"
        );
        Ok(())
    }

    /// Proves nothing inside a `<template>` is read: not an item, not a
    /// property, not an element `itemref` names by id, and not the text of a
    /// property's value.
    ///
    /// A browser keeps a template's contents out of the document, and a page
    /// keeps markup there for its scripts to copy in. The row template's
    /// offer was reported as an item of the page, its `id="brand"` was the
    /// brand the product's `itemref` found, ahead of the real one below it,
    /// and the product's name read `PackRow`.
    #[test]
    fn markup_inside_a_template_is_not_read() -> crate::Result<()> {
        let page = r#"
            <div itemscope itemtype="https://schema.org/Product" itemref="brand">
              <span itemprop="name">Pack<template><b>Row</b></template></span>
              <template><span itemprop="sku">ROW-1</span></template>
            </div>
            <template id="row">
              <div itemscope itemtype="https://schema.org/Offer"><span itemprop="price">1</span></div>
              <div id="brand" itemprop="brand">Templated</div>
            </template>
            <div id="brand" itemprop="brand">Northfield</div>"#;
        let (items, skipped) = items(page)?;
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
        let [product] = items.as_slice() else {
            return Err(crate::Error::other(format!(
                "one top-level item, the product, and not the template's offer: {items:#?}"
            )));
        };
        assert_eq!(
            (
                product.types.as_slice(),
                texts(product, "name"),
                texts(product, "sku"),
                texts(product, "brand"),
            ),
            (
                ["https://schema.org/Product".to_owned()].as_slice(),
                vec!["Pack"],
                vec![],
                vec!["Northfield"]
            ),
            "the product's type, name, sku and brand, read from the document only"
        );
        Ok(())
    }

    /// Proves an item that becomes a property of itself through `itemref`
    /// is cut off and recorded, rather than expanded again and again.
    ///
    /// Two people who each `itemref` the other is an easy mistake to make in
    /// a template. Followed naively, it nests Ann inside Bob inside Ann
    /// until something stops it.
    #[test]
    fn a_reference_cycle_is_cut_rather_than_followed() -> crate::Result<()> {
        let page = r#"
            <div itemscope itemtype="https://schema.org/Person" itemref="ann"></div>
            <div id="ann" itemprop="knows" itemscope itemtype="https://schema.org/Person" itemref="bob">
              <span itemprop="name">Ann</span>
            </div>
            <div id="bob" itemprop="knows" itemscope itemtype="https://schema.org/Person" itemref="ann">
              <span itemprop="name">Bob</span>
            </div>"#;
        let (items, skipped) = items(page)?;
        let ann = items.first().and_then(|root| nested(root, "knows"));
        let bob = ann.and_then(|ann| nested(ann, "knows"));
        assert_eq!(
            (
                ann.map(|ann| texts(ann, "name")),
                bob.map(|bob| texts(bob, "name"))
            ),
            (Some(vec!["Ann"]), Some(vec!["Bob"])),
            "Ann knows Bob, read once each"
        );
        assert!(
            bob.is_some_and(|bob| nested(bob, "knows").is_none()),
            "Bob's reference back to Ann must be cut, not expanded: {items:#?}"
        );
        assert_eq!(
            skipped
                .iter()
                .map(|skip| (skip.reason, skip.count))
                .collect::<Vec<_>>(),
            vec![(SkipReason::Cycle, 1)],
            "the cut must be recorded as a cycle"
        );
        Ok(())
    }

    /// Proves items nested past the depth limit are skipped and recorded,
    /// and the shallower ones kept.
    #[test]
    fn nesting_past_the_limit_is_skipped() -> crate::Result<()> {
        let levels = MAX_ENTITY_DEPTH + 4;
        let page = format!(
            "<div itemscope>{}{}</div>",
            r#"<div itemprop="part" itemscope><span itemprop="name">x</span>"#.repeat(levels),
            "</div>".repeat(levels)
        );
        let (items, skipped) = items(&page)?;
        let mut depth = 0;
        let mut at = items.first();
        while let Some(item) = at {
            depth += 1;
            at = nested(item, "part");
        }
        assert_eq!(
            depth, MAX_ENTITY_DEPTH,
            "exactly the allowed depth must be kept"
        );
        assert_eq!(
            skipped.first().map(|skip| skip.reason),
            Some(SkipReason::TooDeep),
            "the cut must be recorded as too_deep: {skipped:?}"
        );
        Ok(())
    }

    /// Proves many items reading one large shared block cost a bounded
    /// number of element visits.
    ///
    /// Two thousand items each naming the same thousand-element block with
    /// `itemref` is a few kilobytes of markup and two million visits. Each
    /// visit is cheap; what matters is that the count stops somewhere that
    /// does not depend on how many references a page cares to write.
    #[test]
    fn a_shared_block_read_by_many_items_costs_a_bounded_amount() -> crate::Result<()> {
        let page = format!(
            r#"<div id="shared">{}</div>{}"#,
            "<span>filler</span>".repeat(1_000),
            r#"<div itemscope itemref="shared"></div>"#.repeat(2_000)
        );
        let (_, skipped) = items(&page)?;
        assert!(
            skipped
                .iter()
                .any(|skip| skip.reason == SkipReason::TooLarge),
            "the visits must run out and be recorded as too_large: {skipped:?}"
        );
        Ok(())
    }
}
