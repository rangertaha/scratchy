//! Text read out of a fragment of markup: [`markup_to_text`].
//!
//! # Why this module exists
//!
//! A fragment of HTML inside text (a feed entry's title or summary, a
//! JSON-LD `description`, a value an extractor's `strip_html` is given) was
//! turned into its words by hand in two places, and the two drifted. The
//! feed's took every `<` for the start of a tag, so a title such as
//! `S&P 500 < 4,000 for the first time <b>today</b>` lost everything
//! between the `<` and the next `>`; `strip_html` read a bare `<` as text
//! but decoded seven entities by name, so `&rsquo;`, `&#8217;`, `&mdash;`
//! and every other came out raw. One function now does it for both, and
//! `tests/it/one_markup_text.rs` fails on a tag state or an entity chain
//! written by hand anywhere else.
//!
//! # Not a parse
//!
//! A fragment's words are all its callers want: a tree would be built for
//! nothing, and a parse of markup nested deep costs the square of its
//! depth. A tag is everything from a `<` that opens one to the next `>`.

/// `markup` with every tag taken out, every HTML entity decoded and runs of
/// whitespace one space, trimmed.
///
/// A `<` opens a tag only when a letter, `/`, `!` or `?` follows it, as
/// HTML's tokenizer reads it in its data state; any other `<` is the
/// character itself (`5 < 10`, `<3`). A tag between two words parts them,
/// but not a word from the stop after it (`<b>run</b>.` is `run.`).
/// Entities are decoded after the tags are taken out, so an escaped
/// `&lt;b&gt;` is the text `<b>`, never a tag.
#[must_use]
pub fn markup_to_text(markup: &str) -> String {
    let mut words = String::with_capacity(markup.len());
    let mut in_tag = false;
    // A tag was taken out since the last character kept.
    let mut parted = false;
    let mut chars = markup.chars().peekable();
    while let Some(c) = chars.next() {
        if in_tag {
            in_tag = c != '>';
            continue;
        }
        if c == '<' && chars.peek().is_some_and(|&next| opens_tag(next)) {
            in_tag = true;
            parted = true;
            continue;
        }
        if parted && !is_stop(c) {
            words.push(' ');
        }
        parted = false;
        words.push(c);
    }
    html_escape::decode_html_entities(&words)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a `<` followed by `next` opens a tag (a start or end tag, a
/// comment, a doctype or a processing instruction).
fn opens_tag(next: char) -> bool {
    next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?')
}

/// Whether `c` ends a clause, and so follows its word with no space.
fn is_stop(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')')
}

#[cfg(test)]
mod tests {
    use super::markup_to_text;

    /// Proves a bare `<` is text, a tag parts words, and every entity is
    /// decoded.
    #[test]
    fn markup_becomes_its_words() {
        for (markup, text) in [
            ("<p>Fish &amp; <b>chips</b></p>", "Fish & chips"),
            (
                "S&amp;P 500 < 4,000 for the first time <b>today</b>",
                "S&P 500 < 4,000 for the first time today",
            ),
            ("Heart <3 this recipe", "Heart <3 this recipe"),
            ("a<b", "a"),
            ("x <= y</p>", "x <= y"),
            ("<!-- note -->kept<?php ?>", "kept"),
            ("1 &lt; 2 <", "1 < 2 <"),
            ("&lt;b&gt;bold&lt;/b&gt;", "<b>bold</b>"),
            (
                "It&#8217;s &rsquo;s &mdash; caf&eacute; &#x27;",
                "It’s ’s — café '",
            ),
            ("one<br>two", "one two"),
            ("<b>run</b>.", "run."),
            ("a&nbsp;&nbsp; b", "a b"),
        ] {
            assert_eq!(markup_to_text(markup), text, "{markup:?}");
        }
    }
}
