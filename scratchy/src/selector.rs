//! Thin conveniences over the [`scraper`] crate for CSS selection.
//!
//! # Where this fits in the crawl
//!
//! Spiders parse a `Response` into an `Html` document (see `response.rs`)
//! and then pick elements out of it with CSS selectors. `scraper` provides
//! the parser and the selector engine; this module only smooths two rough
//! edges so spider code stays short.
//!
//! First, `Selector::parse` returns its own error type that does not convert
//! into the crate `Error`, so `css` wraps it and lets spiders use `?`.
//! Second, `ElementRef` gives text as an iterator of fragments and attributes
//! as borrowed `&str`, and `ElementExt` adds the owned, trimmed versions that
//! are almost always what a spider wants to store.
//!
//! # Re-exports
//!
//! `ElementRef`, `Html`, and `Selector` are re-exported with `pub use` so
//! that users import everything selector-related from one place and do not
//! need `scraper` as a direct dependency of their own crate.
//!
//! # Read next
//!
//! `response.rs` for `Response::base_in`, which uses both helpers,
//! `linkextractor.rs` for another user of `css`, and `spiders` for complete
//! examples.

pub use scraper::{ElementRef, Html, Selector};

use crate::error::{Error, Result};

/// Parses a CSS selector, converting the error into the crate [`Error`].
///
/// Selectors are usually literals, so the error only ever signals a typo in
/// the spider source, but the framework still reports it through the normal
/// `Result` path rather than panicking.
pub fn css(selector: &str) -> Result<Selector> {
    // `map_err` transforms the error half of a `Result` and leaves `Ok`
    // untouched. The closure turns the `scraper` error into a `String`,
    // because `Error::Selector` stores a message rather than the foreign type
    // (which would leak `scraper`'s internals into the public API).
    Selector::parse(selector).map_err(|err| Error::Selector(err.to_string()))
}

/// Extra accessors for selected elements.
///
/// This is an "extension trait": Rust does not allow adding inherent methods
/// to a type from another crate, but it does allow defining a trait and
/// implementing it for that type. Callers must have the trait in scope
/// (`use scratchy::selector::ElementExt`) for the methods to be visible.
pub trait ElementExt {
    /// All descendant text joined and trimmed.
    ///
    /// For `<a> hi <b>there</b> </a>` this returns `hi there`.
    ///
    /// Every text node below the element, including what a `<template>`
    /// inside it holds, which a browser keeps out of the page: this reads the
    /// element a spider author selected, as they selected it, as
    /// [`Html::select`] finds what a template holds when asked to. The crate's
    /// own readers leave template contents out; a `linkextractor::Link`'s
    /// `text` is one.
    fn inner_text(&self) -> String;

    /// An attribute value as an owned string.
    ///
    /// Owned rather than borrowed so the result can outlive the parsed
    /// document, for example when pushed into an `Item`.
    fn attr_string(&self, name: &str) -> Option<String>;
}

/// The implementation for `scraper`'s element handle. The `'_` lifetime
/// means "for an `ElementRef` borrowing a document of any lifetime".
impl ElementExt for ElementRef<'_> {
    /// Concatenates every text node under the element and trims the result.
    fn inner_text(&self) -> String {
        // `text()` yields every text node under the element. `collect` into
        // a `String` concatenates them; the turbofish `::<String>` tells
        // `collect` which type to build. `trim` returns a borrowed slice, so
        // `to_owned` copies it into a fresh `String` to return.
        self.text().collect::<String>().trim().to_owned()
    }

    /// Copies the named attribute out of the element, if it has one.
    fn attr_string(&self, name: &str) -> Option<String> {
        // `attr` returns `Option<&str>`; `map(ToOwned::to_owned)` converts
        // the `Some` case to an owned `String` and passes `None` through.
        // `ToOwned::to_owned` is the function itself passed as the closure.
        self.value().attr(name).map(ToOwned::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves that a class selector finds the element, that `inner_text`
    /// joins nested text and trims the outer whitespace, and that
    /// `attr_string` returns the attribute as an owned value.
    #[test]
    fn selects_text_and_attributes() -> Result<()> {
        let doc = Html::parse_fragment(r#"<a href="/x" class="k"> hi <b>there</b> </a>"#);
        // `select` returns an iterator; `next` takes the first match, and
        // `ok_or_else` turns a missing match into a crate error for `?`.
        let anchor = doc
            .select(&css("a.k")?)
            .next()
            .ok_or_else(|| Error::other("no anchor"))?;
        assert_eq!(anchor.inner_text(), "hi there");
        assert_eq!(anchor.attr_string("href").as_deref(), Some("/x"));
        Ok(())
    }

    /// Proves that a malformed selector is reported as `Error::Selector`
    /// rather than some other variant or a panic.
    #[test]
    fn rejects_bad_selectors() {
        assert!(matches!(css("a[["), Err(Error::Selector(_))));
    }
}
