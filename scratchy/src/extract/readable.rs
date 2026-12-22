//! A page's main text: Mozilla's Readability (`dom_smoothie`) over the tree
//! the page was parsed into, copied rather than parsed again.
//!
//! # Why the tree is copied
//!
//! Readability works on a DOM of its own, `dom_query`'s, and was given the
//! page as text, which it parsed again: a second parse of every article
//! page, and a third, of the article it kept, serialised to HTML, to read the
//! paragraphs out of with `scraper`. `dom_smoothie` also takes a
//! `dom_query::Document` built elsewhere, and `dom_query`'s document is a
//! tree builder's sink (html5ever's `TreeSink`), so [`copy`] builds one from
//! the page's tree through the calls html5ever makes while parsing, without
//! the tokenizer or the tree builder. Both parsers are html5ever with
//! scripting off, so the copy is the tree `dom_query` would have built of the
//! same text, which `copy_is_the_tree_a_parse_builds` holds it to. (One
//! place the two sinks differ is no copy's doing: `scraper`'s sink does not
//! mark a `MathML` `<annotation-xml encoding="text/html">` as an integration
//! point, so the page's own parse puts the HTML written inside one after
//! it, where `dom_query`'s puts it inside. The copy is the page's tree,
//! which every other reader of the page reads.) The
//! paragraphs are then read from Readability's own document, where it left
//! the article.
//!
//! An attribute's place among its element's attributes is not kept:
//! `scraper` keeps them sorted by name. Nothing Readability does depends on
//! it.

use dom_query::{Document, Matcher};
use html5ever::tendril::StrTendril;
use html5ever::tree_builder::{Attribute, NodeOrText, TreeSink, create_element};
use scraper::{Html, Node};

use super::page::floor_char_boundary;

/// The most elements Readability reads of one page: past it, it gives up,
/// so a page built to be slow to score costs a bounded amount.
const MAIN_TEXT_ELEMENTS: usize = 20_000;

/// The most paragraphs a page's main text keeps.
const MAIN_TEXT_PARAGRAPHS: usize = 500;

/// The most bytes one paragraph of the main text keeps.
const MAIN_TEXT_PARAGRAPH_BYTES: usize = 64 * 1024;

/// The paragraph blocks the main text is read from.
const BLOCKS: &str = "p, li, blockquote, pre";

/// The block Readability leaves the article in.
const ARTICLE: &str = "#readability-page-1";

/// `Page::main_text` of the page `doc` at `url`: the innermost paragraph
/// blocks of the article Readability keeps, each its text (what a
/// `<template>` holds left out, as `dom_query` keeps it out of the tree) cut
/// to [`MAIN_TEXT_PARAGRAPH_BYTES`], its words joined by single spaces.
pub(super) fn main_text_of(doc: &Html, url: &str) -> Option<Vec<String>> {
    let config = dom_smoothie::Config {
        max_elements_to_parse: MAIN_TEXT_ELEMENTS,
        // The page's JSON-LD is read by extraction itself.
        disable_json_ld: true,
        ..dom_smoothie::Config::default()
    };
    let mut readability =
        dom_smoothie::Readability::with_document(copy(doc), Some(url), Some(config)).ok()?;
    readability.parse().ok()?;
    // Compiled per page, a few microseconds beside Readability's scoring.
    let (blocks, article) = (Matcher::new(BLOCKS).ok()?, Matcher::new(ARTICLE).ok()?);
    let root = readability.doc.select_single_matcher(&article);
    let paragraphs: Vec<String> = root
        .select_matcher(&blocks)
        .nodes()
        .iter()
        // A list item or quote holding paragraphs is read through them.
        .filter(|block| !block.descendants_it().any(|inner| inner.is_match(&blocks)))
        .map(|block| {
            let text = block.text();
            let cut = &text[..floor_char_boundary(&text, MAIN_TEXT_PARAGRAPH_BYTES)];
            cut.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .filter(|text| !text.is_empty())
        .take(MAIN_TEXT_PARAGRAPHS)
        .collect();
    (!paragraphs.is_empty()).then_some(paragraphs)
}

/// `doc` as a `dom_query` document: the document's tree, and each
/// template's contents as its template's, made by the sink calls a parse
/// makes. A tree the parser detached (the `<body>` a `<frameset>`
/// replaced) is not copied: `dom_query` keeps it out of reach of the root
/// too, where Readability never walks.
pub(crate) fn copy(doc: &Html) -> Document {
    let copy = Document::default();
    copy.set_quirks_mode(doc.quirks_mode);
    // Every node's children are appended before any child's own, so each
    // parent's children keep their order; the stack only orders the
    // subtrees.
    let mut pending = vec![(doc.tree.root(), copy.get_document())];
    while let Some((from, into)) = pending.pop() {
        for child in from.children() {
            match child.value() {
                Node::Element(element) => {
                    let attrs = element
                        .attrs
                        .iter()
                        .map(|(name, value)| Attribute {
                            name: name.clone(),
                            value: StrTendril::from_slice(value),
                        })
                        .collect();
                    // html5ever's own helper, which sets the flags (a
                    // template's contents, a MathML integration point) as a
                    // parse does.
                    let made = create_element(&copy, element.name.clone(), attrs);
                    copy.append(&into, NodeOrText::AppendNode(made));
                    pending.push((child, made));
                }
                // The contents of the template `from` is: `scraper` holds
                // them below a fragment, `dom_query` beside the element.
                Node::Fragment => pending.push((child, copy.get_template_contents(&into))),
                Node::Text(text) => {
                    copy.append(&into, NodeOrText::AppendText(StrTendril::from_slice(text)));
                }
                Node::Comment(comment) => {
                    let made = copy.create_comment(StrTendril::from_slice(comment));
                    copy.append(&into, NodeOrText::AppendNode(made));
                }
                Node::ProcessingInstruction(instruction) => {
                    let made = copy.create_pi(
                        StrTendril::from_slice(&instruction.target),
                        StrTendril::from_slice(&instruction.data),
                    );
                    copy.append(&into, NodeOrText::AppendNode(made));
                }
                Node::Doctype(doctype) => copy.append_doctype_to_document(
                    StrTendril::from_slice(&doctype.name),
                    StrTendril::from_slice(&doctype.public_id),
                    StrTendril::from_slice(&doctype.system_id),
                ),
                Node::Document => {}
            }
        }
    }
    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fmt::Write as _;

    use dom_query::{NodeData, NodeRef};

    /// `node`'s tree written out, one line a node, indented by depth, each
    /// element's attributes sorted by name and a template's contents below
    /// it: what two documents must agree on to be the same tree.
    fn dump(node: &NodeRef<'_>, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        if node.is_element() {
            let name = node
                .qual_name_ref()
                .map(|name| format!("{{{}}}{}", &*name.ns, &*name.local));
            let mut attrs: Vec<String> = node
                .attrs()
                .iter()
                .map(|attr| format!("{}={:?}", &*attr.name.local, &*attr.value))
                .collect();
            attrs.sort();
            let _ = writeln!(
                out,
                "{pad}<{}> {}",
                name.unwrap_or_default(),
                attrs.join(" ")
            );
            let contents = node
                .query(|tree_node| tree_node.as_element().and_then(|e| e.template_contents))
                .flatten();
            if let Some(contents) = contents {
                let _ = writeln!(out, "{pad}  #contents");
                for child in NodeRef::new(contents, node.tree).children_it(false) {
                    dump(&child, depth + 2, out);
                }
            }
        } else if node.is_text() {
            let _ = writeln!(out, "{pad}{:?}", &*node.text());
        } else if node.is_comment() {
            let comment = node.query(|tree_node| match &tree_node.data {
                NodeData::Comment { contents } => contents.to_string(),
                _ => String::new(),
            });
            let _ = writeln!(out, "{pad}<!--{:?}-->", comment.unwrap_or_default());
        } else if node.is_doctype() {
            let _ = writeln!(out, "{pad}<!doctype>");
        }
        if !node.is_text() {
            for child in node.children_it(false) {
                dump(&child, depth + 1, out);
            }
        }
    }

    fn dumped(doc: &Document) -> String {
        let mut out = String::new();
        dump(&doc.root(), 0, &mut out);
        out
    }

    /// Proves the copy of a page's tree is the tree `dom_query` builds by
    /// parsing the same text: templates, foreign content, tables, a
    /// `<noscript>` (elements, scripting off), comments, a doctype and a
    /// quirks-mode page, and a `<frameset>` that detaches the body.
    #[test]
    fn copy_is_the_tree_a_parse_builds() {
        let pages = [
            "<!DOCTYPE html><html lang=en><head><title>T</title>\
             <meta http-equiv=refresh content='5; url=/x'></head>\
             <body><p class=a id=b>one <b>two</b></p><!-- c --></body></html>",
            "<p>no doctype, quirks <table><tr><td>cell<p>in table</table>",
            "<template><p>held <a href=/t>apart</a></p></template><p>shown</p>",
            "<noscript><a href=/n>for no script</a></noscript><div>after</div>",
            "<svg viewBox='0 0 1 1'><title>Icon</title><foreignObject><p>x</p>\
             </foreignObject></svg><math><mi>x</mi><mtext><b>in math</b></mtext></math>",
            "<b><i>misnested</b> text</i><ul><li>one<li>two</ul>",
            "<p>before</p><frameset><frame src=a></frameset>",
            "<pre>\n\nleading newlines</pre><textarea>a <b> c</textarea>",
        ];
        for page in pages {
            let ours = copy(&crate::markup::parse_html(page));
            let theirs = Document::from(page);
            assert_eq!(dumped(&ours), dumped(&theirs), "{page}");
            assert_eq!(ours.quirks_mode.get(), theirs.quirks_mode.get(), "{page}");
        }
    }

    /// Proves the main text is read from Readability's own document: the
    /// article's innermost paragraphs, a template's text left out, a long
    /// paragraph cut to its byte limit at a character's boundary.
    #[test]
    fn the_main_text_is_the_articles_innermost_paragraphs() {
        let story = "The river rose overnight, flooding the lower town and closing \
                     both bridges while volunteers handed out blankets.";
        let long = "\u{e9}".repeat(MAIN_TEXT_PARAGRAPH_BYTES);
        let page = format!(
            "<html><body><nav><a href=/>Home</a></nav><div class=story>\
             <p>{story}</p><blockquote><p>{story} Quoted.</p></blockquote>\
             <template><p>Hidden</p></template><p>{story}   Last.</p><p>{long}</p>\
             </div></body></html>"
        );
        let text = main_text_of(&crate::markup::parse_html(&page), "https://news.example/a")
            .unwrap_or_default();
        assert_eq!(text.first().map(String::as_str), Some(story), "{text:?}");
        assert!(
            text.iter().any(|p| p == &format!("{story} Quoted.")),
            "{text:?}"
        );
        assert!(
            text.iter().any(|p| p == &format!("{story} Last.")),
            "{text:?}"
        );
        assert!(!text.iter().any(|p| p.contains("Hidden")), "{text:?}");
        let cut = text.last().map_or(0, String::len);
        assert_eq!(cut, MAIN_TEXT_PARAGRAPH_BYTES, "{cut}");
    }
}
