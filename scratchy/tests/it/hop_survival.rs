//! What a value the caller set on a request looks like when the request is
//! next downloaded.
//!
//! # Why this file exists
//!
//! A request that has been downloaded once can be sent again as a new
//! request: a retry, a redirect, a meta refresh, or a trip through a
//! persistent queue that a resumed crawl reads back. Each of those paths
//! decides what the request keeps, and middlewares write into the same
//! headers and meta keys a spider sets. Several defects came from a value
//! the caller set being treated as a middleware's value, or the other way
//! round, on one path and not another.
//!
//! So this is one table instead of one test per defect. A row is a value the
//! caller sets. A column is a path to the next download. The table is run
//! with the middleware that owns the value installed, absent, and opted out
//! where an opt-out exists, and each cell says whether the caller's value
//! arrives at the next download. **A new header or meta key that a caller
//! can set, or that a middleware writes, gets a row here.**
//!
//! Every value is made up for the test and none is a real credential. A
//! failure names the cell, never the value.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use bytes::Bytes;
use scratchy::middleware::{
    CookiesMiddleware, DefaultHeadersMiddleware, Downloaded, DownloaderMiddlewareChain,
    HttpAuthMiddleware, HttpProxyMiddleware, MetaRefreshMiddleware, RedirectMiddleware,
    RetryMiddleware,
};
use scratchy::prelude::*;
use scratchy::request::{DONT_MERGE_COOKIES_KEY, PROXY_KEY};
use scratchy::spiders::LinkSpider;
use scratchy::stats::Stats;
use http::{HeaderMap, HeaderValue, StatusCode, header};

/// Where every row's first request goes.
const START: &str = "https://example.com/start";

/// The path from the first download to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hop {
    /// The first response is a 503, and the retry middleware sends it again.
    Retry,
    /// A 302 to another path on the same origin.
    SameOriginRedirect,
    /// A 302 to another host.
    CrossOriginRedirect,
    /// A 200 page with a `<meta http-equiv="refresh">` to another path on the
    /// same origin.
    MetaRefresh,
    /// The request as the chain left it is written to a persistent queue,
    /// read back by a new process (every middleware new, the jar empty) and
    /// downloaded again.
    Queue,
}

/// The columns, in the order the table lists them.
const HOPS: [Hop; 5] = [
    Hop::Retry,
    Hop::SameOriginRedirect,
    Hop::CrossOriginRedirect,
    Hop::MetaRefresh,
    Hop::Queue,
];

/// The state of the middleware that owns a row's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// Installed, as a crawl that uses it has it.
    Installed,
    /// Not in the chain, as with `cookies_enabled = false`.
    Absent,
    /// Installed, and the request opts out of it.
    OptedOut,
}

/// A value a caller sets on the request before its first download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    /// `Cookie: api_key=...`, a pair the jar accepts.
    Cookie,
    /// The same pair, marked sensitive by the caller so a queue never
    /// stores it.
    SensitiveCookie,
    /// `Cookie: opaque-caller-token`, a bare token the jar refuses to store.
    RefusedCookie,
    /// `Authorization: Bearer ...`, set by hand.
    Authorization,
    /// `Proxy-Authorization: Basic ...`, set by hand for a proxy that takes a
    /// header. No built-in middleware owns it.
    ProxyAuthorization,
    /// A header no standard names, marked sensitive by the caller, as a
    /// spider protects its own API key.
    SensitiveCustom,
    /// A `proxy` meta value the spider pinned.
    Proxy,
    /// A `Referer` set by hand.
    Referer,
    /// A header no built-in middleware knows.
    Custom,
}

/// The caller's cookie pair.
const COOKIE_PAIR: &str = "api_key=caller-cookie";
/// The caller's bare cookie token.
const COOKIE_TOKEN: &str = "opaque-caller-token";
/// The caller's `Authorization` value.
const AUTHORIZATION: &str = "Bearer caller-token";
/// The proxy the caller pinned.
const PINNED_PROXY: &str = "http://pinned.test:3128";
/// The caller's `Referer`.
const REFERER: &str = "https://example.com/from";
/// The caller's `Proxy-Authorization` value.
const PROXY_AUTHORIZATION: &str = "Basic caller-proxy-token";
/// The custom header and the caller's value for it.
const CUSTOM: (&str, &str) = ("x-caller", "caller-value");
/// The custom header the caller marks sensitive, and its value.
const SENSITIVE_CUSTOM: (&str, &str) = ("x-api-key", "caller-api-key");

impl Value {
    /// `request` with this value set as a caller sets it.
    fn set(self, request: Request) -> Result<Request> {
        Ok(match self {
            Self::Cookie => request.with_header("cookie", COOKIE_PAIR)?,
            Self::SensitiveCookie => {
                let mut request = request;
                let mut value = HeaderValue::from_static(COOKIE_PAIR);
                value.set_sensitive(true);
                request.headers.insert(header::COOKIE, value);
                request
            }
            Self::RefusedCookie => request.with_header("cookie", COOKIE_TOKEN)?,
            Self::Authorization => request.with_header("authorization", AUTHORIZATION)?,
            Self::ProxyAuthorization => {
                request.with_header("proxy-authorization", PROXY_AUTHORIZATION)?
            }
            Self::SensitiveCustom => {
                let mut request = request;
                let mut value = HeaderValue::from_static(SENSITIVE_CUSTOM.1);
                value.set_sensitive(true);
                request.headers.insert(SENSITIVE_CUSTOM.0, value);
                request
            }
            Self::Proxy => request.with_meta(PROXY_KEY, &PINNED_PROXY)?,
            Self::Referer => request.with_header("referer", REFERER)?,
            Self::Custom => request.with_header(CUSTOM.0, CUSTOM.1)?,
        })
    }

    /// Whether `sent`, a request as the downloader was asked to fetch it,
    /// carries the caller's value.
    fn arrived(self, sent: &Request) -> bool {
        let header_is = |name: &str, expected: &str| {
            sent.headers
                .get(name)
                .is_some_and(|value| value.as_bytes() == expected.as_bytes())
        };
        let cookie_carries = |pair: &str| {
            sent.headers
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(';'))
                .any(|sent_pair| sent_pair.trim() == pair)
        };
        match self {
            Self::Cookie | Self::SensitiveCookie => cookie_carries(COOKIE_PAIR),
            Self::RefusedCookie => cookie_carries(COOKIE_TOKEN),
            Self::Authorization => header_is("authorization", AUTHORIZATION),
            Self::ProxyAuthorization => header_is("proxy-authorization", PROXY_AUTHORIZATION),
            Self::SensitiveCustom => header_is(SENSITIVE_CUSTOM.0, SENSITIVE_CUSTOM.1),
            Self::Proxy => sent.meta_value::<String>(PROXY_KEY).as_deref() == Some(PINNED_PROXY),
            Self::Referer => header_is("referer", REFERER),
            Self::Custom => header_is(CUSTOM.0, CUSTOM.1),
        }
    }

    /// Whether this value is a cookie, owned by the cookies middleware.
    fn is_cookie(self) -> bool {
        matches!(
            self,
            Self::Cookie | Self::SensitiveCookie | Self::RefusedCookie
        )
    }
}

/// The downloader middlewares a crawl installs by default that act on a
/// hop, in the default order, plus the middleware that owns `value` when
/// `owner` has it installed.
fn chain_for(value: Value, owner: Owner) -> Result<DownloaderMiddlewareChain> {
    let stats = Arc::new(Stats::new());
    let mut chain = DownloaderMiddlewareChain::new();
    chain.push(Arc::new(RetryMiddleware::new(
        2,
        &[503],
        -1,
        Arc::clone(&stats),
    )));
    chain.push(Arc::new(MetaRefreshMiddleware::new(
        10,
        5,
        Arc::clone(&stats),
    )));
    chain.push(Arc::new(RedirectMiddleware::new(5, Arc::clone(&stats))));
    // The cookies middleware is installed by default, so every row but a
    // cookie row with the owner absent has it.
    if !(value.is_cookie() && owner == Owner::Absent) {
        chain.push(Arc::new(CookiesMiddleware::new(Arc::clone(&stats))));
    }
    if owner == Owner::Installed {
        match value {
            Value::Authorization => chain.push(Arc::new(HttpAuthMiddleware::new(
                "crawler",
                "middleware-password",
                "example.com",
            )?)),
            Value::Proxy => chain.push(Arc::new(HttpProxyMiddleware::new(
                "http://middleware.test:3128",
            ))),
            Value::Custom => {
                let mut defaults = HeaderMap::new();
                defaults.insert(CUSTOM.0, HeaderValue::from_static("middleware-value"));
                chain.push(Arc::new(DefaultHeadersMiddleware::new(defaults)?));
            }
            // The cookies middleware is above. `Referer` is owned by a spider
            // middleware, which only sees links a spider extracts, never a
            // hop, so it has no downloader middleware to install. No built-in
            // middleware owns `Proxy-Authorization` or a sensitive custom
            // header.
            Value::Cookie
            | Value::SensitiveCookie
            | Value::RefusedCookie
            | Value::Referer
            | Value::ProxyAuthorization
            | Value::SensitiveCustom => {}
        }
    }
    Ok(chain)
}

/// A downloader that answers the first fetch as `hop` needs and every later
/// one with a plain 200, and records every request it is asked to fetch.
struct Scripted {
    /// The path the first response starts.
    hop: Hop,
    /// Every request fetched, in order.
    fetched: Mutex<Vec<Request>>,
}

impl Scripted {
    /// A downloader with nothing fetched yet.
    fn new(hop: Hop) -> Self {
        Self {
            hop,
            fetched: Mutex::new(Vec::new()),
        }
    }

    /// The `index`th request fetched.
    fn fetched(&self, index: usize) -> Result<Request> {
        self.fetched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(index)
            .cloned()
            .ok_or_else(|| Error::other(format!("no download number {index}")))
    }
}

#[async_trait]
impl Downloader for Scripted {
    async fn fetch(&self, request: &Request) -> Result<Response> {
        let first = {
            let mut fetched = self.fetched.lock().unwrap_or_else(PoisonError::into_inner);
            fetched.push(request.clone());
            fetched.len() == 1
        };
        let mut headers = HeaderMap::new();
        let mut status = StatusCode::OK;
        let mut body = Bytes::from_static(b"page");
        headers.insert(header::CONTENT_TYPE, "text/plain".parse()?);
        if first {
            // The site sets a cookie of its own on the first response, so
            // the jar has something for the URL at the next download.
            headers.insert(header::SET_COOKIE, "tracking=1; Path=/".parse()?);
            match self.hop {
                Hop::Retry => status = StatusCode::SERVICE_UNAVAILABLE,
                Hop::SameOriginRedirect => {
                    status = StatusCode::FOUND;
                    headers.insert(header::LOCATION, "/next".parse()?);
                }
                Hop::CrossOriginRedirect => {
                    status = StatusCode::FOUND;
                    headers.insert(header::LOCATION, "https://other.test/next".parse()?);
                }
                Hop::MetaRefresh => {
                    headers.insert(header::CONTENT_TYPE, "text/html".parse()?);
                    body = Bytes::from_static(
                        br#"<meta http-equiv="refresh" content="0; url=/next">"#,
                    );
                }
                Hop::Queue => {}
            }
        }
        Ok(Response::new(
            request.clone(),
            request.url.clone(),
            status,
            headers,
            body,
        ))
    }
}

/// The request the downloader is asked to fetch after `hop`, for a first
/// request carrying `value` with its owner in state `owner`.
async fn next_download(value: Value, owner: Owner, hop: Hop) -> Result<Request> {
    // No allowed domains, so the cross-origin redirect is followed rather
    // than dropped as offsite.
    let spider = LinkSpider::new(&[START])?.with_allowed_domains(Vec::new());
    let mut request = value.set(Request::get(START)?)?;
    if owner == Owner::OptedOut {
        request.set_meta(DONT_MERGE_COOKIES_KEY, &true)?;
    }
    let chain = chain_for(value, owner)?;
    let downloader = Scripted::new(hop);
    // What the walk reports is not what a cell checks; a cell is the request
    // the downloader receives.
    let observer = Stats::new();
    let first = chain
        .download(request, &downloader, &spider, &observer)
        .await?;
    if hop == Hop::Queue {
        // Stored as the chain left it, the way the engine hands back a
        // request, and read back by a new process.
        let stored = serde_json::to_string(&downloader.fetched(0)?)?;
        let back: Request = serde_json::from_str(&stored)?;
        // Built again: nothing in memory survives a restart.
        let resumed = chain_for(value, owner)?;
        let downloader = Scripted::new(Hop::Queue);
        resumed
            .download(back, &downloader, &spider, &observer)
            .await?;
        return downloader.fetched(0);
    }
    let Downloaded::Reschedule(next) = first else {
        return Err(Error::other(format!("{hop:?} did not reschedule")));
    };
    chain
        .download(next, &downloader, &spider, &observer)
        .await?;
    downloader.fetched(1)
}

/// Whether the caller's value arrived at the next download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrives {
    /// It did.
    Kept,
    /// It did not.
    Dropped,
}

use Arrives::{Dropped, Kept};

/// One row of the table: a value, the state of its owner, and what arrives
/// after each hop in [`HOPS`] order.
type Row = (Value, Owner, [Arrives; 5]);

/// The table. Columns: retry, same-origin redirect, cross-origin redirect,
/// meta refresh, queue round trip.
///
/// A cross-origin redirect drops a credential the caller granted one origin,
/// as a browser does: every header `request::CREDENTIAL_HEADERS` names and
/// every value marked sensitive, by one rule. Every other `Dropped` is marked
/// with why it is right or which defect it is.
///
/// An unmarked header no standard names (`Custom`) is not a credential and
/// crosses origins; a spider that means it as one marks it (`SensitiveCustom`).
/// A spider's own `Authorization` or `Proxy-Authorization`, unmarked, is
/// written to a queue and comes back (the last column), so a resumed crawl
/// still sends it: marking it sensitive is how a spider keeps it off disk.
const TABLE: &[Row] = &[
    // The caller's cookie is input, kept apart from the jar's header, so a hop
    // within the origin keeps it whether the jar is installed, absent or opted
    // out. Before `spider_cookie` recorded whose header it was, these were
    // `Dropped`: with the jar absent (read-only case 1) or opted out (DF2),
    // after a retry, a same-origin redirect and a meta refresh; and with the
    // jar installed, after a queue round trip (read-only case 2), because
    // only the jar's sensitive header was on the request.
    (
        Value::Cookie,
        Owner::Installed,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    (
        Value::Cookie,
        Owner::Absent,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    (
        Value::Cookie,
        Owner::OptedOut,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    // Queue: dropped by design, the caller marked it sensitive. The hops
    // within the origin were `Dropped` with the jar absent or opted out.
    (
        Value::SensitiveCookie,
        Owner::Installed,
        [Kept, Kept, Dropped, Kept, Dropped],
    ),
    (
        Value::SensitiveCookie,
        Owner::Absent,
        [Kept, Kept, Dropped, Kept, Dropped],
    ),
    (
        Value::SensitiveCookie,
        Owner::OptedOut,
        [Kept, Kept, Dropped, Kept, Dropped],
    ),
    // Sent as written although the jar refuses it, with the site's cookie
    // after it. The hops within the origin were `Dropped` (DF1 and DF2): the
    // hop removed it, and the jar's header then replaced it.
    (
        Value::RefusedCookie,
        Owner::Installed,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    (
        Value::Authorization,
        Owner::Installed,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    (
        Value::Authorization,
        Owner::Absent,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    // Cross-origin: `Kept` before one table decided, which headers were
    // credentials, because the hop removed `Authorization` and `Cookie` by
    // name and nothing else.
    (
        Value::ProxyAuthorization,
        Owner::Absent,
        [Kept, Kept, Dropped, Kept, Kept],
    ),
    // Cross-origin: `Kept` before, as above; the sensitive mark was read by
    // `Debug` and the queue and not by the hop. Queue: dropped by design, the
    // caller marked it sensitive.
    (
        Value::SensitiveCustom,
        Owner::Absent,
        [Kept, Kept, Dropped, Kept, Dropped],
    ),
    (
        Value::Proxy,
        Owner::Installed,
        [Kept, Kept, Kept, Kept, Kept],
    ),
    (Value::Proxy, Owner::Absent, [Kept, Kept, Kept, Kept, Kept]),
    // Owned by a spider middleware, which never sees a hop: one row.
    (
        Value::Referer,
        Owner::Absent,
        [Kept, Kept, Kept, Kept, Kept],
    ),
    (
        Value::Custom,
        Owner::Installed,
        [Kept, Kept, Kept, Kept, Kept],
    ),
    (Value::Custom, Owner::Absent, [Kept, Kept, Kept, Kept, Kept]),
];

/// Proves every cell of [`TABLE`]: runs each value, owner state and hop, and
/// fails with every cell that disagrees, named, never with a value.
#[tokio::test]
async fn what_the_caller_set_arrives_at_the_next_download() -> Result<()> {
    let mut wrong = Vec::new();
    for &(value, owner, expected) in TABLE {
        for (hop, expected) in HOPS.into_iter().zip(expected) {
            let sent = next_download(value, owner, hop).await?;
            let got = if value.arrived(&sent) { Kept } else { Dropped };
            if got != expected {
                wrong.push(format!(
                    "{value:?} with its owner {owner:?}, after {hop:?}: expected {expected:?}, got {got:?}"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "cells that disagree with the table:\n{}",
        wrong.join("\n")
    );
    Ok(())
}
