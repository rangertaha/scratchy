//! What is read from a response's body once and shared by every reader of
//! it: the text the body decodes to, and the tree the guarded parse built.
//!
//! # Why this module exists
//!
//! Each reader of a page used to decode and parse its body for itself. The
//! meta-refresh middleware parsed every page, the spider then parsed it
//! again, and Readability, for the main text, decoded the body a third time
//! and parsed it with a DOM of its own: 3.87 HTML parses per page in
//! `make bench`, where one is all a page needs. The body was decoded from
//! its charset by each of them too.
//!
//! So a response carries one [`Shared`] slot, which every clone of it shares
//! (a clone is how a response reaches the blocking pool, and how the
//! middleware hands it on to the spider): the decoded text, decoded the
//! first time any reader asks, and the outcome of the guarded parse, which
//! `markup::parse` takes before parsing and every read through `markup::read`
//! puts back. A second reader of a page, now or added later, finds the tree
//! already built rather than building it again.
//!
//! # Keyed by what it was read from
//!
//! `Response::body` and its headers are public fields a caller may replace.
//! What the slot holds is therefore kept with the body it was read from (the
//! buffer, compared by address and length, and held so it cannot be freed
//! and another allocated in its place) and the encoding it was decoded with:
//! a response whose body or charset changed reads its new body afresh.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use encoding_rs::Encoding;
use scraper::Html;

/// What the guarded parse made of a body, kept for its next reader.
pub(crate) enum Parsed {
    /// The tree, which the next reader takes and, reading through
    /// `markup::read`, puts back.
    Document(Html),
    /// The nesting guard refused the body; kept so another reader is refused
    /// at once rather than by parsing it again.
    TooDeep,
}

/// The slot every clone of a response shares.
#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Readings>>);

/// What a [`Shared`] holds.
#[derive(Default)]
struct Readings {
    /// What the rest was read from; `None` until something was.
    from: Option<ReadFrom>,
    /// The body decoded.
    text: Option<Arc<str>>,
    /// The guarded parse's outcome.
    parsed: Option<Parsed>,
}

/// A body and the encoding it is decoded with.
#[derive(Clone)]
pub(crate) struct ReadFrom {
    body: Bytes,
    encoding: &'static Encoding,
}

impl ReadFrom {
    /// `body`, decoded with `encoding`.
    pub(crate) fn new(body: Bytes, encoding: &'static Encoding) -> Self {
        Self { body, encoding }
    }

    fn same(&self, other: &Self) -> bool {
        self.body.as_ptr() == other.body.as_ptr()
            && self.body.len() == other.body.len()
            && self.encoding == other.encoding
    }
}

impl Shared {
    /// The slot, emptied first when what it holds was read from another
    /// body or encoding than `key`.
    fn slot(&self, key: &ReadFrom) -> MutexGuard<'_, Readings> {
        // A panic while the slot was held left nothing half written: each
        // write below is one assignment.
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !slot.from.as_ref().is_some_and(|from| from.same(key)) {
            *slot = Readings {
                from: Some(key.clone()),
                text: None,
                parsed: None,
            };
        }
        slot
    }

    /// The body of `key` decoded: decoded here the first time, outside the
    /// lock, and shared after. `decode` also sniffs a byte order mark, which
    /// overrides the label, and never fails: undecodable bytes become U+FFFD.
    pub(crate) fn text(&self, key: &ReadFrom) -> Arc<str> {
        if let Some(text) = &self.slot(key).text {
            return Arc::clone(text);
        }
        let (decoded, _, _) = key.encoding.decode(&key.body);
        let text: Arc<str> = Arc::from(decoded);
        // Two readers decoding at once each keep a whole text; the second
        // to finish replaces the first's, which is the same text.
        self.slot(key).text = Some(Arc::clone(&text));
        text
    }

    /// The guarded parse's outcome for `key`, if one is kept: a tree is
    /// taken (its reader owns it now), a refusal stays.
    pub(crate) fn take_parsed(&self, key: &ReadFrom) -> Option<Parsed> {
        let mut slot = self.slot(key);
        match slot.parsed.take() {
            Some(Parsed::TooDeep) => {
                slot.parsed = Some(Parsed::TooDeep);
                Some(Parsed::TooDeep)
            }
            taken => taken,
        }
    }

    /// Keeps `parsed` as the guarded parse's outcome for `key`.
    pub(crate) fn keep_parsed(&self, key: &ReadFrom, parsed: Parsed) {
        self.slot(key).parsed = Some(parsed);
    }
}

/// A body's text as a reader on the blocking pool is given it: what to
/// decode, and the slot the decoded text is shared through. Owned, so it
/// goes where the work goes.
pub(crate) struct TextSource {
    pub(crate) key: ReadFrom,
    pub(crate) shared: Shared,
}

impl TextSource {
    /// The body decoded, once for every reader ([`Shared::text`]).
    pub(crate) fn text(&self) -> Arc<str> {
        self.shared.text(&self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use encoding_rs::{UTF_8, WINDOWS_1252};

    /// Proves the text is decoded once for one body and encoding, and afresh
    /// for another body or another encoding.
    #[test]
    fn the_text_is_kept_for_the_body_and_encoding_it_was_decoded_from() {
        let shared = Shared::default();
        let body = Bytes::from_static(b"caf\xe9");
        let latin = ReadFrom::new(body.clone(), WINDOWS_1252);
        let first = shared.text(&latin);
        assert_eq!(&*first, "caf\u{e9}");
        assert!(Arc::ptr_eq(&first, &shared.text(&latin)), "decoded once");

        let utf8 = shared.text(&ReadFrom::new(body, UTF_8));
        assert_eq!(&*utf8, "caf\u{fffd}", "another encoding decodes again");

        let other = shared.text(&ReadFrom::new(Bytes::from_static(b"tea"), UTF_8));
        assert_eq!(&*other, "tea", "another body decodes again");
    }

    /// Proves a kept tree is taken by one reader, a refusal stays for every
    /// reader, and neither is handed out for another body.
    #[test]
    fn a_tree_is_taken_and_a_refusal_stays() {
        let shared = Shared::default();
        let key = ReadFrom::new(Bytes::from_static(b"<p>x"), UTF_8);
        shared.keep_parsed(&key, Parsed::Document(Html::new_document()));
        assert!(matches!(
            shared.take_parsed(&key),
            Some(Parsed::Document(_))
        ));
        assert!(shared.take_parsed(&key).is_none(), "taken");

        shared.keep_parsed(&key, Parsed::TooDeep);
        assert!(matches!(shared.take_parsed(&key), Some(Parsed::TooDeep)));
        assert!(matches!(shared.take_parsed(&key), Some(Parsed::TooDeep)));

        let other = ReadFrom::new(Bytes::from_static(b"<p>y"), UTF_8);
        assert!(shared.take_parsed(&other).is_none());
    }
}
