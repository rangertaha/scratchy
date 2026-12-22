//! Every reader of a page reads the same page: what a `<template>` holds is
//! not part of it, what the parser built outside the document's tree is, and
//! a relative URL on it resolves against its `<base href>`.
//! Checked by reading the code and by reading one page through every reader.
//!
//! # Why this file exists
//!
//! A browser parses the markup inside `<template>` into a fragment kept out of
//! the document: nothing in it does anything until a script copies it in.
//! `scraper` keeps it in the tree, below the template element, and both
//! `Html::select` and `descendants` walk into it. Every reader of a fact about
//! the page walked the tree its own way, and one had been fixed: the page
//! title skipped a `<title>` inside a template. The rest did not.
//! `Response::base_in` took `<template><base href="https://elsewhere.example/">`
//! as the page's base, so every relative link, `follow_in` and the link
//! extractor resolved against another site; the meta-refresh middleware
//! followed a refresh a browser never fires, through both of its readings;
//! and the JSON-LD, meta tag, microdata and `RDFa` extractors reported markup
//! a page kept for its scripts as its metadata.
//!
//! The fix was a walk leaving template contents out, and a second one running
//! it over every tree the parser built, since a `<body>` a `<frameset>`
//! replaces is detached with everything in it. Each reader then chose which
//! to call and from which root, and they chose differently: on such a page
//! the JSON-LD extractor found an entity where the microdata and `RDFa`
//! extractors, walking down from the document's root, found none, and a
//! link's text still read `<a>Read<template>HIDDEN</template></a>` as
//! `ReadHIDDEN`, through `.text()`, which the scan did not count.
//!
//! So `crawl/src/markup.rs` offers two ways in and keeps the walk private:
//! `page_nodes`, every node of every tree the parser built, and
//! `subtree_nodes`, an element's own contents, both leaving template contents
//! out. [`every_walk_over_a_page_leaves_template_contents_out`] reads
//! the `src` of every workspace member but those [`NOT_SCANNED`] names, and
//! fails on a walk over a parsed tree
//! anywhere else, unless it is listed in [`ALLOWED`] with the reason.
//! [`every_reader_of_a_page_is_in_the_agreement_test`] fails on a caller of
//! either that [`READERS`] does not list, and
//! [`every_reader_reads_one_page_alike`] reads two pages through every entry
//! of [`READERS`], so a new reader joins the one test that compares them.
//!
//! # What counts as a walk
//!
//! A method call, `.name(`, to one of [`WALKS`] made on a parsed page or a
//! node of one: the ways `scraper` and its tree go down from a node,
//! `inner_text` and `text`, which read every text node below an element, and
//! `root_element`; and `.tree.root(` on a document, which starts a walk from a
//! root the caller chose. `parent` and `ancestors` go up and never into a
//! template's contents, so they are not walks. The source is read as tokens
//! by `source/mod.rs`, so comments, strings and `#[cfg(test)]` code are not
//! counted.
//!
//! What a call is made on is read as `Holding` in `source/mod.rs` reads it,
//! for the types in [`TREES`]: a page or a node is held by a name written with
//! one of them, by `self` in an `impl` for one, by what a function returning
//! one answers (`parse_html`, `Response::html`, `page_nodes`), and by a
//! binding made from any of those. A method named like a walk on anything
//! else is no walk. The scan once took every `.text(` for one, so
//! `Response::text`, the body decoded, needed a row per function, and an
//! error's `text` failed the scan fifteen times over.
//!
//! A page reached any other way is not seen as one, and a walk over it is not
//! found: through a tuple struct's field, a `match` arm's binding, a generic
//! parameter, or past a call in [`READS`], which the scan takes to answer
//! text or a number.
//!
//! # What is allowed, and why
//!
//! An entry names the function and the methods it may call there, so a new
//! walk added beside an allowed one is still found.
//!
//! A selector a spider author runs is theirs, and still finds what a
//! template holds when asked to; so does `ElementExt::inner_text`, which
//! reads the element they selected as they selected it. The link extractor
//! keeps extracting links a template holds, as Scrapy's does, though not
//! their text from one, and a copy of the URL outside every template wins.
//!
//! The service's readers are scanned too; this crate's tests cannot call
//! them, so each is held to a test of its own crate reading a `<template>`
//! through it ([`HELD_READERS`]). The nesting guard counts template contents, because
//! the parser builds them and its cost is what the guard bounds.

use crate::source;

use std::sync::Arc;

use anyhow::ensure;
use scratchy::extract::{Extractor, Page, Schema};
use scratchy::metadata::{Entity, Metadata, PropertyValue};
use scratchy::middleware::MetaRefreshMiddleware;
use scratchy::prelude::*;
use scratchy::reexports::bytes::Bytes;
use scratchy::reexports::serde_json;
use scratchy::spiders::LinkSpider;
use http::{HeaderMap, StatusCode, header};

use source::{
    Holding, NotScanned, Source, Token, enclosing_function, render, tokens, workspace_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// The file holding the walks.
const HELPER_FILE: &str = "scratchy/src/markup.rs";

/// The two ways into the walk: the page, and an element's contents.
const ENTRY_POINTS: &[&str] = &["page_nodes", "subtree_nodes"];

/// The walk itself, private to [`HELPER_FILE`].
const PRIVATE_WALK: &str = "document_nodes";

/// The methods that walk down a parsed tree, or read what is below a node.
const WALKS: &[&str] = &[
    "select",
    "descendants",
    "descendent_elements",
    "nodes",
    "traverse",
    "children",
    "child_elements",
    "first_child",
    "last_child",
    "next_sibling",
    "prev_sibling",
    "inner_text",
    "text",
    "root_element",
];

/// How a walk from the tree's root is named in [`Walk::methods`].
const TREE_ROOT: &str = "tree.root";

/// The types whose values are a parsed page or a node of one: `scraper`'s
/// document, element and node handles, the name `markup.rs` gives a node, the
/// tree and the iterator `select` answers, and the sink holding the document
/// `nesting.rs` builds.
const TREES: &[&str] = &[
    "Html",
    "ElementRef",
    "NodeRef",
    "TreeNode",
    "Tree",
    "Select",
    "HtmlTreeSink",
];

/// Methods of a node that answer text, a number or an attribute rather than a
/// node, so that nothing after one of them holds a page.
const READS: &[&str] = &[
    "text",
    "inner_text",
    "attr",
    "attr_string",
    "value",
    "id",
    "count",
];

/// How the scan follows a parsed page through `sources`.
fn trees(sources: &[Source]) -> Holding<'static> {
    Holding::new(TREES.iter().copied(), sources, |tokens, at| {
        at > 0
            && tokens[at - 1].is(".")
            && tokens.get(at + 1).is_some_and(|token| token.is("("))
            && READS.iter().any(|read| tokens[at].is(read))
    })
}

/// Walks allowed in one function without the entry points.
struct Walk {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function the walks are in.
    function: &'static str,
    /// The methods of [`WALKS`], or [`TREE_ROOT`], it may call; any other is
    /// still a bypass.
    methods: &'static [&'static str],
    /// Why it may.
    why: &'static str,
}

/// Every such function. An entry that no longer walks anything fails the
/// test, so this list cannot quietly outlive the code it excuses.
const ALLOWED: &[Walk] = &[
    Walk {
        file: HELPER_FILE,
        function: PRIVATE_WALK,
        methods: &["first_child", "next_sibling"],
        why: "the walk itself, which goes down through every node but a template's children",
    },
    Walk {
        file: HELPER_FILE,
        function: "page_nodes",
        methods: &["nodes"],
        why: "finds the roots of the trees the parser built, the document's and any it \
              detached, and walks each through document_nodes",
    },
    Walk {
        file: "scratchy/src/linkextractor.rs",
        function: "extract_in",
        methods: &["select"],
        why: "a link inside a <template> is still extracted, as Scrapy's link extractor \
              extracts it: a page usually keeps in a template the links its script puts into \
              the document, and skipping them would lose pages. A copy of its URL outside \
              every template wins over it (unique_links), its text is read through \
              subtree_nodes, and the base the links resolve against is base_in's",
    },
    Walk {
        file: "scratchy/src/extract/page.rs",
        function: "select_in_page",
        methods: &["select"],
        why: "an extractor's css stage selects over the page, and every match reached by descending \
              into a <template> is left out (is_template_content, from its ancestors) before \
              anything reads it; its text is read through subtree_nodes",
    },
    Walk {
        file: "scratchy/src/extract/readable.rs",
        function: "copy",
        methods: &["tree.root", "children"],
        why: "copies the document's tree into Readability's DOM rather than parsing the page \
              again; a template's contents are copied as the template's contents, which \
              dom_query keeps out of the tree a browser keeps them out of, so Readability \
              never reads them",
    },
    Walk {
        file: "scratchy/src/extract/readable.rs",
        function: "main_text_of",
        methods: &["nodes", "text"],
        why: "reads the paragraphs out of Readability's own document, a dom_query tree made by \
              copy, which holds no template's contents in the tree it walks",
    },
    Walk {
        file: "scratchy/src/nesting.rs",
        function: "tree_depth",
        methods: &["nodes", "descendants", TREE_ROOT],
        why: "the nesting guard measures the tree the parser built, and the parser builds a \
              template's contents like any other markup, at the same cost; the document's root \
              is read for its id, to tell its tree from a detached one",
    },
    Walk {
        file: "scratchy/src/nesting.rs",
        function: "depth_of",
        methods: &[TREE_ROOT],
        why: "reads the document's root for its id, to tell whether the path it climbed up \
              ended there; it walks nothing down",
    },
    Walk {
        file: "scratchy/src/nesting.rs",
        function: "reparent_children",
        methods: &["children"],
        why: "charges the parser's own work of moving children, which it does inside \
              templates too",
    },
    Walk {
        file: "scratchy/src/metadata/microdata.rs",
        function: "properties",
        methods: &["child_elements"],
        why: "the specification's crawl of an item's child elements, from items and itemref \
              targets found through page_nodes; the tree holds a template's contents below \
              a fragment node, not as the template's child elements, so the crawl never reaches \
              them (microdata's markup_inside_a_template_is_not_read)",
    },
    Walk {
        file: "scratchy/src/selector.rs",
        function: "inner_text",
        methods: &["text"],
        why: "ElementExt::inner_text, offered to a spider author: it reads the element they \
              selected as they selected it, template contents included, as Html::select finds \
              them; its documentation says so. The crate's own readers read an element's text \
              through subtree_nodes",
    },
    Walk {
        file: "scratchy/src/extract/page.rs",
        function: "lang",
        methods: &["root_element"],
        why: "one attribute of the document's root element, `<html lang>`: a template's \
              contents are a fragment of their own, never the document's root, so this \
              reads nothing a template holds",
    },
];

/// The walk the token at `index` makes, if it makes one: a method of
/// [`WALKS`] called on a value, or [`TREE_ROOT`] for `.tree.root(`.
fn walk_at(tokens: &[Token], index: usize) -> Option<&'static str> {
    let name = tokens[index].word()?;
    let before = |back: usize| index.checked_sub(back).and_then(|at| tokens.get(at));
    let is = |token: Option<&Token>, text: &str| token.is_some_and(|token| token.is(text));
    if !is(before(1), ".") || !is(tokens.get(index + 1), "(") {
        return None;
    }
    if name == "root" && is(before(2), "tree") && is(before(3), ".") {
        return Some(TREE_ROOT);
    }
    WALKS.iter().copied().find(|walk| *walk == name)
}

/// Every walk in `source` that is not allowed: its line, the function it is
/// in and enough of the code to recognise it by. Marks each [`ALLOWED`] entry
/// that excused one in `used`. A walk is one of [`walk_at`]'s made on what
/// `trees` holds a page by.
fn bypasses(source: &Source, trees: &Holding<'_>, used: &mut [bool]) -> Vec<String> {
    let tokens = &source.tokens;
    let holders = trees.holders(tokens);
    let mut found = Vec::new();
    for index in 0..tokens.len() {
        let Some(method) = walk_at(tokens, index) else {
            continue;
        };
        // What it is made on: for `.tree.root(`, what `.tree` is read from.
        let dot = if method == TREE_ROOT {
            index - 3
        } else {
            index - 1
        };
        if trees.receiver(tokens, dot, &holders).is_none() {
            continue;
        }
        let function = enclosing_function(tokens, index).unwrap_or("<none>");
        if let Some(entry) = ALLOWED.iter().position(|entry| {
            entry.file == source.path
                && entry.function == function
                && entry.methods.contains(&method)
        }) {
            used[entry] = true;
            continue;
        }
        let start = index.saturating_sub(4);
        let end = (index + 4).min(tokens.len());
        found.push(format!(
            "{}:{} in fn {function}: {method} in `{}`",
            source.path,
            tokens[index].line,
            render(&tokens[start..end])
        ));
    }
    found
}

/// What is wrong with how [`HELPER_FILE`] offers the walk: an entry point
/// missing, the walk itself callable from elsewhere, or named anywhere else.
fn helper_problems(sources: &[Source]) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(helper) = sources.iter().find(|source| source.path == HELPER_FILE) else {
        return vec![format!("{HELPER_FILE} is not where this test looks for it")];
    };
    let defined = |name: &str| {
        helper
            .tokens
            .windows(2)
            .position(|pair| pair[0].is("fn") && pair[1].is(name))
    };
    for entry in ENTRY_POINTS {
        if defined(entry).is_none() {
            problems.push(format!("fn {entry} is not in {HELPER_FILE}"));
        }
    }
    match defined(PRIVATE_WALK) {
        None => problems.push(format!("fn {PRIVATE_WALK} is not in {HELPER_FILE}")),
        // `pub fn` and `pub(crate) fn` both put a `pub` or a `)` before `fn`.
        Some(at)
            if at > 0
                && ["pub", ")"]
                    .iter()
                    .any(|text| helper.tokens[at - 1].is(text)) =>
        {
            problems.push(format!(
                "fn {PRIVATE_WALK} is visible outside {HELPER_FILE}; a caller choosing the root \
                 it walks from is how the readers came to disagree. Call {} instead",
                ENTRY_POINTS.join(" or ")
            ));
        }
        Some(_) => {}
    }
    for source in sources.iter().filter(|source| source.path != HELPER_FILE) {
        for token in source.tokens.iter().filter(|token| token.is(PRIVATE_WALK)) {
            problems.push(format!(
                "{}:{} names {PRIVATE_WALK}, which only {HELPER_FILE} may",
                source.path, token.line
            ));
        }
    }
    problems
}

/// Proves no code walks a parsed tree except through `markup::page_nodes`
/// or `markup::subtree_nodes`, or in one of the functions listed in
/// [`ALLOWED`], and that the walk behind them is not reachable otherwise.
#[test]
fn every_walk_over_a_page_leaves_template_contents_out() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let trees = trees(&sources);
    let mut problems = helper_problems(&sources);
    let mut used = vec![false; ALLOWED.len()];
    for source in &sources {
        for bypass in bypasses(source, &trees, &mut used) {
            problems.push(format!(
                "{bypass} walks a parsed tree without markup::page_nodes or \
                 markup::subtree_nodes, so it reads what a <template> holds as part of the page, \
                 which a browser does not, or reads a different page from the other readers (see \
                 the documentation of page_nodes). Walk with one of them, or, for a walk that \
                 must see template contents, add it to ALLOWED with the reason"
            ));
        }
    }
    for (entry, used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "ALLOWED lists fn {} in {} ({}), which no longer walks a parsed tree; remove the \
                 entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds the walks that bypassed the helper before it
/// existed, the shapes that bypassed it after (`.text()`, `root_element`,
/// `.tree.root()`), and a walk in an allowed function that its entry does not
/// name; and passes over a walk going up, a function merely named like a
/// walk, a walk's name called on what holds no page, and what an entry names.
#[test]
fn the_scan_finds_a_selection_that_bypasses_the_helper() -> anyhow::Result<()> {
    let trees = trees(&workspace_sources(NOT_SCANNED)?);
    let title = Source {
        path: HELPER_FILE.to_owned(),
        tokens: tokens(
            "fn page_nodes(doc: &Html) -> impl Iterator {
                doc.tree.nodes().filter(|node| node.parent().is_none()).flat_map(document_nodes)
            }
            fn title(doc: &Html) -> Option<String> {
                doc.tree.root().descendants().filter_map(ElementRef::wrap)
                    .find(|element| is_title(element)).map(|element| element.inner_text())
            }",
        )?,
    };
    let found = bypasses(&title, &trees, &mut vec![false; ALLOWED.len()]);
    ensure!(
        found.len() == 3
            && found[0].contains("in fn title: tree.root")
            && found[1].contains("in fn title: descendants")
            && found[2].contains("in fn title: inner_text"),
        "the scan must find the walk from the root, the descendants and the inner_text in title, \
         which no entry names, and pass over page_nodes' own: {found:#?}"
    );

    let fixture = r#"
        fn base_in(doc: &Html) -> Option<String> {
            doc.select(&bases).next().and_then(|element| element.attr_string("href"))
        }
        fn extract(doc: &Html) {
            for node in doc.tree.root().descendants() {}
        }
        fn anchor_text(element: ElementRef<'_>) -> String {
            element.text().collect()
        }
        fn page_text(doc: &Html) -> String {
            doc.root_element().text().collect()
        }
        fn reader(doc: &Html) {
            for node in crate::markup::page_nodes(doc) {
                let _ = node.parent();
                let _ = node.ancestors();
                let _ = select(node);
                let _ = text(node);
            }
        }
        // doc.select(&in_a_comment)
        #[cfg(test)]
        mod tests {
            fn oracle(doc: &Html) { doc.tree.root().descendants(); }
        }
    "#;
    let source = Source {
        path: "scratchy/src/fixture.rs".to_owned(),
        tokens: tokens(fixture)?,
    };
    let found = bypasses(&source, &trees, &mut vec![false; ALLOWED.len()]);
    let expected = [
        "in fn base_in: select",
        "in fn extract: tree.root",
        "in fn extract: descendants",
        "in fn anchor_text: text",
        "in fn page_text: root_element",
        "in fn page_text: text",
    ];
    ensure!(
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(found, expected)| found.contains(expected)),
        "the scan must find exactly {expected:#?}: {found:#?}"
    );

    // `Response::text` is called on a response, which holds no page, so it is
    // no walk; the text of the document `Response::html` answers is one, in
    // the same file.
    let response = Source {
        path: "scratchy/src/response.rs".to_owned(),
        tokens: tokens(
            "fn html(&self) -> Html { crate::markup::parse_html(&self.text()) }
             fn title(&self) -> String { self.html().root_element().text().collect() }",
        )?,
    };
    let found = bypasses(&response, &trees, &mut vec![false; ALLOWED.len()]);
    ensure!(
        found.len() == 2
            && found[0].contains("in fn title: root_element")
            && found[1].contains("in fn title: text"),
        "Response::text in html is no walk, and the element's text in title is one: {found:#?}"
    );
    Ok(())
}

/// Proves a walk's name called on what holds no page is no walk: an error's
/// text, a response's body, a rule's children; and that an element selected
/// from a document is still walked by the same names.
///
/// Measured before: every `.text(` outside `markup.rs` was taken for a walk,
/// and an error-text helper's `text` failed the scan fifteen times.
#[test]
fn a_walk_name_on_what_holds_no_page_is_no_walk() -> anyhow::Result<()> {
    let trees = trees(&workspace_sources(NOT_SCANNED)?);
    let unrelated = Source {
        path: "scratchy/src/fixture.rs".to_owned(),
        tokens: tokens(
            "struct Shown { message: String }
             impl Shown { fn text(&self) -> String { self.message.clone() } }
             fn report(err: &Error) -> String { shown(err).text() }
             fn body(response: &Response) -> String { response.text().into_owned() }
             fn rules(rule: &Rule) -> usize { rule.children().count() }
             fn texts(shown: &Shown) -> String { shown.text() }
             fn titles(doc: &Html) -> Vec<String> {
                 doc.select(&links).map(|link| link.text().collect()).collect()
             }",
        )?,
    };
    let found = bypasses(&unrelated, &trees, &mut vec![false; ALLOWED.len()]);
    ensure!(
        found.len() == 2
            && found[0].contains("in fn titles: select")
            && found[1].contains("in fn titles: text"),
        "only the select over the document and the text of an element it selected are walks, \
         and no text, body or children of something holding no page: {found:#?}"
    );
    Ok(())
}

/// Proves the check on the walk behind the entry points finds it made
/// visible outside `markup.rs`, and named in another file, where a caller
/// would choose the root it walks from again.
#[test]
fn the_scan_finds_the_private_walk_exposed_or_named() -> anyhow::Result<()> {
    let exposed = vec![
        Source {
            path: HELPER_FILE.to_owned(),
            tokens: tokens(
                "pub(crate) fn page_nodes() {} pub(crate) fn subtree_nodes() {}
                 pub(crate) fn document_nodes() {}",
            )?,
        },
        Source {
            path: "scratchy/src/metadata/rdfa.rs".to_owned(),
            tokens: tokens("fn extract(doc: &Html) { crate::markup::document_nodes(root); }")?,
        },
    ];
    let problems = helper_problems(&exposed);
    ensure!(
        problems.len() == 2
            && problems[0].contains("is visible outside")
            && problems[1].contains("rdfa.rs:1 names document_nodes"),
        "a visible walk, and a file naming it, must both be found: {problems:#?}"
    );
    Ok(())
}

/// A fact about the page, as one reader finds it and the public API shows it.
#[derive(Debug, Clone, Copy)]
enum Fact {
    /// `Response::base_in`: the base relative links resolve against.
    Base,
    /// `LinkSpider`'s item `title`.
    Title,
    /// Where the meta-refresh middleware sends the page. The refresh is
    /// relative, so the target holds the base it resolved against as well as
    /// the refresh it chose: the middleware once resolved it against the
    /// response URL while every link reader honoured `<base href>`.
    Refresh,
    /// The `name` of the first JSON-LD node.
    JsonLd,
    /// The content of the first prefixed `<meta>` tag.
    MetaTag,
    /// The type of the first microdata item.
    MicrodataItem,
    /// The `name` the first microdata item takes through `itemref`.
    ItemrefTarget,
    /// The first microdata item's `description`, a text value.
    PropertyText,
    /// The `name` of the first `RDFa` resource.
    RdfaResource,
    /// The text of the first link the link extractor finds.
    LinkText,
    /// The text of the first link, as an extractor's `css` stage reads it.
    ExtractedText,
    /// The text of the first `<b>` in a paragraph, as an extractor's `css`
    /// stage nested in a `css` stage reads it.
    ExtractedNested,
    /// The content of the first `og:title` `<meta>`, as an extractor's
    /// `meta[property='og:title']@content` stage reads it from the page's
    /// meta index.
    ExtractedMeta,
    /// The first `Kept` or `Hidden` in the page's text, as an extractor's `regex`
    /// stage finds it.
    ExtractedPageText,
    /// The first feed the page advertises, with `scratchy::discover::feeds`:
    /// relative, so it holds the base it resolved against too, which the
    /// feed reader once took from the page's URL.
    Feed,
    /// The first link's `href` through an extractor's `absolute_url`
    /// transform, which once resolved against the page's URL rather than
    /// its base.
    AbsoluteUrl,
}

/// A function reading a fact about the page through `markup::page_nodes` or
/// `markup::subtree_nodes`, and how to see what it read.
struct Reader {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function.
    function: &'static str,
    /// What of the page it decides, as the public API shows it.
    fact: Fact,
    /// What both pages must show for it.
    expected: &'static str,
}

/// Every caller of `markup::page_nodes` and `markup::subtree_nodes`.
/// [`every_reader_of_a_page_is_in_the_agreement_test`] fails until a new one
/// is listed, and [`every_reader_reads_one_page_alike`] reads each through
/// its fact.
const READERS: &[Reader] = &[
    Reader {
        file: HELPER_FILE,
        function: "base",
        fact: Fact::Base,
        expected: "https://example.com/kept/",
    },
    Reader {
        file: HELPER_FILE,
        function: "title",
        fact: Fact::Title,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/middleware/builtin/metarefresh.rs",
        function: "refreshes_in",
        fact: Fact::Refresh,
        expected: "https://example.com/kept/refreshed",
    },
    Reader {
        file: "scratchy/src/metadata/json_ld.rs",
        function: "extract",
        fact: Fact::JsonLd,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/metadata/meta_tags.rs",
        function: "extract",
        fact: Fact::MetaTag,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/metadata/microdata.rs",
        function: "extract",
        fact: Fact::MicrodataItem,
        expected: "https://schema.org/Thing",
    },
    Reader {
        file: "scratchy/src/metadata/microdata.rs",
        function: "new",
        fact: Fact::ItemrefTarget,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/metadata/mod.rs",
        function: "text_content",
        fact: Fact::PropertyText,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/metadata/rdfa.rs",
        function: "extract",
        fact: Fact::RdfaResource,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/linkextractor.rs",
        function: "link_text",
        fact: Fact::LinkText,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/extract/page.rs",
        function: "read_text",
        fact: Fact::ExtractedText,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/extract/page.rs",
        function: "select_within",
        fact: Fact::ExtractedNested,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/extract/page.rs",
        function: "meta",
        fact: Fact::ExtractedMeta,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/extract/page.rs",
        function: "page_text",
        fact: Fact::ExtractedPageText,
        expected: "Kept",
    },
    Reader {
        file: "scratchy/src/discover.rs",
        function: "feeds_in",
        fact: Fact::Feed,
        expected: "https://example.com/kept/kept.xml",
    },
];

/// Every function resolving a relative URL on the page through its base
/// (`markup::base`, by `Response::base_in` or `Page::base`) rather than
/// walking the page itself, read by [`every_reader_reads_one_page_alike`]
/// beside [`READERS`]. [`every_resolver_still_reads_the_base`] fails on an
/// entry that no longer does.
const RESOLVERS: &[Reader] = &[Reader {
    file: "scratchy/src/extract/page.rs",
    function: "base",
    fact: Fact::AbsoluteUrl,
    expected: "https://example.com/kept/next",
}];

/// A reader of the page in a crate this test cannot call, and the test of
/// that crate holding it to a page with `<template>` markup in it: the
/// service's readers, which this crate's tests do not depend on.
struct HeldReader {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function.
    function: &'static str,
    /// The file holding the test.
    test_file: &'static str,
    /// The test, which reads a page with a `<template>` through it.
    test: &'static str,
}

/// Every caller of `scratchy::page_nodes` and `scratchy::subtree_nodes` outside
/// `crawl`, with the test holding it. [`every_reader_of_a_page_is_in_the_agreement_test`]
/// fails on one this does not list, and on a test that is gone or reads no
/// `<template>`.
const HELD_READERS: &[HeldReader] = &[
];

/// What is wrong with `held`'s test: gone, or reading no `<template>`.
fn held_test_problem(held: &HeldReader) -> Option<String> {
    let path = source::workspace_root().join(held.test_file);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Some(format!("{} is not there", held.test_file));
    };
    let Some(at) = text.find(&format!("fn {}(", held.test)) else {
        return Some(format!(
            "HELD_READERS names the test {} in {} for fn {} in {}, which is not there",
            held.test, held.test_file, held.function, held.file
        ));
    };
    let body = &text[at..];
    let end = body[1..]
        .find("\n    fn ")
        .map_or(body.len(), |end| end + 1);
    let end = end.min(body[1..].find("\nfn ").map_or(body.len(), |end| end + 1));
    (!body[..end].contains("<template>")).then(|| {
        format!(
            "the test {} in {} holding fn {} reads no <template>",
            held.test, held.test_file, held.function
        )
    })
}

/// Whether the token at `index` is inside a `use` item.
fn in_use_item(tokens: &[Token], index: usize) -> bool {
    // Back to the end of the item before: a `;`, a `}`, or a `{` that opens
    // a block rather than a `use` group (`markup::{`).
    let start = (0..index)
        .rev()
        .find(|&at| {
            tokens[at].is(";")
                || tokens[at].is("}")
                || (tokens[at].is("{") && !(at > 0 && tokens[at - 1].is(":")))
        })
        .map_or(0, |at| at + 1);
    tokens[start..index].iter().any(|token| token.is("use"))
}

/// Every function naming an entry point, other than its definition: the
/// file, the function and the line of the first mention.
fn callers(sources: &[Source]) -> Vec<(String, String, usize)> {
    let mut found: Vec<(String, String, usize)> = Vec::new();
    for source in sources {
        let tokens = &source.tokens;
        for (index, token) in tokens.iter().enumerate() {
            let named = ENTRY_POINTS.iter().any(|entry| token.is(entry));
            let defined = index
                .checked_sub(1)
                .is_some_and(|before| tokens[before].is("fn"));
            if !named || defined || in_use_item(tokens, index) {
                continue;
            }
            let function = enclosing_function(tokens, index).unwrap_or("<none>");
            if !found
                .iter()
                .any(|(file, name, _)| *file == source.path && name == function)
            {
                found.push((source.path.clone(), function.to_owned(), token.line));
            }
        }
    }
    found
}

/// Proves every function calling `markup::page_nodes` or
/// `markup::subtree_nodes` is in [`READERS`], so a new reader of the page is
/// read by [`every_reader_reads_one_page_alike`], and every entry still calls
/// one.
#[test]
fn every_reader_of_a_page_is_in_the_agreement_test() -> anyhow::Result<()> {
    let found = callers(&workspace_sources(NOT_SCANNED)?);
    let mut problems = Vec::new();
    for (file, function, line) in &found {
        let held = HELD_READERS
            .iter()
            .any(|held| held.file == file && held.function == function);
        if !held
            && !READERS
                .iter()
                .any(|reader| reader.file == file && reader.function == function)
        {
            problems.push(format!(
                "{file}:{line} in fn {function} reads the page through {}, and READERS does not \
                 list it, so nothing holds it to the page the other readers read. Add it to \
                 READERS with the fact the public API shows it deciding, and to both pages of \
                 every_reader_reads_one_page_alike; outside crawl, to HELD_READERS with the \
                 test of its crate reading a <template> through it",
                ENTRY_POINTS.join(" or ")
            ));
        }
    }
    for reader in READERS {
        if !found
            .iter()
            .any(|(file, function, _)| reader.file == file && reader.function == function)
        {
            problems.push(format!(
                "READERS lists fn {} in {} ({:?}), which no longer calls {}; remove the entry",
                reader.function,
                reader.file,
                reader.fact,
                ENTRY_POINTS.join(" or ")
            ));
        }
    }
    for held in HELD_READERS {
        if !found
            .iter()
            .any(|(file, function, _)| held.file == file && held.function == function)
        {
            problems.push(format!(
                "HELD_READERS lists fn {} in {}, which no longer calls {}; remove the entry",
                held.function,
                held.file,
                ENTRY_POINTS.join(" or ")
            ));
        }
        problems.extend(held_test_problem(held));
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));

    let fixture = Source {
        path: "scratchy/src/fixture.rs".to_owned(),
        tokens: tokens(
            "pub(crate) fn page_nodes(doc: &Html) {}
             fn by_path(doc: &Html) { crate::markup::page_nodes(doc); }
             fn by_value(element: ElementRef<'_>) { Some(element).into_iter().flat_map(markup::subtree_nodes); }
             fn neither(doc: &Html) { doc.tree.nodes(); }
             pub use markup::{page_nodes, subtree_nodes};",
        )?,
    };
    let names: Vec<String> = callers(&[fixture])
        .into_iter()
        .map(|(_, function, _)| function)
        .collect();
    ensure!(
        names == ["by_path", "by_value"],
        "a call by path and a function passed by name are callers, and a definition is not: \
         {names:?}"
    );
    Ok(())
}

/// The page whose implicit `<body>` a `<frameset>` replaces, carrying one of
/// every fact [`READERS`] reads, all inside that `<body>`.
///
/// The parser replaces the `<body>` only while nothing has made the document
/// a page rather than a frameset: an explicit `<body>` tag, text, or a
/// `<template>` all do. So the body is opened by a `<div>`, the text a link or
/// a property holds is in `<noembed>`, whose contents the parser reads as raw
/// text, and templates are in [`TEMPLATE_PAGE`] instead.
const FRAMESET_PAGE: &str = r#"<div>
  <title>Kept</title>
  <base href="https://example.com/kept/">
  <meta http-equiv="refresh" content="0; url=refreshed">
  <meta property="og:title" content="Kept">
  <link rel="alternate" type="application/rss+xml" href="kept.xml">
  <script type="application/ld+json">{"@type": "Thing", "name": "Kept"}</script>
  <div itemscope itemtype="https://schema.org/Thing" itemref="shared">
    <span itemprop="description"><noembed>Kept</noembed></span>
  </div>
  <meta id="shared" itemprop="name" content="Kept">
  <div vocab="https://schema.org/" typeof="Thing"><meta property="name" content="Kept"></div>
  <a href="next"><noembed>Kept</noembed></a>
  <p><b><noembed>Kept</noembed></b></p>
</div>
<frameset><frame src="/frame"></frameset>"#;

/// The page keeping, ahead of every fact [`READERS`] reads, another inside a
/// `<template>`, and inside the link and the property whose text is read.
///
/// The second refresh, outside every template, is written to the place the
/// templated one names: the middleware follows the first refresh in the tree
/// that its pass over the markup also finds, so a tree holding the templated
/// one would send the page there. Both are relative, so a templated base
/// honoured would send it under `/hidden/` too.
const TEMPLATE_PAGE: &str = r#"<!DOCTYPE html><html><head>
  <template>
    <title>Hidden</title>
    <base href="https://example.com/hidden/">
    <meta http-equiv="refresh" content="0; url=hidden">
    <meta property="og:title" content="Hidden">
    <link rel="alternate" type="application/rss+xml" href="hidden.xml">
    <script type="application/ld+json">{"@type": "Thing", "name": "Hidden"}</script>
  </template>
  <title>Kept</title>
  <base href="https://example.com/kept/">
  <meta http-equiv="refresh" content="0; url=refreshed">
  <meta http-equiv="refresh" content="0; url=hidden">
  <meta property="og:title" content="Kept">
  <link rel="alternate" type="application/rss+xml" href="kept.xml">
  <script type="application/ld+json">{"@type": "Thing", "name": "Kept"}</script>
</head><body>
  <template>
    <div itemscope itemtype="https://schema.org/Hidden"></div>
    <meta id="shared" itemprop="name" content="Hidden">
    <div vocab="https://schema.org/" typeof="Thing"><meta property="name" content="Hidden"></div>
  </template>
  <div itemscope itemtype="https://schema.org/Thing" itemref="shared">
    <span itemprop="description">Kept<template>Hidden</template></span>
  </div>
  <meta id="shared" itemprop="name" content="Kept">
  <div vocab="https://schema.org/" typeof="Thing"><meta property="name" content="Kept"></div>
  <template><a href="next" rel="nofollow">Hidden</a></template>
  <a href="next">Kept<template>Hidden</template></a>
  <p><template><b>Hidden</b></template><b>Kept<template>Hidden</template></b></p>
</body></html>"#;

/// What nothing found is shown as.
const NOTHING: &str = "<nothing>";

/// The first text value of `name` on `entity`.
fn first_text(entity: &Entity, name: &str) -> Option<String> {
    entity
        .properties
        .get(name)?
        .iter()
        .find_map(|value| match value {
            PropertyValue::Text(text) => Some(text.clone()),
            PropertyValue::Entity(_) => None,
        })
}

/// What the public API shows `fact` to be for `page`.
async fn read(fact: Fact, page: &str) -> anyhow::Result<String> {
    let response = html_response(page)?;
    let found = match fact {
        Fact::Base => Some(response.base_in(&response.html()).to_string()),
        Fact::Title => {
            let spider = LinkSpider::new(&["https://example.com/"])?;
            match spider.parse(response).await?.first() {
                Some(Output::Item(item)) => item
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .map(ToOwned::to_owned),
                _ => None,
            }
        }
        Fact::Refresh => {
            let spider = LinkSpider::new(&["https://example.com/"])?;
            let middleware = MetaRefreshMiddleware::new(10, 5, Arc::new(Stats::new()));
            match middleware.process_response(response, &spider).await? {
                ResponseFlow::Reschedule(request) => Some(request.url.to_string()),
                _ => None,
            }
        }
        Fact::JsonLd => Metadata::extract(&response)
            .json_ld
            .first()
            .and_then(|node| node["name"].as_str().map(ToOwned::to_owned)),
        Fact::MetaTag => Metadata::extract(&response)
            .meta
            .first()
            .map(|tag| tag.content.clone()),
        Fact::MicrodataItem => Metadata::extract(&response)
            .microdata
            .first()
            .and_then(|item| item.types.first().cloned()),
        Fact::ItemrefTarget => Metadata::extract(&response)
            .microdata
            .first()
            .and_then(|item| first_text(item, "name")),
        Fact::PropertyText => Metadata::extract(&response)
            .microdata
            .first()
            .and_then(|item| first_text(item, "description")),
        Fact::RdfaResource => Metadata::extract(&response)
            .rdfa
            .first()
            .and_then(|resource| first_text(resource, "name")),
        Fact::LinkText => LinkExtractor::new()
            .extract(&response)
            .first()
            .map(|link| link.text.clone()),
        Fact::ExtractedText => extracted(&response, "css", "a"),
        Fact::ExtractedNested => nested(&response, "p", "b"),
        Fact::ExtractedMeta => extracted(&response, "attr", "meta[property='og:title']@content"),
        Fact::ExtractedPageText => extracted(&response, "regex", "Kept|Hidden"),
        Fact::Feed => scratchy::discover::feeds(page, &Url::parse("https://example.com/dir/page")?)
            .first()
            .map(ToString::to_string),
        Fact::AbsoluteUrl => transformed(&response, "a@href", "absolute_url"),
    };
    Ok(found.unwrap_or_else(|| NOTHING.to_owned()))
}

/// What a schema of one `string` prop, found by one stage of `kind`
/// reading `value`, finds on `response`'s page.
fn extracted(response: &Response, kind: &str, value: &str) -> Option<String> {
    let schema: Schema = serde_json::from_value(serde_json::json!({
        "name": "fact",
        "props": [{"name": "fact", "selectors": [{"kind": kind, "value": value}]}],
    }))
    .ok()?;
    let doc = response.html();
    let found = Extractor::new(&schema).apply(&Page::html(response, &doc));
    found
        .into_first()
        .get("fact")?
        .as_str()
        .map(ToOwned::to_owned)
}

/// What a schema of one `string` prop, found by an `attr` stage reading
/// `value` through the transform `transform`, finds on `response`'s page.
fn transformed(response: &Response, value: &str, transform: &str) -> Option<String> {
    let schema: Schema = serde_json::from_value(serde_json::json!({
        "name": "fact",
        "props": [{"name": "fact", "selectors": [
            {"kind": "attr", "value": value, "transforms": [{"name": transform}]}
        ]}],
    }))
    .ok()?;
    let doc = response.html();
    let found = Extractor::new(&schema).apply(&Page::html(response, &doc));
    found
        .into_first()
        .get("fact")?
        .as_str()
        .map(ToOwned::to_owned)
}

/// Proves every entry of [`RESOLVERS`] still takes the page's base, from
/// `markup::base` or `Response::base_in`, so the agreement test reads a
/// resolver that resolves.
#[test]
fn every_resolver_still_reads_the_base() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut problems = Vec::new();
    for resolver in RESOLVERS {
        let Some(source) = sources.iter().find(|source| source.path == resolver.file) else {
            problems.push(format!("{} is not read", resolver.file));
            continue;
        };
        let reads = source.tokens.iter().enumerate().any(|(at, token)| {
            (token.is("base_in") || (token.is("base") && at >= 2 && source.tokens[at - 1].is(":")))
                && enclosing_function(&source.tokens, at) == Some(resolver.function)
        });
        if !reads {
            problems.push(format!(
                "RESOLVERS lists fn {} in {} ({:?}), which no longer reads the page's base; \
                 remove the entry",
                resolver.function, resolver.file, resolver.fact
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// What a schema of one `string` prop, found by a `css` stage reading
/// `inner` nested in one reading `outer`, finds on `response`'s page.
fn nested(response: &Response, outer: &str, inner: &str) -> Option<String> {
    let schema: Schema = serde_json::from_value(serde_json::json!({
        "name": "fact",
        "props": [{"name": "fact", "selectors": [
            {"kind": "css", "value": outer, "then": [{"kind": "css", "value": inner}]}
        ]}],
    }))
    .ok()?;
    let doc = response.html();
    let found = Extractor::new(&schema).apply(&Page::html(response, &doc));
    found
        .into_first()
        .get("fact")?
        .as_str()
        .map(ToOwned::to_owned)
}

/// Proves every reader of a page reads the same page: a `<body>` a
/// `<frameset>` replaced is part of it, and what a `<template>` holds is not,
/// for each entry of [`READERS`].
///
/// On the first page the JSON-LD and meta tag extractors, the base and the
/// refresh found their fact, while the microdata and `RDFa` extractors, the
/// `itemref` lookup and the page title, which walked down from the document's
/// root, found nothing. On the second a link's text read `KeptHidden`.
#[tokio::test]
async fn every_reader_reads_one_page_alike() -> anyhow::Result<()> {
    let doc = html_response(FRAMESET_PAGE)?.html();
    // The detached `<body>` is counted as a second tree with no parent:
    // `Html::select` passes over an element with no parent, though not over
    // what such an element holds.
    ensure!(
        doc.select(&css("frameset")?).count() == 1
            && doc
                .tree
                .nodes()
                .filter(|node| node.parent().is_none())
                .count()
                == 2,
        "the first page must be one whose <body> the parser detached for a <frameset>"
    );
    let mut wrong = Vec::new();
    for (shape, page) in [
        ("a <body> a <frameset> replaced", FRAMESET_PAGE),
        ("markup kept in templates", TEMPLATE_PAGE),
    ] {
        for reader in READERS.iter().chain(RESOLVERS) {
            let found = read(reader.fact, page).await?;
            if found != reader.expected {
                wrong.push(format!(
                    "{shape}: fn {} in {} reads {:?} as {found:?}, not {:?}",
                    reader.function, reader.file, reader.fact, reader.expected
                ));
            }
        }
    }
    ensure!(
        wrong.is_empty(),
        "the readers of a page disagree about what the page is:\n{}",
        wrong.join("\n")
    );
    Ok(())
}

/// A `200 OK` `text/html` response for `https://example.com/dir/page` with
/// `body`, so relative resolution has a directory to get wrong.
fn html_response(body: &str) -> Result<Response> {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "text/html".parse()?);
    let request = Request::get("https://example.com/dir/page")?;
    Ok(Response::new(
        request.clone(),
        request.url,
        StatusCode::OK,
        headers,
        Bytes::copy_from_slice(body.as_bytes()),
    ))
}

/// The links `Response::links` reads from `body`, as strings.
fn links(body: &str) -> Result<Vec<String>> {
    Ok(html_response(body)?
        .links()
        .iter()
        .map(ToString::to_string)
        .collect())
}

/// Proves a `<base>` inside a `<template>` does not set the document's base,
/// through `base_in`, `follow_in` and the links every spider reads.
///
/// A browser keeps a template's contents out of the document, so
/// `intro.html` here is `/dir/intro.html`. It resolved to
/// `https://evil.example/intro.html`, and so did every relative link on the
/// page.
#[test]
fn a_base_inside_a_template_does_not_set_the_document_base() -> Result<()> {
    let body = r#"<template><base href="https://evil.example/"></template>
           <a href="intro.html">i</a>"#;
    let response = html_response(body)?;
    let doc = response.html();
    assert_eq!(
        response.base_in(&doc).as_str(),
        "https://example.com/dir/page",
        "a <base> in a <template> must not become the document base"
    );
    assert_eq!(
        response.follow_in(&doc, "intro.html")?.url.as_str(),
        "https://example.com/dir/intro.html",
        "follow_in resolves against the response URL"
    );
    assert_eq!(
        links(body)?,
        ["https://example.com/dir/intro.html"],
        "a relative link resolves against the response URL, not a templated <base>"
    );

    // Nested, and in a template inside the head.
    assert_eq!(
        links(
            r#"<html><head><template><template><base href="https://evil.example/"></template></template></head>
               <body><a href="intro.html">i</a></body></html>"#
        )?,
        ["https://example.com/dir/intro.html"],
        "a <base> in a template inside a template does not count either"
    );
    Ok(())
}

/// Proves a real `<base href>` still counts: in the head, after a template
/// holding another, and only the first of several.
///
/// The fix must leave out template contents only, not every base, and not
/// every base after a template.
#[test]
fn a_base_outside_a_template_is_still_honoured() -> Result<()> {
    assert_eq!(
        links(r#"<head><base href="/docs/"></head><body><a href="intro.html">i</a></body>"#)?,
        ["https://example.com/docs/intro.html"],
        "a base in the head"
    );
    assert_eq!(
        links(
            r#"<head><template><base href="https://evil.example/"></template><base href="/docs/"></head>
               <body><a href="intro.html">i</a></body>"#
        )?,
        ["https://example.com/docs/intro.html"],
        "a base after a template holding one"
    );
    assert_eq!(
        links(
            r#"<template><base href="https://evil.example/"></template></template>
               <base href="/first/"><base href="/second/"><a href="intro.html">i</a>"#
        )?,
        ["https://example.com/first/intro.html"],
        "the first base outside every template, past a </template> with none open"
    );
    Ok(())
}
