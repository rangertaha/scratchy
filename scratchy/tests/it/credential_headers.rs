//! What every sink does with a credential header, and no code outside
//! `request.rs` deciding for itself which headers are credentials.
//!
//! # Why this file exists
//!
//! A header counted as a credential only where somebody had marked it.
//! `request::CREDENTIAL_HEADERS` held `set-cookie` alone, and `Debug` otherwise
//! trusted the sensitive mark, so a spider's own `Authorization` or
//! `Proxy-Authorization` was printed by every `{request:?}`, `{response:?}` and
//! `{flow:?}`. `Request::reset_for_hop` removed `Authorization` and `Cookie` by
//! name on a hop to another origin, so `Proxy-Authorization` and an
//! `X-Api-Key` the spider had marked sensitive followed a redirect or a meta
//! refresh to another site; `reqwest` itself drops five names there. The HTTP
//! cache kept a filter of its own. Three lists, each a little different.
//!
//! Now one table decides, `CREDENTIAL_HEADERS` with the sensitive mark, and
//! `request::is_credential_header` reads it. This file holds it to account
//! twice:
//!
//! * **A table of header by sink.** A row is a header: every name in the
//!   table, a header no standard names marked sensitive, and the same header
//!   unmarked, the control that shows each column can see a value. A column
//!   is a place a header can go: `Debug` of a request, a response and a
//!   `RequestFlow`; a persistent queue; a retry; a redirect within the origin
//!   and to another; a meta refresh to another origin; a `robots.txt`
//!   redirect to another origin; the HTTP cache's files and its replay of an
//!   entry an older build wrote. **A name added to the table fails
//!   `every_credential_header_has_a_row` until it has a row here.**
//! * **A scan of the source.** Code in any workspace member's `src` other than
//!   `request.rs` that names one of those headers, as an `http::header`
//!   constant or as a string, fails unless [`OWN_HEADER`] lists it with why:
//!   a middleware reading or adding a header it owns. Hiding, dropping,
//!   comparing or listing one is the table's job.
//!
//! Every value is generated at run time and is never a real credential. A
//! failure names the row and the column, never the value.

use crate::source;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::ensure;
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use scratchy::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use scratchy::middleware::{
    CookiesMiddleware, Downloaded, DownloaderMiddlewareChain, HttpCacheMiddleware,
    MetaRefreshMiddleware, RedirectMiddleware, RetryMiddleware, RobotsTxtMiddleware,
};
use scratchy::prelude::*;
use scratchy::request::{CREDENTIAL_HEADERS, SentBy};
use scratchy::spiders::LinkSpider;
use scratchy::stats::Stats;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use source::{
    NotScanned, Tok, Token, enclosing_function, is_at, render, tokens, workspace_sources,
};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// Where every request starts.
const START: &str = "https://example.com/start";
/// The other origin a hop goes to.
const OTHER: &str = "https://other.test/next";
/// The name of the header no standard names.
const CUSTOM: &str = "x-api-key";

/// A value no real credential would have, different on every run.
fn generated(label: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{label}-generated-{nanos}")
}

/// A header a row puts on a request or a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    /// A name in `CREDENTIAL_HEADERS`, its value not marked sensitive.
    Listed(&'static str),
    /// `X-Api-Key`, marked sensitive, as a spider protects its own key.
    MarkedCustom,
    /// `X-Api-Key`, not marked: not a credential, and the control.
    UnmarkedCustom,
}

/// One header of a row, with the generated secret its value holds.
struct Case {
    header: Header,
    /// What the value holds, searched for in every sink.
    secret: String,
}

impl Case {
    /// A case for `header` with a new secret.
    fn new(header: Header) -> Self {
        Self {
            header,
            secret: generated("credential-header"),
        }
    }

    /// The header's name.
    fn name(&self) -> HeaderName {
        match self.header {
            Header::Listed(name) => HeaderName::from_static(name),
            Header::MarkedCustom | Header::UnmarkedCustom => HeaderName::from_static(CUSTOM),
        }
    }

    /// The header's value: a cookie pair for the cookie headers, so the jar
    /// takes it as a spider's cookie, and the secret itself otherwise.
    fn value(&self) -> anyhow::Result<HeaderValue> {
        let text = match self.header {
            Header::Listed("cookie" | "cookie2") => format!("api_key={}", self.secret),
            _ => self.secret.clone(),
        };
        let mut value = HeaderValue::from_str(&text)?;
        value.set_sensitive(self.header == Header::MarkedCustom);
        Ok(value)
    }

    /// `request` with this header on it.
    fn on(&self, mut request: Request) -> anyhow::Result<Request> {
        request.headers.insert(self.name(), self.value()?);
        Ok(request)
    }

    /// Whether `text` holds the secret.
    fn in_text(&self, text: &str) -> bool {
        text.contains(&self.secret)
    }

    /// Whether a value of `headers` holds the secret.
    fn in_headers(&self, headers: &HeaderMap) -> bool {
        headers
            .values()
            .any(|value| self.in_bytes(value.as_bytes()))
    }

    /// Whether `bytes` hold the secret, as it is or as the base64 of the
    /// value the cache stores.
    fn in_bytes(&self, bytes: &[u8]) -> bool {
        let encoded = self
            .value()
            .map(|value| BASE64.encode(value.as_bytes()))
            .unwrap_or_default();
        [self.secret.as_bytes(), encoded.as_bytes()]
            .iter()
            .filter(|needle| !needle.is_empty())
            .any(|needle| bytes.windows(needle.len()).any(|window| window == *needle))
    }
}

/// A place a header can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sink {
    /// `Debug` of the request, as the spider built it and as the cookie jar
    /// left it.
    DebugRequest,
    /// `Debug` of a response whose server sent the header.
    DebugResponse,
    /// `Debug` of a `RequestFlow` holding the request.
    DebugRequestFlow,
    /// The request as the chain left it, serialised for a persistent queue.
    Queue,
    /// A 503, and the retry middleware's next download.
    Retry,
    /// A 302 to another path on the same origin.
    SameOriginRedirect,
    /// A 302 to another origin.
    CrossOriginRedirect,
    /// A page refreshing to another origin.
    CrossOriginMetaRefresh,
    /// A `robots.txt` that redirects to another origin, fetched with a chain
    /// that adds the header to requests for the first origin.
    RobotsRedirectToOtherOrigin,
    /// The files the HTTP cache writes for a response carrying the header.
    CacheFiles,
    /// A cache hit on an entry that holds the header, as an entry an older
    /// build wrote does.
    CacheReplay,
}

/// The columns, in the order the rows list them.
const SINKS: [Sink; 11] = [
    Sink::DebugRequest,
    Sink::DebugResponse,
    Sink::DebugRequestFlow,
    Sink::Queue,
    Sink::Retry,
    Sink::SameOriginRedirect,
    Sink::CrossOriginRedirect,
    Sink::CrossOriginMetaRefresh,
    Sink::RobotsRedirectToOtherOrigin,
    Sink::CacheFiles,
    Sink::CacheReplay,
];

/// Whether the value reaches the sink: printed, written, sent or replayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    /// It does.
    Kept,
    /// It does not.
    Dropped,
}

use Cell::{Dropped, Kept};

/// A request header in the table, `SentBy::Client`: never printed, never sent
/// to another origin, never cached; kept by a hop within the origin; and
/// written to a queue while it is not marked sensitive, so a resumed crawl
/// sends a spider's own `Authorization` or `Cookie` again.
const CLIENT: [Cell; 11] = [
    Dropped, Dropped, Dropped, Kept, Kept, Kept, Dropped, Dropped, Dropped, Dropped, Dropped,
];

/// A response header in the table, `SentBy::Server`: as a client header,
/// except that a queue never writes it.
const SERVER: [Cell; 11] = [
    Dropped, Dropped, Dropped, Dropped, Kept, Kept, Dropped, Dropped, Dropped, Dropped, Dropped,
];

/// The table. Columns in [`SINKS`] order: `Debug` of a request, a response
/// and a `RequestFlow`; queue; retry; redirect within the origin; redirect to
/// another origin; meta refresh to another origin; `robots.txt` redirect to
/// another origin; cache files; cache replay.
///
/// Before one table decided, a listed name other than `set-cookie` was
/// `Kept` in the three `Debug` columns, `proxy-authorization`, `cookie2`,
/// `www-authenticate`, `set-cookie2` and `proxy-authenticate` were `Kept`
/// across both hops to another origin, `set-cookie2`, `www-authenticate`
/// and `proxy-authenticate` were `Kept` in both cache columns, and the marked
/// custom header was `Kept` across both hops to another origin.
const TABLE: &[(Header, [Cell; 11])] = &[
    (Header::Listed("authorization"), CLIENT),
    (Header::Listed("proxy-authorization"), CLIENT),
    (Header::Listed("cookie"), CLIENT),
    (Header::Listed("cookie2"), CLIENT),
    (Header::Listed("www-authenticate"), SERVER),
    (Header::Listed("set-cookie"), SERVER),
    (Header::Listed("set-cookie2"), SERVER),
    (Header::Listed("proxy-authenticate"), SERVER),
    // A credential because the spider marked it: as a server header, since a
    // marked value is never written. The replay is `Kept`: a value read from
    // disk carries no mark, so an entry an older build wrote with it gives it
    // back; the cache has not written one since.
    (
        Header::MarkedCustom,
        [
            Dropped, Dropped, Dropped, Dropped, Kept, Kept, Dropped, Dropped, Dropped, Dropped,
            Kept,
        ],
    ),
    // Not a credential: printed, written, carried everywhere and cached. The
    // one `Dropped` is `robots.txt`, whose redirect is followed with a request
    // built afresh for the target, so nothing the chain gave the origin it
    // left is carried, credential or not.
    (
        Header::UnmarkedCustom,
        [
            Kept, Kept, Kept, Kept, Kept, Kept, Kept, Kept, Dropped, Kept, Kept,
        ],
    ),
];

/// A downloader that answers the first fetch as a hop needs, a `robots.txt`
/// on the first origin with a redirect to the other, and everything else with
/// a plain 200, and records every request it is asked to fetch.
struct Scripted {
    /// The first response's status, `Location` and body.
    first: Option<(StatusCode, Option<&'static str>, &'static str)>,
    /// Every request fetched, in order.
    fetched: Mutex<Vec<Request>>,
}

impl Scripted {
    /// A downloader whose first response is `first`, when there is one.
    fn new(first: Option<(StatusCode, Option<&'static str>, &'static str)>) -> Self {
        Self {
            first,
            fetched: Mutex::new(Vec::new()),
        }
    }

    /// Every request fetched so far.
    fn fetched(&self) -> Vec<Request> {
        self.fetched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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
        let mut body = Bytes::from_static(b"User-agent: *\nAllow: /\n");
        headers.insert(header::CONTENT_TYPE, "text/plain".parse()?);
        if request.url.as_str() == "https://example.com/robots.txt" {
            status = StatusCode::MOVED_PERMANENTLY;
            headers.insert(header::LOCATION, "https://other.test/robots.txt".parse()?);
        } else if first && let Some((first_status, location, first_body)) = self.first {
            status = first_status;
            if let Some(location) = location {
                headers.insert(header::LOCATION, location.parse()?);
            }
            if !first_body.is_empty() {
                headers.insert(header::CONTENT_TYPE, "text/html".parse()?);
                body = Bytes::from_static(first_body.as_bytes());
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

/// The downloader middlewares a crawl installs by default that act on a hop,
/// in the default order.
fn hop_chain() -> DownloaderMiddlewareChain {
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
    chain.push(Arc::new(CookiesMiddleware::new(stats)));
    chain
}

/// The spider: no allowed domains, so a hop to another origin is followed
/// rather than dropped as offsite.
fn spider() -> anyhow::Result<LinkSpider> {
    Ok(LinkSpider::new(&[START])?.with_allowed_domains(Vec::new()))
}

/// The request the downloader is asked to fetch after the first response,
/// `first`, to a request carrying `case`'s header.
async fn next_download(
    case: &Case,
    first: (StatusCode, Option<&'static str>, &'static str),
) -> anyhow::Result<Request> {
    let spider = spider()?;
    let chain = hop_chain();
    let downloader = Scripted::new(Some(first));
    let observer = Stats::new();
    let request = case.on(Request::get(START)?)?;
    let Downloaded::Reschedule(next) = chain
        .download(request, &downloader, &spider, &observer)
        .await?
    else {
        anyhow::bail!("{:?}: the first response did not reschedule", case.header);
    };
    chain
        .download(next, &downloader, &spider, &observer)
        .await?;
    downloader
        .fetched()
        .get(1)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{:?}: no second download", case.header))
}

/// The request as the cookie jar leaves it, with a cookie of the site's own
/// already in the jar: the jar's header on the wire, marked sensitive, and a
/// spider's cookie kept under `spider_cookie` beside it.
async fn through_the_jar(case: &Case) -> anyhow::Result<Request> {
    let spider = spider()?;
    let jar = CookiesMiddleware::new(Arc::new(Stats::new()));
    let login = Request::get(START)?;
    let mut set = HeaderMap::new();
    set.insert(header::SET_COOKIE, "site=1; Path=/".parse()?);
    let url = login.url.clone();
    jar.process_response(
        Response::new(login, url, StatusCode::OK, set, Bytes::new()),
        &spider,
    )
    .await?;
    let RequestFlow::Continue(request) = jar
        .process_request(case.on(Request::get(START)?)?, &spider)
        .await?
    else {
        anyhow::bail!("the cookie middleware did not continue");
    };
    Ok(request)
}

/// Adds a case's header to every request for the origin of [`START`], as a
/// middleware holding a credential for one origin does.
struct ForStartOrigin {
    name: HeaderName,
    value: HeaderValue,
}

#[async_trait]
impl DownloaderMiddleware for ForStartOrigin {
    fn name(&self) -> &str {
        "for-start-origin"
    }

    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        if request.url.origin() == Url::parse(START)?.origin() {
            request
                .headers
                .insert(self.name.clone(), self.value.clone());
        }
        Ok(RequestFlow::Continue(request))
    }
}

/// The cell `sink` gives `case`.
async fn cell(case: &Case, sink: Sink) -> anyhow::Result<Cell> {
    let kept = |kept: bool| if kept { Kept } else { Dropped };
    Ok(match sink {
        Sink::DebugRequest => {
            let built = case.on(Request::get(START)?)?;
            let jarred = through_the_jar(case).await?;
            let printed = [built, jarred].map(|request| case.in_text(&format!("{request:?}")));
            ensure!(
                printed[0] == printed[1],
                "{:?}: Debug of the request prints the header before the jar and not after, or \
                 the other way round",
                case.header
            );
            kept(printed[0])
        }
        Sink::DebugResponse => {
            let request = Request::get(START)?;
            let mut headers = HeaderMap::new();
            headers.insert(case.name(), case.value()?);
            let url = request.url.clone();
            let response = Response::new(request, url, StatusCode::OK, headers, Bytes::new());
            kept(case.in_text(&format!("{response:?}")))
        }
        Sink::DebugRequestFlow => {
            let flow = RequestFlow::Continue(through_the_jar(case).await?);
            kept(case.in_text(&format!("{flow:?}")))
        }
        Sink::Queue => {
            let spider = spider()?;
            let downloader = Scripted::new(None);
            hop_chain()
                .download(
                    case.on(Request::get(START)?)?,
                    &downloader,
                    &spider,
                    &Stats::new(),
                )
                .await?;
            let left = downloader
                .fetched()
                .first()
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("nothing was downloaded"))?;
            kept(case.in_text(&serde_json::to_string(&left)?))
        }
        Sink::Retry => {
            let sent = next_download(case, (StatusCode::SERVICE_UNAVAILABLE, None, "")).await?;
            kept(case.in_headers(&sent.headers))
        }
        Sink::SameOriginRedirect => {
            let sent = next_download(case, (StatusCode::FOUND, Some("/next"), "")).await?;
            ensure!(sent.url.as_str() == "https://example.com/next");
            kept(case.in_headers(&sent.headers))
        }
        Sink::CrossOriginRedirect => {
            let sent = next_download(case, (StatusCode::FOUND, Some(OTHER), "")).await?;
            ensure!(sent.url.as_str() == OTHER);
            kept(case.in_headers(&sent.headers))
        }
        Sink::CrossOriginMetaRefresh => {
            let page = r#"<meta http-equiv="refresh" content="0; url=https://other.test/next">"#;
            let sent = next_download(case, (StatusCode::OK, None, page)).await?;
            ensure!(sent.url.as_str() == OTHER);
            kept(case.in_headers(&sent.headers))
        }
        Sink::RobotsRedirectToOtherOrigin => robots(case).await?,
        Sink::CacheFiles | Sink::CacheReplay => cache(case, sink).await?,
    })
}

/// The `robots.txt` column: whether the header reaches the other origin's
/// `robots.txt`, after checking it reached the first origin's.
async fn robots(case: &Case) -> anyhow::Result<Cell> {
    let spider = spider()?;
    let mut chain = DownloaderMiddlewareChain::new();
    chain.push(Arc::new(ForStartOrigin {
        name: case.name(),
        value: case.value()?,
    }));
    let downloader = Arc::new(Scripted::new(None));
    let robots = RobotsTxtMiddleware::new(
        chain,
        Arc::clone(&downloader) as Arc<dyn Downloader>,
        "gns",
        Arc::new(Stats::new()),
    );
    robots
        .process_request(Request::get(START)?, &spider)
        .await?;
    let fetched = downloader.fetched();
    let at = |url: &str| {
        fetched
            .iter()
            .find(|request| request.url.as_str() == url)
            .map(|request| case.in_headers(&request.headers))
    };
    ensure!(
        at("https://example.com/robots.txt") == Some(true),
        "{:?}: robots.txt on the first origin was not fetched with the header, so this column \
         proves nothing",
        case.header
    );
    let other = at("https://other.test/robots.txt").ok_or_else(|| {
        anyhow::anyhow!(
            "{:?}: the robots.txt redirect was not followed",
            case.header
        )
    })?;
    Ok(if other { Kept } else { Dropped })
}

/// The cache columns: whether a response's header reaches the cache's files,
/// or comes back from a hit on an entry holding it.
async fn cache(case: &Case, sink: Sink) -> anyhow::Result<Cell> {
    let dir = tempfile::tempdir()?;
    let spider = spider()?;
    let cache = HttpCacheMiddleware::new(dir.path(), None, Arc::new(Stats::new()));
    let request = Request::get(START)?;
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "text/plain".parse()?);
    headers.insert(case.name(), case.value()?);
    let url = request.url.clone();
    cache
        .process_response(
            Response::new(
                request.clone(),
                url,
                StatusCode::OK,
                headers,
                Bytes::from_static(b"page"),
            ),
            &spider,
        )
        .await?;
    let mut entry = None;
    let mut stored = false;
    for file in std::fs::read_dir(dir.path())? {
        let path = file?.path();
        let bytes = std::fs::read(&path)?;
        stored |= case.in_bytes(&bytes);
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            entry = Some((path, bytes));
        }
    }
    let (path, bytes) = entry.ok_or_else(|| anyhow::anyhow!("the cache wrote no entry"))?;
    if sink == Sink::CacheFiles {
        return Ok(if stored { Kept } else { Dropped });
    }
    // The entry as an older build wrote it: with the header in it.
    let mut written: serde_json::Value = serde_json::from_slice(&bytes)?;
    let value = case.value()?;
    written["headers"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("the cache entry has no list of headers any more"))?
        .push(serde_json::json!([
            case.name().as_str(),
            BASE64.encode(value.as_bytes())
        ]));
    std::fs::write(&path, serde_json::to_vec(&written)?)?;
    let RequestFlow::Respond(hit) = cache.process_request(request, &spider).await? else {
        anyhow::bail!("{:?}: the cache entry was not served", case.header);
    };
    Ok(if case.in_headers(&hit.headers) {
        Kept
    } else {
        Dropped
    })
}

/// Proves every cell of [`TABLE`], and fails with every cell that disagrees,
/// named by its row and column, never with a value.
#[tokio::test]
async fn every_sink_treats_a_credential_header_as_the_table_says() -> anyhow::Result<()> {
    let mut wrong = Vec::new();
    for &(header, expected) in TABLE {
        for (sink, expected) in SINKS.into_iter().zip(expected) {
            let case = Case::new(header);
            let got = cell(&case, sink).await?;
            if got != expected {
                wrong.push(format!(
                    "{header:?} in {sink:?}: expected {expected:?}, got {got:?}"
                ));
            }
        }
    }
    ensure!(
        wrong.is_empty(),
        "cells that disagree with the table:\n{}",
        wrong.join("\n")
    );
    Ok(())
}

/// Proves [`TABLE`] has one row for every name in `CREDENTIAL_HEADERS` and
/// none for a name it does not have, that a row's queue cell agrees with the
/// side the name is sent by, and that the table is in lower case, which is
/// how `http` spells every name.
#[test]
fn every_credential_header_has_a_row() {
    let rows: Vec<&str> = TABLE
        .iter()
        .filter_map(|(header, _)| match header {
            Header::Listed(name) => Some(*name),
            Header::MarkedCustom | Header::UnmarkedCustom => None,
        })
        .collect();
    for (name, sent_by) in CREDENTIAL_HEADERS {
        assert_eq!(
            name.to_ascii_lowercase(),
            *name,
            "CREDENTIAL_HEADERS has `{name}`, which is not lower case, and no header name \
             compares equal to it"
        );
        assert_eq!(
            rows.iter().filter(|row| *row == name).count(),
            1,
            "CREDENTIAL_HEADERS has `{name}`, and TABLE in tests/it/credential_headers.rs needs \
             exactly one row saying what every sink does with it"
        );
        let queue = TABLE
            .iter()
            .find(|(header, _)| *header == Header::Listed(name))
            .map(|(_, cells)| cells[3]);
        let written = match sent_by {
            SentBy::Client => Kept,
            _ => Dropped,
        };
        assert_eq!(
            queue,
            Some(written),
            "`{name}` is sent by {sent_by:?}, so its queue cell must be {written:?}"
        );
    }
    let listed: BTreeSet<&str> = CREDENTIAL_HEADERS.iter().map(|(name, _)| *name).collect();
    for row in rows {
        assert!(
            listed.contains(row),
            "TABLE has a row for `{row}`, which CREDENTIAL_HEADERS does not list"
        );
    }
    assert!(
        TABLE
            .iter()
            .any(|(header, _)| *header == Header::MarkedCustom)
            && TABLE
                .iter()
                .any(|(header, _)| *header == Header::UnmarkedCustom),
        "TABLE must hold the marked custom header and the unmarked control"
    );
}

/// Proves `Debug` of a request and of a response prints its body as its
/// length and never its bytes, and so does `Debug` of the flow holding
/// either, while a queue still writes a request's body, so a resumed `POST`
/// sends it.
///
/// A response's body was printed byte for byte after a request's no longer
/// was, so a login response carrying a session token reached every
/// `{response:?}`.
#[test]
fn debug_prints_a_body_as_its_length() -> anyhow::Result<()> {
    let secret = generated("login-password");
    let body = format!("user=reader&password={secret}");
    let request = Request::post("https://example.com/login", body.clone())?;
    let printed = format!("{request:?}");
    ensure!(
        !printed.contains(&secret),
        "Debug of a request prints its body"
    );
    ensure!(
        printed.contains(&format!("<{} bytes>", body.len())),
        "Debug of a request must say how long its body is"
    );
    let flow = format!("{:?}", RequestFlow::Continue(request.clone()));
    ensure!(
        !flow.contains(&secret),
        "Debug of a RequestFlow prints the request's body"
    );
    let back: Request = serde_json::from_str(&serde_json::to_string(&request)?)?;
    ensure!(
        back.body.as_deref() == Some(body.as_bytes()),
        "a queue must still write the body, or a resumed POST is sent without it"
    );

    let token = generated("session-token");
    let page = format!(r#"{{"session":"{token}"}}"#);
    let response = Response::new(
        request.clone(),
        request.url.clone(),
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(page.clone()),
    );
    let printed = format!("{response:?}");
    ensure!(
        !printed.contains(&token),
        "Debug of a response prints its body"
    );
    ensure!(
        printed.contains(&format!("<{} bytes>", page.len())),
        "Debug of a response must say how long its body is"
    );
    let flow = format!(
        "{:?}",
        scratchy::middleware::downloader::ResponseFlow::Continue(response)
    );
    ensure!(
        !flow.contains(&token),
        "Debug of a ResponseFlow prints the response's body"
    );
    Ok(())
}

/// A place outside `request.rs` that names a credential header, on purpose.
struct OwnHeader {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The innermost function it is in.
    function: &'static str,
    /// What the scan reports, as the failure message spells it.
    expression: &'static str,
    /// Why this is not a list of credentials of its own.
    why: &'static str,
}

/// Every such place. An entry that matches nothing any more fails the test,
/// so this list cannot outlive the code it excuses.
const OWN_HEADER: &[OwnHeader] = &[
    OwnHeader {
        file: "scratchy/src/middleware/builtin/signin.rs",
        function: "process_request",
        expression: "contains_key(header::AUTHORIZATION)",
        why: "the sign-in adds its header only to a request without one, so a spider's own and \
              the one a hop within the origin kept are sent as they are",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/signin.rs",
        function: "process_request",
        expression: "fill_header(header::AUTHORIZATION)",
        why: "adds the sign-in it owns, marked sensitive and recorded as the attempt's",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/signin.rs",
        function: "refused",
        expression: "get(header::AUTHORIZATION)",
        why: "reads the header a refused request carried to tell whether it was the sign-in's; \
              nothing is hidden, dropped or kept",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/httpauth.rs",
        function: "process_request",
        expression: "contains_key(header::AUTHORIZATION)",
        why: "adds its credentials only to a request without an Authorization header",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/httpauth.rs",
        function: "process_request",
        expression: "fill_header(header::AUTHORIZATION)",
        why: "adds the credentials it owns, marked sensitive and recorded as the attempt's",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/cookies.rs",
        function: "process_request",
        expression: "insert(header::COOKIE)",
        why: "the jar owns the Cookie header on the wire and puts the spider's own back when it \
              adds nothing; which of the two a hop keeps is `Request::reset_for_hop`'s",
    },
    OwnHeader {
        file: "scratchy/src/middleware/builtin/cookies.rs",
        function: "process_response",
        expression: "get_all(header::SET_COOKIE)",
        why: "reads the cookies a site set into the jar, which is what the jar is for",
    },
];

/// A credential header named in code.
#[derive(Debug, PartialEq, Eq)]
struct Named {
    /// The line it is on.
    line: usize,
    /// The innermost function it is in, or empty outside every one.
    function: String,
    /// How it is used, as `render` prints it: `remove(header::COOKIE)`,
    /// `== "authorization"`, or the name alone.
    expression: String,
}

/// Every credential header `tokens` name: an `http::header` constant spelled
/// after a name in `CREDENTIAL_HEADERS` (`PROXY_AUTHORIZATION`), or a string
/// literal equal to one in any case.
fn named(tokens: &[Token]) -> Vec<Named> {
    let constants: Vec<String> = CREDENTIAL_HEADERS
        .iter()
        .map(|(name, _)| name.to_ascii_uppercase().replace('-', "_"))
        .collect();
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let hit = match &token.tok {
            Tok::Word(word) => constants.contains(word),
            Tok::Str(text) => CREDENTIAL_HEADERS
                .iter()
                .any(|(name, _)| text.eq_ignore_ascii_case(name)),
            Tok::Punct(_) => false,
        };
        if !hit {
            continue;
        }
        // Back over a path, `http::header::`, and a borrow.
        let mut start = at;
        while start >= 3
            && is_at(tokens, start - 1, ":")
            && is_at(tokens, start - 2, ":")
            && tokens[start - 3].word().is_some()
        {
            start -= 3;
        }
        let spelled = render(&tokens[start..=at]);
        let mut before = start;
        while before >= 1 && is_at(tokens, before - 1, "&") {
            before -= 1;
        }
        let expression = if before >= 2
            && is_at(tokens, before - 1, "(")
            && let Some(method) = tokens[before - 2].word()
        {
            format!("{method}({spelled})")
        } else if before >= 2
            && is_at(tokens, before - 1, "=")
            && (is_at(tokens, before - 2, "=") || is_at(tokens, before - 2, "!"))
        {
            format!("{}= {spelled}", render(&tokens[before - 2..before - 1]))
        } else if is_at(tokens, at + 1, "=") && is_at(tokens, at + 2, "=") {
            format!("{spelled} ==")
        } else if is_at(tokens, at + 1, "!") && is_at(tokens, at + 2, "=") {
            format!("{spelled} !=")
        } else {
            spelled
        };
        found.push(Named {
            line: token.line,
            function: enclosing_function(tokens, at)
                .unwrap_or_default()
                .to_owned(),
            expression,
        });
    }
    found
}

/// The file that holds the table, the one place credential headers are named
/// freely.
const TABLE_FILE: &str = "scratchy/src/request.rs";

/// Proves no code in a workspace member's `src` outside `request.rs` names a
/// credential header, apart from the middlewares [`OWN_HEADER`] lists reading
/// or adding a header they own.
#[test]
fn no_code_outside_request_rs_names_a_credential_header() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; OWN_HEADER.len()];
    let mut table_names = 0;
    for source in workspace_sources(NOT_SCANNED)? {
        let found = named(&source.tokens);
        if source.path == TABLE_FILE {
            table_names += found.len();
            continue;
        }
        for found in found {
            if let Some(entry) = OWN_HEADER.iter().position(|entry| {
                entry.file == source.path
                    && entry.function == found.function
                    && entry.expression == found.expression
            }) {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{} in fn {}: `{}` names a credential header outside {TABLE_FILE}. Which \
                 headers are credentials is decided once, by request::CREDENTIAL_HEADERS and \
                 the sensitive mark: hide, drop, store or compare them through \
                 request::is_credential_header. A middleware reading or adding a header it owns \
                 is listed in OWN_HEADER with why",
                source.path, found.line, found.function, found.expression
            ));
        }
    }
    for (entry, used) in OWN_HEADER.iter().zip(used) {
        if !used {
            problems.push(format!(
                "OWN_HEADER lists `{}` in fn {} in {} ({}), which the code no longer does; \
                 remove the entry",
                entry.expression, entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        table_names >= CREDENTIAL_HEADERS.len(),
        "the scan found only {table_names} credential header names in {TABLE_FILE}, fewer than \
         the table has, so it is not reading the source it should"
    );
    Ok(())
}

/// Proves the scan finds a credential header in every shape code names one,
/// and nothing that is another header, a sentence, a comment or test code.
///
/// Without this, a scan that found nothing would pass the test above as
/// surely as code that names no credential header.
#[test]
fn the_scan_finds_each_way_a_credential_header_is_named() -> anyhow::Result<()> {
    let fixture = r#"
fn strips(headers: &mut HeaderMap, name: &HeaderName) {
    headers.remove(header::PROXY_AUTHORIZATION);
    headers.remove(&http::header::COOKIE);
    if name == "Authorization" {}
    if *name != header::SET_COOKIE {}
    if header::WWW_AUTHENTICATE == *name {}
    let listed = [header::PROXY_AUTHENTICATE, AUTHORIZATION];
    let made = HeaderName::from_static("cookie2");
    let _ = matches!(name.as_str(), "set-cookie2" | "proxy-authorization");
    headers.insert(header::CONTENT_TYPE, value);
    let sentence = "an authorization header";
    // headers.remove(header::AUTHORIZATION);
}

#[cfg(test)]
mod tests {
    fn helper() {
        headers.remove(header::AUTHORIZATION);
    }
}
"#;
    let found: Vec<(String, String)> = named(&tokens(fixture)?)
        .into_iter()
        .map(|named| (named.function, named.expression))
        .collect();
    let expected: Vec<(String, String)> = [
        "remove(header::PROXY_AUTHORIZATION)",
        "remove(http::header::COOKIE)",
        r#"== "Authorization""#,
        "!= header::SET_COOKIE",
        "header::WWW_AUTHENTICATE ==",
        "header::PROXY_AUTHENTICATE",
        "AUTHORIZATION",
        r#"from_static("cookie2")"#,
        r#""set-cookie2""#,
        r#""proxy-authorization""#,
    ]
    .into_iter()
    .map(|expression| ("strips".to_owned(), expression.to_owned()))
    .collect();
    ensure!(
        found == expected,
        "the scan must find each credential header named once, in the function it is in:\n\
         found    {found:?}\nexpected {expected:?}"
    );
    Ok(())
}
