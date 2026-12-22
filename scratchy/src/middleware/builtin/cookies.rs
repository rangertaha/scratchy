//! Cookie handling: one jar per crawl, filled from `Set-Cookie` headers
//! and replayed on later requests to the same site.
//!
//! # What lives here
//!
//! `CookiesMiddleware`, a downloader middleware installed by default (after
//! `redirect`, before `httpcache`) when `cookies_enabled` is on. It uses both
//! downloader hooks: `process_request` runs just before a request goes on
//! the wire and adds the `Cookie` header; `process_response` runs as soon as
//! the response comes back and reads its `Set-Cookie` headers into the jar.
//!
//! # What it changes
//!
//! Requests gain a `Cookie` header built from the jar for their URL, using
//! the `cookie_store` crate to apply the same domain, path, `Secure` and
//! expiry rules a browser does, so a login cookie set on `/login` follows
//! the crawl to `/account` but never to another host. The header lists
//! cookies in the order RFC 6265 section 5.4 gives: longer paths first, then
//! older cookies first. The jar is one `CookieStore` for the whole crawl,
//! shared by all workers, which is why it sits behind a `Mutex`.
//!
//! # Public suffixes
//!
//! A cookie whose `Domain` is a public suffix by the Public Suffix List
//! (`Domain=com`, `Domain=co.uk`, `Domain=github.io`; the `psl` crate compiles
//! the list in) is refused, unless the request's host is that very name, in
//! which case it is kept as host-only: RFC 6265 section 5.3 step 5, as a
//! browser applies it. `CookieStore` applies the rule only when it is handed
//! a list, and a default store has none, so the jar applies it itself. Before
//! it did, any page could set a cookie every other site under its suffix was
//! sent, fixing a session on every `.com` host in a broad crawl, or fill
//! those sites' header bound so their own session cookie was evicted.
//!
//! # A `Cookie` header the spider sets
//!
//! The `Cookie` header has two writers, and which one wrote it is recorded,
//! never guessed from the value. The spider's header is input, and the spider
//! owns it. The jar's header is output, built for one URL just before one
//! download. On every download this middleware takes the spider's header,
//! from the header itself or from where an earlier pass kept it, stores each
//! pair the jar accepts as if the site had set it for the URL, and sends the
//! spider's header exactly as written, followed by the jar's cookies for the
//! URL except those with a name the spider set, whose value the spider's
//! header already gives. A pair the jar refuses, such as a bare token, is sent
//! all the same: it is part of the spider's header.
//!
//! When the jar adds anything, the header on the request becomes output. It is
//! marked sensitive, and the spider's own header is kept under the
//! `spider_cookie` meta key (`SPIDER_COOKIE_KEY`), whose presence records that
//! the header is the jar's. So:
//!
//! * a hop (`Request::reset_for_hop`: a retry, a redirect, a meta refresh)
//!   removes the jar's header and puts the spider's back. It drops the
//!   spider's too only when the origin changes, as it drops every credential
//!   header (`request::CREDENTIAL_HEADERS`);
//!   the pairs the jar accepted follow the jar's domain rules instead;
//! * a persistent queue never stores the jar's header, and stores the
//!   spider's under `spider_cookie` unless the spider marked its header
//!   sensitive, so a resumed crawl sends the spider's cookie again. A spider
//!   that does not want its own cookie stored marks the header sensitive;
//! * with `dont_merge_cookies`, or with this middleware not installed, the
//!   spider's header is sent as it is, and a hop keeps it the same way.
//!
//! Before the record, a hop removed the header as though it were always the
//! jar's, and this middleware put the jar's header in place of the spider's
//! whenever the jar had something for the URL. A `dont_merge_cookies` request
//! lost its cookie on the first retry, a crawl with cookies off lost it on
//! every hop, a bare token was dropped as soon as the site set a cookie of its
//! own, and a hand-set cookie did not survive a resume.
//!
//! # Limits
//!
//! A jar that keeps every cookie it is given grows for as long as the crawl
//! runs, and it grows where it hurts: in the `Cookie` header of every request
//! to the site. A news site that remembers each article read with a cookie of
//! its own (`recently_viewed_article_000123=1`) adds one cookie per page.
//! Before these limits, after 242 pages the header was 8,226 bytes, the
//! server answered `400 Request Header Too Large` to every further request,
//! and the crawl of that site ended early with no error. For a crawl that
//! polls sites for ever, that is a certainty rather than a risk.
//!
//! Browsers bound their jars, and RFC 6265 section 5.3 step 12 permits it.
//! The limits here are a browser's, so a site that works in a browser keeps
//! working:
//!
//! (The links below spell out the full path because this module also has a
//! one-line doc on its `pub mod` in `builtin/mod.rs`, and rustdoc resolves
//! the links of such a module from the parent, where these names are not in
//! scope.)
//!
//! * [`MAX_COOKIE_BYTES`](crate::middleware::builtin::cookies::MAX_COOKIE_BYTES),
//!   4096: a cookie whose name and value together are longer is refused, as
//!   Chromium and Firefox refuse it. Section 6.1 asks for at least 4096 bytes
//!   per cookie.
//! * [`MAX_SET_COOKIE_BYTES`](crate::middleware::builtin::cookies::MAX_SET_COOKIE_BYTES),
//!   8192: a `Set-Cookie` whose whole text, attributes and all, is longer
//!   is refused. The jar keeps each cookie's text, so a long `Path` or an
//!   unknown attribute would otherwise hold up to the header's size a cookie.
//! * [`MAX_COOKIES_PER_DOMAIN`](crate::middleware::builtin::cookies::MAX_COOKIES_PER_DOMAIN),
//!   180: Chromium's and Firefox's cap per domain; section 6.1 asks for at
//!   least 50. The domain is the one the jar files the cookie under, so a
//!   host-only cookie from `example.com` and one set with
//!   `Domain=example.com` share a cap, and `www.example.com` has its own.
//! * [`MAX_COOKIES`](crate::middleware::builtin::cookies::MAX_COOKIES), 3300:
//!   Chromium's total; section 6.1 asks for at least 3000. It matters for a
//!   broad crawl, where a cap per domain alone lets the jar grow with the
//!   number of sites.
//! * [`MAX_COOKIE_HEADER_BYTES`](crate::middleware::builtin::cookies::MAX_COOKIE_HEADER_BYTES),
//!   8000: the longest `Cookie` header sent.
//!
//! The cap per domain does not make the header safe on its own, so the
//! header has a bound of its own. 180 cookies of 4096 bytes is a header of
//! 720 KiB, and a request also carries the cookies of every parent domain.
//! Short cookies come close too: 180 of the 34-byte pairs above make 6 KiB,
//! and 180 pairs of 50 bytes are over the 8 KiB that nginx
//! (`large_client_header_buffers`) and Apache (`LimitRequestFieldSize`,
//! 8190) accept by default. 8000 bytes keeps the whole `Cookie: ` line inside
//! both, and is still larger than the largest single cookie the jar stores,
//! so no cookie is ever unsendable. Browsers have no such bound: they send
//! the oversized header, and a person clears their cookies. A crawler has
//! nobody to do that.
//!
//! # Eviction order
//!
//! The caps on stored cookies, per domain and in total, are checked after all
//! the `Set-Cookie` headers of a response are stored. While one is exceeded,
//! cookies are removed in this order:
//!
//! 1. Expired cookies. A server that expired a cookie wanted it gone, so
//!    these are not counted as evictions.
//! 2. The cookie used least recently: stored, refreshed, or sent on a request
//!    longest ago, which is the order section 5.3 asks for. The candidates are
//!    that domain's cookies for the cap per domain, and every cookie for the
//!    total.
//! 3. Among cookies last used at the same moment, which is every cookie sent
//!    on the same request, the one created most recently.
//!
//! The header bound is checked when the `Cookie` header of a request is built,
//! among the cookies about to be sent, and goes by sending alone:
//!
//! 1. A cookie never sent.
//! 2. The cookie sent longest ago.
//! 3. Among equals, the one created most recently.
//!
//! # Why eviction cannot lock a crawl out
//!
//! A bound on a cache is only safe when losing an entry costs one repeat, not
//! a cycle. Losing a cookie the site sets again on the next page costs
//! nothing. The cookie that can start a cycle is one a site sets once and
//! needs on every request, a login session. Evict it and the crawl is logged
//! out; a spider that logs in again is logged out again the next time the
//! site's other cookies push the session out, for as long as the crawl runs.
//! The orders above protect that cookie four ways:
//!
//! * A cookie in use is never the least recently used. A session is sent with
//!   every request to its site, so its last use is as recent as any cookie's.
//!   Cookies for paths the crawl has left, and sites it has not visited
//!   lately, go first.
//! * Cookies stored from the response being processed are the most recently
//!   used in the jar, so the caps take them only after every older cookie,
//!   which happens only when one response sets more cookies than a cap on its
//!   own. A refresh (the site setting the same cookie again) counts as a use.
//! * Cookies sent together tie on last use, and the tie goes against the
//!   newest. A session set at login is older than every cookie a site adds
//!   page by page after it, so it outlives them all. Chromium breaks the tie
//!   the other way, oldest first; under a cookie per page, that is the order
//!   that logs the session out.
//! * The header bound does not count storing as use. A response's cookies
//!   are stored after its request was sent, so by last use they are newer
//!   than the session that request carried, and one stamp for both let them
//!   push it out: a login set a 200-byte `session`, page 1 was sent with it,
//!   page 1's response set four cookies of 1950 bytes, and building page 2's
//!   header evicted the session, so `/account` went out logged out; a site
//!   setting such cookies on every response logged out each new login the
//!   same way. By last send, the session has been sent and the four have not,
//!   so one of the four goes.
//!
//! The price of the caps' tie-break is paid by a cookie set by the previous
//! page and sent once: when the next page adds a cookie to a full domain, that
//! one goes. A site that needs it again sets it again, which is one repeat.
//! The case left unprotected is a site that sets a cookie once, needs it on
//! several later requests, and meanwhile adds new cookies to a domain that
//! already holds 180.
//!
//! The price of the header bound's order is paid by the newest cookies. While
//! the header is full of cookies in use, a new cookie is evicted before it is
//! ever sent, and one the site sets on every response is evicted again each
//! time. That costs no request, which a lost login does, and it lasts until a
//! cookie in use expires, is deleted by the site, or stops matching the
//! requests. A caller's own `Cookie` header takes room from the bound too, but
//! the jar's cookies that do not fit beside it are left out of that request,
//! not evicted.
//!
//! # Settings and stats
//!
//! * `cookies_enabled` (setting): whether the middleware is installed.
//! * `dont_merge_cookies` (request meta, `DONT_MERGE_COOKIES_KEY`): opt a
//!   single request out of both sending and storing cookies.
//! * `cookies/evicted` (stat): unexpired cookies removed to keep within a
//!   limit. A value that keeps climbing means a site sets cookies faster
//!   than any limit keeps them; the crawl carries on. Expired cookies
//!   removed and oversized cookies refused are not counted.
//! * The `debug!` log line reports how many cookies each response stored and
//!   evicted. It never logs a cookie's name or value.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use cookie_store::{Cookie, CookieDomain, CookieExpiration, CookieStore, StoreAction};
use http::{HeaderValue, header};
use tracing::debug;
use url::Url;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow, ResponseFlow};
use crate::request::{DONT_MERGE_COOKIES_KEY, RedactedUrl, Request};
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;

/// The longest name plus value, in bytes, of a cookie the jar stores.
/// Chromium's and Firefox's limit; see the module documentation.
pub const MAX_COOKIE_BYTES: usize = 4096;

/// The longest `Set-Cookie` text the jar takes, its attributes with its name
/// and value: twice [`MAX_COOKIE_BYTES`], room for a full cookie and every
/// attribute a server sends. A browser bounds each attribute's value (1,024
/// bytes in Chromium); the jar keeps each cookie's whole text, so it bounds
/// that, and [`MAX_COOKIE_BYTES`] times the cookie limits no longer
/// understates what it can hold by a hundredfold.
pub const MAX_SET_COOKIE_BYTES: usize = 2 * MAX_COOKIE_BYTES;

/// The most cookies the jar keeps for one domain. Chromium's and Firefox's
/// limit; see the module documentation.
pub const MAX_COOKIES_PER_DOMAIN: usize = 180;

/// The most cookies the jar keeps in total. Chromium's limit; see the module
/// documentation.
pub const MAX_COOKIES: usize = 3300;

/// The longest `Cookie` header value sent, in bytes. Below the 8 KiB request
/// header lines nginx and Apache accept by default; see the module
/// documentation.
pub const MAX_COOKIE_HEADER_BYTES: usize = 8000;

/// When a cookie was created, last stored and last sent, on the jar's own
/// clock.
///
/// `cookie_store` records none of these, and eviction needs all three. The
/// clock is a counter rather than the time of day so that two events never tie
/// by accident and a test can rely on the order.
///
/// Storing and sending are kept apart because they mean different things to
/// the header bound: a cookie a response stored after a request was sent is
/// newer, but it is not in use, and one stamp for both let it push out the
/// session that request had just sent. See "Eviction order" in the module
/// documentation.
struct Stamp {
    /// When the cookie was first stored. A refresh keeps it, as section 5.3
    /// step 11 asks.
    created: u64,
    /// When the cookie was last stored or refreshed.
    stored: u64,
    /// When the cookie was last sent on a request, or `None` if it never has
    /// been. A refresh keeps it: the site set the same cookie again, and it is
    /// still the one in use.
    sent: Option<u64>,
    /// A copy of the cookie's expiry, so finding expired cookies does not
    /// need a lookup in the store for each one.
    expires: CookieExpiration,
}

impl Stamp {
    /// When the cookie was last stored, refreshed or sent: the order in which
    /// the caps on stored cookies evict.
    fn used(&self) -> u64 {
        self.sent.map_or(self.stored, |sent| sent.max(self.stored))
    }
}

/// Cookie names to their stamps, for one path.
type Names = HashMap<String, Stamp>;
/// Paths to their cookies, for one domain.
type Paths = HashMap<String, Names>;

/// A cookie's place in the jar: the domain, path and name the store files it
/// under.
struct Key {
    /// The domain, as `String::from(&CookieDomain)` gives it.
    domain: String,
    /// The path, as `String::from(&CookiePath)` gives it.
    path: String,
    /// The cookie's name.
    name: String,
}

/// One stamped cookie, borrowed: domain, path, name and stamp.
type Entry<'a> = (&'a str, &'a str, &'a str, &'a Stamp);

impl Key {
    /// Copies the place of a borrowed entry.
    fn of((domain, path, name, _): Entry<'_>) -> Self {
        Self {
            domain: domain.to_owned(),
            path: path.to_owned(),
            name: name.to_owned(),
        }
    }
}

/// A cookie about to go into a `Cookie` header.
struct Outgoing {
    /// Where it lives, so it can be evicted or stamped.
    key: Key,
    /// Its value.
    value: String,
    /// Its stamp's creation time.
    created: u64,
    /// Its stamp's last send.
    sent: Option<u64>,
}

/// The cookie store plus the bookkeeping that bounds it.
///
/// Every change to the store goes through this type, so `stamps` holds
/// exactly one stamp for every cookie in `store`, filed the same way.
#[derive(Default)]
struct Jar {
    /// The cookies themselves, and the browser rules for matching them.
    store: CookieStore,
    /// Domain, then path, then name, to the stamp; the same shape as the
    /// store, so a cookie can be found with borrowed strings.
    stamps: HashMap<String, Paths>,
    /// Stamps held, which is cookies held.
    total: usize,
    /// The last time handed out.
    clock: u64,
}

impl Jar {
    /// Advances the clock and returns the new time.
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The stamp of the cookie at `domain`, `path`, `name`.
    fn stamp(&self, domain: &str, path: &str, name: &str) -> Option<&Stamp> {
        self.stamps.get(domain)?.get(path)?.get(name)
    }

    /// The stamp of the cookie at `domain`, `path`, `name`, for updating.
    fn stamp_mut(&mut self, domain: &str, path: &str, name: &str) -> Option<&mut Stamp> {
        self.stamps.get_mut(domain)?.get_mut(path)?.get_mut(name)
    }

    /// Cookies held for `domain`.
    fn domain_len(&self, domain: &str) -> usize {
        self.stamps
            .get(domain)
            .map_or(0, |paths| paths.values().map(HashMap::len).sum())
    }

    /// Every stamped cookie in `domain`, or in the whole jar for `None`.
    fn entries<'a>(&'a self, domain: Option<&'a str>) -> impl Iterator<Item = Entry<'a>> + 'a {
        self.stamps
            .iter()
            .filter(move |(filed, _)| domain.is_none_or(|only| only == filed.as_str()))
            .flat_map(|(domain, paths)| {
                paths.iter().flat_map(move |(path, names)| {
                    names.iter().map(move |(name, stamp)| {
                        (domain.as_str(), path.as_str(), name.as_str(), stamp)
                    })
                })
            })
    }

    /// Parses one `Set-Cookie` value received from `url` and stores it.
    ///
    /// Returns the domain the cookie was filed under when the jar took it
    /// (stored, refreshed, or deleted by an expired copy), and `None` when it
    /// refused it, for the same reasons a browser would or for being longer
    /// than [`MAX_COOKIE_BYTES`], or its text than [`MAX_SET_COOKIE_BYTES`].
    /// Limits are not checked here; see
    /// [`Jar::enforce`].
    fn store(&mut self, text: &str, url: &Url) -> Option<String> {
        // The jar keeps the whole `Set-Cookie` text, its attributes with it,
        // so the text is bounded, not the name and value alone: a long
        // `Path` let one host's 180 cookies hold 72 MB.
        if text.len() > MAX_SET_COOKIE_BYTES {
            return None;
        }
        let mut cookie = Cookie::parse(text, url).ok()?;
        // RFC 6265 section 5.3 step 5, which `CookieStore` applies only when
        // given a list, and the jar's store is given none.
        if let CookieDomain::Suffix(domain) = &cookie.domain
            && is_public_suffix(domain)
        {
            if url.host_str() != Some(domain.as_str()) {
                return None;
            }
            cookie.domain = CookieDomain::host_only(url).ok()?;
        }
        let (name, value) = cookie.name_value();
        if name.len() + value.len() > MAX_COOKIE_BYTES {
            return None;
        }
        let key = Key {
            domain: String::from(&cookie.domain),
            path: String::from(&cookie.path),
            name: name.to_owned(),
        };
        let expires = cookie.expires.clone();
        match self.store.insert(cookie.into_owned(), url).ok()? {
            StoreAction::Inserted | StoreAction::UpdatedExisting => {
                let now = self.tick();
                // A refresh keeps the creation time and the last send of the
                // cookie it replaces, unless that one had already expired, in
                // which case this is a new cookie as far as section 5.3 goes.
                let (created, sent) = self
                    .stamp(&key.domain, &key.path, &key.name)
                    .filter(|old| !old.expires.is_expired())
                    .map_or((now, None), |old| (old.created, old.sent));
                let Key { domain, path, name } = key;
                let previous = self
                    .stamps
                    .entry(domain.clone())
                    .or_default()
                    .entry(path)
                    .or_default()
                    .insert(
                        name,
                        Stamp {
                            created,
                            stored: now,
                            sent,
                            expires,
                        },
                    );
                if previous.is_none() {
                    self.total += 1;
                }
                Some(domain)
            }
            // The server deleted the cookie by sending it already expired.
            // The store only marks it expired; remove it outright so it does
            // not sit in the jar until a limit sweeps it.
            StoreAction::ExpiredExisting => {
                self.remove(&key);
                Some(key.domain)
            }
        }
    }

    /// Removes a cookie from the store and its stamp from the bookkeeping.
    fn remove(&mut self, key: &Key) {
        self.store.remove(&key.domain, &key.path, &key.name);
        let Some(paths) = self.stamps.get_mut(&key.domain) else {
            return;
        };
        let Some(names) = paths.get_mut(&key.path) else {
            return;
        };
        if names.remove(&key.name).is_none() {
            return;
        }
        self.total -= 1;
        if names.is_empty() {
            paths.remove(&key.path);
        }
        if paths.is_empty() {
            self.stamps.remove(&key.domain);
        }
    }

    /// Brings every domain in `domains`, then the whole jar, back within its
    /// cap. Returns how many unexpired cookies were evicted.
    fn enforce(&mut self, mut domains: Vec<String>) -> usize {
        domains.sort_unstable();
        domains.dedup();
        let mut evicted = 0;
        for domain in &domains {
            evicted += self.evict_while(Some(domain), |jar| {
                jar.domain_len(domain) > MAX_COOKIES_PER_DOMAIN
            });
        }
        evicted + self.evict_while(None, |jar| jar.total > MAX_COOKIES)
    }

    /// While `over` holds, removes cookies from `domain` (or from the whole
    /// jar): expired ones first, then in eviction order. Returns how many
    /// unexpired cookies it removed.
    fn evict_while(&mut self, domain: Option<&str>, over: impl Fn(&Self) -> bool) -> usize {
        if !over(self) {
            return 0;
        }
        let expired: Vec<Key> = self
            .entries(domain)
            .filter(|(_, _, _, stamp)| stamp.expires.is_expired())
            .map(Key::of)
            .collect();
        for key in &expired {
            self.remove(key);
        }
        let mut evicted = 0;
        while over(self) {
            // Least recently used first; among those used at the same
            // moment, the newest first. The module documentation explains
            // why the tie goes that way.
            let Some(victim) = self
                .entries(domain)
                .min_by_key(|(_, _, _, stamp)| (stamp.used(), Reverse(stamp.created)))
                .map(Key::of)
            else {
                break;
            };
            self.remove(&victim);
            evicted += 1;
        }
        evicted
    }

    /// Builds the jar's part of the `Cookie` header for `url` and marks every
    /// cookie in it as sent.
    ///
    /// `caller_names` are the names of the pairs in the caller's own header,
    /// which goes out as the caller wrote it: a jar cookie of the same name is
    /// left out, because the caller's value wins on this request, and is
    /// marked as sent, because a cookie of that name went out. `room` is how
    /// many bytes of header the caller's header leaves.
    ///
    /// While the jar's part would be longer than [`MAX_COOKIE_HEADER_BYTES`],
    /// the cookie about to be sent that [`first_to_go`] picks is evicted from
    /// the jar, not just left out: a cookie that cannot be sent would
    /// otherwise sit in the jar, never used, holding a place under the caps.
    /// Past that, cookies that do not fit in `room` are left out of this
    /// request only, in the same order, and stay in the jar: that they do not
    /// fit is down to the caller's header, not the jar. Returns the header
    /// value (empty when nothing is sent) and how many cookies were evicted.
    fn header(&mut self, url: &Url, caller_names: &[&str], room: usize) -> (String, usize) {
        let (mut outgoing, overridden): (Vec<Outgoing>, Vec<Outgoing>) = self
            .store
            .matches(url)
            .into_iter()
            .map(|cookie| {
                let (name, value) = cookie.name_value();
                let key = Key {
                    domain: String::from(&cookie.domain),
                    path: String::from(&cookie.path),
                    name: name.to_owned(),
                };
                let (created, sent) = self
                    .stamp(&key.domain, &key.path, &key.name)
                    .map_or((0, None), |stamp| (stamp.created, stamp.sent));
                Outgoing {
                    key,
                    value: value.to_owned(),
                    created,
                    sent,
                }
            })
            .partition(|cookie| !caller_names.contains(&cookie.key.name.as_str()));
        let mut evicted = 0;
        while header_len(&outgoing) > MAX_COOKIE_HEADER_BYTES {
            let Some(index) = first_to_go(&outgoing) else {
                break;
            };
            let victim = outgoing.swap_remove(index);
            self.remove(&victim.key);
            evicted += 1;
        }
        while header_len(&outgoing) > room {
            let Some(index) = first_to_go(&outgoing) else {
                break;
            };
            outgoing.swap_remove(index);
        }
        // Section 5.4 step 2: longer paths first, then earlier creation.
        outgoing.sort_by_key(|cookie| (Reverse(cookie.key.path.len()), cookie.created));
        let now = self.tick();
        for cookie in outgoing.iter().chain(&overridden) {
            let Key { domain, path, name } = &cookie.key;
            if let Some(stamp) = self.stamp_mut(domain, path, name) {
                stamp.sent = Some(now);
            }
        }
        let header = outgoing
            .iter()
            .map(|cookie| format!("{}={}", cookie.key.name, cookie.value))
            .collect::<Vec<_>>()
            .join("; ");
        (header, evicted)
    }
}

/// Whether `domain` is a public suffix (`com`, `co.uk`, `github.io`) by the
/// Public Suffix List, including its default rule, under which an unlisted
/// top-level name such as `localhost` is one too.
fn is_public_suffix(domain: &str) -> bool {
    psl::suffix(domain.as_bytes()).is_some_and(|suffix| suffix.as_bytes() == domain.as_bytes())
}

/// The length of the header `cookies` make: `name=value` pairs joined by
/// `"; "`.
fn header_len(cookies: &[Outgoing]) -> usize {
    let pairs: usize = cookies
        .iter()
        .map(|cookie| cookie.key.name.len() + 1 + cookie.value.len())
        .sum();
    pairs + 2 * cookies.len().saturating_sub(1)
}

/// The index of the cookie in `cookies` that the header bound drops first:
/// one never sent, then the one sent longest ago, and among equals the one
/// created most recently.
///
/// Sending decides, not storing, so a cookie stored after a request was sent
/// cannot push out a cookie that request carried. `Option` orders `None` before
/// `Some`, which puts cookies never sent first.
fn first_to_go(cookies: &[Outgoing]) -> Option<usize> {
    cookies
        .iter()
        .enumerate()
        .min_by_key(|(_, cookie)| (cookie.sent, Reverse(cookie.created)))
        .map(|(index, _)| index)
}

/// Stores cookies from responses and sends them with matching requests,
/// following the same domain, path, secure and expiry rules a browser uses,
/// within a browser's limits (see the module documentation).
///
/// A request with the [`DONT_MERGE_COOKIES_KEY`] meta flag neither sends nor
/// stores the jar's cookies, and goes out with the `Cookie` header it was
/// given. A `Cookie` header set by hand stays the caller's: its pairs the jar
/// accepts join the jar, and the header itself is sent as written, with the
/// jar's other cookies for the URL after it, on every download of the request
/// within its origin. See the module documentation for how the header the jar
/// builds is recorded, so that a hop removes it and not the caller's.
pub struct CookiesMiddleware {
    /// The cookie jar. Middleware methods take `&self` (shared reference) but
    /// storing a cookie needs mutation, so the jar is wrapped in a
    /// `std::sync::Mutex`: `lock()` hands out a guard that acts like `&mut
    /// Jar` and releases the lock when the guard goes out of scope. A `std`
    /// mutex (not a tokio one) is fine because the lock is never held across
    /// an `.await`.
    jar: Mutex<Jar>,
    /// Where `cookies/evicted` is counted.
    stats: Arc<Stats>,
}

impl CookiesMiddleware {
    /// Creates the middleware with an empty jar, counting evictions in
    /// `stats`.
    #[must_use]
    pub fn new(stats: Arc<Stats>) -> Self {
        Self {
            jar: Mutex::default(),
            stats,
        }
    }

    /// Number of cookies currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        // `lock()` returns `Err(PoisonError)` if another thread panicked while
        // holding the lock. The data is still there, so
        // `unwrap_or_else(PoisonError::into_inner)` takes the guard out of
        // the error and carries on; the alternative, `unwrap`, would turn
        // one panic into a cascade of panics.
        self.jar
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .store
            .iter_any()
            .count()
    }

    /// Whether the jar is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Counts `evicted` cookies in `cookies/evicted`.
    fn count_evicted(&self, evicted: usize) {
        if evicted > 0 {
            self.stats.add(
                "cookies/evicted",
                i64::try_from(evicted).unwrap_or(i64::MAX),
            );
        }
    }
}

// `#[async_trait]` rewrites the `async fn` hooks into methods returning boxed
// futures so they can be called through `dyn DownloaderMiddleware`.
#[async_trait]
impl DownloaderMiddleware for CookiesMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "cookies"
    }

    /// Puts the `Cookie` header on `request` for this download: the header
    /// the caller set, as written, followed by the jar's cookies for the URL.
    ///
    /// The request is moved in as `mut` so it can be edited in place and then
    /// moved back out inside `RequestFlow::Continue`; nothing is copied.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // The caller's own header, wherever it is kept: in the header of a
        // request the jar has not written to, or under `SPIDER_COOKIE_KEY` on
        // one that came through here before. The jar's old header goes with
        // it; it was built for an earlier download.
        let caller = request.take_caller_cookie();
        // Per-request opt-out: the caller's header goes out as it is, and the
        // jar neither adds to it nor learns from it.
        if request.meta_flag(DONT_MERGE_COOKIES_KEY) {
            if let Some(caller) = caller {
                request.headers.insert(header::COOKIE, caller);
            }
            return Ok(RequestFlow::Continue(request));
        }
        // `unwrap_or_default` gives `""` for a header that is not text: no
        // pairs to merge, but it is still sent.
        let caller_text = caller
            .as_ref()
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        // What the caller's header and its `"; "` leave of the bound.
        let room = caller.as_ref().map_or(MAX_COOKIE_HEADER_BYTES, |caller| {
            MAX_COOKIE_HEADER_BYTES.saturating_sub(caller.len() + 2)
        });
        // The block scopes the mutex guard: `jar` is dropped (and the lock
        // released) at the closing brace, before the `HeaderValue` work and
        // long before any `.await` could suspend this task while holding it.
        let (built, evicted) = {
            let mut jar = self.jar.lock().unwrap_or_else(PoisonError::into_inner);
            // A `Cookie` header is `a=1; b=2`. Each pair is stored as if the
            // site had set it for this URL, so the caller's cookies persist
            // for later requests to the site. A pair the jar refuses (a bare
            // token, a `__Secure-` prefix over plain HTTP) is not stored, and
            // is sent all the same, because the caller's header goes out as
            // written.
            let mut names = Vec::new();
            let mut domains = Vec::new();
            for pair in caller_text
                .split(';')
                .map(str::trim)
                .filter(|pair| !pair.is_empty())
            {
                if let Some((name, _)) = pair.split_once('=') {
                    names.push(name.trim());
                }
                // Given over `https`, a pair is stored `Secure`: the caller
                // sent it only to this origin, and a hop that downgrades to
                // `http` removes the header (`Request::reset_for_hop`). Stored
                // as a plain cookie, the jar put it straight back, in clear
                // text, on that hop and on every later `http` request to the
                // host.
                if request.url.scheme() == "https" {
                    domains.extend(jar.store(&format!("{pair}; Secure"), &request.url));
                } else {
                    domains.extend(jar.store(pair, &request.url));
                }
            }
            let evicted = jar.enforce(domains);
            let (built, header_evicted) = jar.header(&request.url, &names, room);
            (built, evicted + header_evicted)
        };
        self.count_evicted(evicted);
        if built.is_empty() {
            // Nothing to add: the header on the wire is the caller's, as it
            // was, so there is nothing to record.
            if let Some(caller) = caller {
                request.headers.insert(header::COOKIE, caller);
            }
            return Ok(RequestFlow::Continue(request));
        }
        let mut wire = caller
            .as_ref()
            .map_or_else(Vec::new, |caller| [caller.as_bytes(), &b"; "[..]].concat());
        wire.extend_from_slice(built.as_bytes());
        match HeaderValue::from_bytes(&wire) {
            Ok(mut value) => {
                // The value carries the site's session. Marked sensitive, it
                // stays out of `Debug` output and out of a persistent queue (a
                // `Request` never serialises a sensitive header), and the jar
                // builds it again when the request next comes through here.
                // Recorded as the jar's, so a hop removes it and puts the
                // caller's own header back; see `Request::reset_for_hop`.
                value.set_sensitive(true);
                request.set_jar_cookie(value, caller.as_ref());
            }
            // Both parts are header values already, so this cannot fail;
            // should it, the caller's header still goes.
            Err(_) => {
                if let Some(caller) = caller {
                    request.headers.insert(header::COOKIE, caller);
                }
            }
        }
        Ok(RequestFlow::Continue(request))
    }

    /// Stores every `Set-Cookie` header of `response` in the jar, then
    /// brings the jar back within its limits.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        if response.request.meta_flag(DONT_MERGE_COOKIES_KEY) {
            return Ok(ResponseFlow::Continue(response));
        }
        // Same scoping trick as in `process_request`: hold the lock only for
        // storing and evicting, not for the counting and logging after it.
        let (stored, evicted) = {
            let mut jar = self.jar.lock().unwrap_or_else(PoisonError::into_inner);
            // `get_all` because `Set-Cookie` legitimately appears many times
            // in one response, one header per cookie. A header that is not
            // valid UTF-8 has nothing to parse and is skipped. The URL decides
            // which domain and path each cookie belongs to.
            let domains: Vec<String> = response
                .headers
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .filter_map(|text| jar.store(text, &response.url))
                .collect();
            // All of the response is stored before any limit is checked, so
            // its cookies are the most recently used when eviction chooses.
            (domains.len(), jar.enforce(domains))
        };
        self.count_evicted(evicted);
        if stored > 0 {
            debug!(url = %RedactedUrl(&response.url), stored, evicted, "stored cookies");
        }
        Ok(ResponseFlow::Continue(response))
    }
}

/// Unit tests. Unlike the spider-side middlewares these build their own
/// fixtures (`spider`, `response_with_cookies`) because the shared helpers
/// in `builtin/testing.rs` produce responses without `Set-Cookie` headers.
/// `#[cfg(test)]` and `use super::*` are explained in `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::spiders::LinkSpider;
    use bytes::Bytes;
    use http::{HeaderMap, StatusCode};

    /// A spider allowed on `example.com`, the site the tests set cookies on.
    fn spider() -> Result<LinkSpider> {
        LinkSpider::new(&["https://example.com/"])
    }

    /// A middleware with an empty jar, and the stats it counts evictions in.
    fn middleware() -> (CookiesMiddleware, Arc<Stats>) {
        let stats = Arc::new(Stats::new());
        (CookiesMiddleware::new(Arc::clone(&stats)), stats)
    }

    /// The `cookies/evicted` statistic.
    fn evicted(stats: &Stats) -> usize {
        usize::try_from(stats.get_int("cookies/evicted")).unwrap_or(usize::MAX)
    }

    /// An empty 200 response for `url` carrying one `Set-Cookie` header per
    /// entry in `cookies`.
    fn response_with_cookies<S: AsRef<str>>(url: &str, cookies: &[S]) -> Result<Response> {
        let request = Request::get(url)?;
        let mut headers = HeaderMap::new();
        for cookie in cookies {
            // `append`, not `insert`, so several `Set-Cookie` headers coexist.
            headers.append(header::SET_COOKIE, cookie.as_ref().parse()?);
        }
        Ok(Response::new(
            request.clone(),
            request.url,
            StatusCode::OK,
            headers,
            Bytes::new(),
        ))
    }

    /// Stores `cookies` as a response from `url` would set them.
    async fn set<S: AsRef<str>>(
        middleware: &CookiesMiddleware,
        url: &str,
        cookies: &[S],
    ) -> Result<()> {
        middleware
            .process_response(response_with_cookies(url, cookies)?, &spider()?)
            .await?;
        Ok(())
    }

    /// The `Cookie` header a request to `url` goes out with. This is a use
    /// of every cookie in it, so it changes the eviction order; tests that
    /// only want to look use [`holds`].
    async fn sent(middleware: &CookiesMiddleware, url: &str) -> Result<String> {
        let RequestFlow::Continue(request) = middleware
            .process_request(Request::get(url)?, &spider()?)
            .await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        Ok(request
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned())
    }

    /// Whether `header` carries exactly the pair `pair`.
    fn carries(header: &str, pair: &str) -> bool {
        header.split("; ").any(|sent| sent == pair)
    }

    /// Whether the jar holds an unexpired cookie `name` for `domain` and
    /// `path`, without counting as a use.
    fn holds(middleware: &CookiesMiddleware, domain: &str, path: &str, name: &str) -> bool {
        middleware
            .jar
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .store
            .contains(domain, path, name)
    }

    /// `count` `Set-Cookie` values named `<prefix>000`, `<prefix>001`, ...,
    /// each with `attributes`.
    fn numbered(prefix: &str, count: usize, attributes: &str) -> Vec<String> {
        (0..count)
            .map(|i| format!("{prefix}{i:03}=1; {attributes}"))
            .collect()
    }

    /// Proves the browser rules: two cookies stored from `/login`, only the
    /// one whose path covers `/account` is sent there, and nothing at all is
    /// sent to a different host.
    #[tokio::test]
    async fn stores_and_replays_cookies_for_the_same_site() -> Result<()> {
        let (middleware, _) = middleware();
        let spider = spider()?;
        middleware
            .process_response(
                response_with_cookies(
                    "https://example.com/login",
                    &["session=abc; Path=/", "theme=dark; Path=/settings"],
                )?,
                &spider,
            )
            .await?;
        assert_eq!(middleware.len(), 2);

        // `let ... else` unpacks the `Continue` variant; any other flow is a
        // test failure. Written this way (instead of `unwrap`) because the
        // workspace lints forbid `unwrap` and `expect`.
        let RequestFlow::Continue(same_site) = middleware
            .process_request(Request::get("https://example.com/account")?, &spider)
            .await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert_eq!(
            same_site
                .headers
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok()),
            Some("session=abc"),
            "path-scoped cookie is not sent outside its path"
        );

        // A different host must get no `Cookie` header at all.
        let RequestFlow::Continue(other_site) = middleware
            .process_request(Request::get("https://other.test/")?, &spider)
            .await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert!(other_site.headers.get(header::COOKIE).is_none());
        Ok(())
    }

    /// Proves the per-request opt-out: with the jar holding a cookie for
    /// the site, a request flagged `dont_merge_cookies` is sent without one.
    #[tokio::test]
    async fn dont_merge_cookies_opts_out() -> Result<()> {
        let (middleware, _) = middleware();
        let spider = spider()?;
        middleware
            .process_response(
                response_with_cookies("https://example.com/", &["a=1"])?,
                &spider,
            )
            .await?;
        let request =
            Request::get("https://example.com/")?.with_meta(DONT_MERGE_COOKIES_KEY, &true)?;
        let RequestFlow::Continue(request) = middleware.process_request(request, &spider).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert!(request.headers.get(header::COOKIE).is_none());
        Ok(())
    }

    /// Proves the merge rule: a hand-set `Cookie: session=old` on a request
    /// is sent as written, not joined by the jar's `session=new` of the same
    /// name, and is parsed into the jar (replacing `session=new`), so it also
    /// persists for the next request to the site.
    #[tokio::test]
    async fn a_hand_set_cookie_wins_over_the_jar_and_joins_it() -> Result<()> {
        let (middleware, _) = middleware();
        let spider = spider()?;
        middleware
            .process_response(
                response_with_cookies("https://example.com/", &["session=new"])?,
                &spider,
            )
            .await?;
        let request =
            Request::get("https://example.com/next")?.with_header("cookie", "session=old")?;
        let RequestFlow::Continue(request) = middleware.process_request(request, &spider).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert_eq!(
            request
                .headers
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok()),
            Some("session=old"),
            "a hand-set cookie overrides the jar for this request and joins it"
        );
        // A follow-up request with no hand-set header still gets a cookie,
        // proving the merged value was stored rather than used once.
        let RequestFlow::Continue(again) = middleware
            .process_request(Request::get("https://example.com/next")?, &spider)
            .await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert!(again.headers.get(header::COOKIE).is_some());
        Ok(())
    }

    /// Proves a cookie the caller set on an `https` request never goes out
    /// over `http`: not on the hop a downgrading redirect makes, and not on a
    /// later request to the host. It still goes to the host over `https`.
    #[tokio::test]
    async fn a_hand_set_cookie_over_https_is_not_sent_over_http() -> Result<()> {
        let (middleware, _) = middleware();
        let spider = spider()?;
        let request = Request::get("https://example.com/")?.with_header("cookie", "session=s3")?;
        let RequestFlow::Continue(mut hop) = middleware.process_request(request, &spider).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        let target = url::Url::parse("http://example.com/next")?;
        hop.reset_for_hop(&target);
        hop.url = target;
        let RequestFlow::Continue(hop) = middleware.process_request(hop, &spider).await? else {
            return Err(crate::Error::other("expected continue"));
        };
        let on_the_hop = hop
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        assert!(!carries(&on_the_hop, "session=s3"), "the hop: {on_the_hop}");
        let later = sent(&middleware, "http://example.com/later").await?;
        assert!(!carries(&later, "session=s3"), "a later request: {later}");
        let secure = sent(&middleware, "https://example.com/later").await?;
        assert!(carries(&secure, "session=s3"), "over https: {secure}");
        Ok(())
    }

    /// Proves that a `Cookie` header the jar will not accept still reaches
    /// the server. A bare token with no `=` is not a cookie the jar can
    /// store, and some APIs expect exactly that, so after the merge the jar
    /// has nothing to offer for this host. Dropping the header there would
    /// be silent data loss, because the caller set it deliberately.
    #[tokio::test]
    async fn a_cookie_the_jar_refuses_is_still_sent() -> Result<()> {
        let (middleware, _) = middleware();
        let spider = spider()?;
        let request =
            Request::get("http://example.com/")?.with_header("cookie", "opaque-session-token")?;
        let RequestFlow::Continue(request) = middleware.process_request(request, &spider).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        assert_eq!(
            middleware.len(),
            0,
            "the jar must have refused the cookie, or this test proves nothing"
        );
        assert_eq!(
            request
                .headers
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok()),
            Some("opaque-session-token")
        );
        Ok(())
    }

    /// Proves eviction is by last use, not by age. `late` is the newest
    /// cookie but its path is never requested; every older cookie is sent
    /// once. When the domain overflows, `late` goes, and the oldest stays.
    #[tokio::test]
    async fn the_least_recently_used_cookie_goes_first() -> Result<()> {
        let (middleware, stats) = middleware();
        set(
            &middleware,
            "https://example.com/",
            &numbered("c", MAX_COOKIES_PER_DOMAIN - 1, "Path=/"),
        )
        .await?;
        set(
            &middleware,
            "https://example.com/late",
            &["late=1; Path=/late"],
        )
        .await?;
        sent(&middleware, "https://example.com/").await?;
        set(&middleware, "https://example.com/", &["new=1; Path=/"]).await?;

        assert!(
            !holds(&middleware, "example.com", "/late", "late"),
            "the cookie used least recently must be the one evicted"
        );
        assert!(
            holds(&middleware, "example.com", "/", "c000"),
            "the oldest cookie was used more recently than `late`, so it stays"
        );
        assert!(holds(&middleware, "example.com", "/", "new"));
        assert_eq!(middleware.len(), MAX_COOKIES_PER_DOMAIN);
        assert_eq!(evicted(&stats), 1);
        Ok(())
    }

    /// Proves expired cookies go before live ones, and are not counted.
    /// `old` is the least recently used cookie, so without that rule it
    /// would be the one evicted.
    #[tokio::test]
    async fn an_expired_cookie_goes_before_a_live_one() -> Result<()> {
        let (middleware, stats) = middleware();
        set(
            &middleware,
            "https://example.com/old",
            &["old=1; Path=/old"],
        )
        .await?;
        let mut cookies = numbered("c", MAX_COOKIES_PER_DOMAIN - 2, "Path=/");
        cookies.push("short=1; Path=/; Max-Age=1".to_owned());
        set(&middleware, "https://example.com/", &cookies).await?;
        sent(&middleware, "https://example.com/").await?;
        // `Max-Age` counts on the wall clock, which no test can pause, so the
        // test waits until the cookie has expired rather than for a second
        // to pass.
        crate::wait::until("the one-second cookie to expire", async || {
            (!holds(&middleware, "example.com", "/", "short")).then_some(())
        })
        .await?;

        set(&middleware, "https://example.com/", &["new=1; Path=/"]).await?;
        assert!(
            holds(&middleware, "example.com", "/old", "old"),
            "an expired cookie was in the jar, so no live cookie should have gone"
        );
        assert_eq!(
            evicted(&stats),
            0,
            "removing an expired cookie is not an eviction"
        );
        assert_eq!(middleware.len(), MAX_COOKIES_PER_DOMAIN);
        Ok(())
    }

    /// Proves a cookie the site sets again counts as used. `session` is the
    /// oldest cookie and its path is never requested, so it would be evicted
    /// if the refresh did not count.
    #[tokio::test]
    async fn a_refreshed_cookie_stays() -> Result<()> {
        let (middleware, stats) = middleware();
        set(&middleware, "https://example.com/", &["session=1; Path=/"]).await?;
        set(
            &middleware,
            "https://example.com/other",
            &numbered("c", MAX_COOKIES_PER_DOMAIN - 1, "Path=/other"),
        )
        .await?;
        set(&middleware, "https://example.com/", &["session=2; Path=/"]).await?;
        set(
            &middleware,
            "https://example.com/other",
            &["new=1; Path=/other"],
        )
        .await?;

        assert_eq!(evicted(&stats), 1);
        assert!(
            !holds(&middleware, "example.com", "/other", "c000"),
            "the oldest cookie never refreshed must be the one evicted"
        );
        assert_eq!(
            sent(&middleware, "https://example.com/").await?,
            "session=2",
            "the refreshed cookie must stay, with its new value"
        );
        Ok(())
    }

    /// Proves the cookies of the response being stored are not evicted to
    /// make room for each other's predecessors, and that one response over
    /// the cap on its own keeps its last cookies, as a browser storing them
    /// in order does.
    #[tokio::test]
    async fn cookies_from_the_response_being_stored_are_kept() -> Result<()> {
        let (middleware, stats) = middleware();
        set(
            &middleware,
            "https://example.com/",
            &numbered("old", MAX_COOKIES_PER_DOMAIN, "Path=/"),
        )
        .await?;
        set(
            &middleware,
            "https://example.com/",
            &numbered("new", 5, "Path=/"),
        )
        .await?;
        for i in 0..5 {
            assert!(
                holds(&middleware, "example.com", "/", &format!("new{i:03}")),
                "new{i:03} was set by the response being stored, so an older cookie must go"
            );
        }
        assert_eq!(evicted(&stats), 5);
        assert_eq!(middleware.len(), MAX_COOKIES_PER_DOMAIN);

        let flood = MAX_COOKIES_PER_DOMAIN + 20;
        set(
            &middleware,
            "https://example.com/",
            &numbered("flood", flood, "Path=/"),
        )
        .await?;
        assert!(holds(
            &middleware,
            "example.com",
            "/",
            &format!("flood{:03}", flood - 1)
        ));
        assert!(!holds(&middleware, "example.com", "/", "flood000"));
        assert_eq!(middleware.len(), MAX_COOKIES_PER_DOMAIN);
        Ok(())
    }

    /// Proves the tie-break that keeps a crawl logged in. Every cookie is
    /// sent with every request, so all but the newest tie on last use; if
    /// the oldest went first, the session set before the first page would
    /// be evicted as soon as the domain filled.
    #[tokio::test]
    async fn a_session_cookie_outlives_a_cookie_per_page() -> Result<()> {
        const PAGES: usize = 400;
        let (middleware, stats) = middleware();
        set(
            &middleware,
            "https://example.com/login",
            &["session=1; Path=/"],
        )
        .await?;
        for page in 0..PAGES {
            let header = sent(&middleware, "https://example.com/").await?;
            assert!(
                carries(&header, "session=1"),
                "page {page} was requested without the session cookie"
            );
            assert!(header.len() <= MAX_COOKIE_HEADER_BYTES);
            set(
                &middleware,
                "https://example.com/",
                &[format!("viewed{page:03}=1; Path=/")],
            )
            .await?;
        }
        assert_eq!(middleware.len(), MAX_COOKIES_PER_DOMAIN);
        assert_eq!(evicted(&stats), PAGES + 1 - MAX_COOKIES_PER_DOMAIN);
        Ok(())
    }

    /// Proves the total cap: one site more than the total allows at the cap
    /// per domain, and the cookies evicted are those of the site used least
    /// recently.
    #[tokio::test]
    async fn the_total_cap_evicts_the_site_used_least_recently() -> Result<()> {
        let (middleware, stats) = middleware();
        let sites = MAX_COOKIES / MAX_COOKIES_PER_DOMAIN + 1;
        for site in 0..sites {
            set(
                &middleware,
                &format!("https://site{site:02}.example/"),
                &numbered("c", MAX_COOKIES_PER_DOMAIN, "Path=/"),
            )
            .await?;
        }
        let over = sites * MAX_COOKIES_PER_DOMAIN - MAX_COOKIES;
        assert_eq!(middleware.len(), MAX_COOKIES);
        assert_eq!(evicted(&stats), over);
        let jar = middleware
            .jar
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            jar.domain_len("site00.example"),
            MAX_COOKIES_PER_DOMAIN - over
        );
        assert_eq!(
            jar.domain_len(&format!("site{:02}.example", sites - 1)),
            MAX_COOKIES_PER_DOMAIN
        );
        Ok(())
    }

    /// Proves a pair the jar refuses is sent beside the jar's cookies, not
    /// replaced by them. A bare token cannot be stored, and once the site had
    /// set `tracking=1` the header the jar built took the place of the
    /// caller's, so the token was dropped.
    #[tokio::test]
    async fn a_cookie_the_jar_refuses_is_sent_beside_the_jars() -> Result<()> {
        let (middleware, _) = middleware();
        set(&middleware, "https://example.com/", &["tracking=1"]).await?;
        let request = Request::get("https://example.com/api")?
            .with_header("cookie", "opaque-session-token")?;
        let RequestFlow::Continue(request) =
            middleware.process_request(request, &spider()?).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        let header = request
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(
            carries(header, "opaque-session-token"),
            "the caller's token must be sent although the jar refuses it"
        );
        assert!(
            carries(header, "tracking=1"),
            "and the jar's cookie beside it"
        );
        Ok(())
    }

    /// Proves the header bound cannot evict a session in use for cookies a
    /// response stored after the session was sent.
    ///
    /// With one stamp for storing and sending, a login set a 200-byte
    /// `session`, page 1 was sent with it, page 1's response set four cookies
    /// of 1950 bytes, and building page 2's header evicted the session, since
    /// the four had been used more recently. `/account` went out logged out,
    /// and a site that sets those cookies on every response logged out each
    /// new login the same way.
    #[tokio::test]
    async fn cookies_stored_after_a_send_do_not_evict_the_session_it_carried() -> Result<()> {
        let (middleware, stats) = middleware();
        let session = format!("session={}", "s".repeat(200));
        set(
            &middleware,
            "https://example.com/login",
            &[format!("{session}; Path=/")],
        )
        .await?;
        assert!(
            carries(
                &sent(&middleware, "https://example.com/page1").await?,
                &session
            ),
            "page 1 must be sent with the session, or this test proves nothing"
        );
        let large: Vec<String> = (0..4)
            .map(|i| format!("ab{i}={}; Path=/", "v".repeat(1950)))
            .collect();
        set(&middleware, "https://example.com/page1", &large).await?;

        let page2 = sent(&middleware, "https://example.com/page2").await?;
        assert!(page2.len() <= MAX_COOKIE_HEADER_BYTES);
        assert_eq!(
            evicted(&stats),
            1,
            "the four and the session do not fit in one header, so one cookie goes"
        );
        assert!(
            carries(&page2, &session),
            "page 2 went out without the session it was logged in with"
        );
        assert!(
            carries(
                &sent(&middleware, "https://example.com/account").await?,
                &session
            ),
            "the account page went out logged out"
        );
        for page in 3..10 {
            set(&middleware, "https://example.com/", &large).await?;
            assert!(
                carries(&sent(&middleware, "https://example.com/").await?, &session),
                "page {page} lost the session to cookies its previous response set"
            );
        }
        Ok(())
    }

    /// Proves a caller's own header takes its room from the header bound
    /// without costing the jar a cookie: the jar's cookies that do not fit
    /// beside it are left out of that request, not evicted.
    #[tokio::test]
    async fn a_callers_header_leaves_out_jar_cookies_without_evicting_them() -> Result<()> {
        let (middleware, stats) = middleware();
        let value = "v".repeat(3000);
        set(
            &middleware,
            "https://example.com/",
            &[format!("a={value}; Path=/"), format!("b={value}; Path=/")],
        )
        .await?;
        let caller = format!("mine={}", "m".repeat(3000));
        let request = Request::get("https://example.com/")?.with_header("cookie", &caller)?;
        let RequestFlow::Continue(request) =
            middleware.process_request(request, &spider()?).await?
        else {
            return Err(crate::Error::other("expected continue"));
        };
        let header = request
            .headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(header.len() <= MAX_COOKIE_HEADER_BYTES);
        assert!(
            carries(header, &caller),
            "the caller's header is sent whole"
        );
        assert_eq!(
            header.split("; ").count(),
            2,
            "one of the jar's cookies fits beside the caller's header"
        );
        assert_eq!(
            evicted(&stats),
            0,
            "a cookie left out for the caller's header must not be evicted"
        );
        assert_eq!(
            middleware.len(),
            3,
            "the caller's pair joined the jar, and the site's two stayed"
        );
        Ok(())
    }

    /// Proves the header bound where the cap per domain does not help: a
    /// few kilobyte-sized cookies overflow it long before the domain is full.
    /// The header stays within the bound, the session and the cookies in use
    /// are still sent, and the cookies that did not fit left the jar.
    ///
    /// This test used to assert that the newest cookie was sent. It was, only
    /// because it pushed out a cookie the previous request had carried, which
    /// is the order that evicted a session in use; see
    /// `cookies_stored_after_a_send_do_not_evict_the_session_it_carried`.
    #[tokio::test]
    async fn the_header_stays_within_its_bound() -> Result<()> {
        const PAGES: usize = 30;
        let (middleware, stats) = middleware();
        let value = "v".repeat(1000);
        set(
            &middleware,
            "https://example.com/login",
            &["session=1; Path=/"],
        )
        .await?;
        for page in 0..PAGES {
            let header = sent(&middleware, "https://example.com/").await?;
            assert!(
                header.len() <= MAX_COOKIE_HEADER_BYTES,
                "page {page} was sent a {}-byte Cookie header",
                header.len()
            );
            assert!(
                carries(&header, "session=1"),
                "page {page} lost the session"
            );
            set(
                &middleware,
                "https://example.com/",
                &[format!("big{page:02}={value}; Path=/")],
            )
            .await?;
        }
        let header = sent(&middleware, "https://example.com/").await?;
        assert!(header.len() <= MAX_COOKIE_HEADER_BYTES);
        assert!(
            carries(&header, &format!("big00={value}")),
            "the oldest cookie in use must still be sent"
        );
        assert!(
            !carries(&header, &format!("big{:02}={value}", PAGES - 1)),
            "a cookie never sent must not push out one in use"
        );
        assert!(evicted(&stats) > 0);
        assert!(
            middleware.len() < PAGES,
            "cookies that could not be sent must leave the jar, not wait in it"
        );
        Ok(())
    }

    /// Proves the size limit: a cookie of exactly [`MAX_COOKIE_BYTES`] is
    /// stored and one a byte longer is refused.
    #[tokio::test]
    async fn a_cookie_longer_than_a_browser_stores_is_refused() -> Result<()> {
        let (middleware, _) = middleware();
        let fits = format!("a={}", "v".repeat(MAX_COOKIE_BYTES - 1));
        let over = format!("b={}", "v".repeat(MAX_COOKIE_BYTES));
        set(&middleware, "https://example.com/", &[fits, over]).await?;
        assert!(holds(&middleware, "example.com", "/", "a"));
        assert!(!holds(&middleware, "example.com", "/", "b"));
        Ok(())
    }

    /// Proves the bound on a cookie's whole text: one of exactly
    /// [`MAX_SET_COOKIE_BYTES`] with a long attribute is stored, one a byte
    /// longer refused. Only the name and value were bounded, and the jar
    /// keeps the whole text, so a long attribute let a host's cookies hold
    /// a hundred times what the limits implied.
    #[tokio::test]
    async fn a_cookie_whose_attributes_run_long_is_refused() -> Result<()> {
        let (middleware, _) = middleware();
        let padded = |name: &str, len: usize| {
            let head = format!("{name}=v; Path=/; Comment=");
            format!("{head}{}", "x".repeat(len - head.len()))
        };
        let fits = padded("a", MAX_SET_COOKIE_BYTES);
        let over = padded("b", MAX_SET_COOKIE_BYTES + 1);
        set(&middleware, "https://example.com/", &[fits, over]).await?;
        assert!(holds(&middleware, "example.com", "/", "a"));
        assert!(!holds(&middleware, "example.com", "/", "b"));
        Ok(())
    }

    /// Proves a cookie scoped to a public suffix never reaches another site:
    /// `Domain=com`, `Domain=co.uk` and `Domain=github.io` (a suffix a
    /// company lists, not a top-level name) are refused, so nothing is sent
    /// to a second host under them, while an ordinary parent domain still
    /// works and a host that is itself a suffix keeps its cookie as host-only.
    #[tokio::test]
    async fn a_cookie_scoped_to_a_public_suffix_is_refused() -> Result<()> {
        let (middleware, _) = middleware();
        for (from, cookie, other) in [
            (
                "https://evil.com/",
                "sid=a; Domain=com",
                "https://victim.com/",
            ),
            (
                "https://evil.co.uk/",
                "sid=b; Domain=co.uk",
                "https://victim.co.uk/",
            ),
            (
                "https://evil.github.io/",
                "sid=c; Domain=github.io",
                "https://victim.github.io/",
            ),
        ] {
            set(&middleware, from, &[cookie]).await?;
            assert_eq!(
                sent(&middleware, other).await?,
                "",
                "{cookie} set by {from} was sent to {other}"
            );
        }
        assert!(middleware.is_empty(), "the jar kept a public-suffix cookie");

        set(
            &middleware,
            "https://www.example.com/",
            &["sid=d; Domain=example.com"],
        )
        .await?;
        assert_eq!(
            sent(&middleware, "https://shop.example.com/").await?,
            "sid=d"
        );

        set(
            &middleware,
            "https://github.io/",
            &["sid=e; Domain=github.io"],
        )
        .await?;
        assert_eq!(sent(&middleware, "https://github.io/").await?, "sid=e");
        assert_eq!(sent(&middleware, "https://victim.github.io/").await?, "");
        Ok(())
    }
}
