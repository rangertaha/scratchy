//! Prefixed `<meta>` tags: Open Graph, Twitter Cards, Dublin Core and their
//! relatives.
//!
//! # Why one extractor serves three vendors
//!
//! All three are the same construction: a `<meta>` element whose name starts
//! with a prefix naming a vocabulary, and whose `content` is the value. The
//! only differences are the prefix and which attribute holds the name, so the
//! extractor takes the prefixes as data ([`PREFIXES`]) rather than having one
//! copy of the loop per vendor.
//!
//! # The attribute mix-up
//!
//! Open Graph is formally `RDFa` and puts its names in `property`; Twitter's
//! documentation uses `name`. Templates copy one from the other, so
//! `<meta property="twitter:title">` and `<meta name="og:title">` are both
//! everyday markup, and reading only the "right" attribute for each
//! vocabulary silently loses them. Both attributes are read for every
//! prefix. An element carrying the same name in both, which templates also
//! do to satisfy both readers at once, yields one entry rather than two.
//!
//! # Repeated and structured properties
//!
//! `og:image` may appear several times, once per image, so a repeat is a new
//! entry rather than an overwrite of the first.
//!
//! Open Graph's structured properties such as `og:image:width` describe the
//! value before them. They are attached to the most recent `og:image` as its
//! `structured` fields instead of being listed on their own. Listed on their
//! own, a page with two images of different sizes produces two widths and no
//! way to tell which image either belongs to. A structured property with
//! nothing before it to attach to is kept as an entry of its own, never
//! dropped.
//!
//! # Why every structured field is a list
//!
//! A field holds every value written for it, in page order, even when there
//! is only one: `{"width": ["1200"]}`, never `{"width": "1200"}`.
//!
//! Some structured properties repeat by definition. `og:locale:alternate`
//! lists the other locales a page is available in, and Open Graph's own
//! documentation writes one tag per locale. With one string per field, the
//! first alternate attached to `og:locale` and every later one, finding the
//! field taken, became an entry of its own: a page offering three alternates
//! reported one inside `og:locale` and two beside it, and a consumer reading
//! either shape lost the others.
//!
//! Two shapes hold every value in one place: a list only when a field
//! repeats, or a list always. The first gives one key a different JSON type
//! from page to page, which is the two-shapes problem again, moved inside the
//! map. A list always is one shape, and it is the rule the item already
//! follows for microdata and `RDFa`, whose properties are lists because any
//! property may repeat.
//!
//! Lists do not change which value a field belongs to. The search for a
//! parent starts from the latest entry, so `og:image:width` after a second
//! `og:image` still describes the second image, and a repeat appends to the
//! latest value's list only. A width written twice for one image is
//! therefore `["20", "30"]` on that image, in order, for the consumer to
//! judge; it used to become an entry of its own, cut off from the image.

use std::collections::BTreeMap;

use scraper::{ElementRef, Html};

use super::{Budget, MAX_META_TAGS, MetaTag, OrRecord as _, Skipped};
use crate::selector::css;

/// The prefixes recognised, and the vocabulary each one belongs to.
///
/// `article:`, `book:`, `profile:`, `music:` and `video:` are Open Graph's
/// own namespaces for its object types, so they are labelled `opengraph`
/// rather than given names of their own. Dublin Core is written with a dot
/// in HTML (`DC.creator`) and a colon in `RDFa` (`dc:creator`), and both are
/// in use. Matching ignores case.
pub(super) const PREFIXES: &[(&str, &str)] = &[
    ("og:", "opengraph"),
    ("article:", "opengraph"),
    ("book:", "opengraph"),
    ("profile:", "opengraph"),
    ("music:", "opengraph"),
    ("video:", "opengraph"),
    ("fb:", "facebook"),
    ("twitter:", "twitter"),
    ("dc.", "dublin_core"),
    ("dc:", "dublin_core"),
    ("dcterms.", "dublin_core"),
    ("dcterms:", "dublin_core"),
];

/// Reads every `<meta>` tag whose `property` or `name` starts with one of
/// `prefixes`, in page order.
pub(super) fn extract(
    doc: &Html,
    prefixes: &[(&str, &str)],
    budget: &mut Budget,
    skipped: &mut Vec<Skipped>,
) -> Vec<MetaTag> {
    // `"meta"` always parses; the `else` is only there because `css` returns
    // a `Result` and a literal does not change that.
    let Ok(metas) = css("meta") else {
        return Vec::new();
    };
    let mut tags: Vec<MetaTag> = Vec::new();
    // A tag inside a `<template>` is not part of the page; see
    // `markup::page_nodes`.
    let elements = crate::markup::page_nodes(doc)
        .filter_map(ElementRef::wrap)
        .filter(|element| metas.matches(element));
    for element in elements {
        let attributes = element.value();
        // A tag with no content says nothing, and an empty `og:image` is not
        // an image.
        let Some(content) = attributes
            .attr("content")
            .map(str::trim)
            .filter(|content| !content.is_empty())
        else {
            continue;
        };
        for key in keys(attributes.attr("property"), attributes.attr("name")) {
            // `find` over the table returns the first matching prefix, and
            // `map` keeps only its vocabulary label.
            let Some(vocabulary) = prefixes
                .iter()
                .find(|(prefix, _)| has_prefix(key, prefix))
                .map(|(_, vocabulary)| *vocabulary)
            else {
                continue;
            };
            if !budget.take_entry().or_record(skipped, || {
                format!("{key} and every tag after it: a page may carry {MAX_META_TAGS}")
            }) {
                continue;
            }
            if !budget
                .take_bytes(key.len() + content.len())
                .or_record(skipped, || {
                    format!(
                        "{key}: {} bytes of content, more than the page had left",
                        content.len()
                    )
                })
            {
                continue;
            }
            if attach_to_parent(&mut tags, key, content) {
                continue;
            }
            tags.push(MetaTag {
                vocabulary: vocabulary.to_owned(),
                property: key.to_owned(),
                content: content.to_owned(),
                structured: BTreeMap::new(),
            });
        }
    }
    tags
}

/// The distinct names an element gives itself across `property` and `name`.
///
/// `property` is an `RDFa` attribute and may list several names separated by
/// spaces. `name` may not, but splitting it too costs nothing, since a name
/// with a space in it could never match a prefix.
fn keys<'a>(property: Option<&'a str>, name: Option<&'a str>) -> Vec<&'a str> {
    let mut keys: Vec<&str> = Vec::new();
    // `into_iter().flatten()` turns the two `Option`s into the attributes
    // that are present, skipping the `None`s.
    for attribute in [property, name].into_iter().flatten() {
        for key in super::unique_tokens(attribute) {
            if !keys.iter().any(|seen| seen.eq_ignore_ascii_case(key)) {
                keys.push(key);
            }
        }
    }
    keys
}

/// Whether `key` starts with `prefix`, ignoring ASCII case, and has
/// something after it.
fn has_prefix(key: &str, prefix: &str) -> bool {
    // `get` returns `None` rather than panicking when `prefix.len()` does not
    // fall on a character boundary, which a non-ASCII key could arrange.
    key.len() > prefix.len()
        && key
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// Attaches a structured property such as `og:image:width` to the most
/// recent value it describes, and says whether it did.
///
/// A field that value already has gets this one appended rather than
/// refused; the module documentation says why every field is a list.
///
/// Only colon-separated names with at least three parts qualify: the parent
/// of `og:image:width` is `og:image`, while `og:title` has no parent and
/// `DC.date.issued` is a Dublin Core refinement, a property of its own.
fn attach_to_parent(tags: &mut [MetaTag], key: &str, content: &str) -> bool {
    let Some((parent, field)) = key.rsplit_once(':') else {
        return false;
    };
    if field.is_empty() || !parent.contains(':') {
        return false;
    }
    let field = field.to_ascii_lowercase();
    // `rev()` searches from the end, so the value found is the latest one,
    // which is the one a structured property written after it describes.
    let Some(tag) = tags
        .iter_mut()
        .rev()
        .find(|tag| tag.property.eq_ignore_ascii_case(parent))
    else {
        return false;
    };
    // `entry(..).or_default()` finds the field's list, creating an empty one
    // the first time, so the first value and every repeat take one path.
    tag.structured
        .entry(field)
        .or_default()
        .push(content.to_owned());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{SkipReason, Syntax};

    /// The news article fixture: Open Graph, Twitter and Dublin Core tags as a
    /// publishing template writes them, attribute mix-ups included.
    const NEWS_ARTICLE: &str = include_str!("testdata/news-article.html");

    /// Runs the extractor with the real prefix table and limits.
    fn extract_tags(html: &str) -> (Vec<MetaTag>, Vec<Skipped>) {
        let mut skipped = Vec::new();
        let tags = extract(
            &crate::markup::parse_html(html),
            PREFIXES,
            &mut Budget::new(Syntax::Meta, MAX_META_TAGS, 0),
            &mut skipped,
        );
        (tags, skipped)
    }

    /// Finds the entries for one property, in page order.
    fn named<'a>(tags: &'a [MetaTag], property: &str) -> Vec<&'a MetaTag> {
        tags.iter().filter(|tag| tag.property == property).collect()
    }

    /// Every value of one structured field on a tag, empty when it has none.
    fn field<'a>(tag: &'a MetaTag, name: &str) -> Vec<&'a str> {
        tag.structured
            .get(name)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect()
    }

    /// Proves a tag inside a `<template>` is not read, and does not attach
    /// itself to a tag outside the template either.
    ///
    /// A browser keeps a template's contents out of the document, so a card
    /// template's `og:title` is not the page's title, and its
    /// `og:image:width` does not describe the page's image. Both were read
    /// as the page's.
    #[test]
    fn a_tag_inside_a_template_is_not_read() {
        let (tags, skipped) = extract_tags(
            r#"<html><head>
            <meta property="og:title" content="Real">
            <meta property="og:image" content="/real.png">
            <template>
              <meta property="og:image:width" content="10">
              <meta property="og:title" content="Card">
            </template>
            <meta property="og:image:height" content="600">
            </head></html>"#,
        );
        let read: Vec<(&str, &str, Vec<&str>, Vec<&str>)> = tags
            .iter()
            .map(|tag| {
                (
                    tag.property.as_str(),
                    tag.content.as_str(),
                    field(tag, "width"),
                    field(tag, "height"),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("og:title", "Real", vec![], vec![]),
                ("og:image", "/real.png", vec![], vec!["600"]),
            ],
            "only the tags outside the template are the page's"
        );
        assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
    }

    /// Proves both attributes are read for every vocabulary: Twitter's
    /// `name`, Open Graph's `property`, and each used for the other's tags.
    ///
    /// Reading only the attribute each vocabulary's documentation names
    /// loses `<meta property="twitter:title">`, which the fixture carries
    /// because real templates do.
    #[test]
    fn names_are_read_from_either_attribute() {
        let (tags, _) = extract_tags(NEWS_ARTICLE);
        assert_eq!(
            named(&tags, "twitter:card")
                .first()
                .map(|tag| tag.content.as_str()),
            Some("summary_large_image"),
            "a Twitter tag in `name` must be read"
        );
        assert_eq!(
            named(&tags, "twitter:title")
                .first()
                .map(|tag| (tag.vocabulary.as_str(), tag.content.as_str())),
            Some(("twitter", "Rivers are running dry")),
            "a Twitter tag written in `property` must be read and labelled twitter"
        );

        let (both, _) =
            extract_tags(r#"<meta property="og:title" name="og:title" content="Once">"#);
        assert_eq!(
            both.len(),
            1,
            "one element naming itself twice must be one entry: {both:?}"
        );
    }

    /// Proves a repeated property is kept as several entries and that
    /// structured properties attach to the value written just before them.
    ///
    /// The fixture has two images of different sizes. Overwriting would
    /// lose the first image, and listing the widths separately would leave
    /// no way to say which image is 1200 wide and which 600.
    #[test]
    fn repeats_are_kept_and_structured_properties_attach_to_their_value() {
        let (tags, _) = extract_tags(NEWS_ARTICLE);
        let images = named(&tags, "og:image");
        let described: Vec<(&str, Vec<&str>, Vec<&str>)> = images
            .iter()
            .map(|tag| (tag.content.as_str(), field(tag, "width"), field(tag, "alt")))
            .collect();
        assert_eq!(
            described,
            vec![
                (
                    "https://cdn.news.example.com/images/rivers-1200.jpg",
                    vec!["1200"],
                    vec!["A dry riverbed under a stone bridge"],
                ),
                (
                    "https://cdn.news.example.com/images/rivers-square.jpg",
                    vec!["600"],
                    Vec::new(),
                ),
            ],
            "each og:image must be its own entry, carrying the width written after it"
        );
        assert!(
            named(&tags, "og:image:width").is_empty(),
            "a structured property with a value to attach to must not also be listed"
        );
        assert_eq!(
            named(&tags, "article:tag").len(),
            2,
            "repeated article:tag values must both be kept"
        );
        assert_eq!(
            named(&tags, "twitter:image")
                .first()
                .map(|tag| field(tag, "alt")),
            Some(vec!["A dry riverbed under a stone bridge"]),
            "the rule is not Open Graph's alone: twitter:image:alt describes twitter:image"
        );

        let (orphans, _) = extract_tags(
            r#"<meta property="og:image:width" content="10">
               <meta property="og:image" content="a.jpg">
               <meta property="og:image:width" content="20">
               <meta property="og:image:width" content="30">"#,
        );
        let kept: Vec<(&str, &str, Vec<&str>)> = orphans
            .iter()
            .map(|tag| {
                (
                    tag.property.as_str(),
                    tag.content.as_str(),
                    field(tag, "width"),
                )
            })
            .collect();
        assert_eq!(
            kept,
            vec![
                ("og:image:width", "10", Vec::new()),
                ("og:image", "a.jpg", vec!["20", "30"]),
            ],
            "a structured property with no value before it must be kept on its own, and \
             a second one for the same value appended to it, neither dropped nor overwriting"
        );
    }

    /// Proves every value of a repeated structured property lands in one list
    /// on the value it describes, and that a list never pulls a field onto an
    /// earlier value than the latest.
    ///
    /// `og:locale:alternate` repeats by definition. With one string per field
    /// the first alternate attached to `og:locale` and the rest became entries
    /// of their own, so either shape a consumer read was missing locales. The
    /// images check the other half: `og:image:width` after a second `og:image`
    /// must still describe the second.
    #[test]
    fn a_repeated_structured_property_is_one_list_on_its_value() {
        let (tags, _) = extract_tags(
            r#"<meta property="og:locale" content="en_GB">
               <meta property="og:locale:alternate" content="fr_FR">
               <meta property="og:locale:alternate" content="es_ES">
               <meta property="og:locale:alternate" content="de_DE">
               <meta property="og:image" content="first.jpg">
               <meta property="og:image:width" content="1200">
               <meta property="og:image" content="second.jpg">
               <meta property="og:image:width" content="600">"#,
        );
        let entries: Vec<(&str, &str)> = tags
            .iter()
            .map(|tag| (tag.property.as_str(), tag.content.as_str()))
            .collect();
        assert_eq!(
            entries,
            vec![
                ("og:locale", "en_GB"),
                ("og:image", "first.jpg"),
                ("og:image", "second.jpg"),
            ],
            "no og:locale:alternate may be split off into an entry of its own"
        );
        assert_eq!(
            named(&tags, "og:locale")
                .first()
                .map(|tag| field(tag, "alternate")),
            Some(vec!["fr_FR", "es_ES", "de_DE"]),
            "all three alternates must be one list on og:locale, in page order"
        );
        assert_eq!(
            named(&tags, "og:image")
                .iter()
                .map(|tag| field(tag, "width"))
                .collect::<Vec<_>>(),
            vec![vec!["1200"], vec!["600"]],
            "each width must describe the og:image written just before it"
        );
    }

    /// Proves prefixes match without regard to case and are labelled with
    /// their vocabulary, and that an unprefixed tag is not picked up.
    ///
    /// Dublin Core is written `DC.`, `dc.` and `dcterms.` by different
    /// templates. A case-sensitive match would read one catalogue's tags and
    /// silently skip the next one's.
    #[test]
    fn prefixes_match_in_any_case_and_name_their_vocabulary() {
        let (tags, _) = extract_tags(NEWS_ARTICLE);
        let dublin: Vec<(&str, &str)> = tags
            .iter()
            .filter(|tag| tag.vocabulary == "dublin_core")
            .map(|tag| (tag.property.as_str(), tag.content.as_str()))
            .collect();
        assert_eq!(
            dublin,
            vec![
                ("DC.creator", "Amina Okafor"),
                ("dcterms.modified", "2026-09-10")
            ],
            "Dublin Core in upper and lower case must both be read, spelled as written"
        );
        assert_eq!(
            named(&tags, "fb:app_id")
                .first()
                .map(|tag| tag.vocabulary.as_str()),
            Some("facebook"),
            "fb: must be labelled facebook"
        );
        assert!(
            !tags
                .iter()
                .any(|tag| tag.property == "description" || tag.property == "viewport"),
            "a tag with no recognised prefix must not be read: {tags:?}"
        );
    }

    /// Proves a page of endless tags keeps the first thousand and records
    /// the rest as one counted skip, and that an oversized value is refused
    /// without starving the tags after it.
    #[test]
    fn a_page_of_endless_tags_costs_a_bounded_amount() {
        let many = r#"<meta property="og:image" content="x.jpg">"#.repeat(MAX_META_TAGS + 5);
        let (tags, skipped) = extract_tags(&many);
        assert_eq!(tags.len(), MAX_META_TAGS, "only the allowance is kept");
        assert_eq!(
            skipped
                .iter()
                .map(|skip| (skip.reason, skip.count))
                .collect::<Vec<_>>(),
            vec![(SkipReason::TooMany, 5)],
            "the rest must be one counted entry, not one entry each"
        );

        let huge = format!(
            r#"<meta property="og:description" content="{}"><meta property="og:title" content="Small">"#,
            "x".repeat(super::super::MAX_BYTES + 1)
        );
        let (tags, skipped) = extract_tags(&huge);
        assert_eq!(
            tags.iter()
                .map(|tag| tag.property.as_str())
                .collect::<Vec<_>>(),
            vec!["og:title"],
            "the oversized value is refused and the small one after it still fits"
        );
        assert_eq!(
            skipped.first().map(|skip| skip.reason),
            Some(SkipReason::TooLarge),
            "the refusal must be recorded as too_large: {skipped:?}"
        );
    }
}
