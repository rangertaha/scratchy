//! A credential a downloader middleware adds never reaches a queue.
//!
//! A request goes back to the scheduler after the middleware chain has run on
//! it (a retry, a redirect within one origin, a cancelled download), and the
//! SQLite scheduler writes it to disk. The queue used to hold session
//! cookies, basic credentials and proxy passwords in plain text. These tests
//! hold the rule for every built-in middleware that adds a credential:
//! serialised, the request carries none of them; read back and sent through
//! the chain again, it carries all of them. A new middleware that adds a
//! credential belongs in `Chain` below, and
//! `every_built_in_middleware_that_adds_a_credential_is_in_the_chain` fails
//! until it is: it reads every `impl DownloaderMiddleware` in the crate and
//! holds each to a row saying whether it adds one.
//!
//! The files of a SQLite queue are scanned on each path that writes a
//! request carrying credentials: a request enqueued directly, a download
//! cancelled in flight, a request quarantined as unhandled, and the repair of
//! a row an earlier release wrote. Every scan first finds the request's own
//! host and path in the bytes, so a store that wrote the request somewhere
//! else, or not at all, fails it rather than passing.
//!
//! Nor is a credential printed. `Debug` of a request, of a response and of a
//! `RequestFlow` reads the tables serialisation reads, `CREDENTIAL_META` and
//! `CREDENTIAL_HEADERS` in `request.rs`, and `Carrier` below holds both forms
//! to every rule in them: a new row in `CREDENTIAL_META` fails
//! `every_credential_rule_has_a_case` until it has a case, and a new name in
//! `CREDENTIAL_HEADERS` fails `tests/it/credential_headers.rs` until it has a row
//! there, which holds every name to every sink a header reaches. A user name and
//! password in the URL itself used to be the one credential written, since a
//! resumed crawl signed in with them. A crawl now takes them out of every
//! request URL, a start URL's into the sign-in for the URL's origin, sent as
//! an `Authorization` header marked sensitive, and serialisation writes a URL
//! without them, so they are held to the same rule as the rest.
//!
//! The crawls near the end hold that sign-in to its origin: every request to
//! it signed in, a retry, a redirect, a meta refresh and `robots.txt`
//! included, a request read back from a queue signed in again, and no request
//! to another origin signed in at all. They hold the credentials in any other
//! URL, a link's or a queued row's, to signing nothing in.
//!
//! Every secret here is generated at run time and is never a real credential.

use crate::logs;
use crate::source;
use scratchy::mock_site::MockSite;
// Only the persistent queue's tests wait on anything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use scratchy::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use scratchy::middleware::{
    CookiesMiddleware, DefaultHeadersMiddleware, HttpAuthMiddleware, HttpProxyMiddleware,
    SignInMiddleware, SignIns,
};
use scratchy::prelude::*;
use scratchy::request::{CREDENTIAL_HEADERS, CREDENTIAL_META, PROXY_KEY, SPIDER_COOKIE_KEY};
use scratchy::scheduler::MemoryScheduler;
use scratchy::spiders::LinkSpider;
use scratchy::stats::Stats;
use http::{HeaderMap, StatusCode, header};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// A value no real credential would have, different on every run.
fn generated(label: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{label}-generated-{nanos}")
}

/// The credentials a chain adds, as they would appear in stored bytes.
struct Secrets {
    session: String,
    /// `HttpAuthMiddleware`'s credentials, as base64.
    basic: String,
    /// The user name in `signed_site`.
    url_user: String,
    /// The password in `signed_site`.
    url_password: String,
    /// The sign-in `signed_site` gives its origin, as base64.
    signin: String,
    /// The site's URL with `url_user` and `url_password` in it.
    signed_site: String,
    proxy_password: String,
    proxy_url: String,
    /// The value of the header `DefaultHeadersMiddleware` adds to requests for
    /// the site's origin, marked sensitive, as a program configures an API
    /// key.
    api_key: String,
}

/// The header `DefaultHeadersMiddleware` adds in `Chain`.
const API_KEY_HEADER: &str = "x-api-key";

impl Secrets {
    /// Each secret with a name for the failure message. The values
    /// themselves are never printed.
    fn named(&self) -> [(&'static str, &str); 7] {
        [
            ("the session cookie", &self.session),
            ("the basic credentials", &self.basic),
            ("the user name in the site's URL", &self.url_user),
            ("the password in the site's URL", &self.url_password),
            ("the sign-in from the site's URL", &self.signin),
            ("the proxy password", &self.proxy_password),
            ("the API key a default header adds", &self.api_key),
        ]
    }
}

/// Every built-in middleware that adds a credential, and the sign-in's table.
///
/// `BUILT_IN_DOWNLOADER_MIDDLEWARES` says which those are, and
/// `every_built_in_middleware_that_adds_a_credential_is_in_the_chain` fails
/// when `all` leaves one out.
struct Chain {
    /// The table `signin` reads, which the engine fills from start URLs.
    sign_ins: Arc<SignIns>,
    signin: SignInMiddleware,
    cookies: CookiesMiddleware,
    auth: HttpAuthMiddleware,
    proxy: HttpProxyMiddleware,
    defaults: DefaultHeadersMiddleware,
}

impl Chain {
    /// The middlewares in the order a crawl runs them: the sign-in first, the
    /// cookie jar among the defaults, then the program's own.
    fn all(&self) -> [&dyn DownloaderMiddleware; 5] {
        [
            &self.signin,
            &self.cookies,
            &self.auth,
            &self.proxy,
            &self.defaults,
        ]
    }
}

/// What a built-in downloader middleware adds to a request.
enum Adds {
    /// A credential, so it belongs in `Chain`, through which every test here
    /// sends the requests it writes, prints and queues.
    Credential,
    /// No credential, and why not.
    Nothing(&'static str),
}

/// Every downloader middleware the crate ships, by type, with whether it adds
/// a credential to a request.
///
/// `every_built_in_middleware_that_adds_a_credential_is_in_the_chain` reads
/// every `impl DownloaderMiddleware for` in `crawl/src` and fails on one
/// without a row, on a row naming none, and on a `Credential` row whose
/// middleware `Chain::all` leaves out, so a new middleware that adds one
/// cannot escape the scans here by not being sent requests.
const BUILT_IN_DOWNLOADER_MIDDLEWARES: &[(&str, Adds)] = &[
    ("CookiesMiddleware", Adds::Credential),
    ("DefaultHeadersMiddleware", Adds::Credential),
    (
        "DownloadTimeoutMiddleware",
        Adds::Nothing("sets the download timeout under DOWNLOAD_TIMEOUT_KEY"),
    ),
    ("HttpAuthMiddleware", Adds::Credential),
    (
        "HttpCacheMiddleware",
        Adds::Nothing(
            "marks a request answered from the cache with CACHED_KEY; what it stores is held to \
             every name in CREDENTIAL_HEADERS by tests/it/credential_headers.rs",
        ),
    ),
    ("HttpProxyMiddleware", Adds::Credential),
    (
        "MetaRefreshMiddleware",
        Adds::Nothing(
            "builds the next hop from a response, and the chain adds that hop's credentials again; \
             what a hop carries over is held by tests/it/hop_survival.rs",
        ),
    ),
    (
        "RandomUserAgentMiddleware",
        Adds::Nothing("sets the User-Agent header to one of the settings' user_agents"),
    ),
    (
        "RedirectMiddleware",
        Adds::Nothing(
            "builds the next hop from a response, and the chain adds that hop's credentials again; \
             what a hop carries over is held by tests/it/hop_survival.rs",
        ),
    ),
    (
        "RetryMiddleware",
        Adds::Nothing("sends the request it was given again, with its retry count"),
    ),
    (
        "RobotsTxtMiddleware",
        Adds::Nothing(
            "marks its own robots.txt request to skip robots and redirects; that fetch goes \
             through the middlewares after it, which add its credentials",
        ),
    ),
    ("SignInMiddleware", Adds::Credential),
    (
        "UserAgentMiddleware",
        Adds::Nothing("sets the User-Agent header"),
    ),
];

/// Every `impl DownloaderMiddleware for` a type in the crate's shipped source,
/// test code aside, by type, with the text its `name()` returns.
fn downloader_middlewares_in_the_source() -> anyhow::Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    for file in source::sources()? {
        let tokens = &file.tokens;
        for at in 1..tokens.len() {
            let implemented = tokens[at].is("DownloaderMiddleware")
                && (tokens[at - 1].is("impl") || tokens[at - 1].is(":"))
                && source::is_at(tokens, at + 1, "for");
            let Some(name) = tokens
                .get(at + 2)
                .and_then(source::Token::word)
                .filter(|_| implemented)
            else {
                continue;
            };
            let body = (at + 3..tokens.len())
                .find(|&open| tokens[open].is("{"))
                .map(|open| &tokens[open..source::closing(tokens, open)])
                .unwrap_or_default();
            let shown = (0..body.len())
                .find(|&index| body[index].is("fn") && source::is_at(body, index + 1, "name"))
                .and_then(|index| {
                    body[index..].iter().find_map(|token| match &token.tok {
                        source::Tok::Str(text) => Some(text.clone()),
                        _ => None,
                    })
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "scratchy/src/{}: `{name}` implements DownloaderMiddleware without a \
                         `name()` this test can read; return a literal",
                        file.path
                    )
                })?;
            found.insert(name.to_owned(), shown);
        }
    }
    Ok(found)
}

/// Proves every downloader middleware the crate ships has a row in
/// `BUILT_IN_DOWNLOADER_MIDDLEWARES`, and every one that adds a credential is
/// in `Chain::all`, which every scan in this file sends requests through.
///
/// The chain was a list someone kept by hand. `DefaultHeadersMiddleware`
/// adds whatever headers a program configures, an API key or a bearer token
/// among them, and it was not in the list, so no scan here ever sent a request
/// through it.
#[tokio::test]
async fn every_built_in_middleware_that_adds_a_credential_is_in_the_chain() -> anyhow::Result<()> {
    let implemented = downloader_middlewares_in_the_source()?;
    anyhow::ensure!(
        implemented.len() >= 10,
        "found only {} implementations of DownloaderMiddleware in crawl/src; is the scan broken?",
        implemented.len()
    );
    let mut problems = Vec::new();
    let listed: BTreeSet<&str> = BUILT_IN_DOWNLOADER_MIDDLEWARES
        .iter()
        .map(|(name, _)| *name)
        .collect();
    for name in implemented.keys() {
        if !listed.contains(name.as_str()) {
            problems.push(format!(
                "`{name}` is a downloader middleware in crawl/src with no row in \
                 BUILT_IN_DOWNLOADER_MIDDLEWARES; add one saying whether it adds a credential to a \
                 request, and if it does, add it to Chain"
            ));
        }
    }
    let mut credential_names = BTreeSet::new();
    for (name, adds) in BUILT_IN_DOWNLOADER_MIDDLEWARES {
        match (implemented.get(*name), adds) {
            (None, _) => problems.push(format!(
                "BUILT_IN_DOWNLOADER_MIDDLEWARES lists `{name}`, which no `impl \
                 DownloaderMiddleware for` in crawl/src names any more; remove the row"
            )),
            (Some(shown), Adds::Credential) => {
                credential_names.insert(shown.as_str());
            }
            (Some(_), Adds::Nothing(why)) => {
                if why.trim().is_empty() {
                    problems.push(format!(
                        "BUILT_IN_DOWNLOADER_MIDDLEWARES says `{name}` adds no credential without \
                         saying what it adds instead; say it"
                    ));
                }
            }
        }
    }
    let site = "https://example.com/";
    let (_, chain) = chain_for(site, "example.com", "proxy.test:3128").await?;
    let in_chain: BTreeSet<&str> = chain
        .all()
        .iter()
        .map(|middleware| middleware.name())
        .collect();
    for missing in credential_names.difference(&in_chain) {
        problems.push(format!(
            "the middleware named `{missing}` adds a credential, and Chain::all leaves it out, so \
             no scan in tests/it/credentials.rs sends a request through it; add it to Chain"
        ));
    }
    for extra in in_chain.difference(&credential_names) {
        problems.push(format!(
            "Chain::all holds the middleware named `{extra}`, which \
             BUILT_IN_DOWNLOADER_MIDDLEWARES does not mark as adding a credential; mark its row \
             or take it out of Chain"
        ));
    }
    anyhow::ensure!(problems.is_empty(), "\n{}", problems.join("\n"));
    Ok(())
}

/// Builds the chain for `site` (which ends in `/`) on `domain`, with a
/// session cookie already in the jar as if the site had set it on a login
/// page, the sign-in a start URL with credentials gives the site's origin,
/// and a proxy at `proxy_host`.
async fn chain_for(site: &str, domain: &str, proxy_host: &str) -> Result<(Secrets, Chain)> {
    let session = generated("session");
    let password = generated("password");
    let proxy_password = generated("proxy");
    let url_user = generated("reader");
    let url_password = generated("url-password");
    let mut signed_site = Url::parse(site)?;
    signed_site
        .set_username(&url_user)
        .and_then(|()| signed_site.set_password(Some(&url_password)))
        .map_err(|()| Error::other("the site's URL cannot hold a user name"))?;
    let signed_site = signed_site.to_string();
    // What the engine records when a crawl starts at `signed_site`.
    let sign_ins = Arc::new(SignIns::new(Arc::new(Stats::new())));
    sign_ins.take_from(&mut Url::parse(&signed_site)?);
    let spider = LinkSpider::new(&[site])?;
    let cookies = CookiesMiddleware::new(std::sync::Arc::new(scratchy::stats::Stats::new()));
    let login = Request::get(&format!("{site}login"))?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        format!("session={session}; Path=/").parse()?,
    );
    let response = Response::new(
        login.clone(),
        login.url.clone(),
        StatusCode::OK,
        headers,
        Bytes::new(),
    );
    cookies.process_response(response, &spider).await?;
    let proxy_url = format!("http://crawler:{proxy_password}@{proxy_host}");
    let api_key = generated("api-key");
    let mut key = http::HeaderValue::from_str(&api_key)?;
    key.set_sensitive(true);
    let mut defaults = HeaderMap::new();
    defaults.insert(API_KEY_HEADER, key);
    let chain = Chain {
        signin: SignInMiddleware::new(Arc::clone(&sign_ins)),
        sign_ins,
        cookies,
        // Plain `http` so the same chain serves the local test below.
        auth: HttpAuthMiddleware::new("crawler", &password, domain)?.allow_insecure(),
        proxy: HttpProxyMiddleware::new(proxy_url.clone()),
        // Bound to the site: a credential given for every host is refused.
        defaults: DefaultHeadersMiddleware::new(HeaderMap::new())?
            .with_origin_headers(site, defaults)?,
    };
    let secrets = Secrets {
        session,
        basic: BASE64.encode(format!("crawler:{password}")),
        signin: BASE64.encode(format!("{url_user}:{url_password}")),
        url_user,
        url_password,
        signed_site,
        proxy_password,
        proxy_url,
        api_key,
    };
    Ok((secrets, chain))
}

/// The value of the header named `name` on `request` as text, empty when
/// there is none.
fn header_text(request: &Request, name: &str) -> String {
    request
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Sends `request` through `chain` in order, as the engine does before a
/// download.
async fn through(chain: &Chain, mut request: Request, spider: &dyn Spider) -> Result<Request> {
    for middleware in chain.all() {
        let RequestFlow::Continue(next) = middleware.process_request(request, spider).await? else {
            return Err(Error::other("a middleware in the chain did not continue"));
        };
        request = next;
    }
    Ok(request)
}

/// The `Cookie` header of `request` as text, empty when there is none.
fn cookie(request: &Request) -> String {
    request
        .headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Proves a request that has been through every credential-adding built-in
/// serialises without any of the credentials, and gets all of them back from
/// the same chain after it is read back.
#[tokio::test]
async fn a_serialised_request_carries_no_credential_and_the_chain_restores_them() -> Result<()> {
    let site = "https://example.com/";
    let (secrets, chain) = chain_for(site, "example.com", "proxy.test:3128").await?;
    let spider = LinkSpider::new(&[site])?;

    let processed = through(
        &chain,
        Request::get("https://example.com/account")?,
        &spider,
    )
    .await?;
    // Without these the assertions below would pass for the wrong reason.
    assert!(cookie(&processed).contains(&secrets.session));
    assert_eq!(
        processed
            .headers
            .get(header::AUTHORIZATION)
            .map(http::HeaderValue::as_bytes),
        Some(format!("Basic {}", secrets.signin).as_bytes()),
        "the sign-in from the site's URL must win over HttpAuthMiddleware for its origin"
    );
    // The start URL itself, as it reaches the chain outside the engine: it
    // loses its credentials and is signed in with the same header.
    let start = through(&chain, Request::get(&secrets.signed_site)?, &spider).await?;
    assert!(start.url.username().is_empty() && start.url.password().is_none());
    assert_eq!(
        start.headers.get(header::AUTHORIZATION),
        processed.headers.get(header::AUTHORIZATION)
    );
    assert_eq!(
        processed.meta_value::<String>(PROXY_KEY).as_deref(),
        Some(secrets.proxy_url.as_str())
    );
    assert_eq!(header_text(&processed, API_KEY_HEADER), secrets.api_key);

    let json = serde_json::to_string(&processed)?;
    for (what, secret) in secrets.named() {
        assert!(
            !json.contains(secret),
            "the serialised request carries {what}"
        );
    }

    let back: Request = serde_json::from_str(&json)?;
    assert_eq!(
        back.meta_value::<String>(PROXY_KEY),
        None,
        "a proxy the middleware filled in is not written: the chain of the crawl that sends the \
         next attempt fills in its own"
    );
    let again = through(&chain, back, &spider).await?;
    assert!(
        cookie(&again).contains(&secrets.session),
        "the jar must add the session again"
    );
    assert_eq!(
        again.headers.get(header::AUTHORIZATION),
        processed.headers.get(header::AUTHORIZATION),
        "the basic credentials must be added again"
    );
    assert_eq!(
        again.meta_value::<String>(PROXY_KEY).as_deref(),
        Some(secrets.proxy_url.as_str()),
        "the proxy credentials must be put back"
    );
    assert_eq!(
        header_text(&again, API_KEY_HEADER),
        secrets.api_key,
        "the default header must be added again"
    );
    Ok(())
}

/// Proves a `Cookie` header a spider set itself is written to a queue and
/// sent again by a new process whose jar is empty, while the jar's header
/// beside it is not written, and that a spider cookie marked sensitive is
/// never written.
///
/// The jar's header used to take the place of the spider's on the request,
/// and it is marked sensitive, so a queue kept neither: the spider's cookie
/// lived only in the jar of the process that stopped.
#[tokio::test]
async fn a_spiders_own_cookie_comes_back_from_a_queue_unless_marked_sensitive() -> Result<()> {
    let site = "https://example.com/";
    let spider = LinkSpider::new(&[site])?;
    let (secrets, chain) = chain_for(site, "example.com", "proxy.test:3128").await?;

    let own = format!("api_key={}", generated("own-cookie"));
    let request = Request::get("https://example.com/account")?.with_header("cookie", &own)?;
    let processed = through(&chain, request, &spider).await?;
    assert!(
        cookie(&processed).contains(&secrets.session),
        "the jar must have added the session, or this test proves nothing"
    );
    assert!(cookie(&processed).contains(&own));
    let json = serde_json::to_string(&processed)?;
    assert!(
        !json.contains(&secrets.session),
        "the serialised request carries the session cookie"
    );
    let back: Request = serde_json::from_str(&json)?;
    let new_process = CookiesMiddleware::new(std::sync::Arc::new(scratchy::stats::Stats::new()));
    let RequestFlow::Continue(again) = new_process.process_request(back, &spider).await? else {
        return Err(Error::other("the cookie middleware did not continue"));
    };
    assert!(
        cookie(&again).split("; ").any(|pair| pair == own),
        "the spider's own cookie must come back from the queue"
    );

    let secret = generated("sensitive-cookie");
    let mut value = http::HeaderValue::from_str(&format!("api_key={secret}"))?;
    value.set_sensitive(true);
    let mut request = Request::get("https://example.com/account")?;
    request.headers.insert(header::COOKIE, value);
    let processed = through(&chain, request, &spider).await?;
    assert!(
        cookie(&processed).contains(&secret),
        "the spider's sensitive cookie must still be sent"
    );
    assert!(
        !serde_json::to_string(&processed)?.contains(&secret),
        "the serialised request carries a cookie the spider marked sensitive"
    );
    Ok(())
}

/// One way a credential enters a request or a response.
#[derive(Clone, Copy, Debug)]
enum Carrier {
    /// `Authorization`, added by `HttpAuthMiddleware` and marked sensitive,
    /// on a subdomain its domain (`*.example.com`) names and no URL signed
    /// in to.
    Authorization,
    /// A `Cookie` header a spider set and marked sensitive, before the jar.
    SensitiveSpiderCookie,
    /// The same cookie, kept under `SPIDER_COOKIE_KEY` once the jar's header
    /// has taken its place.
    SensitiveSpiderCookieKept,
    /// The `Cookie` header the jar built from a session a site set.
    JarCookie,
    /// A proxy URL with a password, filled in by `HttpProxyMiddleware`.
    ProxyByMiddleware,
    /// A proxy URL with a password, pinned by a spider.
    ProxyPinned,
    /// A `Set-Cookie` header a server sent.
    SetCookie,
    /// A password in a request URL, as a start URL that signs in to a site
    /// carries it, once the chain's sign-in has taken it out of the URL into
    /// the `Authorization` header.
    UrlPassword,
    /// A token in the user name of that URL, with no password, the way a
    /// service that authenticates with one token takes it.
    UrlUserName,
}

/// The rule a case holds serialisation and `Debug` to.
#[derive(Debug, PartialEq, Eq)]
enum Rule {
    /// A header value marked sensitive.
    SensitiveMark,
    /// A key in `CREDENTIAL_META`.
    Meta(&'static str),
    /// A name in `CREDENTIAL_HEADERS`.
    Header(&'static str),
    /// The user name and password of a request URL, which the crawl's
    /// sign-in takes out of the URL into a sensitive `Authorization` header.
    Url,
}

impl Carrier {
    /// Every case.
    const ALL: [Self; 9] = [
        Self::Authorization,
        Self::SensitiveSpiderCookie,
        Self::SensitiveSpiderCookieKept,
        Self::JarCookie,
        Self::ProxyByMiddleware,
        Self::ProxyPinned,
        Self::SetCookie,
        Self::UrlPassword,
        Self::UrlUserName,
    ];

    /// The rule this case holds to account.
    fn rule(self) -> Rule {
        match self {
            Self::Authorization | Self::SensitiveSpiderCookie | Self::JarCookie => {
                Rule::SensitiveMark
            }
            Self::SensitiveSpiderCookieKept => Rule::Meta(SPIDER_COOKIE_KEY),
            Self::ProxyByMiddleware | Self::ProxyPinned => Rule::Meta(PROXY_KEY),
            Self::SetCookie => Rule::Header("set-cookie"),
            Self::UrlPassword | Self::UrlUserName => Rule::Url,
        }
    }

    /// A response to a request carrying a credential this way, and the
    /// credential as its text appears in them.
    async fn carrying(self) -> Result<(Response, String)> {
        let site = "https://example.com/";
        let spider = LinkSpider::new(&[site])?;
        let (secrets, chain) = chain_for(site, "*.example.com", "proxy.test:3128").await?;
        let account = Request::get("https://example.com/account")?;
        let mut from_server = HeaderMap::new();
        let (request, secret) = match self {
            Self::Authorization => (
                through(
                    &chain,
                    Request::get("https://api.example.com/account")?,
                    &spider,
                )
                .await?,
                secrets.basic,
            ),
            Self::JarCookie => (through(&chain, account, &spider).await?, secrets.session),
            Self::ProxyByMiddleware => (
                through(&chain, account, &spider).await?,
                secrets.proxy_password,
            ),
            Self::SensitiveSpiderCookie | Self::SensitiveSpiderCookieKept => {
                let secret = generated("spider-cookie");
                let mut value = http::HeaderValue::from_str(&format!("api_key={secret}"))?;
                value.set_sensitive(true);
                let mut request = account;
                request.headers.insert(header::COOKIE, value);
                if matches!(self, Self::SensitiveSpiderCookieKept) {
                    request = through(&chain, request, &spider).await?;
                    if !request
                        .meta
                        .get(SPIDER_COOKIE_KEY)
                        .is_some_and(serde_json::Value::is_object)
                    {
                        return Err(Error::other(
                            "the jar did not keep the spider's sensitive cookie in meta, so this \
                             case proves nothing",
                        ));
                    }
                }
                (request, secret)
            }
            Self::ProxyPinned => {
                let secret = generated("pinned-proxy");
                let proxy = format!("http://pinned:{secret}@proxy.test:3128");
                (account.with_meta(PROXY_KEY, &proxy)?, secret)
            }
            Self::SetCookie => {
                let secret = generated("set-cookie");
                from_server.insert(
                    header::SET_COOKIE,
                    format!("session={secret}; Path=/").parse()?,
                );
                (account, secret)
            }
            Self::UrlPassword | Self::UrlUserName => {
                let secret = generated("url-secret");
                // An origin of its own: the chain already signs in to
                // `example.com`, and the first sign-in for an origin stays.
                let (written, pair) = if matches!(self, Self::UrlPassword) {
                    (
                        format!("https://reader:{secret}@members.test/account"),
                        format!("reader:{secret}"),
                    )
                } else {
                    (
                        format!("https://{secret}@members.test/account"),
                        format!("{secret}:"),
                    )
                };
                // Recorded as the engine records a start request's: only a
                // start URL signs in, and the chain ignores credentials in
                // any URL it is handed. This case sent the URL through the
                // chain alone until then.
                let mut start = Request::get(&written)?;
                if !chain.sign_ins.take_from(&mut start.url) {
                    return Err(Error::other(format!(
                        "{self:?}: the start URL held no credentials, so this case proves nothing"
                    )));
                }
                let request = through(&chain, start, &spider).await?;
                if !request.url.username().is_empty() || request.url.password().is_some() {
                    return Err(Error::other(format!(
                        "{self:?}: the sign-in left the credentials in the request URL"
                    )));
                }
                // What carries the credential from here on is the header.
                (request, BASE64.encode(pair))
            }
        };
        let url = request.url.clone();
        let response = Response::new(request, url, StatusCode::OK, from_server, Bytes::new());
        Ok((response, secret))
    }
}

/// Whether `secret` is in `response` at all: in its URL or its request's, in
/// a header of it or of its request, or in its request's meta as the map
/// holds it.
fn carried(response: &Response, secret: &str) -> Result<bool> {
    let in_url = |url: &Url| url.username() == secret || url.password() == Some(secret);
    if in_url(&response.url) && in_url(&response.request.url) {
        return Ok(true);
    }
    let in_headers = |headers: &HeaderMap| {
        headers.values().any(|value| {
            value
                .as_bytes()
                .windows(secret.len())
                .any(|window| window == secret.as_bytes())
        })
    };
    // The map on its own, which `serialize_meta` does not see.
    let meta = serde_json::to_string(&response.request.meta)?;
    Ok(in_headers(&response.headers)
        || in_headers(&response.request.headers)
        || meta.contains(secret))
}

/// Proves every rule in `CREDENTIAL_META` has a case in `Carrier`, so a key
/// added to it cannot go untested, and that the cases reach a name in
/// `CREDENTIAL_HEADERS` and the sensitive mark.
///
/// A name in `CREDENTIAL_HEADERS` needs no case here: `tests/it/credential_headers.rs`
/// fails until it has a row, which holds it to `Debug`, the queue, every hop
/// and the cache.
#[test]
fn every_credential_rule_has_a_case() {
    let rules: Vec<Rule> = Carrier::ALL.iter().map(|carrier| carrier.rule()).collect();
    for (key, _) in CREDENTIAL_META {
        assert!(
            rules.contains(&Rule::Meta(key)),
            "CREDENTIAL_META has `{key}`, and no case in Carrier puts a credential under it"
        );
    }
    assert!(
        CREDENTIAL_HEADERS
            .iter()
            .any(|(name, _)| rules.contains(&Rule::Header(name))),
        "no case in Carrier sends a credential in a header CREDENTIAL_HEADERS names"
    );
    assert!(rules.contains(&Rule::SensitiveMark));
    assert!(
        rules.contains(&Rule::Url),
        "no case in Carrier puts a credential in a request URL, which the crawl's sign-in takes out"
    );
}

/// Proves no credential is printed by `Debug` of a request, of a response or
/// of a `RequestFlow`, for every way one enters them, nor written when the
/// request is serialised.
///
/// Serialisation and `Debug` each kept a list of their own, and the lists
/// disagreed: `Debug` printed the proxy password serialisation removed, and
/// `Response` derived its `Debug` over its request, so every `{response:?}`
/// in a crawl through `HttpProxyMiddleware::new("http://user:pass@host")`
/// printed the password. And both printed the URL as it was, so a start URL
/// signing in to a site printed its password too. The URL's own credentials
/// were the one exception to the writing rule, kept so that a resumed crawl
/// could sign in; the crawl signs in from its start URLs now, and a queue
/// holds none.
#[tokio::test]
async fn no_credential_is_printed_or_written() -> Result<()> {
    for carrier in Carrier::ALL {
        let (response, secret) = carrier.carrying().await?;
        assert!(
            carried(&response, &secret)?,
            "{carrier:?}: the credential is not in the request or the response, so this case \
             proves nothing"
        );
        let request = &response.request;
        assert!(
            !format!("{request:?}").contains(&secret),
            "{carrier:?}: Debug of the request prints the credential"
        );
        assert!(
            !format!("{response:?}").contains(&secret),
            "{carrier:?}: Debug of the response prints the credential"
        );
        assert!(
            !format!("{:?}", RequestFlow::Continue(request.clone())).contains(&secret),
            "{carrier:?}: Debug of a RequestFlow prints the credential"
        );
        assert!(
            !serde_json::to_string(request)?.contains(&secret),
            "{carrier:?}: the serialised request carries the credential"
        );
    }
    Ok(())
}

/// Proves a user name and password written in a start request's URL are
/// neither written nor printed, before the sign-in takes them out of the URL
/// and after; that once taken out they are a sensitive `Authorization` header;
/// and that a request read back from a queue, which holds neither, is signed
/// in again, while a request to another origin never is.
///
/// A queue used to write them, so that a resumed crawl could sign in. The
/// chain used to record credentials from any URL it was handed; this test
/// recorded its sign-in that way until only start URLs signed in, and now
/// records it as the engine does for a start request.
#[tokio::test]
async fn a_url_credential_leaves_the_url_and_is_neither_written_nor_printed() -> Result<()> {
    let spider = LinkSpider::new(&["https://members.test/"])?;
    let user = generated("reader");
    let password = generated("url-password");
    let token = BASE64.encode(format!("{user}:{password}"));
    let secrets = [
        ("the user name", user.as_str()),
        ("the password", password.as_str()),
        ("the sign-in token", token.as_str()),
    ];
    let mut given = Request::get(&format!("https://{user}:{password}@members.test/account"))?;
    for (what, secret) in secrets {
        assert!(
            !serde_json::to_string(&given)?.contains(secret),
            "a request whose URL still holds {what} was written with it"
        );
        assert!(
            !format!("{given:?}").contains(secret),
            "Debug of a request whose URL still holds {what} printed it"
        );
    }

    let stats = Arc::new(Stats::new());
    let sign_ins = Arc::new(SignIns::new(Arc::clone(&stats)));
    // What the engine does to a start request before it is scheduled.
    assert!(sign_ins.take_from(&mut given.url));
    let signin = SignInMiddleware::new(Arc::clone(&sign_ins));
    let RequestFlow::Continue(signed) = signin.process_request(given, &spider).await? else {
        return Err(Error::other("the sign-in did not continue"));
    };
    assert!(
        signed.url.username().is_empty() && signed.url.password().is_none(),
        "the sign-in must take the credentials out of the request URL"
    );
    let sent = signed
        .headers
        .get(header::AUTHORIZATION)
        .cloned()
        .ok_or_else(|| Error::other("the request to the signed-in origin carries no sign-in"))?;
    assert_eq!(sent.as_bytes(), format!("Basic {token}").as_bytes());
    assert!(
        sent.is_sensitive(),
        "the sign-in header must be marked sensitive"
    );
    let response = Response::new(
        signed.clone(),
        signed.url.clone(),
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::new(),
    );
    let json = serde_json::to_string(&signed)?;
    for (what, secret) in secrets {
        assert!(
            !json.contains(secret),
            "the signed-in request was written with {what}"
        );
        assert!(
            !format!("{signed:?}").contains(secret) && !format!("{response:?}").contains(secret),
            "Debug of the signed-in request or its response printed {what}"
        );
    }

    let back: Request = serde_json::from_str(&json)?;
    assert!(!back.headers.contains_key(header::AUTHORIZATION));
    let RequestFlow::Continue(again) = signin.process_request(back, &spider).await? else {
        return Err(Error::other("the sign-in did not continue"));
    };
    assert_eq!(
        again.headers.get(header::AUTHORIZATION),
        Some(&sent),
        "a request read back from a queue must be signed in again"
    );
    for other in [
        "http://members.test/account",
        "https://members.test:8443/account",
        "https://www.members.test/account",
    ] {
        let RequestFlow::Continue(elsewhere) = signin
            .process_request(Request::get(other)?, &spider)
            .await?
        else {
            return Err(Error::other("the sign-in did not continue"));
        };
        assert!(
            !elsewhere.headers.contains_key(header::AUTHORIZATION),
            "{other} is another origin and must not get the sign-in"
        );
    }
    Ok(())
}

/// Proves credentials in the URL of a request the chain is handed directly,
/// not through the engine's start requests, as a `robots.txt` redirect's or a
/// program's `DownloaderMiddlewareChain::download` request is, leave the URL,
/// are not sent, sign nothing in, and are counted as ignored.
///
/// The chain used to record a sign-in from any URL it was handed.
#[tokio::test]
async fn credentials_in_a_url_the_chain_is_handed_sign_nothing_in() -> Result<()> {
    let spider = LinkSpider::new(&["https://members.test/"])?;
    let stats = Arc::new(Stats::new());
    let sign_ins = Arc::new(SignIns::new(Arc::clone(&stats)));
    let signin = SignInMiddleware::new(Arc::clone(&sign_ins));
    let intruder = generated("intruder-password");
    let handed = Request::get(&format!("https://intruder:{intruder}@portal.test/account"))?;
    let RequestFlow::Continue(handed) = signin.process_request(handed, &spider).await? else {
        return Err(Error::other("the sign-in did not continue"));
    };
    assert!(
        handed.url.username().is_empty() && handed.url.password().is_none(),
        "credentials in the URL of a request that is not a start request must leave it"
    );
    assert!(
        !handed.headers.contains_key(header::AUTHORIZATION),
        "credentials in the URL of a request that is not a start request must not be sent"
    );
    assert!(
        sign_ins.is_empty(),
        "credentials in the URL of a request that is not a start request must sign nothing in"
    );
    assert_eq!(stats.get_int("signin/url_credentials_ignored"), 1);
    Ok(())
}

/// Collects the `url` of every item, which `LinkSpider` gives one per page.
#[derive(Default, Clone)]
struct Pages(Arc<Mutex<Vec<String>>>);

impl Pages {
    /// The URLs as exported.
    fn urls(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The paths of the URLs, sorted.
    fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .urls()
            .iter()
            .filter_map(|url| Url::parse(url).ok())
            .map(|url| url.path().to_owned())
            .collect();
        paths.sort();
        paths
    }
}

#[async_trait]
impl ItemPipeline for Pages {
    fn name(&self) -> &str {
        "pages"
    }
    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        if let Some(url) = item.get("url").and_then(|value| value.as_str()) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(url.to_owned());
        }
        Ok(PipelineFlow::Continue(item))
    }
}

/// A generated user name and password for a start URL, and the
/// `Authorization` value basic authentication sends for them.
fn url_sign_in() -> (String, String, String) {
    let user = generated("reader");
    let password = generated("pw");
    let signed = format!("Basic {}", BASE64.encode(format!("{user}:{password}")));
    (user, password, signed)
}

/// An HTML page.
fn html(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
}

/// Serves `answer` at `at` on `server` to a request signed in with `signed`.
async fn signed_page(server: &MockSite, at: &str, signed: &str, answer: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(at))
        .and(wiremock::matchers::header("authorization", signed))
        .respond_with(answer)
        .mount(server)
        .await;
}

/// Answers 401 to every request on `server` that no other mock answers, as a
/// site behind basic authentication answers a request without the sign-in.
async fn refuse_the_rest(server: &MockSite) {
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(10)
        .mount(server)
        .await;
}

/// The paths of the requests `server` received without `signed` as their
/// `Authorization` header, in the order they arrived.
async fn not_signed_in(server: &MockSite, signed: &str) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| {
            request
                .headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                != Some(signed)
        })
        .map(|request| request.url.path().to_owned())
        .collect()
}

/// Settings for a crawl of a local site: fast heartbeats, short timeouts.
fn local() -> Settings {
    Settings {
        log_stats_interval_secs: 1,
        download_timeout_secs: 5,
        ..Settings::default()
    }
}

/// Runs `crawler`, failing the test if it has not returned within a minute.
async fn run_bounded(crawler: Crawler) -> Result<CrawlReport> {
    tokio::time::timeout(Duration::from_mins(1), crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))?
}

/// Mounts, on `server`, the site the next test crawls, served only to a
/// request carrying `signed`, with a 401 for anything else: `/robots.txt`
/// allowing everything; `/` linking to `/a`, `/old`, `/refresh`, `/away` and
/// `/other` on `elsewhere`; `/a` unavailable once; `/old` redirecting to
/// `/new`; `/refresh` refreshing to `/refreshed`; and `/away` redirecting to
/// `/landed` on `elsewhere`.
async fn mount_signed_in_site(server: &MockSite, signed: &str, elsewhere: &str) {
    signed_page(
        server,
        "/robots.txt",
        signed,
        ResponseTemplate::new(200).set_body_string("User-agent: *\nAllow: /\n"),
    )
    .await;
    signed_page(
        server,
        "/",
        signed,
        html(&format!(
            r#"<a href="/a">a</a><a href="/old">old</a><a href="/refresh">refresh</a><a href="/away">away</a><a href="{elsewhere}/other">other</a>"#
        )),
    )
    .await;
    // Unavailable once, so the page is retried, and the retry has to be
    // signed in too. Mounted first, so it answers first.
    Mock::given(method("GET"))
        .and(path("/a"))
        .and(wiremock::matchers::header("authorization", signed))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(server)
        .await;
    for at in ["/a", "/new", "/refreshed"] {
        signed_page(server, at, signed, html("<title>page</title>")).await;
    }
    signed_page(
        server,
        "/old",
        signed,
        ResponseTemplate::new(302).insert_header("location", "/new"),
    )
    .await;
    signed_page(
        server,
        "/refresh",
        signed,
        html(r#"<meta http-equiv="refresh" content="0; url=/refreshed"><title>refresh</title>"#),
    )
    .await;
    signed_page(
        server,
        "/away",
        signed,
        ResponseTemplate::new(302)
            .insert_header("location", format!("{elsewhere}/landed").as_str()),
    )
    .await;
    refuse_the_rest(server).await;
}

/// Proves a start URL's credentials sign the crawl in to their origin for the
/// whole crawl, and to no other: a link, a retry, a redirect, a meta refresh
/// and `robots.txt` are all fetched signed in, and a link and a redirect to
/// another port of the same host are not.
///
/// The HTTP client used to send them with the start request alone, and
/// resolved every link, redirect and meta refresh against the URL it
/// reported, which has none. Those requests went out signed out, the site
/// refused them, the HTTP error middleware dropped the refusals, and the crawl
/// reported `finished` over the start page alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_url_signs_in_every_request_to_its_origin_and_no_other() -> Result<()> {
    let (user, password, signed) = url_sign_in();
    let other = MockSite::start().await;
    for at in ["/other", "/landed"] {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(html("<title>elsewhere</title>"))
            .mount(&other)
            .await;
    }
    let server = MockSite::start().await;
    mount_signed_in_site(&server, &signed, &other.uri()).await;

    let pages = Pages::default();
    let start = format!("http://{user}:{password}@{}/", server.address());
    let crawler = Crawler::builder(LinkSpider::new(&[start])?)
        .settings(local())
        .pipeline(pages.clone())
        .build()?;
    let report = run_bounded(crawler).await?;

    assert_eq!(report.reason, CloseReason::Finished);
    assert_eq!(
        pages.paths(),
        ["/", "/a", "/landed", "/new", "/other", "/refreshed"],
        "every page must be fetched, the ones the site serves only signed in among them"
    );
    assert_eq!(
        not_signed_in(&server, &signed).await,
        Vec::<String>::new(),
        "every request to the start URL's origin must carry its sign-in"
    );
    let received = server.received_requests().await.unwrap_or_default();
    let asked = |at: &str| {
        received
            .iter()
            .filter(|request| request.url.path() == at)
            .count()
    };
    assert_eq!(asked("/a"), 2, "/a must have been retried once");
    for at in ["/robots.txt", "/old", "/refresh", "/away"] {
        assert!(
            asked(at) > 0,
            "{at} was never requested, so this test proves less than it says"
        );
    }
    let leaked: Vec<String> = other
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.headers.contains_key("authorization"))
        .map(|request| request.url.path().to_owned())
        .collect();
    assert!(
        leaked.is_empty(),
        "a link and a redirect to another port are another origin, and must not carry the \
         sign-in: {leaked:?}"
    );
    for url in pages.urls() {
        assert!(
            !url.contains(&password) && !url.contains(&user),
            "an item's url holds the start URL's credentials"
        );
    }
    Ok(())
}

/// Proves a default header bound to the start URL's origin is sent to every
/// request for that origin, and to no other: not after a redirect to another
/// origin, and not on a link there.
///
/// A default header went to every host, so a credential among them, such as
/// an API key, went to every site the crawl reached; and a redirect to
/// another origin, which `Request::reset_for_hop` strips credentials for, came
/// back through the middleware, which put it straight back on the hop.
#[tokio::test(flavor = "multi_thread")]
async fn a_default_credential_header_goes_to_its_origin_and_to_no_other() -> Result<()> {
    let api_key = generated("api-key");
    let other = MockSite::start().await;
    Mock::given(method("GET"))
        .respond_with(html("<title>elsewhere</title>"))
        .mount(&other)
        .await;
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(&format!(
            r#"<a href="/page">page</a><a href="/away">away</a><a href="{}/linked">linked</a>"#,
            other.uri()
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/away"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/landed", other.uri()).as_str()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(html("<title>page</title>"))
        .with_priority(10)
        .mount(&server)
        .await;

    let mut key = http::HeaderValue::from_str(&api_key)?;
    key.set_sensitive(true);
    let mut bound = HeaderMap::new();
    bound.insert(API_KEY_HEADER, key);
    let start = format!("{}/", server.uri());
    let pages = Pages::default();
    let crawler = Crawler::builder(LinkSpider::new(&[start.as_str()])?)
        .settings(local())
        .pipeline(pages.clone())
        .downloader_middleware(
            DefaultHeadersMiddleware::new(HeaderMap::new())?.with_origin_headers(&start, bound)?,
        )
        .build()?;
    let report = run_bounded(crawler).await?;
    assert_eq!(report.reason, CloseReason::Finished);

    let carrying = |requests: &[wiremock::Request]| -> (Vec<String>, Vec<String>) {
        let (with, without) = requests
            .iter()
            .map(|request| {
                let sent = request
                    .headers
                    .get(API_KEY_HEADER)
                    .is_some_and(|value| value.as_bytes() == api_key.as_bytes());
                (request.url.path().to_owned(), sent)
            })
            .partition::<Vec<_>, _>(|(_, sent)| *sent);
        let paths = |requests: Vec<(String, bool)>| -> Vec<String> {
            requests.into_iter().map(|(at, _)| at).collect()
        };
        (paths(with), paths(without))
    };
    let (_, unkeyed) = carrying(&server.received_requests().await.unwrap_or_default());
    assert_eq!(
        unkeyed,
        Vec::<String>::new(),
        "every request to the origin the header is bound to must carry it"
    );
    let (leaked, reached) = carrying(&other.received_requests().await.unwrap_or_default());
    assert!(
        leaked.is_empty(),
        "a redirect and a link to another origin must not carry the bound header: {leaked:?}"
    );
    for at in ["/landed", "/linked"] {
        assert!(
            reached.iter().any(|path| path == at),
            "{at} on the other origin was never requested, so this test proves less than it \
             says: {reached:?}"
        );
    }
    Ok(())
}

/// Mounts the site the next test crawls. On `server`, served only to a
/// request carrying `signed`, with a 401 for anything else: `/` linking to
/// `/landing` on `second` with the `planted` credentials (`user:password`) in
/// the link, and to `/same` on `server` with the `other` credentials; and
/// `/same`. On `second`, `/landing`, served to any request.
async fn mount_planted_links(
    server: &MockSite,
    second: &MockSite,
    signed: &str,
    planted: &str,
    other: &str,
) {
    Mock::given(method("GET"))
        .and(path("/landing"))
        .respond_with(html("<title>landing</title>"))
        .mount(second)
        .await;
    signed_page(
        server,
        "/",
        signed,
        html(&format!(
            r#"<a href="http://{planted}@{}/landing">away</a><a href="http://{other}@{}/same">same</a>"#,
            second.address(),
            server.address()
        )),
    )
    .await;
    signed_page(server, "/same", signed, html("<title>same</title>")).await;
    refuse_the_rest(server).await;
}

/// Proves only a start URL signs the crawl in. The start page links to a
/// second origin with a user name and password of its own in the link, and to
/// its own origin with other credentials. The second origin is sent no
/// `Authorization` header at all, the same-origin page is sent the start
/// URL's sign-in, both links count as ignored, the table holds the start
/// URL's origin alone, and nothing logged or exported holds any of the three
/// sets of credentials.
///
/// Every request URL used to sign in, a link found on a page included, so a
/// hostile page chose the credentials the crawl sent to any origin no start
/// URL had signed in to, and grew the table by one origin per link for the
/// life of the crawl.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_start_url_signs_in_and_a_links_credentials_are_ignored() -> Result<()> {
    // Everything logged in this test's runtime, the engine's tasks included.
    let capture = logs::capture();
    let (user, password, signed) = url_sign_in();
    let planted_user = generated("planted");
    let planted_password = generated("planted-pw");
    let other_user = generated("other");
    let other_password = generated("other-pw");
    let second = MockSite::start().await;
    let server = MockSite::start().await;
    let site = server.address();
    let planted = format!("{planted_user}:{planted_password}");
    let other = format!("{other_user}:{other_password}");
    mount_planted_links(&server, &second, &signed, &planted, &other).await;

    let dir = tempfile::tempdir()?;
    let items = dir.path().join("items.jsonl");
    let pages = Pages::default();
    let crawler = Crawler::builder(LinkSpider::new(&[format!(
        "http://{user}:{password}@{site}/"
    )])?)
    .settings(Settings {
        robotstxt_obey: false,
        feeds: vec![format!("file://{}", items.display())],
        ..local()
    })
    .pipeline(pages.clone())
    .build()?;
    let stats = crawler.stats();
    let sign_ins = Arc::clone(&crawler.context().sign_ins);
    let report = run_bounded(crawler).await?;

    assert_eq!(report.reason, CloseReason::Finished);
    assert_eq!(
        pages.paths(),
        ["/", "/landing", "/same"],
        "both links must have been followed, or this test proves nothing"
    );
    assert_eq!(
        not_signed_in(&server, &signed).await,
        Vec::<String>::new(),
        "every request to the start URL's origin, the link with other credentials included, \
         must be sent the start URL's sign-in"
    );
    let leaked = second
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.headers.contains_key("authorization"))
        .count();
    assert_eq!(
        leaked, 0,
        "no start URL signs the second origin in, so the credentials in a link to it must not \
         be sent"
    );
    assert_eq!(
        stats.get_int("signin/url_credentials_ignored"),
        2,
        "both links' credentials must be counted as ignored"
    );
    assert_eq!(
        sign_ins.len(),
        1,
        "the start URL's origin must be the only one signed in"
    );

    let exported = std::fs::read_to_string(&items)?;
    // What the scans below stand on. Neither the log nor the items are
    // printed: they may be the leak.
    let ignored = |origin: String| {
        move |event: &logs::Logged| {
            event.message().starts_with(
                "a request URL that is not a start URL carried a user name or password",
            ) && event.field("origin") == Some(origin.as_str())
        }
    };
    let seen = capture
        .expect(
            "the warning naming the second origin, whose link's credentials were ignored",
            ignored(format!("http://{}", second.address())),
        )
        .expect(
            "the warning naming the start URL's origin, whose link's other credentials were \
             ignored",
            ignored(format!("http://{site}")),
        );
    assert!(
        exported.contains("/same\""),
        "the items must have been exported, or scanning them proves nothing"
    );
    let token = signed.trim_start_matches("Basic ");
    for (what, secret) in [
        ("the start URL's user name", user.as_str()),
        ("the start URL's password", password.as_str()),
        ("the start URL's sign-in token", token),
        ("the second origin link's user name", &planted_user),
        ("the second origin link's password", &planted_password),
        ("the same-origin link's user name", &other_user),
        ("the same-origin link's password", &other_password),
    ] {
        seen.never_contains(what, secret);
        assert!(!exported.contains(secret), "the exported items hold {what}");
    }
    Ok(())
}

/// Proves an origin that refuses the sign-in is asked once for each page and
/// not again: a 401 is not retried, the HTTP error middleware drops it, and
/// the crawl ends.
#[tokio::test(flavor = "multi_thread")]
async fn an_origin_refusing_the_sign_in_is_asked_once() -> Result<()> {
    let (user, password, signed) = url_sign_in();
    let server = MockSite::start().await;
    refuse_the_rest(&server).await;

    let start = format!("http://{user}:{password}@{}/", server.address());
    let crawler = Crawler::builder(LinkSpider::new(&[start])?)
        .settings(local())
        .build()?;
    let stats = crawler.stats();
    let report = run_bounded(crawler).await?;

    assert_eq!(report.reason, CloseReason::Finished);
    let mut asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    asked.sort();
    assert_eq!(
        asked,
        ["/", "/robots.txt"],
        "robots.txt and the start page must each be asked once: a refused sign-in is not retried"
    );
    assert_eq!(
        not_signed_in(&server, &signed).await,
        Vec::<String>::new(),
        "both must have been sent signed in, so the 401 is the answer to the sign-in"
    );
    assert_eq!(stats.get_int("retry/count"), 0);
    assert_eq!(stats.get_int("httperror/response_ignored_count"), 1);
    Ok(())
}

/// Proves a request read back from a queue, which holds no credentials, is
/// signed in once the start URL carrying them is given again, even when it is
/// handed out before that start URL is fetched.
///
/// This is what resuming relies on. `gns crawl start --db` gives its start URLs
/// again on every run, and the engine takes the credentials from a start
/// request before the scheduler sees it, so the sign-in is in place before
/// the first queued request goes out.
///
/// The rows an earlier release wrote with credentials in their URLs are sent
/// with the start URL's sign-in too: the start URL's own credentials silently,
/// and other credentials ignored and counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_queued_request_is_signed_in_once_its_start_url_is_given_again() -> Result<()> {
    let (user, password, signed) = url_sign_in();
    let server = MockSite::start().await;
    for at in ["/", "/queued", "/older", "/stranger"] {
        signed_page(&server, at, &signed, html("<title>page</title>")).await;
    }
    refuse_the_rest(&server).await;

    // What an interrupted run left: a row for `/queued`, written without the
    // credentials the request had, ahead of the start request in the queue.
    let site = server.address();
    let written = serde_json::to_string(&Request::get(&format!(
        "http://{user}:{password}@{site}/queued"
    ))?)?;
    assert!(
        !written.contains(&password),
        "the queue must not hold the password"
    );
    let queue = MemoryScheduler::new();
    queue.enqueue(serde_json::from_str(&written)?).await?;
    // And two rows as an earlier release wrote them, credentials in the URL:
    // the start URL's own, and someone else's.
    let stranger = generated("stranger-pw");
    for (pair, at) in [
        (format!("{user}:{password}"), "older"),
        (format!("stranger:{stranger}"), "stranger"),
    ] {
        let earlier =
            format!(r#"{{"url":"http://{pair}@{site}/{at}","method":"GET","headers":{{}}}}"#);
        queue.enqueue(serde_json::from_str(&earlier)?).await?;
    }

    let pages = Pages::default();
    let crawler = Crawler::builder(LinkSpider::new(&[format!(
        "http://{user}:{password}@{site}/"
    )])?)
    .settings(Settings {
        concurrent_requests: 1,
        robotstxt_obey: false,
        ..local()
    })
    .scheduler(Arc::new(queue))
    .pipeline(pages.clone())
    .build()?;
    let stats = crawler.stats();
    run_bounded(crawler).await?;

    let received = server.received_requests().await.unwrap_or_default();
    assert_eq!(
        received.first().map(|request| request.url.path()),
        Some("/queued"),
        "the queued request must go out before the start URL, or this test proves nothing"
    );
    assert_eq!(
        not_signed_in(&server, &signed).await,
        Vec::<String>::new(),
        "every queued request must be signed in from the start URL given again"
    );
    assert_eq!(pages.paths(), ["/", "/older", "/queued", "/stranger"]);
    assert_eq!(
        stats.get_int("signin/url_credentials_ignored"),
        1,
        "only the row with someone else's credentials had any ignored"
    );
    Ok(())
}

/// Proves a row a release from before the sign-in queued, whose URL still
/// holds the credentials, loses them when it is handed out and is not signed
/// in with them: a queued row is not a start request. It is sent without an
/// `Authorization` header, the site refuses it, nothing it links to is
/// fetched, and its credentials are counted as ignored.
///
/// The spider's own start page is on another server that asks for no
/// sign-in, so no start URL signs the row's origin in. The row used to sign
/// in to its origin, and this test held that; it was turned round when only
/// start URLs came to sign in.
#[tokio::test(flavor = "multi_thread")]
async fn a_row_queued_with_credentials_in_its_url_is_not_signed_in_with_them() -> Result<()> {
    let (user, password, signed) = url_sign_in();
    let open = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html("<title>start</title>"))
        .mount(&open)
        .await;
    let server = MockSite::start().await;
    signed_page(
        &server,
        "/row",
        &signed,
        html(r#"<a href="/next">next</a>"#),
    )
    .await;
    signed_page(&server, "/next", &signed, html("<title>next</title>")).await;
    refuse_the_rest(&server).await;

    // The row as an earlier release wrote it, credentials and all.
    let earlier = format!(
        r#"{{"url":"http://{user}:{password}@{}/row","method":"GET","headers":{{}}}}"#,
        server.address()
    );
    let queue = MemoryScheduler::new();
    queue.enqueue(serde_json::from_str(&earlier)?).await?;

    let pages = Pages::default();
    let crawler = Crawler::builder(LinkSpider::new(&[open.uri()])?)
        .settings(Settings {
            robotstxt_obey: false,
            ..local()
        })
        .scheduler(Arc::new(queue))
        .pipeline(pages.clone())
        .build()?;
    let stats = crawler.stats();
    let sign_ins = Arc::clone(&crawler.context().sign_ins);
    run_bounded(crawler).await?;

    let received = server.received_requests().await.unwrap_or_default();
    assert_eq!(
        received
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>(),
        ["/row"],
        "the row must have been fetched, and nothing only a signed-in row links to"
    );
    assert!(
        received
            .iter()
            .all(|request| !request.headers.contains_key("authorization")),
        "the credentials in a queued row's URL must not be sent"
    );
    assert!(
        sign_ins.is_empty(),
        "the credentials in a queued row's URL must sign nothing in"
    );
    assert_eq!(stats.get_int("signin/url_credentials_ignored"), 1);
    assert_eq!(pages.paths(), ["/"]);
    for url in pages.urls() {
        assert!(
            !url.contains(&password) && !url.contains(&user),
            "an item's url holds the row's credentials"
        );
    }
    Ok(())
}





