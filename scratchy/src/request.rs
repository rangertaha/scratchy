//! The `Request` type: everything the downloader needs to fetch a page,
//! plus scheduling hints and spider metadata.
//!
//! Requests are serialisable so that schedulers can persist them to disk or
//! publish them on a message broker.
//!
//! # Where this fits in the crawl
//!
//! A `Request` is the unit of work that moves through the framework. A spider
//! produces start requests, the scheduler queues them, downloader middlewares
//! may rewrite them (add cookies, a `Referer`, a proxy), and the downloader
//! turns each one into a `Response` (see `response.rs`). A response in turn
//! carries its originating `Request`, so metadata written here (link depth,
//! retry count) is still available when the spider parses the page.
//!
//! # Metadata and fingerprints
//!
//! Besides the HTTP essentials (URL, method, headers, body) a request carries
//! a `meta` map. Middlewares use well-known keys, listed as constants below,
//! to talk to each other without changing the struct. Values are stored as
//! `serde_json::Value` so any serialisable type fits and the whole request
//! still round-trips through JSON.
//!
//! The `fingerprint` method hashes the method, a canonicalised URL, and the
//! body with `blake3`. Duplicate filters in `scheduler` compare fingerprints,
//! so two requests that differ only in query-parameter order or a `#fragment`
//! are treated as the same page. The canonical form never decodes the query,
//! so two requests whose parameters differ in any byte are two pages; it is
//! defined once, in `canonical.rs`, for the link extractor as well.
//!
//! Fingerprints are persisted by the SQLite scheduler and the HTTP
//! cache, which is why `fingerprints_are_pinned_because_they_are_persisted`
//! pins them.
//!
//! # Read next
//!
//! `response.rs` for the other half of the round trip, `error.rs` for the
//! `Result` type used by every fallible constructor here, and `scheduler` for
//! how fingerprints are used.

use std::borrow::Cow;
use std::collections::BTreeMap;

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, header};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::{Position, Url};

use crate::error::Result;

/// Free-form metadata attached to a request, propagated to its response.
///
/// This is a `pub type` alias: `Meta` is just another name for the map type,
/// not a new type, so anything that works on a `BTreeMap` works on a `Meta`.
/// A `BTreeMap` (ordered by key) is used instead of a `HashMap` so that the
/// serialised form is deterministic, which keeps fingerprints and logs
/// stable across runs.
pub type Meta = BTreeMap<String, serde_json::Value>;

/// Meta key holding the link depth of a request.
///
/// Start requests have depth `0`; each link followed from a page adds one.
/// The depth middleware enforces `Settings::depth_limit` with this key.
pub const DEPTH_KEY: &str = "depth";
/// Meta key holding the number of retries already attempted.
///
/// The retry middleware increments it on every retry and stops once it
/// reaches `Settings::retry_times`.
pub const RETRY_KEY: &str = "retry_times";
/// Meta key holding the number of redirects already followed.
///
/// The redirect middleware increments it per hop and gives up at
/// `Settings::max_redirects` to avoid redirect loops.
pub const REDIRECT_KEY: &str = "redirect_times";
/// Meta key that, when `true`, bypasses `robots.txt` checks.
pub const IGNORE_ROBOTS_KEY: &str = "ignore_robots";
/// Meta key that, when `true`, lets this request leave the spider's allowed
/// domains: neither the offsite middleware nor a redirect off them drops
/// it.
///
/// Scrapy's `allow_offsite`. For a fetch a page asks for that lives on
/// another host by nature, such as its image on a CDN, while the links it
/// follows stay on the site. Every other policy still applies: robots,
/// politeness, the private-address guard. The caller's intent, so not in
/// [`PER_HOP_META`]: a redirect and a retry keep it.
pub const ALLOW_OFFSITE_KEY: &str = "allow_offsite";
/// Meta key that, when `true`, stops the redirect and meta-refresh
/// middlewares from following this request's response: a 3xx or a refreshing
/// page comes back as it is.
///
/// Scrapy's `dont_redirect`. The `robots.txt` middleware sets it on its own
/// fetch, which follows redirects itself (see `middleware/builtin/robotstxt.rs`
/// for why). It is the caller's intent rather than a fact about one hop, so
/// it is not in [`PER_HOP_META`] and a retry keeps it.
pub const DONT_REDIRECT_KEY: &str = "dont_redirect";
/// Meta key that, when `true`, passes any HTTP status to the spider.
///
/// Without it, non-2xx responses are dropped by the HTTP error middleware
/// unless `Settings::httperror_allow_all` is set.
pub const HANDLE_ALL_STATUS_KEY: &str = "handle_httpstatus_all";
/// Meta key holding a per-request download timeout in seconds.
///
/// Overrides `Settings::download_timeout_secs` for this one request.
pub const DOWNLOAD_TIMEOUT_KEY: &str = "download_timeout_secs";
/// Meta key holding the least delay, in milliseconds, the downloader keeps
/// between two requests to this request's host, on top of
/// `Settings::download_delay_ms`: the larger of the two is kept.
///
/// The robots middleware fills it in from the origin's `robots.txt`
/// `Crawl-delay` ([`Request::fill_meta`]), for each attempt, so a hop and a
/// queue drop it and the next download reads the rules as they are then.
pub const CRAWL_DELAY_KEY: &str = "crawl_delay_ms";
/// Meta key holding the request's number in the order the queue handed
/// requests out, which the engine fills in as it takes each from the
/// scheduler ([`Request::fill_meta`], for the attempt): the downloader's
/// per-host slot lets the requests waiting for it go lowest number first
/// (`downloader::slots`), so a host is fetched in the queue's order however
/// the runtime orders the tasks carrying them. A request with none goes
/// first.
pub const HANDED_OUT_KEY: &str = "handed_out";
/// Meta key holding the most bytes of this request's response body the
/// downloader reads.
///
/// The rest is never downloaded: the body the response carries ends at the
/// limit, with no error, and a caller that must know whether the body went on
/// asks for one byte more than it uses. `Settings::download_max_bytes` still
/// refuses a body larger than itself when this limit is larger still.
///
/// For a fetch that uses only the start of what it asks for. `robots.txt` is
/// one: RFC 9309 lets a crawler parse only its first 500 KiB, and the file was
/// read up to `download_max_bytes`, a gibibyte by default, and held in memory
/// whole before the parser cut it.
pub const BODY_READ_LIMIT_KEY: &str = "body_read_limit";
/// Meta key holding the proxy URL to send the request through.
///
/// A user name and password in the URL are used for the download but never
/// serialised or printed: a request written to a queue keeps a proxy the
/// spider set and loses its credentials, and `Debug` prints the proxy without
/// them. A proxy `HttpProxyMiddleware` filled in is recorded under
/// [`FILLED_KEY`] and not written at all; the middleware fills it in again,
/// credentials included, on the next download. See [`Request`] and
/// [`CREDENTIAL_META`] for why.
pub const PROXY_KEY: &str = "proxy";
/// Meta key recording the values a downloader middleware filled in on this
/// request for one attempt: the headers and meta keys it set where the
/// request had none, such as `User-Agent`, [`DOWNLOAD_TIMEOUT_KEY`] and
/// [`PROXY_KEY`].
///
/// Written by [`Request::fill_header`] and [`Request::fill_meta`], read by
/// [`Request::is_filled_header`] and [`Request::is_filled_meta`], and never
/// set by hand. It holds names, never a value:
/// `{"headers": ["user-agent"], "meta": ["download_timeout_secs"]}`.
///
/// # Why this is recorded rather than deduced
///
/// A header or a meta key has two writers. The spider's value is input: it
/// belongs to the request and goes wherever the request goes. A middleware's
/// value is output: built from the crawl's settings for one attempt, and
/// built again for the next. The request looks the same either way. The
/// `user_agent` and `download_timeout` middlewares fill a value in only where
/// there is none, and a request goes back to the queue after the chain has
/// run on it (a retry, a redirect within the origin, a page no callback
/// handled), so the queue wrote the middlewares' values as if the spider had
/// set them. A crawl resumed with a new user agent sent the old one on every
/// such row, and on every retry of it. The rule "what the chain added for an
/// attempt never reaches the queue" held only for a cancelled download; the
/// cookie jar ([`SPIDER_COOKIE_KEY`]) and the proxy had had the same defect
/// and a fix each.
///
/// # What happens to what it names
///
/// [`Request::forget_filled`] removes every value this names, the record
/// itself, and the cookie jar's header in favour of the spider's. It runs
/// wherever the request one attempt left becomes the start of another: every
/// hop ([`Request::reset_for_hop`]), every request the engine queues, and
/// every serialisation, so no queue writes a filled value or this record. The
/// chain fills each value again on the next download, from the settings of
/// the crawl that sends it. A value the spider set is not named here, and is
/// kept. `Request::with_header` and `Request::set_meta` are how a spider sets
/// one, so they take the name they set out of the record.
///
/// What a middleware writes about the request's history, rather than for one
/// attempt, is not recorded and goes with the request: the retry and redirect
/// counts, the priority, `dont_filter`. No test yet runs every built-in
/// downloader middleware on a bare request to hold each value it fills in to
/// this rule; the tests below cover the record itself.
pub const FILLED_KEY: &str = "filled_by_middleware";
/// The field of the [`FILLED_KEY`] record listing header names.
const FILLED_HEADERS: &str = "headers";
/// The field of the [`FILLED_KEY`] record listing meta keys.
const FILLED_META: &str = "meta";
/// The meta keys that record what a middleware put on a request for one
/// attempt. A request carrying none of them has nothing to forget.
const RECORDS: [&str; 2] = [FILLED_KEY, SPIDER_COOKIE_KEY];
/// Meta key that, when `true`, keeps the cookie jar out of this request.
///
/// Cookies stored from earlier responses are neither sent nor updated.
pub const DONT_MERGE_COOKIES_KEY: &str = "dont_merge_cookies";
/// Meta key that records that the `Cookie` header on this request is the one
/// the cookie jar built, and holds the `Cookie` header the caller set.
///
/// `CookiesMiddleware` writes it when it puts the jar's header in place of the
/// caller's: the caller's header as a JSON string, or `null` when the caller
/// set none. The key is absent while the header, if any, is the caller's own.
///
/// # Why this is recorded rather than deduced
///
/// The header is one slot with two writers: the spider, whose cookies are
/// input, and the jar, whose header is output rebuilt for every download. Code
/// that met a `Cookie` header on a request downloaded before had to guess
/// which it was, and guessed wrong both ways: a retry or a redirect removed it
/// as output when it was the spider's (and nothing put it back when the jar was
/// off, opted out, or had refused the pair), and the middleware treated the
/// jar's own header as a spider's once the jar held a cookie for the URL,
/// dropping a bare token the spider had set. Every value a middleware fills
/// in had the same shape, and [`FILLED_KEY`] is the same fix for them. The
/// `Cookie` header keeps a record of its own because the jar does not fill
/// it in: it adds to a header the spider may have set, so the record has to
/// hold the spider's header, not only the name.
///
/// [`Request::forget_filled`] reads it, as it reads [`FILLED_KEY`]: it puts
/// the caller's header back in place of the jar's on every hop, and a queue
/// writes the request that way, so neither this key nor the jar's header is
/// written. A caller's header marked sensitive (`HeaderValue::set_sensitive`)
/// is kept here across hops too, and not written, as a sensitive header never
/// is, so the request read back from a queue has no caller cookie. `Debug`
/// prints neither form, since a `Cookie` is a credential by
/// [`CREDENTIAL_HEADERS`]: any value but `null` is printed as `"Sensitive"`.
pub const SPIDER_COOKIE_KEY: &str = "spider_cookie";
/// Meta key that, when `true`, bypasses the HTTP cache for this request.
pub const DONT_CACHE_KEY: &str = "dont_cache";
/// Meta key counting how often a worker died holding this request.
///
/// A worker that panics has its request handed back so the URL is not lost,
/// but a panic is a bug in the spider or a middleware, not a transient
/// failure: handing the same request back for ever means the crawl panics,
/// recovers, panics, in a loop that nothing else stops. The page limit
/// cannot stop it, because a panicked worker produces no response to count.
/// Measured against a spider that panicked deterministically on one page,
/// that was 6,843 fetches of one URL in five seconds and a crawl that never
/// returned: a hang for the operator and an unthrottled flood for the site.
///
/// So the hand-back is counted and allowed only so many times. The key lives
/// outside [`PER_HOP_META`] because it belongs to the request, not to a hop.
pub const WORKER_PANIC_KEY: &str = "worker_panics";

/// Meta key holding the id of the offer that hands this request to a
/// scheduler: a random token the engine writes on every request it
/// enqueues, once a call, and keeps when it offers the same requests again.
///
/// # Why
///
/// A call to the scheduler the engine gives up on (it outlasted
/// `engine::PLUGIN_CALL_LIMIT`) may still have stored some of its requests,
/// or all of them, and the engine offers them all again. The duplicate
/// filter rejects the second offer of an ordinary request, but never of one
/// marked [`Request::dont_filter`] (a retry, a request handed back, a seed
/// polled again): each was queued, and fetched, twice. A scheduler that
/// stores an exempt request remembers its offer, and stores nothing for
/// another offer with the same id (see
/// [`Scheduler::enqueue`](crate::scheduler::Scheduler::enqueue)).
///
/// The schedulers take the key out of the request they store, so a request
/// handed out carries none, and its next offer is a new one. Written, not
/// filled in ([`Request::fill_meta`]), so a scheduler across a pipe (the
/// service's worker) still reads it.
pub const OFFER_KEY: &str = "offer";

/// Meta key marking a request whose chain began at a start request.
///
/// Set it with [`Request::mark_as_seed`] rather than by hand, and read it
/// with `meta_flag(SEED_KEY)`.
///
/// # Why this is recorded rather than deduced
///
/// A spider may hand a start URL back from `Spider::idle` so a long-running
/// crawl re-polls it, and the engine marks what that hook returns as seeds
/// too, which means the seed *and* every page it redirects to
/// must stay exempt from the duplicate filter and from the offsite filter.
/// The redirect middleware used to work out whether it was looking at a
/// seed by inspecting the request in front of it: first `dont_filter`, then
/// also `depth`, then also the hop count. Each of those was wrong in its own
/// way, because none of them says "this chain began at a start request":
/// a retry looks identical, and so does a page several hops into an
/// ordinary crawl. Four defects, one cause, which is that the fact was
/// never written down.
///
/// So the engine writes it down once, and it travels with the chain. This
/// key is deliberately absent from [`PER_HOP_META`]: descending from a seed
/// is a property of the whole chain, not of one hop.
pub const SEED_KEY: &str = "seed";

/// Meta keys that describe the hop a request just completed rather than the
/// crawl it belongs to, and are therefore cleared by
/// `Request::reset_for_hop`.
///
/// Keeping the list here, beside the key definitions, is what stops a new
/// key from silently defaulting to "carried forever": adding one above means
/// deciding which side of this list it belongs on.
pub const PER_HOP_META: &[&str] = &[RETRY_KEY, CACHED_KEY];

/// Meta key set to `true` on the request of a response served from the
/// HTTP cache.
///
/// Lets spiders and stats tell a fresh download from a cache hit.
pub const CACHED_KEY: &str = "cached";

/// How a credential kept under a key of [`Request::meta`] is kept out of
/// what is written and what is printed. Every key that can hold one has a
/// row in [`CREDENTIAL_META`].
///
/// `#[non_exhaustive]` asks code outside this crate to match with a wildcard
/// arm, so a variant can be added later without breaking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Redaction {
    /// The value is a URL whose user name and password are removed; the rest
    /// of it is kept, written and printed alike. A proxy URL is one: the
    /// request read back from a queue still goes through the proxy.
    UrlUserinfo,
    /// The value holds a `Cookie` header, a credential by
    /// [`CREDENTIAL_HEADERS`], so any value but `null` is printed as
    /// `"Sensitive"`. A queue writes the header it holds in the request's
    /// `Cookie` header instead ([`Request::forget_filled`]), where a caller
    /// cookie marked sensitive is not written and one not marked comes back.
    /// Were the key itself written, it would be as that header: `null` for a
    /// JSON object, the form a caller cookie marked sensitive takes, and as it
    /// is otherwise.
    CallerCookie,
}

/// Every meta key that can hold a credential, with how it is redacted.
///
/// # Why one table
///
/// A request leaves the process in two ways: a persistent queue writes it,
/// and `Debug` prints it. Each used to decide on its own which meta values
/// were credentials, and the two disagreed. Serialisation removed the
/// password from a [`PROXY_KEY`] URL and `Debug` did not, and `Response`
/// derived its `Debug` over its request, so every `{response:?}` in a crawl
/// through `HttpProxyMiddleware::new("http://user:pass@host")` printed the
/// password. Serialisation and every `Debug` of [`Request`] and `Response`
/// now read this table and [`CREDENTIAL_HEADERS`], so they cannot disagree.
///
/// **A meta key that can hold a credential is one row here.**
/// `tests/it/credentials.rs` fails until it has a case that puts a credential
/// under the key and finds it in neither form.
///
/// # What it cannot reach
///
/// [`Meta`] is a plain map, not a type of this crate, so a map or a value
/// printed on its own is not redacted: `{:?}` of `request.meta`, or of one
/// value taken out of it, prints what it holds.
pub const CREDENTIAL_META: &[(&str, Redaction)] = &[
    (PROXY_KEY, Redaction::UrlUserinfo),
    (SPIDER_COOKIE_KEY, Redaction::CallerCookie),
];

/// Which side of an exchange sends a header in [`CREDENTIAL_HEADERS`].
///
/// It decides one thing: whether a persistent queue writes the header when a
/// request carries it unmarked. Every other sink treats the two alike.
///
/// `#[non_exhaustive]` asks code outside this crate to match with a wildcard
/// arm, so a variant can be added later without breaking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SentBy {
    /// A request header. A spider or a middleware sets it, and whoever sets it
    /// can mark its value sensitive, so a queue writes it unless it is
    /// marked: that is how a spider's own `Authorization` or `Cookie` comes
    /// back when a crawl resumes.
    Client,
    /// A response header. A server sends it and nobody marks it, and a
    /// request has no use for it, so a queue never writes it.
    Server,
}

/// Every header name, in lower case, whose values are credentials whether or
/// not they are marked sensitive, with the side that sends it.
///
/// # The rule
///
/// A header is a credential when its name is here **or** its value is marked
/// sensitive (`HeaderValue::set_sensitive`). [`is_credential_header`] says
/// which, and every place a header can leave the process reads it:
///
/// * `Debug` of a [`Request`], of a `Response` and of everything that holds
///   one (`RequestFlow`, `Downloaded`, a signal) prints a credential's value
///   as `Sensitive`.
/// * [`Request::reset_for_hop`] drops every credential when the next hop goes
///   to another origin: a redirect, a meta refresh, anything else built from
///   a request already sent. The sign-in and `HttpAuthMiddleware` put their
///   own header back on a request to an origin they cover.
/// * The HTTP cache neither stores nor replays a credential a response
///   carries.
/// * A persistent queue writes a request without every value marked sensitive
///   and every [`SentBy::Server`] name, and **writes a [`SentBy::Client`] header
///   that is not marked**, so a resumed crawl still sends a spider's own
///   `Authorization` or `Cookie`. A spider that wants its header kept off disk
///   marks it sensitive. The request read back then has none, and the spider
///   or a middleware adds it again.
///
/// A header no standard names, such as `X-Api-Key`, is a credential only when
/// its value is marked sensitive, and the spider that sets it marks it: then
/// it is not printed, not sent to another origin and not written to a queue.
/// Unmarked, it is an ordinary header, printed, carried and written.
///
/// # Why one table
///
/// Each sink used to decide on its own. This list held `set-cookie` alone;
/// `Debug` otherwise trusted the sensitive mark, so a spider's hand-set
/// `Authorization` or `Proxy-Authorization` was printed by every `{request:?}`;
/// a cross-origin hop removed `Authorization` and `Cookie` by name, so
/// `Proxy-Authorization` and a sensitive `X-Api-Key` followed a redirect to
/// another site; and the HTTP cache kept a filter of its own. A new name goes
/// here, and `tests/it/credential_headers.rs` fails until it has a row saying
/// what every sink does with it; the same file fails on code elsewhere that
/// names one of these headers to hide, drop or compare it.
///
/// # Why each name
///
/// The first five are the ones `reqwest` removes from a redirect to another
/// host (`remove_sensitive_headers`), which is what a client following
/// redirects is expected to do.
///
/// * `authorization`: the credentials a client sends an origin (RFC 9110,
///   section 11.6.2): the sign-in, `HttpAuthMiddleware`, a spider's token.
/// * `proxy-authorization`: the credentials a client sends a proxy (section
///   11.7.2), set by hand for a proxy that takes a header.
/// * `cookie`: the session a site handed out (RFC 6265), from the jar or set
///   by a spider.
/// * `cookie2`: the request header of the obsolete RFC 2965 cookies, which
///   carries the same.
/// * `www-authenticate`: an origin's challenge (section 11.6.1). It holds no
///   password, but a Digest or Negotiate challenge carries a nonce or a token
///   tied to one exchange, and `reqwest` treats it as sensitive.
/// * `set-cookie`: the session a site hands out. A `Response` is printed long
///   before anyone could mark it.
/// * `set-cookie2`: the obsolete RFC 2965 form of `set-cookie`, for the same
///   reason. Neither `reqwest` nor `http` names it; a server that still sends
///   it sends a session.
/// * `proxy-authenticate`: a proxy's challenge (section 11.7.1), listed with
///   `www-authenticate` as `proxy-authorization` is with `authorization`.
///
/// Left out: `authentication-info` and `proxy-authentication-info` (section
/// 11.6.3), which acknowledge a sign-in rather than grant one, and names no
/// standard defines, which are the spider's to mark.
pub const CREDENTIAL_HEADERS: &[(&str, SentBy)] = &[
    ("authorization", SentBy::Client),
    ("proxy-authorization", SentBy::Client),
    ("cookie", SentBy::Client),
    ("cookie2", SentBy::Client),
    ("www-authenticate", SentBy::Server),
    ("set-cookie", SentBy::Server),
    ("set-cookie2", SentBy::Server),
    ("proxy-authenticate", SentBy::Server),
];

/// The side that sends `name`, when [`CREDENTIAL_HEADERS`] lists it.
fn listed(name: &HeaderName) -> Option<SentBy> {
    CREDENTIAL_HEADERS
        .iter()
        .find(|(listed, _)| *listed == name.as_str())
        .map(|(_, sent_by)| *sent_by)
}

/// Whether the header `name` holding `value` is a credential: its name is in
/// [`CREDENTIAL_HEADERS`], or its value is marked sensitive.
///
/// For a plug-in that shows, stores or forwards headers of its own: what this
/// calls a credential, the crate's own sinks hide.
///
/// # Example
///
/// ```
/// use scratchy::request::is_credential_header;
/// use http::{HeaderName, HeaderValue};
///
/// let token = std::process::id().to_string();
/// let plain = HeaderValue::from_str(&token)?;
/// let mut marked = plain.clone();
/// marked.set_sensitive(true);
/// let key = HeaderName::from_static("x-api-key");
/// assert!(is_credential_header(&HeaderName::from_static("proxy-authorization"), &plain));
/// assert!(is_credential_header(&key, &marked));
/// assert!(!is_credential_header(&key, &plain));
/// # Ok::<(), http::header::InvalidHeaderValue>(())
/// ```
#[must_use]
pub fn is_credential_header(name: &HeaderName, value: &HeaderValue) -> bool {
    value.is_sensitive() || listed(name).is_some()
}

/// Where a copy of a header map with its credentials redacted is going.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Purpose {
    /// Written to a queue: a value marked sensitive and a [`SentBy::Server`]
    /// name are left out; an unmarked [`SentBy::Client`] header is written.
    Queue,
    /// Printed by `Debug`: every credential is shown as `Sensitive`, so a
    /// reader still sees that there was one.
    Print,
    /// Sent to another origin by [`Request::reset_for_hop`]: every credential
    /// is left out.
    OtherOrigin,
    /// Written to the HTTP cache with a response: every credential is left
    /// out.
    Cache,
}

/// Whether the header `name` holding `value` is left out of, or shown as
/// `Sensitive` in, the copy for `purpose`.
fn redacts(name: &HeaderName, value: &HeaderValue, purpose: Purpose) -> bool {
    match purpose {
        Purpose::Queue => value.is_sensitive() || listed(name) == Some(SentBy::Server),
        Purpose::Print | Purpose::OtherOrigin | Purpose::Cache => is_credential_header(name, value),
    }
}

/// `headers` with their credentials redacted for `purpose`: left out, and
/// when printed kept with the sensitive mark set, which `HeaderValue`'s own
/// `Debug` prints as `Sensitive`.
///
/// The map is copied only when there is something to change, which for most
/// requests and responses is never.
pub(crate) fn redacted_headers(headers: &HeaderMap, purpose: Purpose) -> Cow<'_, HeaderMap> {
    let changes = |name: &HeaderName, value: &HeaderValue| match purpose {
        // A value already marked prints as `Sensitive` by itself.
        Purpose::Print => !value.is_sensitive() && redacts(name, value, purpose),
        Purpose::Queue | Purpose::OtherOrigin | Purpose::Cache => redacts(name, value, purpose),
    };
    if !headers.iter().any(|(name, value)| changes(name, value)) {
        return Cow::Borrowed(headers);
    }
    let mut kept = HeaderMap::with_capacity(headers.len());
    for (name, value) in headers {
        if !redacts(name, value, purpose) {
            // `append`, not `insert`, so a repeated header keeps every value.
            kept.append(name.clone(), value.clone());
        } else if matches!(purpose, Purpose::Print) {
            let mut marked = value.clone();
            marked.set_sensitive(true);
            kept.append(name.clone(), marked);
        }
    }
    Cow::Owned(kept)
}

/// `meta` with every credential [`CREDENTIAL_META`] describes redacted for
/// `purpose`, [`Purpose::Queue`] or [`Purpose::Print`]. The map is copied
/// only when there is something to hide.
fn redacted_meta(meta: &Meta, purpose: Purpose) -> Cow<'_, Meta> {
    let mut redacted = Cow::Borrowed(meta);
    for (key, redaction) in CREDENTIAL_META {
        let Some(value) = meta.get(*key) else {
            continue;
        };
        let replacement = match redaction {
            Redaction::UrlUserinfo => {
                value
                    .as_str()
                    .and_then(|url| match without_credentials(url) {
                        Cow::Owned(stripped) => Some(serde_json::Value::String(stripped)),
                        Cow::Borrowed(_) => None,
                    })
            }
            Redaction::CallerCookie => match purpose {
                Purpose::Print => {
                    (!value.is_null()).then(|| serde_json::Value::String("Sensitive".to_owned()))
                }
                Purpose::Queue | Purpose::OtherOrigin | Purpose::Cache => {
                    value.is_object().then_some(serde_json::Value::Null)
                }
            },
        };
        if let Some(replacement) = replacement {
            redacted.to_mut().insert((*key).to_owned(), replacement);
        }
    }
    redacted
}

/// An HTTP request scheduled for download.
///
/// `#[derive(...)]` asks the compiler to generate trait implementations:
/// `Debug` for `{:?}` printing, `Clone` for explicit copies (requests are
/// cloned when retried or redirected), and `Serialize`/`Deserialize` so the
/// scheduler can store requests as JSON. The `http` types do not implement
/// serde themselves, hence the `#[serde(with = ...)]` attributes below that
/// delegate to helper modules from the `http-serde` crate.
///
/// # What is never written or printed
///
/// A request is serialised when a persistent scheduler stores it, and that
/// happens after the downloader middlewares have added credentials to it as
/// well as before: a retry, a redirect within one origin and a cancelled
/// download all hand the processed request back to the queue. So a header
/// value marked sensitive (`HeaderValue::set_sensitive`) is never written,
/// nor are the user name and password of the [`PROXY_KEY`] URL, nor those of
/// the request's own URL; the middleware that added them adds them again on
/// the next download. A crawl takes a URL's own user name and password out
/// of it before a scheduler sees the request, as the sign-in for its origin
/// (`SignIns`), so a request a crawl stores has none in its URL to leave out. Before
/// this, the queue held session cookies, basic credentials and proxy
/// passwords in plain text, and a queue shared by several crawlers handed
/// one crawler's session to another.
///
/// # What a middleware filled in is not written either
///
/// Nor is any value a downloader middleware filled in for one attempt, as
/// [`FILLED_KEY`] records it: the user agent, the download timeout, a proxy, a
/// default header, the sign-in. Serialisation writes the request as
/// [`Request::forget_filled`] leaves it, so the request read back meets the
/// chain as the spider built it, and a crawl resumed with other settings
/// sends its own values. A value the spider set is written. Before this, a
/// retry queued under `user_agent = "old-agent/1"` was sent as
/// `old-agent/1` by every run resumed after the setting changed.
///
/// Which values are credentials is decided once, by [`CREDENTIAL_META`] and
/// [`CREDENTIAL_HEADERS`], and both ways a request leaves the process read
/// those tables: serialisation, through `WrittenHeaders` and the `Serialize`
/// implementation below, never a plain derive, and `Debug`, written by
/// hand below as `Response`'s is. The rule used to be written into each of
/// them separately. The copy in `Debug` had no proxy password in it, and
/// `Response` derived its `Debug` over its request, so every `{response:?}`
/// in a crawl through a proxy with a password printed the password.
///
/// # A header the spider set: marking it sensitive keeps it off disk
///
/// A header a spider sets itself, `Authorization`, `Cookie` or `X-Api-Key`, is
/// written to a queue **unless its value is marked sensitive**, on purpose: a
/// resumed crawl reads the request back and sends the header again, and a
/// spider that signs in with its own token keeps working after a restart. So
/// a spider that does not want a header on disk marks it:
///
/// ```
/// use scratchy::request::Request;
/// use http::HeaderValue;
///
/// let token = std::process::id().to_string();
/// let mut request = Request::get("https://api.example.com/items")?;
/// let mut key = HeaderValue::from_str(&token)?;
/// key.set_sensitive(true);
/// request.headers.insert("x-api-key", key);
/// assert!(!serde_json::to_string(&request)?.contains(&token));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// The request read back then has no such header, and whatever set it sets it
/// again. The same holds for a caller cookie the cookie middleware keeps under
/// [`SPIDER_COOKIE_KEY`] while the jar's header is on the wire: it is written
/// back in the `Cookie` header, and so not at all when it is marked. A header
/// left unmarked is written and comes back.
///
/// Printing and forwarding do not wait for the mark on a name in
/// [`CREDENTIAL_HEADERS`]: `Debug` shows its value as `Sensitive` and a hop to
/// another origin drops it, marked or not. A header no standard names is a
/// credential only once it is marked. See [`CREDENTIAL_HEADERS`] for the
/// whole rule.
///
/// A token in the query string is none of this: the URL is the page's
/// identity, written, printed and logged as it is (less a user name and
/// password), so a secret does not belong there. Send it in a header marked
/// sensitive, or as a sign-in in the URL's user name and password.
///
/// `Serialize` is written by hand, below, rather than derived: what is
/// written depends on the meta record of what a middleware filled in, across
/// fields.
#[derive(Clone, Deserialize)]
pub struct Request {
    /// Target URL. Always absolute, because `Url` cannot represent a
    /// relative reference on its own.
    ///
    /// In a crawl it holds no user name or password: the engine takes them
    /// out into the sign-in for the URL's origin (`SignIns`). Serialised
    /// without them whatever it holds, and read back as written, so a row an
    /// earlier release stored with them still comes back with them, for the
    /// engine to take out.
    pub url: Url,
    /// HTTP method. `#[serde(with = "http_serde::method")]` names a module
    /// providing `serialize` and `deserialize` functions for a foreign type.
    #[serde(with = "http_serde::method")]
    pub method: Method,
    /// Request headers. Serialised through `http_serde` for the same reason
    /// as `method`, less every value marked sensitive (see above), so a
    /// credential a middleware adds never reaches a queue, and a header the
    /// spider set reaches it unless the spider marked it.
    #[serde(deserialize_with = "http_serde::header_map::deserialize")]
    pub headers: HeaderMap,
    /// Optional request body. `Bytes` is a cheaply clonable, reference
    /// counted byte buffer, so cloning a request does not copy the body.
    /// `#[serde(default)]` lets the key be absent in JSON, in which case the
    /// field takes its `Default` value (`None`).
    #[serde(default)]
    pub body: Option<Bytes>,
    /// Scheduling priority; higher values are downloaded first. Defaults to
    /// `0`. The retry middleware lowers it so retries do not starve new work.
    #[serde(default)]
    pub priority: i32,
    /// Skip duplicate filtering for this request. Defaults to `false`. Set
    /// it for pages that must be re-fetched, such as a feed polled on a timer.
    #[serde(default)]
    pub dont_filter: bool,
    /// Name of the spider callback that should handle the response. `None`
    /// means the spider's default `parse` method.
    #[serde(default)]
    pub callback: Option<String>,
    /// Arbitrary metadata for middlewares and spiders. See the `*_KEY`
    /// constants for the keys the built-in middlewares understand. The
    /// [`PROXY_KEY`] URL is written without its credentials, and a key a
    /// middleware filled in ([`FILLED_KEY`]) is not written.
    #[serde(default)]
    pub meta: Meta,
}

/// A URL as it is shown to people, without the user name and password in its
/// authority: in a log line, an error message, `Debug`, and the `url` of an
/// item a built-in spider exports.
///
/// `Display` writes `https://example.com/feed` for the URL that has
/// `user:password@` before `example.com`, and any other URL as it is. `Debug`
/// writes what `Url`'s own `Debug` writes, with the user name empty and no
/// password. Only a URL that has one of them costs an allocation to format.
///
/// # Why the user name goes too
///
/// A user name can be the whole credential. A service that authenticates
/// with one token takes it as the user name with no password, as in
/// `https://TOKEN@host/` or `https://KEY:@host/`, and a rule that kept user
/// names would print those. A [`PROXY_KEY`] URL is already written and
/// printed without both, for the same reason.
///
/// # Why it is still needed
///
/// A start URL with credentials in it is how a crawl signs in to a site with
/// HTTP basic authentication. The crawl takes them out of [`Request::url`]
/// before anything else sees the request and sends them to that origin as an
/// `Authorization` header (`SignIns`), so the request URLs of a crawl hold
/// none. A URL can still hold them everywhere else: in a spider before it
/// hands the request over, in a proxy URL, in a link written on a page, in a
/// request a program sends to a downloader itself. So what is shown to people
/// is shown through this, whatever URL it is, or through [`RedactedUrlText`]
/// for one held as text: `tests/it/shown_urls.rs` reads the `src` of every
/// workspace member, and fails on a log line or a message that formats a URL
/// any other way.
///
/// A response's URL, which `HttpDownloader` takes from the HTTP client, has
/// none, so a link or a redirect resolved against it has none either.
///
/// # Example
///
/// ```
/// use scratchy::request::RedactedUrl;
/// use url::Url;
///
/// // A made-up password, different on every run.
/// let password = std::process::id().to_string();
/// let url = Url::parse(&format!("https://reader:{password}@example.com/feed"))?;
/// assert_eq!(RedactedUrl(&url).to_string(), "https://example.com/feed");
/// tracing::warn!(url = %RedactedUrl(&url), "download failed");
/// # Ok::<(), url::ParseError>(())
/// ```
pub struct RedactedUrl<'a>(
    /// The URL to show.
    pub &'a Url,
);

impl RedactedUrl<'_> {
    /// Whether the URL has a user name or a password to leave out.
    fn has_credentials(&self) -> bool {
        !self.0.username().is_empty() || self.0.password().is_some()
    }
}

impl std::fmt::Display for RedactedUrl<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let url = self.0;
        if !self.has_credentials() {
            return std::fmt::Display::fmt(url, f);
        }
        // `BeforeUsername` is just past `scheme://`, and `BeforeHost` just
        // past the `@` that ends the user name and password, so the text on
        // either side of them is the URL without both, whatever its host.
        f.pad(
            &[
                &url[..Position::BeforeUsername],
                &url[Position::BeforeHost..],
            ]
            .concat(),
        )
    }
}

impl std::fmt::Debug for RedactedUrl<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let url = self.0;
        if !self.has_credentials() {
            return std::fmt::Debug::fmt(url, f);
        }
        let mut shown = url.clone();
        // Both fail only for a URL with no host to hold a user name, which a
        // URL that has one is not. Were they to fail all the same, the text
        // `Display` writes is printed instead.
        if shown.set_username("").is_err() || shown.set_password(None).is_err() {
            return std::fmt::Debug::fmt(&self.to_string(), f);
        }
        std::fmt::Debug::fmt(&shown, f)
    }
}

/// A URL held as text, or a list of them, shown as [`RedactedUrl`] shows a
/// URL: without its user name and password.
///
/// For a field that keeps a URL as a `String`, such as a service domain's
/// start URLs or the page an item came from, which a derived `Debug` or a
/// message would print as it is. Text that parses as a URL with a host is
/// shown as it is when that URL has neither a user name nor a password, and
/// as [`RedactedUrl`] writes it when it has either. Other text cannot be told
/// from a URL written wrong (`reader:password@example.com` parses as a URL of
/// the scheme `reader`, with no host), so it is shown as it is only when it
/// holds no `@`, which a user name and a password are always followed by, and
/// as `<not shown>` when it does.
///
/// `Debug` of one text writes it quoted, as `Debug` of a `String` does, and
/// of a list writes a list of those. `Display` of one text writes it bare.
///
/// # Example
///
/// ```
/// use scratchy::request::RedactedUrlText;
///
/// // A made-up password, different on every run.
/// let password = std::process::id().to_string();
/// let urls = vec![
///     format!("https://reader:{password}@example.com/feed"),
///     "https://example.org/".to_owned(),
/// ];
/// assert_eq!(
///     format!("{:?}", RedactedUrlText(&urls)),
///     r#"["https://example.com/feed", "https://example.org/"]"#
/// );
/// assert_eq!(RedactedUrlText(&urls[0]).to_string(), "https://example.com/feed");
/// assert_eq!(RedactedUrlText("reader:pw@example.com").to_string(), "<not shown>");
/// ```
pub struct RedactedUrlText<'a, T: ?Sized>(
    /// The text to show.
    pub &'a T,
);

/// What [`RedactedUrlText`] shows: text holding a URL, or a list of them.
pub trait UrlText {
    /// Writes `self` as `Debug` of [`RedactedUrlText`] does.
    ///
    /// # Errors
    ///
    /// Only the formatter's own.
    fn fmt_redacted(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}

impl UrlText for str {
    fn fmt_redacted(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*shown_url_text(self), f)
    }
}

impl UrlText for String {
    fn fmt_redacted(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt_redacted(f)
    }
}

impl<S: AsRef<str>> UrlText for [S] {
    fn fmt_redacted(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.iter().map(|text| RedactedUrlText(text.as_ref())))
            .finish()
    }
}

impl<S: AsRef<str>> UrlText for Vec<S> {
    fn fmt_redacted(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_slice().fmt_redacted(f)
    }
}

impl<T: UrlText + ?Sized> std::fmt::Debug for RedactedUrlText<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt_redacted(f)
    }
}

impl std::fmt::Display for RedactedUrlText<'_, str> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&shown_url_text(self.0))
    }
}

impl std::fmt::Display for RedactedUrlText<'_, String> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&RedactedUrlText(self.0.as_str()), f)
    }
}

/// `text` as [`RedactedUrlText`] shows it; see its doc for the rule.
fn shown_url_text(text: &str) -> Cow<'_, str> {
    match Url::parse(text) {
        Ok(url) if url.has_host() => {
            if url.username().is_empty() && url.password().is_none() {
                Cow::Borrowed(text)
            } else {
                Cow::Owned(RedactedUrl(&url).to_string())
            }
        }
        _ if !text.contains('@') => Cow::Borrowed(text),
        _ => Cow::Borrowed("<not shown>"),
    }
}

/// Prints every field as a derived `Debug` would, with each credential that
/// [`CREDENTIAL_META`] and [`CREDENTIAL_HEADERS`] describe redacted: shown as
/// `Sensitive`, and a proxy URL without its user name and password. The
/// request's own URL is printed without them too, by [`RedactedUrl`], as
/// serialisation writes it.
///
/// The body is printed as its length, `Some(<n bytes>)`. A login `POST`
/// carries a password in it, and a body is not a header anyone can mark. It
/// used to be printed byte for byte. A queue still writes it, because the
/// request read back must send it again.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("url", &RedactedUrl(&self.url))
            .field("method", &self.method)
            .field("headers", &redacted_headers(&self.headers, Purpose::Print))
            .field(
                "body",
                &self.body.as_ref().map(|body| BodyLength(body.len())),
            )
            .field("priority", &self.priority)
            .field("dont_filter", &self.dont_filter)
            .field("callback", &self.callback)
            .field("meta", &redacted_meta(&self.meta, Purpose::Print))
            .finish()
    }
}

/// A body as `Debug` of a [`Request`] and of a `Response` prints it: its
/// length in bytes, never its contents.
pub(crate) struct BodyLength(pub(crate) usize);

impl std::fmt::Debug for BodyLength {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} bytes>", self.0)
    }
}

/// Writes the request as a queue stores it: every field under the name and
/// in the form `Deserialize` reads back, less what
/// [`Request::forget_filled`] removes and less every credential
/// [`CREDENTIAL_META`] and [`CREDENTIAL_HEADERS`] describe.
///
/// # Why it is written by hand
///
/// It used to be derived, each field written on its own. What a middleware
/// filled in is known only from the meta record, which speaks for the
/// headers too: `User-Agent` is the middleware's because [`FILLED_KEY`] says
/// so. So a request carrying a record is copied without what it names first,
/// and the copy is written with exactly the field names and forms the derive
/// wrote, which is what keeps a row this release writes readable by the one
/// before it. A request with no record is written as it is, with no copy.
impl Serialize for Request {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        // Imported only for `serialize_field` and `end`.
        use serde::ser::SerializeStruct as _;
        let stored = self.stored();
        let request = stored.as_ref();
        let mut fields = serializer.serialize_struct("Request", 8)?;
        fields.serialize_field("url", &WrittenUrl(&request.url))?;
        // What `http_serde::method`, which reads it back, writes: the name.
        fields.serialize_field("method", request.method.as_str())?;
        fields.serialize_field("headers", &WrittenHeaders(&request.headers))?;
        fields.serialize_field("body", &request.body)?;
        fields.serialize_field("priority", &request.priority)?;
        fields.serialize_field("dont_filter", &request.dont_filter)?;
        fields.serialize_field("callback", &request.callback)?;
        // A `PROXY_KEY` URL without its user name and password.
        fields.serialize_field(
            "meta",
            redacted_meta(&request.meta, Purpose::Queue).as_ref(),
        )?;
        fields.end()
    }
}

/// A request URL as a queue writes it: without the user name and password in
/// its authority, as [`RedactedUrl`] shows it, and any other URL byte for
/// byte as `Url` writes itself.
///
/// A crawl has already taken them out before a scheduler stores the request,
/// so this is for a request that reaches a serialiser another way, such as a
/// program enqueuing it into a persistent scheduler itself: the queue must
/// not be the one place the password is written.
struct WrittenUrl<'a>(&'a Url);

impl Serialize for WrittenUrl<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(&RedactedUrl(self.0))
    }
}

/// Request headers as a queue writes them, in `http_serde`'s form: without
/// every value marked sensitive and every [`SentBy::Server`] name in
/// [`CREDENTIAL_HEADERS`]. An unmarked [`SentBy::Client`] header is written,
/// so a resumed crawl sends it again.
struct WrittenHeaders<'a>(&'a HeaderMap);

impl Serialize for WrittenHeaders<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        http_serde::header_map::serialize(
            redacted_headers(self.0, Purpose::Queue).as_ref(),
            serializer,
        )
    }
}

/// The names a [`FILLED_KEY`] record lists under `kind`, [`FILLED_HEADERS`]
/// or [`FILLED_META`]. A record in any other shape lists nothing.
fn recorded<'a>(record: &'a serde_json::Value, kind: &str) -> impl Iterator<Item = &'a str> {
    record
        .get(kind)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
}

/// The field of the object form of [`SPIDER_COOKIE_KEY`], which holds a
/// caller cookie marked sensitive.
const SENSITIVE_FIELD: &str = "sensitive";

/// The [`SPIDER_COOKIE_KEY`] value that keeps `caller`: `null` for none, the
/// header as a string (or its bytes, when it is not text), and either of those
/// inside `{"sensitive": ...}` when the caller marked the header sensitive.
fn caller_cookie_to_meta(caller: Option<&HeaderValue>) -> serde_json::Value {
    let Some(caller) = caller else {
        return serde_json::Value::Null;
    };
    let kept = caller.to_str().map_or_else(
        |_| serde_json::Value::from(caller.as_bytes().to_vec()),
        |text| serde_json::Value::String(text.to_owned()),
    );
    if caller.is_sensitive() {
        serde_json::json!({ SENSITIVE_FIELD: kept })
    } else {
        kept
    }
}

/// The caller cookie a [`SPIDER_COOKIE_KEY`] value keeps, with its sensitive
/// mark, or `None` for `null` or a value that is not a header.
fn caller_cookie_from_meta(kept: &serde_json::Value) -> Option<HeaderValue> {
    let (inner, sensitive) = match kept {
        serde_json::Value::Object(fields) => (fields.get(SENSITIVE_FIELD)?, true),
        other => (other, false),
    };
    let mut value = match inner {
        serde_json::Value::String(text) => HeaderValue::from_str(text).ok()?,
        serde_json::Value::Array(_) => {
            let bytes: Vec<u8> = serde_json::from_value(inner.clone()).ok()?;
            HeaderValue::from_bytes(&bytes).ok()?
        }
        _ => return None,
    };
    value.set_sensitive(sensitive);
    Some(value)
}

/// `proxy` without the user name and password in its authority, or `proxy`
/// itself, unchanged, when it carries none.
///
/// Read the way the downloader's HTTP client reads a proxy: as a URL, or as
/// `http://` followed by the text when that has no host of its own
/// (`user:pass@host:3128`). `HttpProxyMiddleware` calls this too, to
/// recognise its own proxy when a request comes back from a queue.
///
/// # The one invariant
///
/// What this returns never contains an `@`. A user name or password in a URL
/// always ends at a literal `@`, so a result without one cannot carry them,
/// and a result that would still hold one becomes empty: such text could not
/// be used as a proxy, and the part before the `@` may be a password. The
/// invariant is checked on the result instead of being left to the parse,
/// because the parse is where it went wrong: a password holding an unencoded
/// `#`, `/` or `?`, or a port out of range, made the URL fail to parse, the
/// `http://` fallback then read the whole text as a path under a host called
/// `http`, found no credentials, and the text went to the queue as it was.
pub(crate) fn without_credentials(proxy: &str) -> Cow<'_, str> {
    let stripped = strip_userinfo(proxy);
    if stripped.contains('@') {
        Cow::Owned(String::new())
    } else {
        stripped
    }
}

/// The parsing half of [`without_credentials`], before its invariant.
fn strip_userinfo(proxy: &str) -> Cow<'_, str> {
    let parsed = Url::parse(proxy)
        .ok()
        .filter(Url::has_host)
        .or_else(|| Url::parse(&format!("http://{proxy}")).ok());
    let Some(mut url) = parsed else {
        return Cow::Borrowed(proxy);
    };
    if url.username().is_empty() && url.password().is_none() {
        return Cow::Borrowed(proxy);
    }
    // Both fail only for a URL that cannot have credentials in the first
    // place, which the checks above have already ruled out.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Cow::Owned(url.to_string())
}

impl Request {
    /// Creates a request with the given method and URL.
    ///
    /// `#[must_use]` makes the compiler warn if the returned value is
    /// ignored, which catches the mistake of calling a constructor or a
    /// `with_*` builder and forgetting to keep the result.
    #[must_use]
    pub fn new(method: Method, url: Url) -> Self {
        // `url` and `method` are moved into the struct: ownership transfers
        // from the parameters to the new `Request`, with no copy. The field
        // init shorthand `url,` is the same as `url: url,`.
        Self {
            url,
            method,
            headers: HeaderMap::new(),
            body: None,
            priority: 0,
            dont_filter: false,
            callback: None,
            meta: Meta::new(),
        }
    }

    /// Creates a `GET` request for an already-parsed URL.
    #[must_use]
    pub fn from_url(url: Url) -> Self {
        Self::new(Method::GET, url)
    }

    /// Creates a `GET` request, parsing `url`.
    ///
    /// Returns an error when `url` is not a valid absolute URL.
    pub fn get(url: &str) -> Result<Self> {
        // The `?` operator returns early with the error if `Url::parse`
        // fails. It also converts `url::ParseError` into the crate `Error`
        // through the `From` impl generated by `#[from]` in `error.rs`, so no
        // explicit `map_err` is needed.
        Ok(Self::from_url(Url::parse(url)?))
    }

    /// Creates a `POST` request, parsing `url`.
    ///
    /// `impl Into<Bytes>` accepts anything convertible into `Bytes`: a
    /// `&'static str`, a `String`, a `Vec<u8>`, and so on.
    pub fn post(url: &str, body: impl Into<Bytes>) -> Result<Self> {
        Ok(Self::new(Method::POST, Url::parse(url)?).with_body(body))
    }

    /// Sets the callback name.
    ///
    /// This is the builder pattern: `mut self` takes the request by value,
    /// modifies it, and hands it back, so calls chain as
    /// `Request::get(..)?.with_callback("x").with_priority(1)`.
    #[must_use]
    pub fn with_callback(mut self, callback: impl Into<String>) -> Self {
        self.callback = Some(callback.into());
        self
    }

    /// Sets the scheduling priority.
    #[must_use]
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Sets the request body.
    #[must_use]
    pub fn with_body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Adds a header, replacing any existing value.
    ///
    /// The header is the caller's from here on: a middleware that had filled
    /// it in ([`FILLED_KEY`]) or built it (the cookie jar,
    /// [`SPIDER_COOKIE_KEY`]) no longer has a record of it, so a hop and a
    /// queue keep it.
    ///
    /// Fails if `name` or `value` contains characters HTTP does not allow.
    pub fn with_header(mut self, name: &str, value: &str) -> Result<Self> {
        // `HeaderMap::insert` requires typed names and values. `try_from`
        // validates the strings; the `?` converts the two distinct `http`
        // error types into `Error::Header` via the `From` impls in `error.rs`.
        let name = HeaderName::try_from(name)?;
        let value = HeaderValue::try_from(value)?;
        self.unrecord_filled(FILLED_HEADERS, name.as_str());
        if name == header::COOKIE {
            self.meta.remove(SPIDER_COOKIE_KEY);
        }
        self.headers.insert(name, value);
        Ok(self)
    }

    /// Stores a serialisable value under `key` in [`Request::meta`].
    ///
    /// Builder-style twin of [`Request::set_meta`].
    pub fn with_meta<T: Serialize>(mut self, key: &str, value: &T) -> Result<Self> {
        self.set_meta(key, value)?;
        Ok(self)
    }

    /// Marks the request as exempt from duplicate filtering.
    #[must_use]
    pub fn without_filter(mut self) -> Self {
        self.dont_filter = true;
        self
    }

    /// Records that this request starts a crawl, so the redirect middleware
    /// can tell a seed's redirect chain from anyone else's. See [`SEED_KEY`]
    /// for why the fact is recorded instead of deduced later.
    ///
    /// The engine calls this on every start request, including the ones a
    /// spider's idle hook produces for the next round, so a spider never has
    /// to remember to.
    ///
    /// Only an unfiltered request is marked. The mark means "exempt from the
    /// duplicate filter because the crawl starts here", so a spider that
    /// wants its start URLs deduplicated like any other page still gets
    /// that, and calling this on such a request does nothing.
    ///
    /// # Errors
    ///
    /// Propagates a serialisation failure from [`Request::set_meta`], which
    /// cannot happen for the `bool` written here.
    pub fn mark_as_seed(&mut self) -> Result<()> {
        if self.dont_filter {
            self.set_meta(SEED_KEY, &true)?;
        }
        Ok(())
    }

    /// Stores a serialisable value under `key` in [`Request::meta`].
    ///
    /// `T: Serialize` is a generic bound: any type that can be serialised
    /// with serde is accepted, and the compiler generates a specialised copy
    /// of this function per concrete `T`. `&mut self` borrows the request
    /// mutably in place, unlike the `with_*` builders which take ownership.
    ///
    /// The value is the caller's from here on: a middleware that had filled
    /// the key in ([`FILLED_KEY`]) no longer has a record of it, so a hop and
    /// a queue keep it. A middleware filling a value in for one attempt calls
    /// [`Request::fill_meta`] instead.
    ///
    /// # Errors
    ///
    /// Returns an error when `value` cannot be serialised to JSON.
    pub fn set_meta<T: Serialize>(&mut self, key: &str, value: &T) -> Result<()> {
        // Converting to a `serde_json::Value` up front means the map holds a
        // uniform type regardless of what `T` was, so it stays serialisable.
        self.meta
            .insert(key.to_owned(), serde_json::to_value(value)?);
        self.unrecord_filled(FILLED_META, key);
        Ok(())
    }

    /// Puts `value` in the header `name` for this attempt, replacing any
    /// value there, and records that a middleware filled it in
    /// ([`FILLED_KEY`]): a hop and a queue drop it, and the chain fills it in
    /// again on the next download.
    ///
    /// For a downloader middleware that adds a header built from its own
    /// settings, such as a user agent, a default header or a sign-in. A
    /// middleware that fills a header in only where the request has none
    /// checks that first; a header the spider set is then left alone, and
    /// kept.
    pub fn fill_header(&mut self, name: HeaderName, value: HeaderValue) {
        self.record_filled(FILLED_HEADERS, name.as_str());
        self.headers.insert(name, value);
    }

    /// Stores `value` under `key` in [`Request::meta`] for this attempt, and
    /// records that a middleware filled it in ([`FILLED_KEY`]): a hop and a
    /// queue drop it, and the chain fills it in again on the next download.
    ///
    /// The meta twin of [`Request::fill_header`], for a value such as the
    /// download timeout or the proxy a middleware takes from its settings.
    ///
    /// # Errors
    ///
    /// Returns an error when `value` cannot be serialised to JSON.
    pub fn fill_meta<T: Serialize>(&mut self, key: &str, value: &T) -> Result<()> {
        self.meta
            .insert(key.to_owned(), serde_json::to_value(value)?);
        self.record_filled(FILLED_META, key);
        Ok(())
    }

    /// Whether the header `name` was filled in by a middleware for this
    /// attempt, as [`Request::fill_header`] records it.
    #[must_use]
    pub fn is_filled_header(&self, name: &HeaderName) -> bool {
        self.meta
            .get(FILLED_KEY)
            .is_some_and(|record| recorded(record, FILLED_HEADERS).any(|n| n == name.as_str()))
    }

    /// Whether the meta value under `key` was filled in by a middleware for
    /// this attempt, as [`Request::fill_meta`] records it.
    #[must_use]
    pub fn is_filled_meta(&self, key: &str) -> bool {
        self.meta
            .get(FILLED_KEY)
            .is_some_and(|record| recorded(record, FILLED_META).any(|n| n == key))
    }

    /// Removes everything a middleware put on this request for one attempt,
    /// and puts back what it replaced.
    ///
    /// Every header and meta value [`FILLED_KEY`] names goes, and the record
    /// with it. The `Cookie` header the jar built goes, and the one the caller
    /// set comes back, from [`SPIDER_COOKIE_KEY`]. Everything else stays: what the spider set, and what a middleware wrote
    /// about the request's history, such as the retry count.
    ///
    /// # Where it runs
    ///
    /// Wherever the request an attempt left becomes the start of another, so
    /// the chain meets it as the spider built it and fills each value in
    /// again from the settings of the crawl that sends it: in
    /// [`Request::reset_for_hop`], on every request the engine queues, and in
    /// serialisation, which writes the request as this leaves it. Calling it
    /// twice does nothing more.
    pub fn forget_filled(&mut self) {
        if let Some(record) = self.meta.remove(FILLED_KEY) {
            for name in recorded(&record, FILLED_HEADERS) {
                // `fill_header` records a `HeaderName`; a name that does not
                // parse was not written by it, and has nothing to remove.
                if let Ok(name) = HeaderName::try_from(name) {
                    self.headers.remove(name);
                }
            }
            for key in recorded(&record, FILLED_META) {
                self.meta.remove(key);
            }
        }
        // The jar's header was built for the URL just fetched and must not
        // survive; the caller's own goes back where the caller set it.
        if let Some(kept) = self.meta.remove(SPIDER_COOKIE_KEY) {
            self.headers.remove(header::COOKIE);
            if let Some(caller) = caller_cookie_from_meta(&kept) {
                self.headers.insert(header::COOKIE, caller);
            }
        }
    }

    /// This request as a queue writes it: itself when no middleware has put
    /// anything on it for one attempt, and otherwise a copy as
    /// [`Request::forget_filled`] leaves it.
    fn stored(&self) -> Cow<'_, Self> {
        if !RECORDS.iter().any(|key| self.meta.contains_key(*key)) {
            return Cow::Borrowed(self);
        }
        let mut stored = self.clone();
        stored.forget_filled();
        // `http_serde` writes only header values that are text. A caller cookie
        // the jar kept that is not text is written as earlier releases wrote
        // it, under `SPIDER_COOKIE_KEY`, which keeps its bytes and which
        // `take_caller_cookie` and those releases both read back.
        if self.meta.contains_key(SPIDER_COOKIE_KEY)
            && let Some(caller) = stored
                .headers
                .get(header::COOKIE)
                .filter(|caller| caller.to_str().is_err())
                .cloned()
        {
            stored.headers.remove(header::COOKIE);
            stored.meta.insert(
                SPIDER_COOKIE_KEY.to_owned(),
                caller_cookie_to_meta(Some(&caller)),
            );
        }
        Cow::Owned(stored)
    }

    /// Adds `name` to the list `kind` of the [`FILLED_KEY`] record, making
    /// the record when there is none. A record in another shape is replaced.
    fn record_filled(&mut self, kind: &str, name: &str) {
        let record = self
            .meta
            .entry(FILLED_KEY.to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !record.is_object() {
            *record = serde_json::Value::Object(serde_json::Map::new());
        }
        let Some(fields) = record.as_object_mut() else {
            return;
        };
        let names = fields
            .entry(kind)
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if !names.is_array() {
            *names = serde_json::Value::Array(Vec::new());
        }
        if let Some(names) = names.as_array_mut()
            && !names.iter().any(|listed| listed.as_str() == Some(name))
        {
            names.push(serde_json::Value::from(name));
        }
    }

    /// Takes `name` off the list `kind` of the [`FILLED_KEY`] record, and the
    /// record off the request once it lists nothing.
    fn unrecord_filled(&mut self, kind: &str, name: &str) {
        let Some(record) = self.meta.get_mut(FILLED_KEY) else {
            return;
        };
        if let Some(names) = record
            .get_mut(kind)
            .and_then(serde_json::Value::as_array_mut)
        {
            names.retain(|listed| listed.as_str() != Some(name));
        }
        let empty = [FILLED_HEADERS, FILLED_META]
            .into_iter()
            .all(|kind| recorded(record, kind).next().is_none());
        if empty {
            self.meta.remove(FILLED_KEY);
        }
    }

    /// Reads and deserialises the value under `key`, if present and well-typed.
    ///
    /// Returns `None` both when the key is missing and when the stored value
    /// cannot be converted into `T`, so callers can treat "absent" and
    /// "wrong shape" the same way and fall back to a default.
    ///
    /// The bound is `DeserializeOwned` rather than `Deserialize<'a>` because
    /// the result must not borrow from the map: the caller gets a value it
    /// owns outright, so it can outlive the `&self` borrow.
    #[must_use]
    pub fn meta_value<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        // `and_then` chains two `Option`s: if `get` finds a value, the closure
        // runs and its own `Option` becomes the result; otherwise `None`
        // passes straight through. `.ok()` turns the `Result` of
        // `from_value` into an `Option`, discarding the error detail.
        // `value.clone()` is needed because `from_value` takes ownership.
        self.meta
            .get(key)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }

    /// Reads a boolean flag from the metadata, defaulting to `false`.
    #[must_use]
    pub fn meta_flag(&self, key: &str) -> bool {
        // `unwrap_or` supplies the value used when the `Option` is `None`.
        self.meta_value(key).unwrap_or(false)
    }

    /// Link depth of the request, `0` for start requests.
    #[must_use]
    pub fn depth(&self) -> u32 {
        self.meta_value(DEPTH_KEY).unwrap_or(0)
    }

    /// Sets the link depth.
    pub fn set_depth(&mut self, depth: u32) {
        // `depth.into()` converts the `u32` into a `serde_json::Value`
        // directly; integers cannot fail to serialise, so no `Result` here.
        self.meta.insert(DEPTH_KEY.to_owned(), depth.into());
    }

    /// Number of retries already attempted.
    #[must_use]
    pub fn retries(&self) -> u32 {
        self.meta_value(RETRY_KEY).unwrap_or(0)
    }

    /// Sets the retry count.
    pub fn set_retries(&mut self, retries: u32) {
        self.meta.insert(RETRY_KEY.to_owned(), retries.into());
    }

    /// Number of redirects already followed to reach this request.
    #[must_use]
    pub fn redirects(&self) -> u32 {
        self.meta_value(REDIRECT_KEY).unwrap_or(0)
    }

    /// Sets the redirect count.
    pub fn set_redirects(&mut self, redirects: u32) {
        self.meta.insert(REDIRECT_KEY.to_owned(), redirects.into());
    }

    /// Prepares this request to be sent again as the next hop, on its way to
    /// `target`.
    ///
    /// # Why this exists
    ///
    /// Several middlewares derive a new request from one that has already
    /// been sent: the redirect and meta-refresh middlewares follow a hop, and
    /// the retry middleware sends the same URL again. Each of them used to
    /// clone the request and then remember, one line at a time, which headers
    /// and meta keys belonged to the hop just completed and had to be
    /// cleared. The lists were different at every site and drifted, and four
    /// separate bugs came out of that single shape: a stale `Cookie` from the
    /// previous hop, a cache-hit marker carried onto a fresh request, a
    /// duplicate-filter exemption inherited by a different URL, and an
    /// `https` `Referer` leaked to a plaintext target.
    ///
    /// So the rule lives here, once, next to the keys it reasons about.
    /// **A new meta key added above belongs either in `PER_HOP_META` or
    /// deliberately outside it**, and a middleware that derives a request
    /// calls this rather than writing its own list.
    ///
    /// # What it does
    ///
    /// Clears the state that described the completed hop: the retry count and
    /// the cache-hit marker. Removes everything a middleware filled in for the
    /// attempt just made ([`Request::forget_filled`]): every value
    /// [`FILLED_KEY`] names, which the chain fills in again for the next one,
    /// and the `Cookie` header the jar built, which the cookie middleware
    /// builds again for the new URL, putting back the `Cookie` header the
    /// caller set (see below). Drops the `Referer` when
    /// `target` is not `https` and the referrer is, so an `https` page URL is
    /// never sent in clear. Drops every credential header (a name in
    /// [`CREDENTIAL_HEADERS`] or a value marked sensitive: `Authorization`,
    /// `Proxy-Authorization`, the caller's `Cookie`, a spider's `X-Api-Key`
    /// marked sensitive) and any `robots.txt` exemption when `target` is on a
    /// different origin, because none of them was granted for that host. The
    /// sign-in and `HttpAuthMiddleware` put their own `Authorization` back on a
    /// request to an origin they cover. An unmarked header no standard names
    /// is not a credential and goes with the request.
    ///
    /// It deliberately keeps the crawl-scoped state: depth, the redirect
    /// count (the caller owns that), a proxy or a download timeout the spider
    /// set, and the spider's own intent flags such as `dont_cache` and
    /// `handle_httpstatus_all`. It does not set the URL; the caller does that
    /// after calling this.
    ///
    /// # The `Cookie` header: whose it is is recorded, never guessed
    ///
    /// The header has two writers. The caller's cookies are input: the spider
    /// owns them, and they reach every download of this request on the origin
    /// they were set for, whether the jar is on, off or opted out, and whether
    /// or not the jar accepts them. The jar's header is output: built for one
    /// URL just before one download, and stale for any other. This used to
    /// remove the header on every hop as if it were always output. A caller's
    /// cookie then survived a retry or a redirect within its origin only if the
    /// jar had merged it and built it again; a `dont_merge_cookies` request, a
    /// crawl with `cookies_enabled` off, and a bare token the jar refuses had
    /// nobody to put it back, and lost it on the first retry.
    ///
    /// Now the cookie middleware records its output when it writes it, by
    /// keeping the caller's header under [`SPIDER_COOKIE_KEY`], so this
    /// removes exactly the output and restores exactly the input. A header
    /// with no record is the caller's, and is left alone. On a change of
    /// origin the caller's header goes too, as every credential does: a
    /// cookie set by hand for one site is not sent to another. The pairs of it that
    /// the jar accepted follow the jar's own domain rules instead.
    pub fn reset_for_hop(&mut self, target: &Url) {
        for key in PER_HOP_META {
            self.meta.remove(*key);
        }
        // What the chain filled in for the attempt just made, the jar's
        // cookie among it, is filled in again for the next one.
        self.forget_filled();
        // `no-referrer-when-downgrade`, applied again here because the
        // referer middleware only ever saw the previous hop's scheme.
        if target.scheme() != "https"
            && self
                .headers
                .get(header::REFERER)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|referer| referer.starts_with("https://"))
        {
            self.headers.remove(header::REFERER);
        }
        // Credentials, cookies set by hand and exemptions are granted per
        // origin, never carried. Which headers are credentials is the one
        // rule `CREDENTIAL_HEADERS` and the sensitive mark make.
        if self.url.origin() != target.origin() {
            if let Cow::Owned(kept) = redacted_headers(&self.headers, Purpose::OtherOrigin) {
                self.headers = kept;
            }
            self.meta.remove(IGNORE_ROBOTS_KEY);
        }
    }

    /// Takes the `Cookie` header the caller set off this request, wherever it
    /// is kept, and removes the jar's header with it: afterwards the request
    /// has no `Cookie` header and no [`SPIDER_COOKIE_KEY`]. For the cookie
    /// middleware, which decides what goes on the wire.
    ///
    /// Several `Cookie` values a caller appended become one, joined by `"; "`,
    /// because a request sends one `Cookie` header; it is marked sensitive
    /// when any of them was.
    pub(crate) fn take_caller_cookie(&mut self) -> Option<HeaderValue> {
        if let Some(kept) = self.meta.remove(SPIDER_COOKIE_KEY) {
            self.headers.remove(header::COOKIE);
            return caller_cookie_from_meta(&kept);
        }
        let mut values: Vec<HeaderValue> = self
            .headers
            .get_all(header::COOKIE)
            .iter()
            .cloned()
            .collect();
        self.headers.remove(header::COOKIE);
        if values.len() <= 1 {
            return values.pop();
        }
        let sensitive = values.iter().any(HeaderValue::is_sensitive);
        let joined = values
            .iter()
            .map(HeaderValue::as_bytes)
            .collect::<Vec<_>>()
            .join(&b"; "[..]);
        // Valid values joined by `"; "` are a valid value; should that ever
        // fail, the first value still goes rather than none.
        let Ok(mut joined) = HeaderValue::from_bytes(&joined) else {
            return values.into_iter().next();
        };
        joined.set_sensitive(sensitive);
        Some(joined)
    }

    /// Puts `built`, the header the jar built for this download, in the
    /// `Cookie` header, and records that it is the jar's by keeping `caller`,
    /// the caller's own header, under [`SPIDER_COOKIE_KEY`]. For the cookie
    /// middleware.
    pub(crate) fn set_jar_cookie(&mut self, built: HeaderValue, caller: Option<&HeaderValue>) {
        self.meta
            .insert(SPIDER_COOKIE_KEY.to_owned(), caller_cookie_to_meta(caller));
        self.headers.insert(header::COOKIE, built);
    }

    /// Host of the request URL, if any.
    ///
    /// Used to pick the downloader's per-host slot, which throttles requests,
    /// and by `HttpAuthMiddleware` to decide whether its credentials apply.
    /// Returns `None` for URLs without a host, such as `data:` URLs.
    #[must_use]
    pub fn domain(&self) -> Option<&str> {
        // Returning `Option<&str>` borrows from `self.url` rather than
        // allocating a new `String`; the borrow lives as long as `&self`.
        self.url.host_str()
    }

    /// The URL as the duplicate filter sees it: one string for two spellings
    /// of one download, and two strings for two different downloads.
    ///
    /// The query parameters are sorted, empty ones and `utm_*` ones removed,
    /// percent-escapes upper-cased, and the user name, password and fragment
    /// dropped, so a URL signing in and the same URL without credentials are
    /// one download, and so are two links to one page from two campaigns.
    /// Nothing is decoded, so two URLs
    /// whose parameters differ in any byte stay apart. The rule, and the
    /// reason for each part of it, lives with the routines that apply
    /// it, in `canonical.rs` (which `LinkExtractor::canonicalize` calls too)
    /// and [`crate::url::canonical`]. There used to be a second copy written
    /// out here. The two drifted, and this copy decoded the query, which
    /// gave two different pages one fingerprint and left the second
    /// unfetched.
    #[must_use]
    pub fn canonical_url(&self) -> String {
        // A copy, so the request's own URL is left untouched; the canonical
        // form is only for hashing, not for fetching.
        crate::url::canonical(&self.url, &[]).to_string()
    }

    /// Stable fingerprint over method, canonical URL, and body, used by
    /// duplicate filters.
    ///
    /// The three parts are separated by a `\0` byte so that, for example,
    /// method `GE` with URL `T...` cannot collide with method `GET`.
    /// `blake3` is a fast cryptographic hash; the result is 32 bytes and
    /// stable across processes and machines, unlike Rust's `Hash` trait.
    ///
    /// Stable is a promise, because the value is stored, as the key of the
    /// `SqliteScheduler` `queue_seen` table and a column of its queue, and as the
    /// HTTP cache's file names: a change to what this hashes is a change to
    /// persisted data, which a store opened afterwards does not recompute.
    /// `fingerprints_are_pinned_because_they_are_persisted` fails on it.
    #[must_use]
    pub fn fingerprint(&self) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(self.method.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(self.canonical_url().as_bytes());
        hasher.update(b"\0");
        // `if let Some(body) = &self.body` borrows the body instead of moving
        // it out of `self`, which is required because we only hold `&self`.
        if let Some(body) = &self.body {
            hasher.update(body);
        }
        hasher.finalize()
    }

    /// Whether `other` asks for the same resource as this request, however
    /// its URL is spelled: the same [`Request::fingerprint`], so a different
    /// query order, percent-escape case or fragment makes no difference.
    ///
    /// # Why one comparison
    ///
    /// The duplicate filter compares fingerprints, so "is this hop the page I
    /// already have" must be asked the same way, or a hop spelled differently
    /// from the page is judged new by one check and a duplicate by the other.
    /// The engine asked by fingerprint and redirect count, and the meta
    /// refresh middleware by raw URL, fragment included, so a `302 Location:
    /// /a` on `/a` (a cookie check), a hop that only reorders the query or
    /// changes a percent-escape's case, and a meta refresh to `#main` each
    /// lost the page: the hop was queued, and the duplicate filter, which had
    /// the page's fingerprint, dropped it. The engine's `handed_back` and
    /// `redirect::follow` both ask this.
    ///
    /// # Both sides as the queue holds them
    ///
    /// The fingerprint strips only the `utm_*` keys; the keys
    /// `Settings::strip_query` names come off in the engine, on the way into
    /// the queue (`crate::url::strip_query`). So both requests compared must
    /// already have lost them, or a hop that only adds such a key is judged
    /// another page here and the page itself by the duplicate filter, which
    /// drops it. A popped request has; a hop is stripped where it is built
    /// (`redirect::follow`, through its `HopPolicy`) and again by the
    /// engine's `handed_back` before it asks.
    #[must_use]
    pub fn is_same_resource(&self, other: &Self) -> bool {
        self.fingerprint() == other.fingerprint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves that canonicalisation sorts query parameters alphabetically
    /// and strips the `#fragment`.
    #[test]
    fn canonical_url_sorts_query_and_drops_fragment() -> Result<()> {
        let request = Request::get("https://example.com/a?b=2&a=1#top")?;
        assert_eq!(request.canonical_url(), "https://example.com/a?a=1&b=2");
        Ok(())
    }

    /// Proves that parameter order does not change the fingerprint but a
    /// different parameter value does.
    #[test]
    fn fingerprint_ignores_parameter_order() -> Result<()> {
        let one = Request::get("https://example.com/?x=1&y=2")?;
        let two = Request::get("https://example.com/?y=2&x=1")?;
        let three = Request::get("https://example.com/?y=2&x=3")?;
        assert_eq!(one.fingerprint(), two.fingerprint());
        assert_ne!(one.fingerprint(), three.fingerprint());
        Ok(())
    }

    /// Proves that the method and the body take part in the fingerprint, so
    /// a `GET` and a `POST` to the same URL, or two `POST`s with different
    /// payloads, are not treated as duplicates.
    #[test]
    fn fingerprint_distinguishes_method_and_body() -> Result<()> {
        let get = Request::get("https://example.com/")?;
        let post = Request::post("https://example.com/", "a=1")?;
        let post_other = Request::post("https://example.com/", "a=2")?;
        assert_ne!(get.fingerprint(), post.fingerprint());
        assert_ne!(post.fingerprint(), post_other.fingerprint());
        Ok(())
    }

    /// Proves two different resources never share a fingerprint just because
    /// a form decoder would read their queries alike.
    ///
    /// The fingerprint used to decode the query, and the decode is lossy: both
    /// Latin-1 escapes below became U+FFFD, the two cities got one
    /// fingerprint, and whichever was enqueued second was dropped as a
    /// duplicate and never fetched. `+` and `%20`, `flag` and `flag=`, and
    /// `%61` and `a` collapsed the same way, and a server reading the raw
    /// query may answer each pair differently.
    #[test]
    fn fingerprint_keeps_apart_queries_only_a_form_decoder_would_merge() -> Result<()> {
        let pairs = [
            (
                "https://example.com/s?city=M%FCnchen",
                "https://example.com/s?city=M%FEnchen",
            ),
            (
                "https://example.com/s?q=a+b",
                "https://example.com/s?q=a%20b",
            ),
            ("https://example.com/s?flag", "https://example.com/s?flag="),
            ("https://example.com/s?a=1", "https://example.com/s?%61=1"),
        ];
        for (left, right) in pairs {
            assert_ne!(
                Request::get(left)?.fingerprint(),
                Request::get(right)?.fingerprint(),
                "{left} and {right} are different resources to a server reading the raw \
                 query, so they must not share a fingerprint: the second would be dropped \
                 as a duplicate and never fetched"
            );
        }
        Ok(())
    }

    /// Proves the fingerprints of a handful of URLs are exactly the values
    /// recorded for fingerprint version 3, which are version 2's for every
    /// URL without a user name or password.
    ///
    /// A fingerprint is stored data, not just a number in memory: the
    /// persistent queue, its duplicate set and the HTTP cache all keep it.
    /// Changing it by accident re-fetches pages after an upgrade, and no
    /// other test notices, because every other test computes both sides with
    /// the same code. These values were computed outside this crate, by a
    /// separate program applying the rule, so they do not merely repeat it.
    #[test]
    fn fingerprints_are_pinned_because_they_are_persisted() -> Result<()> {
        let pinned = [
            (
                "https://example.com/",
                "3ab048087177ae8b530b74b948b5e4b483c84011a26d569c35fd0b32e9cf529d",
            ),
            // Version 3: the credentials are not part of the page, so this is
            // the value of the URL above, which the separate program computed.
            (
                "https://reader:secret@example.com/",
                "3ab048087177ae8b530b74b948b5e4b483c84011a26d569c35fd0b32e9cf529d",
            ),
            (
                "https://token@example.com/",
                "3ab048087177ae8b530b74b948b5e4b483c84011a26d569c35fd0b32e9cf529d",
            ),
            (
                "https://example.com/a?b=2&a=1#top",
                "70f6ca12a370cf2dd27cd3a625dc398960ff0294f6a78bc666dba88027e1ade3",
            ),
            (
                "https://example.com/s?q=a+b",
                "6e98ee7b3d9f9ad432427e312ac351e5884100d466c1c731c84347af4458d7ac",
            ),
            (
                "https://example.com/s?q=a%20b",
                "307f1abe96791748663870628106b3bddb01f4233811fc5f6d7dc9d20db4ecca",
            ),
            (
                "https://example.com/s?flag",
                "2a42ef2be3c96f5dd4e681091fe6682bca42176f170d2617ecc94d9543340670",
            ),
            (
                "https://example.com/s?city=M%FCnchen",
                "e33540a8dccfab8e166badd7571446d1f49ea18febf227d642a3c574188db63a",
            ),
            (
                "https://example.com/s?city=M%FEnchen",
                "a02017506630ed8b9aacb76b215105dea7b7042524f06019618217228ea9f607",
            ),
            // Version 5: a path's escapes upper-cased, so both spellings are
            // the value of the upper-case one, which the separate program
            // computed.
            (
                "https://example.com/caf%C3%A9",
                "2b2be0f2a08202f9cd12f13ebab5c6af279ddb720ef4124fda6c7168f96c7cd1",
            ),
            (
                "https://example.com/caf%c3%a9",
                "2b2be0f2a08202f9cd12f13ebab5c6af279ddb720ef4124fda6c7168f96c7cd1",
            ),
        ];
        for (url, expected) in pinned {
            assert_eq!(
                Request::get(url)?.fingerprint().to_hex().as_str(),
                expected,
                "the fingerprint of {url} changed. Fingerprints are persisted (the \
                 SqliteScheduler queue and seen table, the HTTP cache's file names), so \
                 this re-fetches pages after an upgrade. If it is deliberate, say in \
                 CHANGELOG.md what an existing database and cache do, and update this table"
            );
        }
        Ok(())
    }

    /// Proves that every field, including the `http` types that need
    /// `http_serde`, survives a trip through JSON, which is what a
    /// persistent scheduler relies on.
    #[test]
    fn round_trips_through_json() -> Result<()> {
        let request = Request::post("https://example.com/", "payload")?
            .with_header("x-test", "1")?
            .with_priority(5)
            .with_callback("parse_item")
            .with_meta("depth", &3_u32)?;
        let json = serde_json::to_string(&request)?;
        let back: Request = serde_json::from_str(&json)?;
        assert_eq!(back.url, request.url);
        assert_eq!(back.method, Method::POST);
        assert_eq!(
            back.headers.get("x-test").and_then(|v| v.to_str().ok()),
            Some("1")
        );
        assert_eq!(back.priority, 5);
        // `as_deref` turns `Option<String>` into `Option<&str>` for comparison.
        assert_eq!(back.callback.as_deref(), Some("parse_item"));
        assert_eq!(back.depth(), 3);
        assert_eq!(back.body.as_deref(), Some(&b"payload"[..]));
        Ok(())
    }

    /// Proves a sensitive header value and the credentials of a proxy URL are
    /// left out of the JSON while everything beside them round-trips.
    ///
    /// A persistent queue stores the request the middleware chain produced,
    /// so without this it held session cookies, basic credentials and proxy
    /// passwords in plain text.
    #[test]
    fn serialisation_leaves_out_sensitive_headers_and_proxy_credentials() -> Result<()> {
        let mut request = Request::get("https://example.com/")?
            .with_header("x-test", "1")?
            .with_meta(PROXY_KEY, &"http://crawler:hunter2@proxy.test:3128")?;
        let mut secret = HeaderValue::from_static("Basic c2VjcmV0");
        secret.set_sensitive(true);
        request.headers.insert(header::AUTHORIZATION, secret);
        request
            .headers
            .append("x-test", HeaderValue::from_static("2"));

        let json = serde_json::to_string(&request)?;
        assert!(!json.contains("c2VjcmV0"), "a sensitive header was written");
        assert!(!json.contains("hunter2"), "a proxy password was written");
        let back: Request = serde_json::from_str(&json)?;
        assert!(!back.headers.contains_key(header::AUTHORIZATION));
        let repeated: Vec<_> = back.headers.get_all("x-test").iter().collect();
        assert_eq!(repeated, ["1", "2"], "a repeated header lost a value");
        assert_eq!(
            back.meta_value::<String>(PROXY_KEY).as_deref(),
            Some("http://proxy.test:3128/")
        );
        // The request itself is untouched: serialising only writes less.
        assert!(request.headers.contains_key(header::AUTHORIZATION));
        Ok(())
    }

    /// Proves a request URL is written without its user name and password,
    /// whichever it has, and a URL without either exactly as before.
    ///
    /// A crawl takes them out before a scheduler stores the request; this is
    /// the rule for a request that reaches a queue some other way. A row an
    /// earlier release wrote with them still reads back with them, for the
    /// engine to take out.
    #[test]
    fn a_request_url_is_written_without_its_credentials() -> Result<()> {
        for (url, written) in [
            (
                "https://reader:s3cret@example.com/a?b=1#c",
                "https://example.com/a?b=1#c",
            ),
            ("https://t0ken@example.com/", "https://example.com/"),
            ("https://example.com:8443/a", "https://example.com:8443/a"),
        ] {
            let json = serde_json::to_string(&Request::get(url)?)?;
            assert!(
                json.starts_with(&format!("{{\"url\":\"{written}\"")),
                "{url} was written as {json}"
            );
            assert!(!json.contains("s3cret") && !json.contains("t0ken"));
        }
        let earlier = r#"{"url":"https://reader:s3cret@example.com/","method":"GET","headers":{}}"#;
        let back: Request = serde_json::from_str(earlier)?;
        assert_eq!(back.url.password(), Some("s3cret"));
        Ok(())
    }

    /// A request as a persistent queue hands it back: serialised and read
    /// again.
    fn from_queue(request: &Request) -> Result<Request> {
        Ok(serde_json::from_str(&serde_json::to_string(request)?)?)
    }

    /// The `Cookie` header of `request`, as bytes.
    fn cookie(request: &Request) -> Option<&[u8]> {
        request
            .headers
            .get(header::COOKIE)
            .map(HeaderValue::as_bytes)
    }

    /// A header built by the jar: marked sensitive, as the middleware marks it.
    fn built(text: &'static str) -> HeaderValue {
        let mut value = HeaderValue::from_static(text);
        value.set_sensitive(true);
        value
    }

    /// Proves a hop removes the `Cookie` header the jar built and restores the
    /// caller's, leaves a caller's header with no record alone, and drops the
    /// caller's header when the origin changes.
    ///
    /// The hop used to remove the header on every hop as if it were always the
    /// jar's, so a cookie a spider set by hand was lost on a retry whenever the
    /// jar was off, opted out, or had refused it.
    #[test]
    fn a_hop_removes_the_jars_cookie_and_keeps_the_callers() -> Result<()> {
        let same = Url::parse("https://example.com/next")?;
        let other = Url::parse("https://other.test/next")?;

        let mut own = Request::get("https://example.com/")?.with_header("cookie", "token")?;
        own.reset_for_hop(&same);
        assert_eq!(
            cookie(&own),
            Some(&b"token"[..]),
            "a header nobody recorded as the jar's is the caller's and must survive the hop"
        );

        let mut jarred = Request::get("https://example.com/")?.with_header("cookie", "token")?;
        let caller = jarred.take_caller_cookie();
        assert!(cookie(&jarred).is_none());
        jarred.set_jar_cookie(built("token; site=1"), caller.as_ref());
        let mut hop = jarred.clone();
        hop.reset_for_hop(&same);
        assert_eq!(
            cookie(&hop),
            Some(&b"token"[..]),
            "the jar's header must go and the caller's come back"
        );
        assert!(!hop.meta.contains_key(SPIDER_COOKIE_KEY));

        let mut site_only = Request::get("https://example.com/")?;
        site_only.set_jar_cookie(built("site=1"), None);
        site_only.reset_for_hop(&same);
        assert!(
            cookie(&site_only).is_none(),
            "the jar's header must not survive a hop"
        );

        let own = Request::get("https://example.com/")?.with_header("cookie", "token")?;
        for mut request in [own, jarred] {
            request.reset_for_hop(&other);
            assert!(
                cookie(&request).is_none(),
                "a cookie set by hand for one origin must not follow a redirect to another"
            );
        }
        Ok(())
    }

    /// Proves several `Cookie` values a caller appended are taken as one
    /// header, sensitive when any of them was.
    #[test]
    fn appended_caller_cookies_are_taken_as_one_header() -> Result<()> {
        let mut request = Request::get("https://example.com/")?.with_header("cookie", "a=1")?;
        request.headers.append(header::COOKIE, built("b=2"));
        let taken = request
            .take_caller_cookie()
            .ok_or_else(|| crate::Error::other("the caller's cookies were lost"))?;
        assert_eq!(taken.as_bytes(), b"a=1; b=2");
        assert!(taken.is_sensitive());
        assert!(cookie(&request).is_none());
        Ok(())
    }

    /// Proves a caller cookie kept while the jar's header is on the wire comes
    /// back from a queue when it is not sensitive, and is neither written nor
    /// printed when it is, while a hop in memory still keeps it.
    #[test]
    fn a_kept_caller_cookie_is_written_only_when_not_sensitive() -> Result<()> {
        let mut plain = Request::get("https://example.com/")?;
        plain.set_jar_cookie(
            built("site=1"),
            Some(&HeaderValue::from_static("api_key=plain-value")),
        );
        let mut back = from_queue(&plain)?;
        assert_eq!(
            cookie(&back),
            Some(&b"api_key=plain-value"[..]),
            "the jar's header is never written; the caller's is written in its place"
        );
        assert!(!back.meta.contains_key(SPIDER_COOKIE_KEY));
        assert_eq!(
            back.take_caller_cookie(),
            Some(HeaderValue::from_static("api_key=plain-value")),
            "a caller cookie not marked sensitive must come back from the queue"
        );

        let mut sensitive = Request::get("https://example.com/")?;
        sensitive.set_jar_cookie(built("site=1"), Some(&built("api_key=secret-value")));
        let json = serde_json::to_string(&sensitive)?;
        assert!(
            !json.contains("secret-value"),
            "a caller cookie marked sensitive was written"
        );
        assert!(
            !format!("{sensitive:?}").contains("secret-value"),
            "Debug printed a caller cookie marked sensitive"
        );
        let mut back: Request = serde_json::from_str(&json)?;
        assert!(back.take_caller_cookie().is_none());

        let mut hop = sensitive;
        hop.reset_for_hop(&Url::parse("https://example.com/next")?);
        let kept = hop
            .headers
            .get(header::COOKIE)
            .ok_or_else(|| crate::Error::other("the caller's cookie was lost on the hop"))?;
        assert_eq!(kept.as_bytes(), b"api_key=secret-value");
        assert!(kept.is_sensitive(), "and it must still be marked sensitive");

        let raw = HeaderValue::from_bytes(b"k=\xe9")?;
        let mut not_text = Request::get("https://example.com/")?;
        not_text.set_jar_cookie(built("site=1"), Some(&raw));
        assert_eq!(from_queue(&not_text)?.take_caller_cookie(), Some(raw));
        Ok(())
    }

    /// Proves a header and a meta value a middleware filled in are neither
    /// written nor kept by a hop, while the same values set by the spider
    /// are, and that the record itself is never written.
    ///
    /// `user_agent` and `download_timeout` fill a value in only where there is
    /// none, and nothing told theirs from a spider's, so a retry queued under
    /// one user agent was sent with it by a crawl resumed under another.
    #[test]
    fn a_value_a_middleware_filled_in_is_neither_written_nor_carried_by_a_hop() -> Result<()> {
        let mut filled = Request::get("https://example.com/")?;
        filled.fill_header(header::USER_AGENT, HeaderValue::from_static("old-agent/1"));
        filled.fill_meta(DOWNLOAD_TIMEOUT_KEY, &7_u64)?;
        assert!(filled.is_filled_header(&header::USER_AGENT));
        assert!(filled.is_filled_meta(DOWNLOAD_TIMEOUT_KEY));

        let json = serde_json::to_string(&filled)?;
        for written in ["old-agent", DOWNLOAD_TIMEOUT_KEY, FILLED_KEY] {
            assert!(!json.contains(written), "{written} was written: {json}");
        }
        let mut hop = filled.clone();
        hop.reset_for_hop(&Url::parse("https://example.com/next")?);
        assert!(!hop.headers.contains_key(header::USER_AGENT));
        assert!(!hop.meta.contains_key(DOWNLOAD_TIMEOUT_KEY));
        assert!(!hop.meta.contains_key(FILLED_KEY));
        // Serialising writes less and changes nothing.
        assert!(filled.headers.contains_key(header::USER_AGENT));

        let own = Request::get("https://example.com/")?
            .with_header("user-agent", "spider-agent/1")?
            .with_meta(DOWNLOAD_TIMEOUT_KEY, &9_u64)?;
        let back = from_queue(&own)?;
        assert_eq!(
            back.headers.get(header::USER_AGENT),
            own.headers.get(header::USER_AGENT)
        );
        assert_eq!(back.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY), Some(9));
        let mut hop = own;
        hop.reset_for_hop(&Url::parse("https://example.com/next")?);
        assert!(hop.headers.contains_key(header::USER_AGENT));
        assert_eq!(hop.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY), Some(9));
        Ok(())
    }

    /// Proves setting a value a middleware filled in makes it the caller's,
    /// kept by a queue, and that the record goes once it names nothing.
    #[test]
    fn setting_a_filled_value_makes_it_the_callers() -> Result<()> {
        let mut request = Request::get("https://example.com/")?;
        request.fill_header(header::USER_AGENT, HeaderValue::from_static("old-agent/1"));
        request.fill_meta(DOWNLOAD_TIMEOUT_KEY, &7_u64)?;
        let mut request = request.with_header("user-agent", "spider-agent/1")?;
        assert!(!request.is_filled_header(&header::USER_AGENT));
        assert!(request.meta.contains_key(FILLED_KEY));
        request.set_meta(DOWNLOAD_TIMEOUT_KEY, &9_u64)?;
        assert!(
            !request.meta.contains_key(FILLED_KEY),
            "a record naming nothing must go"
        );
        let back = from_queue(&request)?;
        assert_eq!(
            back.headers
                .get(header::USER_AGENT)
                .map(HeaderValue::as_bytes),
            Some(&b"spider-agent/1"[..])
        );
        assert_eq!(back.meta_value::<u64>(DOWNLOAD_TIMEOUT_KEY), Some(9));
        Ok(())
    }

    /// Proves the proxy rule over each spelling the HTTP client accepts, over
    /// spellings it refuses, and that a proxy without credentials is written
    /// exactly as given.
    #[test]
    fn a_proxy_url_loses_only_its_credentials() {
        let cases = [
            ("http://proxy.test:3128", "http://proxy.test:3128"),
            (
                "http://user:pass@proxy.test:3128",
                "http://proxy.test:3128/",
            ),
            ("http://user@proxy.test:3128", "http://proxy.test:3128/"),
            (
                "socks5://us%40er:p%3Ass@proxy.test:1080",
                "socks5://proxy.test:1080",
            ),
            ("user:pass@proxy.test:3128", "http://proxy.test:3128/"),
            ("proxy.test:3128", "proxy.test:3128"),
            ("not a proxy, secret@", ""),
            // A password the URL parser cannot read sent the fallback to a
            // host called `http` with no credentials, and the text was
            // returned as it was, password included.
            ("http://user:pa#ss@proxy.test:3128", ""),
            ("http://user:pa/ss@proxy.test:3128", ""),
            ("http://user:pa?ss@proxy.test:3128", ""),
            ("http://user:secret@proxy.test:99999", ""),
        ];
        for (given, written) in cases {
            assert_eq!(without_credentials(given), written, "for {given}");
        }
    }
}
