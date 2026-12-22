//! Building an HTML tree while counting what the parser spends on it, and
//! stopping as soon as a document is too deep or too costly: the guard behind
//! [`markup::parse`](crate::markup::parse) and
//! [`markup_depth`](crate::response::markup_depth), and the one place the
//! crate runs html5ever.
//!
//! # Why this module exists
//!
//! The HTML parser's cost grows faster than the page in some shapes: with
//! the square of its depth, since many tags make it search its stack of open
//! elements, and with the product of two counts where it re-creates
//! formatting elements. A page built that way is small and costs seconds or
//! minutes, so the crate refuses such pages instead of parsing them.
//!
//! The guard was first a count of tags, which refused ordinary pages (600
//! `<option>` without end tags counted 602 deep) and admitted expensive ones
//! (12 000 `<div/>` counted none). It then became a scan: a hand-written model
//! of html5ever's tree construction, with implied end tags, raw text, foreign
//! content, the formatting elements and a work budget, promising to err only
//! towards counting more than the parser builds. That promise was never
//! tested against the parser, and it did not hold wherever the model missed
//! an insertion mode:
//!
//! * `<noscript><svg></noscript><style>` then 12 000 `<div>` (60 KB) was
//!   counted two deep. At the head of a document the parser closes a
//!   `<noscript>` at the first element a head may not hold, so it ignores the
//!   `</noscript>` and stays in SVG, where `<style>` is no raw text; the model
//!   closed both and read the `<div>` as text. The parser built it 12 002 deep
//!   in seven seconds, in a debug build.
//! * `<svg></p><section><br>` repeated 12 000 times (264 KB) was counted two
//!   deep: `</p>` and `</br>` close every SVG and `MathML` element, and the
//!   model stayed inside them. Fourteen seconds.
//! * A differential run over generated tag soup found hundreds more shapes
//!   whose shortfall grew with each repetition, most of them in `<template>`,
//!   and nested framesets.
//!
//! A model of a parser agrees with it only where someone remembered to write
//! the rule. So the guard is the parser now: html5ever's own tree builder,
//! with the options every parse in the crate shares, building the tree the
//! crate then reads, through a sink that counts the work and the depth and
//! stops the parse when either passes its limit. It cannot read a document
//! in a different mode from the parser, and it no longer needs the parse
//! that followed it.
//!
//! # What is counted
//!
//! * **Depth**: how deep each element lands in the tree, not counting the
//!   `<html>` and `<body>` every document is built inside, so twelve `<div>`
//!   nested are twelve deep. A document past the limit is refused at the
//!   element that passes it, rather than after the rest is built. The depth
//!   of each insertion is looked up from its parent's, remembered until an
//!   element is moved (the adoption agency moves elements when formatting
//!   and blocks are misnested), and the finished tree's depth is measured
//!   once more, so a moved subtree is counted where it ended up.
//! * **Steps**: every call the tree builder makes into the tree. The
//!   parser's costly work is searching its stack of open elements, and each
//!   element it steps past is a call asking its name or comparing it. See
//!   [Walking the stack](#walking-the-stack).
//! * **Created**: every element the parser creates, and every attribute it
//!   copies onto one. See [Re-created elements](#re-created-elements).
//!
//! The body is fed to the tokenizer in [`CHUNK`]-sized pieces, and once a
//! limit is passed the rest of the piece is tokenized and dropped, so a
//! refusal costs what the parse cost up to it and a little more.
//!
//! # Walking the stack
//!
//! Depth is not the only cost that grows faster than the page. Before it
//! opens a `<p>` the parser looks for an open `<p>` to close, down the stack
//! to the first element that bounds that search, which a `<div>` does not.
//! Five hundred `<div>` left open and then `<p>x</p>` over and over never
//! nests deeper than 501, under the limit, yet every `<p>` walks all five
//! hundred: 2.4 s for 10 MB in a release build, where an ordinary 1 MB page
//! takes 27 ms. No limit on depth can see that.
//!
//! So a document that costs more than [`MIN_WALK_BUDGET`] steps, or
//! [`WALKS_PER_BYTE`] for every byte of a larger body, is refused. The
//! budget grows with the body because an ordinary page's searches do: they
//! are as long as the page is deep, once for each block it opens.
//!
//! Some of the parser's searches do not go through the tree. At every
//! formatting tag such as `<a>` or `<b>` it reads its list of active
//! formatting elements, and for a start tag it compares the tag with every
//! entry of the same name, cloning and sorting both attribute lists (the
//! "Noah's Ark" rule). One `<b>` with ten thousand attributes and then
//! `<b></b>` over and over took it 32 s for 1 MB in a release build. So each
//! formatting tag is charged, before it is built, a step for every entry the
//! list may hold, and for a start tag for every attribute on the tag and on
//! those entries. The list gains an entry only when a formatting element is
//! created, which the sink sees, so what it may hold is what it held when
//! last counted plus what was created since; it is counted again, reading
//! everything the tree builder holds, only once enough has been created to
//! make that loose.
//!
//! Every `<body>` or `<html>` tag after the first adds its attributes to the
//! element already built, looking each up among the ones it has: that is
//! charged as a step for every pair.
//!
//! # Attributes the tokenizer compares
//!
//! Before a tag reaches the tree builder, the tokenizer checks every attribute
//! against each one the tag already has, for a duplicate. One `<p>` with
//! fifty thousand attributes (340 KB) took it 2.7 s in a release build, and
//! the cost grows with the square of their number; no call into the tree
//! shows it, and html5ever lets nothing outside see the attributes of a tag
//! being read. So each piece of the body is read before the tokenizer is given
//! it, by [`Attributes`], which follows the tokenizer's states for tags,
//! values and comments, and each attribute past [`FREE_ATTRIBUTES`] in a tag
//! is charged a step for every attribute before it.
//!
//! That reading is not the tokenizer, and it errs only towards charging more.
//! Whether text is raw, such as a `<script>`'s, and whether `<![CDATA[` opens a
//! section, is the tree builder's to decide, so the reading reads tags in raw
//! text too, and wherever the tokenizer might return to markup from a state
//! the reading would otherwise stay in, it reads on both ways. A test drives
//! the real tokenizer and tree builder over generated documents and fails on
//! any document charged less than the tokenizer compares.
//!
//! # Re-created elements
//!
//! The parser keeps a list of the formatting elements still in effect, such
//! as `<b>`, `<font>` and `<a>`. When a block closes one without its own end
//! tag, the element stays on that list and the parser re-creates it, with a
//! copy of its attributes, inside the next text or inline element. That is
//! ordinary and cheap for a page that leaves a few open: the parser drops a
//! fourth identical one. It is not cheap when many distinct ones are left
//! open: `<p><b id=1>x</p><p><b id=2>x</p>...` took the parser 2.7 s and
//! 12.5 million elements for 94 KB.
//!
//! A body cannot spell out more than one element or attribute for every
//! [`BYTES_PER_REBUILT`] bytes (`<b>` is three, ` a` two). A document whose
//! parser creates more than that, by [`MIN_REBUILD_BUDGET`] or by as many
//! again, whichever is more, is refused.

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::{
    Attribute, ElementFlags, NodeOrText, QuirksMode, Tracer, TreeBuilder, TreeBuilderOpts, TreeSink,
};
use html5ever::{LocalName, QualName, TokenizerResult, local_name, ns};
use scraper::{Html, HtmlTreeSink};

/// A node of the tree `scraper` builds.
type Handle = <HtmlTreeSink as TreeSink>::Handle;

/// The elements the parser builds around every document, `<html>` and
/// `<body>` (or `<head>`, or `<frameset>`), which the depth leaves out.
const IMPLIED: usize = 2;

/// How much text the tokenizer is given at a time. A refusal is noticed
/// within one piece; the rest of it is tokenized and dropped.
const CHUNK: usize = 16 * 1024;

/// How many elements and attributes beyond what the body spells out any
/// document may cost, whatever its size.
///
/// A small page re-creating this many is still a few milliseconds of work;
/// the budget exists for the shape whose count grows with the square of its
/// paragraphs, which passes this within a few kilobytes.
const MIN_REBUILD_BUDGET: usize = 65_536;

/// Bytes of body per element or attribute it can spell out, and per
/// re-created one allowed beyond [`MIN_REBUILD_BUDGET`].
///
/// Markup cannot spell an element in fewer than three bytes (`<b>`) or an
/// attribute in fewer than two, so a document allowed as many again holds at
/// most about twice what its size could spell. A page leaving a `<b>` open
/// through every paragraph has the parser re-create at most three per
/// paragraph, the most identical ones it keeps, which fits for any paragraph
/// of six bytes or more; `<p><b>x</p>` is eleven.
const BYTES_PER_REBUILT: usize = 2;

/// How many steps any document may cost, whatever its size.
///
/// Counted this way, the parser spends about four nanoseconds a step, parsing
/// included, so this is under twenty milliseconds at worst: five hundred open
/// `<div>` and then `<p>x</p>` over and over were refused after 17 ms in a
/// release build.
const MIN_WALK_BUDGET: usize = 1 << 22;

/// Steps allowed for each byte of body beyond [`MIN_WALK_BUDGET`].
///
/// Calibrated in a release build. 40 000 HTML files, 262 MB of the
/// documentation installed on a development machine (the Rust toolchain's
/// and Debian's `/usr/share/doc`), never passed 1.45 steps a byte, nor 0.89
/// for any file of 64 KB or more; a generated ordinary page costs 0.78. The
/// costliest ordinary shape found is a badly generated page 200 levels deep
/// holding a long list of short items, at 13: the parser searches every level
/// twice for each item, so such a page meets the budget at about 240 levels.
/// The shapes built to be slow cost 100 (`<h2>x</h2>`), 126 (`<p>x</p>`) and
/// 201 (`<li>x`) steps a byte under five hundred open `<div>`. At sixteen, a
/// document the budget admits costs at most about 64 ns a byte of parsing on
/// top of the 28 an ordinary page costs, and every such shape is refused with
/// room to spare.
const WALKS_PER_BYTE: usize = 16;

/// Why a document was not parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It nests at least this deep, past the limit.
    Depth(usize),
    /// The parser would create more elements and attributes than the budget
    /// allows; see [Re-created elements](self#re-created-elements).
    Rebuilds,
    /// The parser would take more steps through its open elements than the
    /// budget allows; see [Walking the stack](self#walking-the-stack).
    Walks,
}

/// What a parse may cost before it is stopped.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// The deepest an element may land, not counting [`IMPLIED`].
    depth: usize,
    /// The most elements and attributes the parser may create.
    rebuilds: usize,
    /// The most steps the parser may take.
    walks: usize,
    /// Whether the searches that do not go through the tree are charged.
    /// Off for a parse nobody limits, which needs no count of them.
    charge: bool,
}

impl Limits {
    /// No limits: a parse the caller chose to run whatever it costs.
    const NONE: Self = Self {
        depth: usize::MAX,
        rebuilds: usize::MAX,
        walks: usize::MAX,
        charge: false,
    };

    /// The budgets for a body of `len` bytes, with no limit on depth.
    fn budgets(len: usize) -> Self {
        let spelled = len / BYTES_PER_REBUILT;
        Self {
            depth: usize::MAX,
            rebuilds: spelled.saturating_add(MIN_REBUILD_BUDGET.max(spelled)),
            walks: MIN_WALK_BUDGET.max(len.saturating_mul(WALKS_PER_BYTE)),
            charge: true,
        }
    }
}

/// Parses `text` as an HTML document with scripting disabled, whatever it
/// costs.
pub(crate) fn parse(text: &str) -> Html {
    match build(text, Limits::NONE) {
        Ok((document, _)) => document,
        // Nothing is refused without limits; an empty document is what a
        // refusal would leave.
        Err(_) => Html::new_document(),
    }
}

/// Parses `text` as an HTML document with scripting disabled, unless it
/// nests deeper than `limit` or costs more than a budget allows, in which
/// case the parse is stopped there.
pub(crate) fn guarded(text: &str, limit: usize) -> Result<Html, Refused> {
    let limits = Limits {
        depth: limit,
        ..Limits::budgets(text.len())
    };
    build(text, limits).map(|(document, _)| document)
}

/// How deeply the parser nests `body`, or [`usize::MAX`] when parsing it
/// costs more than a budget allows.
pub(crate) fn depth(body: &[u8]) -> usize {
    let text = String::from_utf8_lossy(body);
    match build(&text, Limits::budgets(body.len())) {
        Ok((_, depth)) => depth,
        Err(_) => usize::MAX,
    }
}

/// Parses `text` within `limits`: the document and its depth, or why it was
/// refused.
fn build(text: &str, limits: Limits) -> Result<(Html, usize), Refused> {
    crate::markup::count_parse();
    let options = TreeBuilderOpts {
        scripting_enabled: false,
        ..TreeBuilderOpts::default()
    };
    let builder = TreeBuilder::new(Counting::new(limits), options);
    let guard = Guard {
        builder,
        bound: Cell::default(),
    };
    let tokenizer = Tokenizer::new(guard, TokenizerOpts::default());
    let input = BufferQueue::default();
    let mut attributes = Attributes::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len().min(CHUNK);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (piece, after) = rest.split_at(cut);
        rest = after;
        let sink = &tokenizer.sink.builder.sink;
        if limits.charge {
            sink.walk(attributes.read(piece.as_bytes()));
        }
        if let Some(refused) = sink.refused.get() {
            return Err(refused);
        }
        input.push_back(StrTendril::from_slice(piece));
        // A `</script>` or a declared encoding pauses the tokenizer, which
        // then carries on where it stopped.
        while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
        if let Some(refused) = tokenizer.sink.builder.sink.refused.get() {
            return Err(refused);
        }
    }
    tokenizer.end();
    let sink = tokenizer.sink.builder.sink;
    if let Some(refused) = sink.refused.get() {
        return Err(refused);
    }
    let document = sink.sink.finish();
    let depth = tree_depth(&document).saturating_sub(IMPLIED);
    if depth > limits.depth {
        return Err(Refused::Depth(depth));
    }
    Ok((document, depth))
}

/// The deepest any element the parser built sits, itself included, in one
/// pass over each tree.
///
/// Trees other than the document's are the elements the parser built and
/// then detached: the `<body>` a `<frameset>` replaces keeps everything built
/// inside it. Such a tree was built below `<html>`, so it is counted one level
/// below the root.
fn tree_depth(document: &Html) -> usize {
    // The nodes from the root down to the one visited last, each with how
    // many elements the path to it holds.
    let mut path: Vec<(Handle, usize)> = Vec::new();
    let mut deepest = 0;
    let document_root = document.tree.root().id();
    for root in document.tree.nodes().filter(|node| node.parent().is_none()) {
        path.clear();
        let base = usize::from(root.id() != document_root);
        for node in root.descendants() {
            let parent = node.parent().map(|parent| parent.id());
            while path.last().is_some_and(|&(id, _)| Some(id) != parent) {
                path.pop();
            }
            let above = path.last().map_or(base, |&(_, depth)| depth);
            let depth = above + usize::from(node.value().is_element());
            deepest = deepest.max(depth);
            path.push((node.id(), depth));
        }
    }
    deepest
}

/// How many attributes a tag may carry before each further one is charged
/// for the comparisons the tokenizer makes with the ones before it.
///
/// Real tags carry a few, and the most an ordinary element was seen with is a
/// few dozen; within this many the comparisons cost a tag a few thousand
/// steps at most, in proportion to its bytes.
const FREE_ATTRIBUTES: usize = 64;

/// Where the tokenizer may be, as far as the attributes of a tag go: the
/// states of the HTML tokenizer that tell a tag's attribute names from its
/// values, from comments and from text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lexed {
    /// Text.
    Data,
    /// After `<`.
    Open,
    /// After `</`.
    EndOpen,
    /// After `<!`.
    Bang,
    /// After `<!-`.
    BangDash,
    /// After `<!` and this many bytes of `[CDATA[`.
    CdataOpen(u8),
    /// After `<!--`.
    CommentStart,
    /// After `<!---`.
    CommentStartDash,
    /// In a comment.
    Comment,
    /// In a comment, after `-`.
    CommentEndDash,
    /// In a comment, after `--`.
    CommentEnd,
    /// In a comment, after `--!`.
    CommentEndBang,
    /// In a bogus comment or a doctype, which end at `>`.
    Bogus,
    /// In a CDATA section, after this many `]`.
    Cdata(u8),
    /// In a tag's name.
    TagName,
    /// Before an attribute's name.
    BeforeName,
    /// In an attribute's name.
    Name,
    /// After an attribute's name.
    AfterName,
    /// Before an attribute's value.
    BeforeValue,
    /// In a value quoted with this byte.
    Quoted(u8),
    /// After a quoted value.
    AfterQuoted,
    /// In an unquoted value.
    Unquoted,
    /// After `/` in a tag.
    SelfClosing,
}

impl Lexed {
    /// Whether a `<` here is not read as the start of a tag: in a quoted
    /// value, a comment, a bogus comment or a CDATA section.
    ///
    /// Only the tree builder knows whether text is raw, such as a `<script>`'s,
    /// or a CDATA section, so the reading assumes neither and reads tags there.
    /// From inside one of these states it cannot be sure the tokenizer is not
    /// in raw text or CDATA instead, back in markup at the next `</` and a
    /// letter, or `]]>`, so it reads on from there both ways.
    fn skips(self) -> bool {
        !matches!(
            self,
            Self::Data
                | Self::Open
                | Self::EndOpen
                | Self::TagName
                | Self::BeforeName
                | Self::Name
                | Self::AfterName
                | Self::BeforeValue
                | Self::AfterQuoted
                | Self::Unquoted
                | Self::SelfClosing
        )
    }

    /// Whether reading `byte` here changes nothing: not the state, not the
    /// attributes counted, and not the reading of a `</` or `]]>` it may
    /// begin. A run of such bytes is passed over at once.
    fn quiet(self, byte: u8) -> bool {
        let space = matches!(byte, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ');
        match self {
            Self::Data => byte != b'<',
            Self::TagName => !space && byte != b'/' && byte != b'>',
            Self::Name => !space && !matches!(byte, b'/' | b'>' | b'='),
            Self::Unquoted => !space && byte != b'>',
            Self::Quoted(quote) => byte != quote && byte != b'<' && byte != b']',
            Self::Comment => !matches!(byte, b'-' | b'<' | b']'),
            Self::Bogus => !matches!(byte, b'>' | b'<' | b']'),
            Self::Cdata(0) => !matches!(byte, b']' | b'<'),
            _ => false,
        }
    }

    /// The state after `byte`, and whether `byte` starts an attribute, or a
    /// second state to read on from as well.
    fn next(self, byte: u8) -> (Self, Step) {
        let space = matches!(byte, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ');
        let state = match (self, byte) {
            (Self::Data, b'<') => Self::Open,
            (Self::Data, _)
            | (
                Self::EndOpen
                | Self::CommentStart
                | Self::CommentStartDash
                | Self::CommentEnd
                | Self::CommentEndBang
                | Self::Bogus
                | Self::Cdata(2)
                | Self::TagName
                | Self::BeforeName
                | Self::Name
                | Self::AfterName
                | Self::AfterQuoted
                | Self::Unquoted
                | Self::BeforeValue
                | Self::SelfClosing,
                b'>',
            ) => Self::Data,
            (Self::Open, b'/') => Self::EndOpen,
            (Self::Open, b'!') => Self::Bang,
            (Self::Open | Self::EndOpen, letter) if letter.is_ascii_alphabetic() => {
                return (Self::TagName, Step::Tag);
            }
            (Self::Open, b'?') | (Self::EndOpen | Self::Bogus, _) => Self::Bogus,
            (Self::Open, _) => return Self::Data.next(byte),
            (Self::Bang, b'-') => Self::BangDash,
            (Self::Bang, b'[') => Self::CdataOpen(1),
            (Self::BangDash, b'-') => Self::CommentStart,
            (Self::Bang | Self::BangDash, _) => return Self::Bogus.next(byte),
            (Self::CdataOpen(at), _) => {
                let matched = b"[CDATA["
                    .get(usize::from(at))
                    .is_some_and(|&expected| expected == byte);
                if !matched {
                    return Self::Bogus.next(byte);
                }
                if at + 1 == 7 {
                    // A CDATA section in SVG or `MathML`; a bogus comment
                    // anywhere else.
                    return (Self::Cdata(0), Step::Also(Self::Bogus));
                }
                Self::CdataOpen(at + 1)
            }
            (Self::CommentStart, b'-') => Self::CommentStartDash,
            (Self::CommentStartDash | Self::CommentEndDash | Self::CommentEnd, b'-') => {
                Self::CommentEnd
            }
            (Self::CommentEnd, b'!') => Self::CommentEndBang,
            (Self::Comment | Self::CommentEndBang, b'-') => Self::CommentEndDash,
            (
                Self::CommentStart
                | Self::CommentStartDash
                | Self::Comment
                | Self::CommentEndDash
                | Self::CommentEnd
                | Self::CommentEndBang,
                _,
            ) => Self::Comment,
            (Self::Cdata(brackets), b']') => Self::Cdata((brackets + 1).min(2)),
            (Self::Cdata(_), _) => Self::Cdata(0),
            (Self::TagName | Self::AfterQuoted | Self::Unquoted, _) if space => Self::BeforeName,
            (
                Self::TagName | Self::BeforeName | Self::Name | Self::AfterName | Self::AfterQuoted,
                b'/',
            ) => Self::SelfClosing,
            (Self::TagName, _) => Self::TagName,
            (Self::BeforeName | Self::AfterName | Self::BeforeValue, _) if space => self,
            (Self::Name | Self::AfterName, b'=') => Self::BeforeValue,
            (Self::BeforeName | Self::AfterName, _) => return (Self::Name, Step::Attribute),
            (Self::Name, _) if space => Self::AfterName,
            (Self::Name, _) => Self::Name,
            (Self::BeforeValue, b'"' | b'\'') => Self::Quoted(byte),
            (Self::Quoted(quote), _) if byte == quote => Self::AfterQuoted,
            (Self::Quoted(_), _) => self,
            (Self::AfterQuoted | Self::SelfClosing, _) => return Self::BeforeName.next(byte),
            (Self::BeforeValue | Self::Unquoted, _) => Self::Unquoted,
        };
        (state, Step::None)
    }
}

/// What reading a byte did besides changing state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Nothing.
    None,
    /// It started a tag.
    Tag,
    /// It started an attribute.
    Attribute,
    /// The tokenizer may be in this state instead.
    Also(Lexed),
}

/// Reads the body ahead of the tokenizer, as the tokenizer reads tags, to
/// charge the comparisons it makes between a tag's attribute names.
///
/// The tokenizer checks every attribute against each one the tag already
/// has, for a duplicate, before any of it reaches the tree: one `<p>` with
/// fifty thousand attributes took it 2.7 s, and the cost grows with the
/// square of their number. Nothing the tree sees can count that, so the
/// reading does: every state the tokenizer may be in is followed, a tag's
/// attributes are counted in each, and each attribute past
/// [`FREE_ATTRIBUTES`] is charged a step for every one before it. It errs
/// towards counting more, since text it cannot tell is raw is read for tags.
#[derive(Debug)]
struct Attributes {
    /// Each state the tokenizer may be in, with the attributes of the tag
    /// read in it so far.
    states: Vec<(Lexed, usize)>,
    /// Scratch space for the next states.
    next: Vec<(Lexed, usize)>,
    /// The last two bytes read.
    last: [u8; 2],
}

impl Attributes {
    /// A reading at the start of a document.
    fn new() -> Self {
        Self {
            states: vec![(Lexed::Data, 0)],
            next: Vec::new(),
            last: [0; 2],
        }
    }

    /// Reads `bytes`, the next piece of the body: the steps to charge.
    ///
    /// With one state to follow, as almost always, a run of bytes that change
    /// nothing is passed over at once and any other byte is read in place;
    /// the bytes after a `<` or `]` are read one at a time, so a `</` and a
    /// letter, or `]]>`, is seen wherever it could begin.
    fn read(&mut self, bytes: &[u8]) -> usize {
        let mut steps = 0_usize;
        let mut at = 0;
        while at < bytes.len() {
            let [(state, attributes)] = self.states[..] else {
                steps = steps.saturating_add(self.byte(bytes[at]));
                at += 1;
                continue;
            };
            let after_marker = matches!(self.last[1], b'<' | b']') || self.last == *b"</";
            if !(after_marker && state.skips()) {
                let rest = &bytes[at..];
                let run = match state {
                    // Text and quoted values are most of a page; a plain
                    // search for the bytes that end them is quickest.
                    Lexed::Data => rest.iter().position(|&byte| byte == b'<'),
                    Lexed::Quoted(quote) => rest
                        .iter()
                        .position(|&byte| byte == quote || byte == b'<' || byte == b']'),
                    _ => rest.iter().position(|&byte| !state.quiet(byte)),
                }
                .unwrap_or(rest.len());
                if run > 0 {
                    let end = at + run;
                    self.last = [
                        if run > 1 {
                            bytes[end - 2]
                        } else {
                            self.last[1]
                        },
                        bytes[end - 1],
                    ];
                    at = end;
                    continue;
                }
            }
            let byte = bytes[at];
            let marker = (self.last == *b"</" && byte.is_ascii_alphabetic())
                || (self.last == *b"]]" && byte == b'>');
            let read = match state.next(byte) {
                _ if marker && state.skips() => None,
                (next, Step::None) => Some((next, attributes)),
                (next, Step::Tag) => Some((next, 0)),
                (next, Step::Attribute) => {
                    let attributes = attributes + 1;
                    if attributes > FREE_ATTRIBUTES {
                        steps = steps.saturating_add(attributes);
                    }
                    Some((next, attributes))
                }
                (_, Step::Also(_)) => None,
            };
            match read {
                Some(next) => {
                    self.states[0] = next;
                    self.last = [self.last[1], byte];
                }
                None => steps = steps.saturating_add(self.byte(byte)),
            }
            at += 1;
        }
        steps
    }

    /// [`Attributes::read`] one byte at a time in every state, with nothing
    /// passed over: what the quicker reading must charge the same as.
    #[cfg(test)]
    fn read_slowly(&mut self, bytes: &[u8]) -> usize {
        bytes.iter().fold(0_usize, |steps, &byte| {
            steps.saturating_add(self.byte(byte))
        })
    }

    /// Reads one byte in every state: the steps to charge.
    fn byte(&mut self, byte: u8) -> usize {
        let end_tag = self.last == *b"</" && byte.is_ascii_alphabetic();
        let cdata_end = self.last == *b"]]" && byte == b'>';
        let mut steps = 0_usize;
        let mut next = std::mem::take(&mut self.next);
        next.clear();
        for &(state, attributes) in &self.states {
            if state.skips() {
                if end_tag {
                    merge(&mut next, Lexed::TagName, 0);
                }
                if cdata_end {
                    merge(&mut next, Lexed::Data, 0);
                }
            }
            match state.next(byte) {
                (state, Step::None) => merge(&mut next, state, attributes),
                (state, Step::Tag) => merge(&mut next, state, 0),
                (state, Step::Attribute) => {
                    let attributes = attributes + 1;
                    if attributes > FREE_ATTRIBUTES {
                        steps = steps.saturating_add(attributes);
                    }
                    merge(&mut next, state, attributes);
                }
                (state, Step::Also(also)) => {
                    merge(&mut next, state, attributes);
                    merge(&mut next, also, attributes);
                }
            }
        }
        self.next = std::mem::replace(&mut self.states, next);
        self.last = [self.last[1], byte];
        steps
    }
}

/// Adds `state` to `states`, keeping the larger count of attributes where it
/// is there already.
fn merge(states: &mut Vec<(Lexed, usize)>, state: Lexed, attributes: usize) {
    match states.iter_mut().find(|(known, _)| *known == state) {
        Some((_, known)) => *known = (*known).max(attributes),
        None => states.push((state, attributes)),
    }
}

/// Whether `name` is an HTML formatting element's, whose handling reads the
/// list of active formatting elements.
fn formatting(name: &QualName) -> bool {
    name.ns == ns!(html) && formatting_local(&name.local)
}

/// Whether `local` names a formatting element.
fn formatting_local(local: &LocalName) -> bool {
    matches!(
        *local,
        local_name!("a")
            | local_name!("b")
            | local_name!("big")
            | local_name!("code")
            | local_name!("em")
            | local_name!("font")
            | local_name!("i")
            | local_name!("nobr")
            | local_name!("s")
            | local_name!("small")
            | local_name!("strike")
            | local_name!("strong")
            | local_name!("tt")
            | local_name!("u")
    )
}

/// How many formatting elements may be created between two counts of the
/// ones the tree builder holds, at least.
const RECOUNT_ENTRIES: usize = 16;

/// How many attributes on formatting elements may be created between two
/// counts, at least.
const RECOUNT_ATTRIBUTES: usize = 64;

/// The tokenizer's sink: the tree builder, with the tokens after a refusal
/// dropped and each formatting tag charged before it is built.
struct Guard {
    /// The tree builder, building into a [`Counting`] sink.
    builder: TreeBuilder<Handle, Counting>,
    /// At most how many entries the list of active formatting elements holds,
    /// and attributes they carry, as last counted.
    bound: Cell<Bound>,
}

/// What the tree builder held when it was last counted, and how many
/// formatting elements had been created then.
#[derive(Debug, Clone, Copy, Default)]
struct Bound {
    /// The formatting elements it held, on its stack or its list.
    entries: usize,
    /// Their attributes.
    attributes: usize,
    /// [`Counting::formatting`] then.
    created: usize,
    /// [`Counting::formatting_attributes`] then.
    created_attributes: usize,
}

impl Guard {
    /// Charges a formatting tag for the searches of the list of active
    /// formatting elements its handling makes without calling into the tree.
    ///
    /// The list gains an entry only when a formatting element is created,
    /// which the sink sees, so it holds at most what was counted last plus
    /// what was created since. Counting means reading everything the tree
    /// builder holds, its stack included, so it is done again only once
    /// enough has been created since to make the bound loose, and is charged
    /// as steps itself.
    fn charge(&self, tag: &Tag) {
        let sink = &self.builder.sink;
        let mut bound = self.bound.get();
        let since = sink.formatting.get() - bound.created;
        let attributes_since = sink.formatting_attributes.get() - bound.created_attributes;
        if since > bound.entries.max(RECOUNT_ENTRIES)
            || attributes_since > bound.attributes.max(RECOUNT_ATTRIBUTES)
        {
            let held = {
                let html = sink.sink.0.borrow();
                let held = Held {
                    html: &html,
                    handles: Cell::new(0),
                    entries: Cell::new(0),
                    attributes: Cell::new(0),
                };
                self.builder.trace_handles(&held);
                (
                    held.handles.get(),
                    held.entries.get(),
                    held.attributes.get(),
                )
            };
            sink.walk(held.0);
            bound = Bound {
                entries: held.1,
                attributes: held.2,
                created: sink.formatting.get(),
                created_attributes: sink.formatting_attributes.get(),
            };
            self.bound.set(bound);
        }
        let entries = bound.entries + (sink.formatting.get() - bound.created);
        let attributes =
            bound.attributes + (sink.formatting_attributes.get() - bound.created_attributes);
        // A start tag compares itself with every entry, cloning and sorting
        // its own attributes and the entry's where the names match; an end
        // tag compares names.
        let steps = if tag.kind == TagKind::StartTag {
            entries
                .saturating_mul(1 + tag.attrs.len())
                .saturating_add(attributes)
        } else {
            entries
        };
        sink.walk(steps);
    }
}

impl TokenSink for Guard {
    type Handle = Handle;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<Handle> {
        let sink = &self.builder.sink;
        if sink.refused.get().is_some() {
            return TokenSinkResult::Continue;
        }
        if let Token::TagToken(tag) = &token
            && sink.limits.charge
            && formatting_local(&tag.name)
        {
            self.charge(tag);
            if sink.refused.get().is_some() {
                return TokenSinkResult::Continue;
            }
        }
        self.builder.process_token(token, line_number)
    }

    fn end(&self) {
        if self.builder.sink.refused.get().is_none() {
            self.builder.end();
        }
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.builder
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

/// Counts what the tree builder holds: every handle, and the formatting
/// elements among them with their attributes.
struct Held<'a> {
    /// The tree, to read each element from.
    html: &'a Html,
    /// Every handle.
    handles: Cell<usize>,
    /// The formatting elements. One that is open is both on the stack and
    /// on the list, and counted twice, which errs towards charging more.
    entries: Cell<usize>,
    /// Their attributes.
    attributes: Cell<usize>,
}

impl Tracer for Held<'_> {
    type Handle = Handle;

    fn trace_handle(&self, node: &Handle) {
        self.handles.set(self.handles.get() + 1);
        if let Some(element) = self
            .html
            .tree
            .get(*node)
            .and_then(|node| node.value().as_element())
            && formatting(&element.name)
        {
            self.entries.set(self.entries.get() + 1);
            self.attributes
                .set(self.attributes.get().saturating_add(element.attrs.len()));
        }
    }
}

/// Where an element was found to sit.
#[derive(Debug, Clone, Copy)]
struct Placed {
    /// How many elements the path from the root to it holds, itself included.
    depth: usize,
    /// [`Counting::moves`] when this was worked out; stale once it changes.
    moves: usize,
}

/// A hasher for node identities, which the tree hands out in order and a
/// page cannot choose, so they need no keyed hash.
#[derive(Default)]
struct Ids(u64);

impl Hasher for Ids {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.mix(u64::from(byte));
        }
    }

    fn write_usize(&mut self, value: usize) {
        self.mix(u64::try_from(value).unwrap_or(u64::MAX));
    }
}

impl Ids {
    /// Folds `value` into the hash.
    fn mix(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// `scraper`'s tree sink, with every call the tree builder makes into it
/// counted and the depth of each insertion checked.
struct Counting {
    /// The sink building the tree.
    sink: HtmlTreeSink,
    /// What the parse may cost.
    limits: Limits,
    /// The steps taken.
    walked: Cell<usize>,
    /// The elements and attributes created.
    created: Cell<usize>,
    /// The formatting elements created. Every entry the tree builder puts on
    /// its list of active formatting elements is one of them.
    formatting: Cell<usize>,
    /// The attributes on them.
    formatting_attributes: Cell<usize>,
    /// How many times an element has been moved or detached, which makes
    /// every remembered depth stale.
    moves: Cell<usize>,
    /// The depth of the elements whose depth was worked out.
    depths: RefCell<HashMap<Handle, Placed, BuildHasherDefault<Ids>>>,
    /// Scratch space for the nodes between an element and an ancestor whose
    /// depth is known.
    path: RefCell<Vec<Handle>>,
    /// Why the parse was stopped, once it was.
    refused: Cell<Option<Refused>>,
}

impl Counting {
    /// A sink building a new document within `limits`.
    fn new(limits: Limits) -> Self {
        Self {
            sink: HtmlTreeSink::new(Html::new_document()),
            limits,
            walked: Cell::new(0),
            created: Cell::new(0),
            formatting: Cell::new(0),
            formatting_attributes: Cell::new(0),
            moves: Cell::new(0),
            depths: RefCell::default(),
            path: RefCell::default(),
            refused: Cell::new(None),
        }
    }

    /// Stops the parse, for the first reason given.
    fn refuse(&self, why: Refused) {
        if self.refused.get().is_none() {
            self.refused.set(Some(why));
        }
    }

    /// Counts `steps`.
    fn walk(&self, steps: usize) {
        let walked = self.walked.get().saturating_add(steps);
        self.walked.set(walked);
        if walked > self.limits.walks {
            self.refuse(Refused::Walks);
        }
    }

    /// Counts `units` elements and attributes created.
    fn create(&self, units: usize) {
        let created = self.created.get().saturating_add(units);
        self.created.set(created);
        if created > self.limits.rebuilds {
            self.refuse(Refused::Rebuilds);
        }
    }

    /// Notes that `child`, about to be inserted, may be moving, which makes
    /// every remembered depth stale.
    fn moving(&self, child: &NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = child
            && self
                .sink
                .0
                .borrow()
                .tree
                .get(*node)
                .is_some_and(|node| node.parent().is_some())
        {
            self.moved();
        }
    }

    /// Notes that an element moved.
    fn moved(&self) {
        self.moves.set(self.moves.get().wrapping_add(1));
    }

    /// Checks the depth of `child`, just inserted, against the limit.
    fn placed(&self, child: Option<Handle>) {
        if self.limits.depth == usize::MAX {
            return;
        }
        let Some(child) = child else {
            return;
        };
        let depth = self.depth_of(child).saturating_sub(IMPLIED);
        if depth > self.limits.depth {
            self.refuse(Refused::Depth(depth));
        }
    }

    /// How many elements the path from the root to `node` holds, `node`
    /// included, from the nearest ancestor whose depth is still known.
    ///
    /// Depths are remembered only for nodes attached to the document: an
    /// element built inside a detached one, as the adoption agency does,
    /// is worked out again once attached.
    fn depth_of(&self, node: Handle) -> usize {
        let moves = self.moves.get();
        let html = self.sink.0.borrow();
        let mut depths = self.depths.borrow_mut();
        let mut path = self.path.borrow_mut();
        path.clear();
        let mut depth = 0;
        let mut attached = false;
        let mut next = Some(node);
        while let Some(id) = next {
            if let Some(placed) = depths.get(&id)
                && placed.moves == moves
            {
                depth = placed.depth;
                attached = true;
                break;
            }
            let Some(current) = html.tree.get(id) else {
                break;
            };
            path.push(id);
            next = current.parent().map(|parent| parent.id());
            if next.is_none() {
                attached = id == html.tree.root().id();
            }
        }
        self.walk(path.len());
        for &id in path.iter().rev() {
            if html
                .tree
                .get(id)
                .is_some_and(|node| node.value().is_element())
            {
                depth += 1;
            }
            if attached {
                depths.insert(id, Placed { depth, moves });
            }
        }
        depth
    }
}

/// The node `child` inserts, if it is not text.
fn node(child: &NodeOrText<Handle>) -> Option<Handle> {
    match child {
        NodeOrText::AppendNode(node) => Some(*node),
        NodeOrText::AppendText(_) => None,
    }
}

impl TreeSink for Counting {
    type Handle = Handle;
    type Output = Html;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Html {
        self.sink.finish()
    }

    fn parse_error(&self, msg: Cow<'static, str>) {
        self.sink.parse_error(msg);
    }

    fn get_document(&self) -> Handle {
        self.walk(1);
        self.sink.get_document()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> Ref<'a, QualName> {
        self.walk(1);
        self.sink.elem_name(target)
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        self.create(1 + attrs.len());
        if formatting(&name) {
            self.formatting.set(self.formatting.get() + 1);
            self.formatting_attributes
                .set(self.formatting_attributes.get().saturating_add(attrs.len()));
        }
        self.sink.create_element(name, attrs, flags)
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        self.create(1);
        self.sink.create_comment(text)
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Handle {
        self.create(1);
        self.sink.create_pi(target, data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.walk(1);
        self.moving(&child);
        let inserted = node(&child);
        self.sink.append(parent, child);
        self.placed(inserted);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        self.walk(1);
        self.moving(&child);
        let inserted = node(&child);
        self.sink
            .append_based_on_parent_node(element, prev_element, child);
        self.placed(inserted);
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        public_id: StrTendril,
        system_id: StrTendril,
    ) {
        self.walk(1);
        self.sink
            .append_doctype_to_document(name, public_id, system_id);
    }

    fn mark_script_already_started(&self, node: &Handle) {
        self.sink.mark_script_already_started(node);
    }

    fn pop(&self, node: &Handle) {
        self.walk(1);
        self.sink.pop(node);
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        self.walk(1);
        self.sink.get_template_contents(target)
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        self.walk(1);
        self.sink.same_node(x, y)
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.sink.set_quirks_mode(mode);
    }

    fn append_before_sibling(&self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        self.walk(1);
        self.moving(&new_node);
        let inserted = node(&new_node);
        self.sink.append_before_sibling(sibling, new_node);
        self.placed(inserted);
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        // Each attribute is looked up, and inserted in order, among the ones
        // the element already has.
        let existing = self
            .sink
            .0
            .borrow()
            .tree
            .get(*target)
            .and_then(|node| node.value().as_element())
            .map_or(0, |element| element.attrs.len());
        self.create(attrs.len());
        self.walk(attrs.len().saturating_mul(existing + 1));
        self.sink.add_attrs_if_missing(target, attrs);
    }

    fn associate_with_form(
        &self,
        target: &Handle,
        form: &Handle,
        nodes: (&Handle, Option<&Handle>),
    ) {
        self.walk(1);
        self.sink.associate_with_form(target, form, nodes);
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.walk(1);
        self.moved();
        self.sink.remove_from_parent(target);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let children = self
            .sink
            .0
            .borrow()
            .tree
            .get(*node)
            .map_or(0, |node| node.children().count());
        self.walk(1 + children);
        self.moved();
        self.sink.reparent_children(node, new_parent);
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        self.walk(1);
        self.sink.is_mathml_annotation_xml_integration_point(handle)
    }

    fn set_current_line(&self, line_number: u64) {
        self.sink.set_current_line(line_number);
    }

    fn allow_declarative_shadow_roots(&self, intended_parent: &Handle) -> bool {
        self.sink.allow_declarative_shadow_roots(intended_parent)
    }

    fn attach_declarative_shadow(
        &self,
        location: &Handle,
        template: &Handle,
        attrs: &[Attribute],
    ) -> bool {
        self.sink
            .attach_declarative_shadow(location, template, attrs)
    }

    fn maybe_clone_an_option_into_selectedcontent(&self, option: &Handle) {
        self.sink.maybe_clone_an_option_into_selectedcontent(option);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fmt::Write as _;

    /// `count` pieces, each written by `piece` from its index.
    fn pieces(count: usize, piece: impl Fn(&mut String, usize)) -> String {
        (0..count).fold(String::new(), |mut out, at| {
            piece(&mut out, at);
            out
        })
    }

    /// `count` distinct attributes, each with a space before it.
    fn attributes(count: usize) -> String {
        pieces(count, |out, at| {
            let _ = write!(out, " a{at}");
        })
    }

    /// `body`, followed by `unit` until it is at least `bytes` long.
    fn fill(mut body: String, unit: &str, bytes: usize) -> String {
        while body.len() < bytes {
            body.push_str(unit);
        }
        body
    }

    /// The document html5ever's own driver builds from `text` in one piece,
    /// with the options [`build`] uses.
    fn in_one_piece(text: &str) -> Html {
        use html5ever::tendril::TendrilSink;

        let options = html5ever::ParseOpts {
            tree_builder: TreeBuilderOpts {
                scripting_enabled: false,
                ..TreeBuilderOpts::default()
            },
            ..html5ever::ParseOpts::default()
        };
        html5ever::parse_document(HtmlTreeSink::new(Html::new_document()), options).one(text)
    }

    /// Proves the guarded parse builds the tree html5ever builds when given
    /// the whole body at once, although it feeds the body in pieces.
    ///
    /// The crate's readers get this tree, so a difference would be a page
    /// read differently from before, not a count gone wrong: a character, a
    /// character reference, a `\r\n` or a tag cut in two at a piece's edge.
    #[test]
    fn the_tree_is_the_one_built_from_the_whole_body() {
        let mut long = String::from("<!DOCTYPE html><title>caf\u{e9}</title><body>");
        let mut item = 0;
        while long.len() < 3 * CHUNK {
            item += 1;
            let _ = write!(
                long,
                "<p class=\"n{item}\">\u{65e5}\u{672c} &amp; &eacute; \u{1f600}\r\n\
                 <a href=\"/{item}?a=1&amp;b=2\">x</a><!-- c --><script>if (a<b) {{}}</script>"
            );
        }
        let mut cases = vec![long];
        // A character of two, three and four bytes across the first edge.
        for character in ["\u{e9}", "\u{65e5}", "\u{1f600}"] {
            cases.push(format!("<p>{}{character}</p>", "a".repeat(CHUNK - 4)));
        }
        // A tag, a reference and a line ending across it.
        cases.push(format!("{}<div class=\"x\">y</div>", "a".repeat(CHUNK - 5)));
        cases.push(format!("<p>{}&amp;</p>", "a".repeat(CHUNK - 5)));
        cases.push(format!("<pre>{}\r\nz</pre>", "a".repeat(CHUNK - 6)));
        for (at, text) in cases.iter().enumerate() {
            assert_eq!(
                parse(text).html(),
                in_one_piece(text).html(),
                "case {at} is built differently"
            );
        }
    }

    /// Proves work the parser does away from the tree is counted: shapes the
    /// scan this module replaced admitted, each costing the parser from a
    /// fifth of a second to half a minute, are refused, while ordinary uses
    /// of the same elements are not.
    ///
    /// * The parser compares each new formatting element with every entry on
    ///   its list of active formatting elements of the same name, cloning and
    ///   sorting both attribute lists. Five hundred `<b id>` left open and
    ///   then `<b id=x></b>` over and over took 1.7 s for 1 MB in a release
    ///   build; one `<b>` with ten thousand attributes and then `<b></b>`
    ///   over and over took 32 s.
    /// * Five hundred distinct `<b>` with fifty attributes each, closed by a
    ///   block and re-created, attributes and all, in each paragraph after it:
    ///   0.8 s for 100 KB. The scan counted the elements, not the attributes.
    /// * Every `<body>` after the first adds its attributes to the one
    ///   `<body>`, each looked up among the ones already there: thirty
    ///   thousand took 0.18 s, growing with the square.
    ///
    /// Each is kept small enough to parse in a few seconds in a debug build
    /// should the guard let it through, so the test fails on the outcome.
    #[test]
    fn work_the_parser_does_away_from_the_tree_is_counted() {
        let open_bold = pieces(500, |out, id| {
            let _ = write!(out, "<b id={id}>");
        });
        let bold_with_attributes = pieces(500, |out, id| {
            let _ = write!(out, "<b id={id}{}>", attributes(50));
        });
        let admitted = [
            (
                "formatting elements compared with five hundred open",
                fill(open_bold, "<b id=x></b>", 300_000),
            ),
            (
                "formatting elements compared with one of a thousand attributes",
                fill(format!("<b{}>", attributes(1_000)), "<b></b>", 60_000),
            ),
            (
                "re-created elements' attributes",
                format!("<div>{bold_with_attributes}</div>{}", "<p>x</p>".repeat(30)),
            ),
            (
                "attributes added to <body> again and again",
                format!(
                    "<body>{}",
                    pieces(30_000, |out, at| {
                        let _ = write!(out, "<body a{}>", 30_000 - at);
                    })
                ),
            ),
            (
                "a tag with eight thousand attributes",
                format!("<p{}>", attributes(8_000)),
            ),
            (
                "the same after a script holding a quote",
                format!("<script>a<b x=\"</script><p{}>", attributes(8_000)),
            ),
            (
                "the same after a CDATA section in SVG",
                format!("<svg><![CDATA[<b x=\"]]></svg><p{}>", attributes(8_000)),
            ),
        ]
        .into_iter()
        .filter_map(|(shape, body)| {
            let outcome = guarded(&body, 512).map(|_| ());
            (!matches!(outcome, Err(Refused::Walks | Refused::Rebuilds)))
                .then(|| format!("{shape}: {outcome:?}"))
        })
        .collect::<Vec<_>>();
        assert!(
            admitted.is_empty(),
            "parsed rather than refused, though the parser spends seconds on them: {}",
            admitted.join("; ")
        );
    }

    /// Proves ordinary uses of the elements and attributes the test above
    /// builds costly pages from are parsed: links, formatting, repeated
    /// `<html>` and `<body>` attributes, a long SVG path, an inline image, and
    /// a script whose text the attribute reading takes for a tag.
    #[test]
    fn ordinary_uses_of_the_same_markup_are_parsed() {
        let numbers = pieces(5_000, |out, at| {
            let _ = write!(out, " {at}.5");
        });
        for (shape, body) in [
            (
                "a link in every item",
                fill(
                    String::new(),
                    "<li><a href=\"/x\" class=\"y\">x</a></li>",
                    300_000,
                ),
            ),
            (
                "a bold with attributes, then many bolds",
                fill(format!("<b{}>", attributes(20)), "<b></b>", 300_000),
            ),
            (
                "attributes on <html> and <body> written twice",
                "<html lang=en><body class=a><html dir=ltr><body id=b><p>x</p>".to_owned(),
            ),
            (
                "an SVG path of five thousand numbers",
                format!("<svg><path d=\"M{numbers}\"/></svg>"),
            ),
            (
                "an inline image of 200 KB",
                format!(
                    "<img src=\"data:image/png;base64,{}\">",
                    "A".repeat(200_000)
                ),
            ),
            (
                "a script comparing, then five hundred words",
                format!("<script>if (a<b) {}</script>", "word ".repeat(500)),
            ),
        ] {
            let outcome = guarded(&body, 512).map(|_| ());
            assert!(outcome.is_ok(), "{shape}: {outcome:?}");
        }
    }

    /// The tokenizer's sink for [`compared`]: the tree builder, with the
    /// number of attributes on every tag the tokenizer reads recorded.
    struct Recorder {
        /// The tree builder.
        builder: TreeBuilder<Handle, HtmlTreeSink>,
        /// The attributes each tag carried, in order.
        attributes: RefCell<Vec<usize>>,
    }

    impl TokenSink for Recorder {
        type Handle = Handle;

        fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<Handle> {
            if let Token::TagToken(tag) = &token {
                self.attributes.borrow_mut().push(tag.attrs.len());
            }
            self.builder.process_token(token, line_number)
        }

        fn end(&self) {
            self.builder.end();
        }

        fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
            self.builder
                .adjusted_current_node_present_but_not_in_html_namespace()
        }
    }

    /// The steps [`Attributes`] must charge at least for `text`: for every tag
    /// the tokenizer read, raw text and CDATA decided by the tree builder, a
    /// step per earlier attribute for each attribute past [`FREE_ATTRIBUTES`].
    fn compared(text: &str) -> usize {
        let options = TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        };
        let recorder = Recorder {
            builder: TreeBuilder::new(HtmlTreeSink::new(Html::new_document()), options),
            attributes: RefCell::default(),
        };
        let tokenizer = Tokenizer::new(recorder, TokenizerOpts::default());
        let input = BufferQueue::default();
        input.push_back(StrTendril::from_slice(text));
        while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
        tokenizer.end();
        tokenizer
            .sink
            .attributes
            .borrow()
            .iter()
            .map(|&count| (FREE_ATTRIBUTES + 1..=count).sum::<usize>())
            .sum()
    }

    /// The pieces [`every_attribute_comparison_the_tokenizer_makes_is_charged`]
    /// builds documents from: what decides whether the tokenizer is reading a
    /// tag's attributes, a value, a comment, raw text or a CDATA section.
    const PIECES: &[&str] = &[
        "<div",
        "<p",
        "</x",
        "<p>",
        "</p>",
        "<svg>",
        "</svg>",
        "<math>",
        "<![CDATA[",
        "]]>",
        "<script>",
        "</script>",
        "<style>",
        "</style>",
        "<textarea>",
        "</textarea>",
        "<title>",
        "</title>",
        "<xmp>",
        "</xmp>",
        "<iframe>",
        "</iframe>",
        "<noscript>",
        "</noscript>",
        "<template>",
        "<plaintext>",
        "<!--",
        "-->",
        "--!>",
        "<!-->",
        "<!DOCTYPE html>",
        "<?x",
        "</",
        "<",
        ">",
        "/",
        "/>",
        "=",
        "\"",
        "'",
        " ",
        "\n",
        "x=\"",
        "x='",
        "a",
        "<table>",
        "<select>",
    ];

    /// What the tree builder may make raw text or a CDATA section.
    const CONTEXTS: &[&str] = &[
        "<script>",
        "<style>",
        "<textarea>",
        "<title>",
        "<xmp>",
        "<iframe>",
        "<noembed>",
        "<noframes>",
        "<svg><![CDATA[",
        "<math><![CDATA[",
        "<svg><title>",
        "",
    ];

    /// What opens a state the reading could stay in past the point where the
    /// tokenizer returns to markup.
    const SKIPPING: &[&str] = &[
        "<b x=\"",
        "<b x='",
        "a<b x=\"",
        "<!--",
        "<!x",
        "<?x",
        "</ x",
        "<![CDATA[",
        "<!DOCTYPE x \"",
    ];

    /// Where the tokenizer may return to markup.
    const CLOSERS: &[&str] = &[
        "</script>",
        "</style>",
        "</textarea>",
        "</title>",
        "</xmp>",
        "</iframe>",
        "</noembed>",
        "</noframes>",
        "]]>",
        "</svg>",
        "-->",
        ">",
        "\"",
        "'",
    ];

    /// Tags a run of attributes is written into.
    const OPENERS: &[&str] = &["<p", "<div", "</x", "<svg><path", "<p x=\">\""];

    /// Appends a run of attributes past [`FREE_ATTRIBUTES`], named for `run`,
    /// and the `>` that ends a tag they are read in: the tokenizer drops a tag
    /// the body ends inside, so it would report no attributes for one left
    /// open, though it compared them all.
    fn attribute_run(doc: &mut String, run: usize) {
        for at in 0..FREE_ATTRIBUTES + 30 {
            let _ = write!(doc, " r{run}n{at}");
        }
        doc.push('>');
    }

    /// Proves every comparison the tokenizer makes between a tag's attributes
    /// is charged, whatever the tree builder decides is raw text.
    ///
    /// The reading runs ahead of the tokenizer and cannot know that a
    /// `<script>` holds raw text, or that `<![CDATA[` in SVG opens a section,
    /// so it follows every state the tokenizer may be in. Were it to settle on
    /// one, a quote inside a script's text would have it read the tags after
    /// the script as a value, and a tag of fifty thousand attributes there
    /// would cost the tokenizer seconds uncharged. So half the generated
    /// documents mix [`PIECES`] with runs of attributes at random, and half
    /// put one together on purpose: something the tree builder may make raw,
    /// a state the reading could stay in, a place the tokenizer may return to
    /// markup, and a tag of many attributes, with the odd piece between. The
    /// charge for each is compared with what the tokenizer, driven by the real
    /// tree builder, read. A failure prints the shortest document found.
    #[test]
    fn every_attribute_comparison_the_tokenizer_makes_is_charged() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut below = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % u64::try_from(bound).unwrap_or(u64::MAX)).unwrap_or(0)
        };
        let mut run = 0;
        let mut short = Vec::new();
        for document in 0..2_000 {
            let mut doc = String::new();
            if document % 2 == 0 {
                for _ in 0..2 + below(20) {
                    if below(5) == 0 {
                        run += 1;
                        attribute_run(&mut doc, run);
                    } else {
                        doc.push_str(PIECES[below(PIECES.len())]);
                    }
                }
            } else {
                for set in [CONTEXTS, SKIPPING, CLOSERS, OPENERS] {
                    for _ in 0..below(3).saturating_sub(1) {
                        doc.push_str(PIECES[below(PIECES.len())]);
                    }
                    doc.push_str(set[below(set.len())]);
                }
                run += 1;
                attribute_run(&mut doc, run);
            }
            let whole = Attributes::new().read(doc.as_bytes());
            let cut = below(doc.len() + 1);
            let mut halves = Attributes::new();
            let in_halves =
                halves.read(&doc.as_bytes()[..cut]) + halves.read(&doc.as_bytes()[cut..]);
            assert_eq!(whole, in_halves, "read whole and in two pieces: {doc:?}");
            assert_eq!(
                whole,
                Attributes::new().read_slowly(doc.as_bytes()),
                "read quickly and a byte at a time: {doc:?}"
            );
            let spent = compared(&doc);
            if whole < spent {
                short.push((doc, whole, spent));
            }
        }
        if let Some((doc, charged, spent)) = short.iter().min_by_key(|(doc, _, _)| doc.len()) {
            panic!(
                "{} generated documents are charged less than the tokenizer compares; the \
                 shortest, charged {charged} for {spent}: {doc:?}",
                short.len()
            );
        }
    }

    /// Proves elements the parser built and then detached are counted as deep
    /// as they were built: a `<frameset>` replaces the `<body>`, which keeps
    /// what was built inside it.
    #[test]
    fn a_detached_tree_counts_as_deep_as_it_was_built() {
        let spans = format!("{}<frameset>", "<span>".repeat(600));
        assert_eq!(depth(spans.as_bytes()), 600);
        assert_eq!(guarded(&spans, 512).map(|_| ()), Err(Refused::Depth(513)));
    }
}
