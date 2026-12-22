//! The canonical form of a URL a program outside this crate compares URLs
//! by, and the query keys a crawl drops from every request it queues.
//!
//! # Why this module exists
//!
//! `canonical.rs` decides when two spellings of a URL are one download,
//! and keeps that rule to what never names another resource. Two more
//! things are true of nearly every site and not of all of them: a
//! `utm_*` parameter (`utm_source`, `utm_campaign`, …) only says where a
//! visitor came from, and a site may have tracking keys of its own
//! (`ref`, `fbclid`) that change nothing about the page. A crawl that
//! keeps them fetches one page once per campaign that linked it, and a
//! program storing what it found keeps one row per spelling.
//!
//! So this module adds that one rule on top of `canonical.rs`, once:
//!
//! - [`canonical`] is the URL as the duplicate filter sees it, with the
//!   `utm_*` keys and the keys a caller names removed. It is what
//!   [`Request::fingerprint`](crate::request::Request::fingerprint) hashes
//!   (with no keys named) and what a program storing URLs, the service's
//!   item `url`s among them, writes, with the keys its crawl strips.
//! - [`strip_query`] removes the same keys from a URL in place and leaves
//!   everything else as it was. The engine runs it on every request it
//!   queues, with [`Settings::strip_query`](crate::settings::Settings),
//!   so a stripped key is never fetched, stored in the queue, or seen by
//!   the duplicate filter.
//!
//! # What a key is
//!
//! A parameter's key is the text before its first `=`, compared byte for
//! byte as the URL holds it: `utm_source=x` and `utm_source` are both the
//! key `utm_source`, and `UTM_SOURCE` is not a `utm_*` key. Nothing is
//! decoded, for the reason `canonical.rs` gives.

use ::url::Url;

/// The prefix of the query keys every crawl drops: Google Analytics'
/// campaign parameters, which say where a visitor came from and never
/// which page it asked for.
pub const TRACKING_PREFIX: &str = "utm_";

/// `url` as two spellings of one page compare equal: canonicalised as the
/// duplicate filter canonicalises it (the scheme and host lower-cased, the
/// default port, the fragment and the user name and password dropped, the
/// query sorted, see `canonical.rs`), with every `utm_*` key and every key
/// in `strip` removed. An empty query left behind goes too.
///
/// ```
/// use scratchy::reexports::url::Url;
///
/// # fn main() -> Result<(), scratchy::reexports::url::ParseError> {
/// let url = Url::parse("HTTPS://Example.com:443/a?b=2&utm_source=x&ref=y&a=1#top")?;
/// let canonical = scratchy::url::canonical(&url, &["ref".to_owned()]);
/// assert_eq!(canonical.as_str(), "https://example.com/a?a=1&b=2");
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn canonical(url: &Url, strip: &[String]) -> Url {
    let mut url = url.clone();
    crate::canonical::canonicalize(&mut url);
    strip_query(&mut url, strip);
    url
}

/// Removes every query parameter of `url` whose key starts with
/// [`TRACKING_PREFIX`] or is one of `strip`, keeping the others in the
/// order they were in, and the query itself when none is left.
pub fn strip_query(url: &mut Url, strip: &[String]) {
    let Some(query) = url.query() else {
        return;
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|parameter| !is_stripped(parameter, strip))
        .collect();
    if kept.len() == query.split('&').count() {
        return;
    }
    let kept = kept
        .into_iter()
        .filter(|parameter| !parameter.is_empty())
        .collect::<Vec<_>>()
        .join("&");
    if kept.is_empty() {
        url.set_query(None);
    } else {
        // Already encoded, as `query()` handed it out; `%` is not in the set
        // `set_query` encodes, so nothing is encoded twice.
        url.set_query(Some(&kept));
    }
}

/// Whether the query parameter `parameter` is one [`strip_query`] removes.
fn is_stripped(parameter: &str, strip: &[String]) -> bool {
    let key = parameter.split_once('=').map_or(parameter, |(key, _)| key);
    !key.is_empty() && (key.starts_with(TRACKING_PREFIX) || strip.iter().any(|named| named == key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Result;

    /// Proves the tracking keys and the named ones go, whatever their
    /// place, and every other parameter stays as it was written.
    #[test]
    fn strip_query_removes_tracking_and_named_keys_only() -> Result<()> {
        let strip = ["ref".to_owned()];
        for (query, expected) in [
            ("a=1&utm_source=x&b=2", Some("a=1&b=2")),
            ("utm_medium&ref=feed", None),
            ("refer=1&ref", Some("refer=1")),
            ("UTM_SOURCE=x", Some("UTM_SOURCE=x")),
            ("b=2&a=1", Some("b=2&a=1")),
        ] {
            let mut url = Url::parse(&format!("https://example.com/p?{query}"))?;
            strip_query(&mut url, &strip);
            assert_eq!(url.query(), expected, "{query}");
        }
        Ok(())
    }

    /// Proves the canonical form is the duplicate filter's with the
    /// stripped keys gone, and that canonicalising twice changes nothing.
    #[test]
    fn canonical_is_the_fingerprints_form_without_the_stripped_keys() -> Result<()> {
        let url = Url::parse("HTTP://Example.COM:80/p?z=1&utm_campaign=c&a=2#frag")?;
        let once = canonical(&url, &[]);
        assert_eq!(once.as_str(), "http://example.com/p?a=2&z=1");
        assert_eq!(canonical(&once, &[]), once);
        Ok(())
    }
}
