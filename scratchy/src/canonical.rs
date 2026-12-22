//! URL canonicalisation: the one place that decides when two spellings of a
//! URL are one download.
//!
//! # Why this module exists
//!
//! Two parts of a crawl ask "are these two URLs the same download?":
//! [`Request::fingerprint`](crate::request::Request::fingerprint), which the
//! duplicate filter, the persistent queue, the HTTP cache and the rule
//! spider's link claims all compare, and
//! [`LinkExtractor`](crate::linkextractor::LinkExtractor) with
//! `canonicalize(true)`, whose answer is the URL the crawl then requests.
//!
//! That rule used to be written out twice, and the copies drifted. The
//! extractor's copy was rewritten to keep every byte of the query, while the
//! fingerprint's still decoded the query as a form and encoded it again. The
//! decode is lossy, so `?city=M%FCnchen` and `?city=M%FEnchen`, two Latin-1
//! spellings of two different cities, both became `M\u{FFFD}nchen` and got one
//! fingerprint. Whichever was enqueued second was dropped as a duplicate: a
//! page the crawl was asked for, never fetched, with nothing in the output
//! saying so.
//!
//! So the rule lives here, once. **New code that needs to know whether two
//! URLs are one download calls [`canonicalize`] rather than writing its own
//! normalisation**, which is what keeps the extractor and the fingerprint
//! from disagreeing again.
//!
//! # The rule
//!
//! A canonical form may make two spellings of one resource equal. It must
//! never make two different resources equal, because for the fingerprint
//! that drops a page, and it must never change which resource is requested,
//! because for the extractor the canonical URL is the one fetched.
//!
//! # Why both callers share one function with no options
//!
//! The two callers could have had different needs, and each candidate was
//! checked:
//!
//! - **The fragment.** The fingerprint must ignore it, since it is never
//!   sent to the server. The extractor removes it before this runs, whether
//!   canonicalising or not, because it keeps the fragment on the `Link` and
//!   because removing it needs no assumption about the server. Removing it
//!   here as well costs the extractor nothing and makes "a canonical URL has
//!   no fragment" true for every caller.
//! - **Folding more for the fingerprint.** It is tempting to think the
//!   fingerprint may merge more than the extractor, since it only decides
//!   what to skip, not what to fetch. But skipping a different resource is
//!   exactly the data loss above, so it has to obey the same rule.
//! - **When it runs.** The fingerprint always canonicalises; the extractor
//!   only when asked, because sorting a query assumes the server ignores
//!   parameter order. That is a choice each caller makes about whether to
//!   call this, not a difference in what it does, so it needs no parameter.
//!
//! The two must agree for a structural reason too. The rule spider claims a
//! link by the fingerprint of the URL an extractor hands back, so if the two
//! disagreed about what one download is, a link could be claimed under one
//! answer and filtered under the other.
//!
//! # What changing this does to stored data
//!
//! Fingerprints are persisted: as the key of the `queue_seen` table and a
//! column of the `queue_request` table in `SqliteScheduler`, and as the file names of the
//! HTTP cache. Any change to what this function returns changes the
//! fingerprint of every URL whose canonical string changes, so it must come
//! with a changelog entry saying what an existing database does. The test
//! `fingerprints_are_pinned_because_they_are_persisted` in `request.rs`
//! fails when that is forgotten.
//!
//! Version 3 removed the user name and password. That changed the canonical
//! string of a URL carrying them and of no other URL, so the values stored
//! for every other URL are the ones version 3 computes.
//!
//! Version 4 removed the `utm_*` query keys from the fingerprint
//! (`crate::url::canonical`, which `Request::canonical_url` calls): that
//! changed the fingerprint of a URL carrying one and of no other URL.
//!
//! Version 5 upper-cases the path's percent-escapes, as the query's were:
//! that changed the fingerprint of a URL whose path holds a lower-case
//! escape and of no other URL.
//!
//! # Read next
//!
//! `request.rs` for `canonical_url` and `fingerprint`, `linkextractor.rs` for
//! where an extractor calls this, and `host.rs` for the other URL rules that
//! were once duplicated and now live in one place.

use url::Url;

/// Normalises a URL so that two spellings of one resource compare equal,
/// without ever changing which resource it names.
///
/// `Url` already lower-cases the scheme and host, removes a default port and
/// resolves `.` and `..` when it parses, so only the user name and password,
/// the fragment, the path's percent-escapes and the query are left to do
/// here.
///
/// The user name and password are removed. They say who asks for the
/// resource, not which resource it is: the server is sent the same request
/// line with them or without them, and a crawl sends them as the sign-in for
/// the origin (`middleware/builtin/signin.rs`), never in the URL. So
/// `https://reader:secret@example.com/` and `https://example.com/` are one
/// download. An extractor that canonicalises hands back its links without
/// them, which changes whom the crawl signs in as and never what it fetches;
/// a crawl takes them out of every request URL all the same.
///
/// The fragment is removed, and **the path's percent-escapes are
/// upper-cased**, `/caf%c3%a9` to `/caf%C3%A9`, as the query's are (below);
/// nothing else in the path changes. The query is treated as
/// what nearly every server treats it as, a list of parameters separated by
/// `&` whose order does not matter, and three things are done to it:
///
/// - **The parameters are sorted**, by the text before the first `=`, then
///   by the text after it, then by the whole parameter. That is what makes
///   `?b=2&a=1` and `?a=1&b=2` one download. The last step matters: without
///   it `flag` and `flag=` compare equal, a stable sort leaves them in page
///   order, and `?flag&flag=` and `?flag=&flag` would stay two URLs.
/// - **Empty parameters are removed**, the nothing between `&&` or after a
///   trailing `&`. A server that splits on `&`, the same assumption sorting
///   rests on, sees no parameter there. A query that ends up empty is
///   removed entirely, so `page?`, `page?&` and `page` are one URL.
/// - **Percent-escapes are upper-cased**, `%fc` to `%FC`. Both spell the
///   same byte, and RFC 3986 section 6.2.2.1 says the two are equivalent and
///   the upper-case form is the normal one.
///
/// Everything else is kept byte for byte. Nothing is decoded, so an escape
/// that is not UTF-8, such as the Latin-1 `M%FCnchen`, is not turned into
/// U+FFFD; `%20` stays `%20` rather than becoming the form encoder's `+`;
/// `flag` does not gain an `=`; and `%61` is not rewritten as `a`. Each of
/// those is a different request to some server. The cost is that two
/// spellings a form decoder would treat as one, such as `?q=a+b` and
/// `?q=a%20b`, are downloaded twice, and a duplicate download is the safer
/// mistake.
///
/// Running it twice gives the same answer as running it once, which is what
/// lets a URL an extractor already canonicalised be fingerprinted, which
/// canonicalises it again, and still match the duplicate set.
pub(crate) fn canonicalize(url: &mut Url) {
    // Credentials pick who asks, not what is asked for. Both calls fail only
    // for a URL that cannot hold a user name, which then has none to remove.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    // Fragments (`#section`) are never sent to the server, so they cannot
    // change the response.
    url.set_fragment(None);
    // A path's percent-escapes are upper-cased as a query's are (below):
    // `Url` keeps them as written, so `/caf%c3%a9` and `/caf%C3%A9`, one
    // page, were two downloads. `set_path` leaves an escape as it is.
    let path = uppercase_percent_escapes(url.path());
    if path != url.path() {
        url.set_path(&path);
    }
    // `let ... else` binds the query or leaves the function: a URL with no
    // `?` at all must not gain one.
    let Some(query) = url.query() else {
        return;
    };
    // `split` hands out slices borrowed from the URL's own string; `map`
    // copies each into an owned `String` as it rewrites the escapes. They
    // have to be owned, because `set_query` below needs the URL mutably and
    // Rust will not allow that while slices of it are still alive.
    let mut parameters: Vec<String> = query
        .split('&')
        .filter(|parameter| !parameter.is_empty())
        .map(uppercase_percent_escapes)
        .collect();
    // `sort_by` takes a function returning an `Ordering`; `then_with` only
    // consults the next comparison when the previous one found a tie.
    parameters.sort_by(|left, right| {
        key_and_value(left)
            .cmp(&key_and_value(right))
            .then_with(|| left.cmp(right))
    });
    if parameters.is_empty() {
        url.set_query(None);
    } else {
        // `set_query` percent-encodes what it is given, but the text came out
        // of `query()` already encoded and `%` is not in the set it encodes,
        // so nothing is encoded twice.
        url.set_query(Some(&parameters.join("&")));
    }
}

/// Splits one query parameter at its first `=`, into the raw key and value
/// the sort compares.
///
/// A parameter with no `=` is all key. Splitting at the *first* `=` is what
/// keeps `k=v=w` a key `k` with the value `v=w`, which is how servers read it.
fn key_and_value(parameter: &str) -> (&str, &str) {
    parameter.split_once('=').unwrap_or((parameter, ""))
}

/// Upper-cases the two hex digits of every `%XX` escape and leaves every
/// other character alone.
///
/// A `%` not followed by two hex digits, which `Url` keeps as it found it,
/// is not an escape and is copied through unchanged.
fn uppercase_percent_escapes(parameter: &str) -> String {
    let mut out = String::with_capacity(parameter.len());
    let mut characters = parameter.chars();
    while let Some(character) = characters.next() {
        out.push(character);
        if character != '%' {
            continue;
        }
        // Cloning a `Chars` iterator copies only its position in the string,
        // so `ahead` can look at the next two characters without consuming
        // them from `characters` unless they turn out to be an escape.
        let mut ahead = characters.clone();
        if let (Some(high), Some(low)) = (ahead.next(), ahead.next())
            && high.is_ascii_hexdigit()
            && low.is_ascii_hexdigit()
        {
            out.push(high.to_ascii_uppercase());
            out.push(low.to_ascii_uppercase());
            characters = ahead;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Result;

    /// The page every test canonicalises, at a URL with a directory so that
    /// nothing about the path is accidentally the empty case.
    const PAGE: &str = "https://example.com/dir/page";

    /// Proves, over queries chosen to break it, that canonicalising twice
    /// changes nothing, that the order parameters arrive in does not matter,
    /// and that the result is the sorted parameters with nothing else
    /// rewritten.
    ///
    /// Idempotence lets a URL canonicalised once match the duplicate set
    /// when something canonicalises it again. Order blindness is the point
    /// of canonicalising at all. The exact expected strings catch the third
    /// kind of mistake, a rewrite that is stable and order-blind and requests
    /// a different resource, which the old form encoder was.
    ///
    /// Moved here unchanged from `linkextractor.rs` along with the function.
    #[test]
    fn canonicalize_is_idempotent_order_blind_and_rewrites_only_order() -> Result<()> {
        // (query as linked, the query it must canonicalise to; "" means the
        // query must be removed altogether)
        let cases = [
            ("b=2&a=1", "a=1&b=2"),
            ("city=M%FCnchen", "city=M%FCnchen"),
            ("q=a+b&q=a%20b", "q=a%20b&q=a+b"),
            // Without the whole-parameter tie-break these two compare equal
            // and keep page order, so reversing them gives another URL.
            ("flag=&flag", "flag&flag="),
            ("x=%fc&x=%FC", "x=%FC&x=%FC"),
            ("&&a=1&&", "a=1"),
            ("&", ""),
            // `%` that is not followed by two hex digits is not an escape.
            ("x=%zz&x=%f&x=%", "x=%&x=%f&x=%zz"),
            // Split at the first `=` only, and `?`, `/` and `:` left alone.
            ("u=http://h/p?k=v&k=v=w", "k=v=w&u=http://h/p?k=v"),
            // `Url` percent-encodes the raw `é` as UTF-8 when it parses.
            ("q=é", "q=%C3%A9"),
            ("a=1;b=2", "a=1;b=2"),
            ("=1&=", "=&=1"),
            ("a=2&%61=1", "%61=1&a=2"),
            ("q=1&Q=1", "Q=1&q=1"),
        ];
        for (query, expected) in cases {
            let mut once = Url::parse(&format!("{PAGE}?{query}"))?;
            canonicalize(&mut once);

            let mut twice = once.clone();
            canonicalize(&mut twice);
            assert_eq!(
                twice.as_str(),
                once.as_str(),
                "canonicalising {query:?} a second time must change nothing"
            );

            // `rev` walks the split parameters back to front; collecting the
            // `&str` slices and joining them builds the reversed query.
            let reversed: Vec<&str> = query.split('&').rev().collect();
            let mut shuffled = Url::parse(&format!("{PAGE}?{}", reversed.join("&")))?;
            canonicalize(&mut shuffled);
            assert_eq!(
                shuffled.as_str(),
                once.as_str(),
                "{query:?} with its parameters reversed must canonicalise to \
                 the same URL"
            );

            let wanted = if expected.is_empty() {
                PAGE.to_owned()
            } else {
                format!("{PAGE}?{expected}")
            };
            assert_eq!(
                once.as_str(),
                wanted,
                "{query:?} must canonicalise to its parameters in order, with \
                 nothing else about them rewritten"
            );
        }
        Ok(())
    }

    /// Proves a user name and a password are removed, whichever of them a
    /// URL has, and nothing else about the URL changes.
    ///
    /// Two URLs differing only in their credentials name one resource, and a
    /// crawl signs in with them rather than fetching them, so they must be
    /// one fingerprint: otherwise a start URL signing in and a link to the
    /// same page were two downloads of it.
    #[test]
    fn canonicalize_removes_the_user_name_and_password() -> Result<()> {
        for written in [
            "https://reader:secret@example.com/dir/page?b=2&a=1",
            "https://reader@example.com/dir/page?a=1&b=2",
            "https://:secret@example.com/dir/page?a=1&b=2#part",
            "https://example.com/dir/page?a=1&b=2",
        ] {
            let mut url = Url::parse(written)?;
            canonicalize(&mut url);
            assert_eq!(
                url.as_str(),
                "https://example.com/dir/page?a=1&b=2",
                "{written} must canonicalise to the URL without its credentials"
            );
        }
        Ok(())
    }
}
