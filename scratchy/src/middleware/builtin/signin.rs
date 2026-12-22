//! Signing in to an origin with the user name and password written in a
//! request URL, the way a browser does.
//!
//! # What lives here
//!
//! [`SignIns`], the crawl's table of the origins it signs in to, and
//! [`SignInMiddleware`], the downloader middleware that puts an origin's
//! sign-in on every request to it. `CrawlerBuilder::build` makes one table
//! per crawl, keeps it in `CrawlContext::sign_ins`, and installs the
//! middleware in every crawl, with the defaults or without them, first after
//! `robotstxt` and before every middleware the program adds.
//!
//! # Why the credentials leave the URL
//!
//! A start URL such as `https://reader:password@example.com/` is how a person
//! signs in to a site with HTTP basic authentication, and a browser given one
//! stays signed in to that origin for every page it then visits. The crawl
//! used to leave the credentials in the URL. The HTTP client took them out of
//! the URL it sent and sent them as an `Authorization` header, for that one
//! request, and reported the response's URL without them; every link,
//! redirect and meta refresh was resolved against that URL. So the start page
//! was the only page fetched signed in. Every other page was refused, the
//! refusal was dropped as an HTTP error, and the crawl reported `finished`
//! over an output holding one page. The credentials stayed in `Request::url`
//! all the same, and so in every row a persistent queue wrote for the start
//! URL.
//!
//! # Only a start URL signs in
//!
//! The user name and password in a start request's URL, one of those
//! `Spider::start_requests` gives, are taken out of it and recorded as the
//! sign-in for the URL's origin by [`SignIns::take_from`], in the engine's
//! `seed`, before the request reaches the scheduler and whether or not the
//! duplicate filter then accepts it.
//!
//! In every other request URL they are taken out and ignored: no sign-in is
//! recorded from them and no request is sent with them. That is:
//!
//! * in the engine, every request it offers the scheduler that is not a start
//!   request: a link found on a page, a request a spider builds in a callback
//!   or in `Spider::idle`, a redirect or a meta refresh, a retry or a
//!   hand-back;
//! * in the engine, every request the scheduler hands out, which is how the
//!   rows of a queue written by an earlier release, whose URLs still hold
//!   credentials, lose them;
//! * in this middleware, a request that reaches the chain without passing the
//!   engine: the `robots.txt` fetch following a `Location` that carries
//!   credentials, or a program calling `DownloaderMiddlewareChain::download`.
//!
//! Each such URL whose credentials are not already its origin's sign-in counts
//! in `signin/url_credentials_ignored`, and the first time for an origin a
//! warning names the origin, never the user name or the password. A request to
//! an origin a start URL signed in to is still sent with that sign-in.
//!
//! ## Why only a start URL
//!
//! The start URLs are the operator's. A page is not: when a link's credentials
//! signed in too, a hostile page linking `https://u:p@host1/`, `host2` and on
//! grew the table by one origin per link for the life of the crawl, and chose
//! the credentials the crawl then sent to any origin no start URL had signed
//! in to, since the first sign-in for an origin stays. A spider callback's
//! request, a redirect and a meta refresh are built from a page, and so is
//! what an idle hook returns after pages were parsed. A queued row is a
//! request that was once one of those.
//!
//! The rule is a line of the engine, not a mark on the request. The seed mark,
//! `Request::mark_as_seed`, is not used: it is set only on a start request
//! exempt from the duplicate filter, it is kept by every redirect of a seed on
//! purpose, it is set on the idle hook's requests too, and it is a meta key,
//! which a queue writes and a callback can set. So nothing a page produces can
//! claim a start request's place, and a spider has nothing to remember.
//!
//! ## A request of a spider's own that needs signing in
//!
//! Give the credentials in a start URL for the origin, and every request to it
//! is sent signed in. Otherwise, for credentials only the program knows: set
//! the header on the request and mark it sensitive
//! (`HeaderValue::set_sensitive`), add `HttpAuthMiddleware` for a domain, or
//! record the sign-in with `crawler.context().sign_ins.take_from(&mut url)`,
//! the programmatic way to sign the crawl in to an origin, before
//! `Crawler::run` or from a plug-in while the crawl runs.
//!
//! # How an origin matches
//!
//! By [`Url::origin`](url::Url::origin): the scheme, the host and the port, with a scheme's
//! default port the same as no port. The sign-in goes to that origin and no
//! other: not to a subdomain, not to another port, and not to the same host
//! over the other scheme, so it is never upgraded to `https` nor downgraded to
//! `http`. That is narrower than `HttpAuthMiddleware`, which is configured for
//! a domain and its subdomains.
//!
//! # What was decided, and why
//!
//! * **One sign-in per origin, and the first stays.** A later start URL whose
//!   credentials differ for an origin already signed in loses them, and a
//!   warning says so once for the origin. Nothing a site writes, a link on a
//!   page or a `Location`, signs in at all, so none of it can swap the account
//!   the crawl signed in with.
//! * **A request's own `Authorization` header is kept.** This middleware adds
//!   the sign-in only to a request with no `Authorization` header, so a header
//!   a spider set is sent as it is, and so is the header a request already
//!   carries from its previous download on the same origin (a retry, or a
//!   redirect or meta refresh within the origin). `Request::reset_for_hop`
//!   removes the header when a hop changes the origin.
//! * **The URL's credentials win over `HttpAuthMiddleware` for their origin.**
//!   This middleware runs before any middleware a program adds, and
//!   `HttpAuthMiddleware` leaves a request that has an `Authorization` header
//!   alone. The credentials in a URL name one exact origin and were written
//!   for it; the middleware's cover a whole domain. On every other origin of
//!   that domain the middleware's credentials apply as before.
//! * **Plain `http` is honoured, with one warning.** `HttpAuthMiddleware`
//!   withholds its credentials from `http` unless told otherwise, because a
//!   redirect from `https` to `http` on its domain would otherwise send them
//!   in clear without anyone choosing it. Here nobody's choice is overridden:
//!   the person wrote the credentials into an `http` URL, and a sign-in for an
//!   `https` origin can never reach an `http` one, which is a different
//!   origin. The warning, once when the origin is recorded, says the password
//!   travels in a form anyone on the path can read.
//! * **`robots.txt` is fetched signed in.** Its fetch goes through every
//!   middleware after `robotstxt`, this one first, so an origin that asks for
//!   a sign-in on every path gets it on its `robots.txt`, as a browser's
//!   request would. A redirect of `robots.txt` is followed with a request
//!   built afresh for the target, which gets the target origin's sign-in, if
//!   it has one, and never the one it came from.
//! * **An origin that refuses the sign-in is not asked again.** A 401 is not
//!   in `Settings::retry_http_codes`, so nothing retries it, and the HTTP
//!   error middleware drops it like any error status. This middleware warns
//!   once per origin that answered 401 to its sign-in, so a crawl with a wrong
//!   password says so instead of finishing quietly over missing pages.
//! * **Nothing writes or prints them.** The header is marked sensitive, which
//!   `Request` never serialises and `Debug` prints as `Sensitive`, and the URL
//!   no longer holds them. A persistent queue stores neither, so a resumed
//!   crawl signs in again from its start URLs: `gns crawl start --db` gives them
//!   again on every run. A program resuming from the queue alone gives the
//!   credentials again before it runs, in any start request's URL (one the
//!   duplicate filter rejects still signs in) or with
//!   `crawler.context().sign_ins.take_from(&mut url)`. A row a queue from an
//!   earlier release wrote with them in its URL loses them when it is handed
//!   out and is sent with its origin's sign-in from the start URLs, if any.
//!
//! # Settings and stats
//!
//! No setting. The behaviour is not optional: the credentials leave the URL in
//! every crawl, so the half that sends them is installed in every crawl.
//! [`URL_CREDENTIALS_IGNORED`] counts the URLs whose credentials were ignored;
//! [`IGNORED_ORIGINS_NAMED`] bounds how many origins the warning names.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
// The `Engine` trait provides `.encode()`; `as _` imports it for its methods
// only. `STANDARD` is the padded base64 alphabet RFC 7617 requires.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use http::{HeaderValue, StatusCode, header};
use percent_encoding::percent_decode_str;
use tracing::warn;
use url::{Origin, Url};

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow, ResponseFlow};
use crate::request::Request;
use crate::response::Response;
use crate::spider::Spider;
use crate::stats::Stats;

/// Statistic key counting the request URLs, other than a start request's,
/// whose user name and password were taken out and not used: no sign-in
/// recorded from them and no header sent with them. A URL carrying exactly
/// the sign-in its origin already has is not counted, because what it would
/// send is sent anyway.
pub const URL_CREDENTIALS_IGNORED: &str = "signin/url_credentials_ignored";

/// How many origins the warning about ignored URL credentials names, each
/// once. Past this, one more warning says further origins are not named, and
/// [`URL_CREDENTIALS_IGNORED`] keeps counting.
///
/// The names are remembered so that each is warned about once, and a page is
/// free to link to as many hosts as it likes: without a cap the memory would
/// grow with every host a hostile page named.
pub const IGNORED_ORIGINS_NAMED: usize = 64;

/// One origin's sign-in.
struct SignIn {
    /// The `Authorization: Basic ...` value, marked sensitive.
    header: HeaderValue,
    /// Whether a request carrying other credentials for this origin has
    /// already been warned about.
    conflict_warned: bool,
    /// Whether the origin answering 401 to this sign-in has already been
    /// warned about.
    refusal_warned: bool,
}

/// The origins a crawl signs in to, each with the credentials a start URL, or
/// a program, gave it. See the module documentation for when they are taken
/// and where they are sent.
///
/// Shared by the engine and [`SignInMiddleware`] through an `Arc`, and
/// reachable from a program as `CrawlContext::sign_ins`. `Debug` prints the
/// origins and never the credentials.
pub struct SignIns {
    /// Sign-ins by origin. A `std::sync::Mutex` is enough: it is held for a
    /// map lookup or insert and never across an `await`.
    origins: Mutex<HashMap<Origin, SignIn>>,
    /// The origins warned about for credentials taken out of a URL and not
    /// used. A lock of its own, never held with `origins`.
    ignored: Mutex<Ignored>,
    /// The crawl's statistics, where [`URL_CREDENTIALS_IGNORED`] is counted.
    stats: Arc<Stats>,
}

/// The origins already named by the warning about ignored URL credentials.
#[derive(Default)]
struct Ignored {
    /// At most [`IGNORED_ORIGINS_NAMED`] origins, each warned about once.
    warned: HashSet<Origin>,
    /// Whether the warning that further origins go unnamed has been given.
    unnamed_warned: bool,
}

/// A warning to log once the table's lock is released, so a slow log
/// subscriber never holds up another request's lookup.
enum Notice {
    /// A new sign-in for a plain-`http` origin.
    Plain(String),
    /// Other credentials for an origin already signed in.
    Conflict(String),
}

/// What a URL held, once its user name and password are out of it.
enum Stripped {
    /// Neither a user name nor a password.
    Nothing,
    /// Credentials, now out of the URL, for an origin no request can match.
    Unmatched,
    /// Credentials, now out of the URL, as the `Authorization` value they are
    /// sent as, marked sensitive, for the URL's origin.
    Matched(Origin, HeaderValue),
}

/// Takes the user name and password out of `url`, and says what they were.
fn strip(url: &mut Url) -> Stripped {
    if url.username().is_empty() && url.password().is_none() {
        return Stripped::Nothing;
    }
    // Bytes, not text: a percent-escape need not be UTF-8, and basic
    // authentication sends the bytes the person wrote.
    let mut credentials: Vec<u8> = percent_decode_str(url.username()).collect();
    credentials.push(b':');
    if let Some(password) = url.password() {
        credentials.extend(percent_decode_str(password));
    }
    // Both fail only for a URL that cannot hold a user name at all, which
    // one holding a user name or a password is not.
    if url.set_username("").is_err() || url.set_password(None).is_err() {
        return Stripped::Nothing;
    }
    let origin = url.origin();
    // A URL whose origin is opaque matches no request, not even itself.
    if !origin.is_tuple() {
        return Stripped::Unmatched;
    }
    // Base64 is always a valid header value; were it not, the URL has still
    // lost its credentials and nothing can be sent.
    let Ok(mut signed) = HeaderValue::from_str(&format!("Basic {}", BASE64.encode(&credentials)))
    else {
        return Stripped::Unmatched;
    };
    // Kept out of every queue and every `Debug`, and out of HTTP/2's header
    // compression table.
    signed.set_sensitive(true);
    Stripped::Matched(origin, signed)
}

impl SignIns {
    /// An empty table, counting what it ignores in `stats`, which a crawl
    /// passes as its own statistics.
    #[must_use]
    pub fn new(stats: Arc<Stats>) -> Self {
        Self {
            origins: Mutex::new(HashMap::new()),
            ignored: Mutex::new(Ignored::default()),
            stats,
        }
    }

    /// The table, recovered if a thread panicked while holding the lock:
    /// every write leaves the map whole, so there is nothing to repair.
    fn origins(&self) -> MutexGuard<'_, HashMap<Origin, SignIn>> {
        self.origins.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The origins warned about, recovered as `origins` is.
    fn ignored(&self) -> MutexGuard<'_, Ignored> {
        self.ignored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the user name and password out of `url` and records them as the
    /// sign-in for its origin, unless that origin already has one. Returns
    /// whether `url` held either.
    ///
    /// The engine calls this on the crawl's start requests alone. It is also
    /// the way for a program to sign the crawl in to an origin itself, before
    /// `Crawler::run` or while the crawl runs: a request of its own that
    /// needs the sign-in gets it from this table, whatever produced it. See
    /// the module documentation.
    ///
    /// The user name and password are percent-decoded, as the HTTP client
    /// decoded them when it sent them itself, so `us%40er` signs in as
    /// `us@er`. A user name with no password signs in as `user:`, which is
    /// how a service that authenticates with one token takes it. A URL whose
    /// origin cannot be matched (one with no host, which cannot hold a user
    /// name in the first place) loses them and records nothing.
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use scratchy::middleware::SignIns;
    /// use scratchy::stats::Stats;
    /// use url::Url;
    ///
    /// // A made-up password, different on every run.
    /// let password = std::process::id().to_string();
    /// let sign_ins = SignIns::new(Arc::new(Stats::new()));
    /// let mut url = Url::parse(&format!("https://reader:{password}@example.com/feed"))?;
    /// assert!(sign_ins.take_from(&mut url));
    /// assert_eq!(url.as_str(), "https://example.com/feed");
    /// let next = Url::parse("https://example.com/next")?;
    /// assert!(sign_ins.authorization(&next).is_some());
    /// let elsewhere = Url::parse("https://example.com:8443/next")?;
    /// assert!(sign_ins.authorization(&elsewhere).is_none());
    /// # Ok::<(), url::ParseError>(())
    /// ```
    pub fn take_from(&self, url: &mut Url) -> bool {
        let (origin, signed) = match strip(url) {
            Stripped::Nothing => return false,
            Stripped::Unmatched => return true,
            Stripped::Matched(origin, signed) => (origin, signed),
        };
        let plain = url.scheme() != "https";
        let notice = match self.origins().entry(origin) {
            Entry::Vacant(slot) => {
                let notice = plain.then(|| Notice::Plain(slot.key().ascii_serialization()));
                slot.insert(SignIn {
                    header: signed,
                    conflict_warned: false,
                    refusal_warned: false,
                });
                notice
            }
            Entry::Occupied(mut held) => {
                if held.get().header == signed || held.get().conflict_warned {
                    None
                } else {
                    held.get_mut().conflict_warned = true;
                    Some(Notice::Conflict(held.key().ascii_serialization()))
                }
            }
        };
        match notice {
            Some(Notice::Plain(origin)) => warn!(
                origin,
                "signing in to a plain-http origin with the credentials in its URL: every request to it sends them in a form anyone on the path can read"
            ),
            Some(Notice::Conflict(origin)) => warn!(
                origin,
                "a start URL carried other credentials for an origin the crawl already signs in to; keeping the first and dropping these"
            ),
            None => {}
        }
        true
    }

    /// Takes the user name and password out of `url` and records nothing:
    /// they are not the crawl's sign-in, and no request is sent with them.
    /// Returns whether `url` held either.
    ///
    /// For every request URL that is not a start request's: a link found on a
    /// page, a request a spider builds in a callback or its idle hook, a
    /// redirect or meta refresh target, a `robots.txt` redirect, and a row a
    /// queue from an earlier release still holds them in. A request to an
    /// origin a start URL signed in to still gets that sign-in from
    /// [`SignInMiddleware`].
    ///
    /// Credentials other than the origin's own sign-in are counted in
    /// [`URL_CREDENTIALS_IGNORED`] and warned about once for their origin, for
    /// the first [`IGNORED_ORIGINS_NAMED`] origins. The warning names the
    /// origin, never the user name or the password. The origin's own sign-in
    /// written into a URL again is taken out silently, since it is what the
    /// request is sent with anyway.
    pub(crate) fn ignore_in(&self, url: &mut Url) -> bool {
        let origin = match strip(url) {
            Stripped::Nothing => return false,
            Stripped::Unmatched => None,
            Stripped::Matched(origin, signed) => {
                if self
                    .origins()
                    .get(&origin)
                    .is_some_and(|held| held.header == signed)
                {
                    return true;
                }
                Some(origin)
            }
        };
        self.stats.inc(URL_CREDENTIALS_IGNORED);
        // An opaque origin cannot be named, and matches no request: counted,
        // and not warned about.
        let Some(origin) = origin else {
            return true;
        };
        // `Some(Some(origin))` names an origin, `Some(None)` says the rest go
        // unnamed, `None` warns about nothing.
        let notice = {
            let mut ignored = self.ignored();
            if ignored.warned.contains(&origin) {
                None
            } else if ignored.warned.len() < IGNORED_ORIGINS_NAMED {
                let named = origin.ascii_serialization();
                ignored.warned.insert(origin);
                Some(Some(named))
            } else if ignored.unnamed_warned {
                None
            } else {
                ignored.unnamed_warned = true;
                Some(None)
            }
        };
        match notice {
            Some(Some(origin)) => warn!(
                origin,
                "a request URL that is not a start URL carried a user name or password; they were taken out and not used, since only a start URL signs the crawl in"
            ),
            Some(None) => warn!(
                named = IGNORED_ORIGINS_NAMED,
                "request URLs that are not start URLs carried a user name or password for more origins than are named; they are taken out and not used, and counted in signin/url_credentials_ignored"
            ),
            None => {}
        }
        true
    }

    /// The `Authorization` header value for `url`'s origin, marked sensitive,
    /// or `None` when the crawl does not sign in to it.
    #[must_use]
    pub fn authorization(&self, url: &Url) -> Option<HeaderValue> {
        self.origins()
            .get(&url.origin())
            .map(|signed| signed.header.clone())
    }

    /// How many origins the crawl signs in to.
    #[must_use]
    pub fn len(&self) -> usize {
        self.origins().len()
    }

    /// Whether the crawl signs in to no origin.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.origins().is_empty()
    }

    /// Warns, once for the origin, when `request` was sent with the origin's
    /// sign-in and came back 401.
    fn refused(&self, request: &Request) {
        let Some(sent) = request.headers.get(header::AUTHORIZATION) else {
            return;
        };
        let origin = request.url.origin();
        let first = match self.origins().get_mut(&origin) {
            Some(signed) if signed.header == sent && !signed.refusal_warned => {
                signed.refusal_warned = true;
                true
            }
            _ => false,
        };
        if first {
            warn!(
                origin = %origin.ascii_serialization(),
                "the origin answered 401 to the credentials a start URL gave it; its refused pages are dropped as HTTP errors"
            );
        }
    }
}

/// Prints the origins signed in to, sorted, and never their credentials.
impl std::fmt::Debug for SignIns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut origins: Vec<String> = self
            .origins()
            .keys()
            .map(Origin::ascii_serialization)
            .collect();
        origins.sort();
        f.debug_struct("SignIns")
            .field("origins", &origins)
            .finish()
    }
}

/// Sends an origin's sign-in, from [`SignIns`], on every request to that
/// origin that has no `Authorization` header, and takes the credentials out
/// of the URL of a request that still has them, without using them.
///
/// Installed by `CrawlerBuilder::build` in every crawl; a program never needs
/// to add it. See the module documentation for the rules.
pub struct SignInMiddleware {
    /// The crawl's table, shared with the engine.
    sign_ins: Arc<SignIns>,
}

impl SignInMiddleware {
    /// Creates the middleware over `sign_ins`.
    #[must_use]
    pub fn new(sign_ins: Arc<SignIns>) -> Self {
        Self { sign_ins }
    }
}

// `#[async_trait]` is explained in `cookies.rs`.
#[async_trait]
impl DownloaderMiddleware for SignInMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "signin"
    }

    /// Takes any credentials out of the URL and ignores them, then adds the
    /// origin's sign-in to a request with no `Authorization` header.
    ///
    /// A request that reaches this with credentials in its URL did not come
    /// through the engine's start requests: a `robots.txt` redirect, or a
    /// program calling `DownloaderMiddlewareChain::download`. They sign
    /// nothing in, as a link's do not.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        self.sign_ins.ignore_in(&mut request.url);
        if !request.headers.contains_key(header::AUTHORIZATION)
            && let Some(signed) = self.sign_ins.authorization(&request.url)
        {
            // Recorded as this attempt's, so a hop or a queue drops it and the
            // next attempt is signed in by the crawl that sends it.
            request.fill_header(header::AUTHORIZATION, signed);
        }
        Ok(RequestFlow::Continue(request))
    }

    /// Passes every response on, warning once per origin that refused its
    /// sign-in with a 401.
    async fn process_response(
        &self,
        response: Response,
        _spider: &dyn Spider,
    ) -> Result<ResponseFlow> {
        if response.status == StatusCode::UNAUTHORIZED {
            self.sign_ins.refused(&response.request);
        }
        Ok(ResponseFlow::Continue(response))
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::middleware::builtin::testing::{redirect, run, spider};
    use crate::middleware::{HttpAuthMiddleware, RedirectMiddleware};
    use crate::stats::Stats;

    /// A value no real credential would have, different on every run.
    fn generated(label: &str) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        format!("{label}-generated-{nanos}")
    }

    /// The header value basic authentication sends for `pair`.
    fn basic(pair: &str) -> String {
        format!("Basic {}", BASE64.encode(pair))
    }

    /// The `Authorization` header of `request`, as text.
    fn authorization(request: &Request) -> Option<&str> {
        request
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
    }

    /// An empty table and the statistics it counts in.
    fn table() -> (Arc<Stats>, Arc<SignIns>) {
        let stats = Arc::new(Stats::new());
        let sign_ins = Arc::new(SignIns::new(Arc::clone(&stats)));
        (stats, sign_ins)
    }

    /// A request for `url` as the engine hands a start request on: its URL's
    /// credentials recorded in `sign_ins` and taken out.
    fn started(sign_ins: &SignIns, url: &str) -> Result<Request> {
        let mut request = Request::get(url)?;
        sign_ins.take_from(&mut request.url);
        Ok(request)
    }

    /// Proves a sign-in taken from a start URL reaches every request to that
    /// exact origin, a default port spelled out included, and none to another
    /// host, a subdomain, another port or the other scheme; and that a
    /// plain-`http` origin is signed in to as written, never on `https`.
    #[tokio::test]
    async fn a_sign_in_reaches_its_exact_origin_and_no_other() -> Result<()> {
        let password = generated("pw");
        let (_, sign_ins) = table();
        let middleware = SignInMiddleware::new(Arc::clone(&sign_ins));
        let start = run(
            &middleware,
            started(
                &sign_ins,
                &format!("https://reader:{password}@example.com/"),
            )?,
        )
        .await?;
        assert!(
            start.url.username().is_empty() && start.url.password().is_none(),
            "the request URL must lose its user name and password"
        );
        let expected = basic(&format!("reader:{password}"));
        assert_eq!(
            authorization(&start),
            Some(expected.as_str()),
            "the request whose URL held the credentials must be signed in with them"
        );

        let plain = run(
            &middleware,
            started(
                &sign_ins,
                &format!("http://reader:{password}@intranet.test:8080/"),
            )?,
        )
        .await?;
        assert_eq!(
            authorization(&plain),
            Some(expected.as_str()),
            "a plain-http origin must be signed in to as the URL wrote it"
        );

        for (url, signed) in [
            ("https://example.com/next?page=2", true),
            ("https://EXAMPLE.com:443/next", true),
            ("http://example.com/next", false),
            ("https://example.com:8443/next", false),
            ("https://www.example.com/next", false),
            ("https://example.com.evil.test/next", false),
            ("https://other.test/next", false),
            ("http://intranet.test:8080/next", true),
            ("https://intranet.test:8080/next", false),
            ("http://intranet.test/next", false),
        ] {
            let request = run(&middleware, Request::get(url)?).await?;
            assert_eq!(
                authorization(&request).is_some(),
                signed,
                "{url}: the sign-in must reach exactly the origin its URL named"
            );
        }
        Ok(())
    }

    /// Proves the header is the one the HTTP client built from a URL when it
    /// sent the credentials itself: percent-escapes decoded, a user name
    /// alone sent as `user:`, and marked sensitive.
    #[test]
    fn the_header_is_the_basic_authentication_the_url_spelled() -> Result<()> {
        let (_, sign_ins) = table();
        for (written, pair, origin) in [
            (
                "https://us%40er:p%3Ass@one.test/",
                "us@er:p:ss",
                "https://one.test/x",
            ),
            ("https://TOKEN@two.test/", "TOKEN:", "https://two.test/"),
            (
                "https://:secret@three.test/",
                ":secret",
                "https://three.test/",
            ),
        ] {
            let mut url = Url::parse(written)?;
            assert!(
                sign_ins.take_from(&mut url),
                "{written} holds credentials, so take_from must take them"
            );
            assert!(
                !url.as_str().contains('@'),
                "{written} kept its credentials in the URL: {url}"
            );
            let header = sign_ins
                .authorization(&Url::parse(origin)?)
                .ok_or_else(|| Error::other(format!("{written} recorded no sign-in")))?;
            assert_eq!(
                header.to_str().ok(),
                Some(basic(pair).as_str()),
                "{written}: the header must be basic authentication of the decoded pair"
            );
            assert!(
                header.is_sensitive(),
                "{written}: the header must be marked sensitive, or a queue writes it and Debug \
                 prints it"
            );
        }
        let mut none = Url::parse("https://example.com/")?;
        assert!(
            !sign_ins.take_from(&mut none),
            "a URL without credentials has nothing to take"
        );
        assert_eq!(sign_ins.len(), 3, "one sign-in for each origin");
        Ok(())
    }

    /// Proves the first sign-in recorded for an origin stays, and a later
    /// start URL with other credentials for it loses them without replacing
    /// it.
    #[test]
    fn the_first_sign_in_for_an_origin_stays() -> Result<()> {
        let (_, sign_ins) = table();
        let first = generated("first");
        let later = generated("later");
        let mut url = Url::parse(&format!("https://reader:{first}@example.com/"))?;
        sign_ins.take_from(&mut url);
        let mut other = Url::parse(&format!("https://intruder:{later}@example.com/login"))?;
        assert!(
            sign_ins.take_from(&mut other),
            "a URL with other credentials for a signed-in origin still has them taken"
        );
        assert_eq!(
            other.as_str(),
            "https://example.com/login",
            "and must lose them"
        );
        assert_eq!(
            sign_ins
                .authorization(&url)
                .as_ref()
                .and_then(|value| value.to_str().ok()),
            Some(basic(&format!("reader:{first}")).as_str()),
            "a later URL must not replace the sign-in the crawl started with"
        );
        assert_eq!(sign_ins.len(), 1, "one origin, one sign-in");
        Ok(())
    }

    /// Proves a request that already has an `Authorization` header keeps it,
    /// and that for the origin a URL signed in to its credentials win over
    /// `HttpAuthMiddleware`'s, which still apply to the rest of its domain.
    #[tokio::test]
    async fn a_requests_own_header_is_kept_and_the_url_wins_over_httpauth() -> Result<()> {
        let from_url = generated("from-url");
        let configured = generated("configured");
        let (_, sign_ins) = table();
        let signin = SignInMiddleware::new(Arc::clone(&sign_ins));
        let auth = HttpAuthMiddleware::new("configured", &configured, "example.com")?;
        // The order `CrawlerBuilder::build` installs them in: the sign-in
        // first, then a middleware the program adds.
        let chain: [&dyn DownloaderMiddleware; 2] = [&signin, &auth];
        let through = async |mut request: Request| -> Result<Request> {
            for middleware in chain {
                request = run(middleware, request).await?;
            }
            Ok(request)
        };

        let url_pair = basic(&format!("reader:{from_url}"));
        let configured_pair = basic(&format!("configured:{configured}"));
        let start = through(started(
            &sign_ins,
            &format!("https://reader:{from_url}@example.com/"),
        )?)
        .await?;
        assert_eq!(
            authorization(&start),
            Some(url_pair.as_str()),
            "the request whose URL held the credentials must be signed in with them"
        );
        let next = through(Request::get("https://example.com/next")?).await?;
        assert_eq!(
            authorization(&next),
            Some(url_pair.as_str()),
            "the URL's credentials must win for their own origin"
        );
        // Another origin of the same host: the URL signed in to its own
        // origin only, and the middleware's domain names the host.
        let other = through(Request::get("https://example.com:8443/")?).await?;
        assert_eq!(
            authorization(&other),
            Some(configured_pair.as_str()),
            "the middleware's credentials must still apply to the rest of its domain"
        );
        let own = through(
            Request::get("https://example.com/own")?.with_header("authorization", "Bearer own")?,
        )
        .await?;
        assert_eq!(
            authorization(&own),
            Some("Bearer own"),
            "a header the request already has must be sent as it is"
        );
        Ok(())
    }

    /// Proves a redirect within the origin arrives signed in and one to the
    /// same host over another scheme or port does not, however the hop comes
    /// back through the chain.
    #[tokio::test]
    async fn a_redirect_carries_the_sign_in_within_its_origin_only() -> Result<()> {
        let password = generated("pw");
        let (_, sign_ins) = table();
        let signin = SignInMiddleware::new(Arc::clone(&sign_ins));
        let redirects = RedirectMiddleware::new(5, Arc::new(Stats::new()));
        let signed = run(
            &signin,
            started(
                &sign_ins,
                &format!("https://reader:{password}@example.com/old"),
            )?,
        )
        .await?;
        assert!(
            signed.headers.contains_key(header::AUTHORIZATION),
            "the request whose URL held the credentials must be signed in, or this test proves \
             nothing"
        );
        for (location, carried) in [
            ("/new", true),
            ("https://example.com:443/new", true),
            ("http://example.com/new", false),
            ("https://example.com:8443/new", false),
        ] {
            let mut response = redirect("https://example.com/old", StatusCode::FOUND, location)?;
            response.request = signed.clone();
            let ResponseFlow::Reschedule(hop) =
                redirects.process_response(response, &spider()?).await?
            else {
                return Err(Error::other(format!("{location} was not followed")));
            };
            let hop = run(&signin, hop).await?;
            assert_eq!(
                hop.headers.contains_key(header::AUTHORIZATION),
                carried,
                "a redirect to {location} must carry the sign-in exactly when it stays in the \
                 origin"
            );
        }
        Ok(())
    }

    /// Proves credentials in a URL that is not a start URL leave it and sign
    /// nothing in: a request to an origin no start URL signed in to goes
    /// without a header, one to a signed-in origin goes with the start URL's
    /// sign-in and not the credentials it carried, and only credentials other
    /// than the origin's own sign-in are counted.
    #[tokio::test]
    async fn credentials_in_a_url_that_is_not_a_start_url_are_ignored() -> Result<()> {
        let seed = generated("seed");
        let intruder = generated("intruder");
        let (stats, sign_ins) = table();
        let middleware = SignInMiddleware::new(Arc::clone(&sign_ins));
        drop(started(
            &sign_ins,
            &format!("https://reader:{seed}@example.com/"),
        )?);
        let ignored = || stats.get_int(URL_CREDENTIALS_IGNORED);

        let elsewhere = run(
            &middleware,
            Request::get(&format!("https://intruder:{intruder}@other.test/"))?,
        )
        .await?;
        assert!(
            elsewhere.url.username().is_empty() && elsewhere.url.password().is_none(),
            "the URL must lose its user name and password"
        );
        // `assert!` rather than `assert_eq!` here and below, so a failure
        // never prints the header, which holds a credential.
        assert!(
            authorization(&elsewhere).is_none(),
            "credentials in a URL that is not a start URL must not be sent"
        );
        let later = Url::parse("https://other.test/later")?;
        assert!(
            sign_ins.authorization(&later).is_none(),
            "credentials in a URL that is not a start URL must not sign the origin in"
        );
        assert_eq!(
            sign_ins.len(),
            1,
            "only the start URL's origin is signed in"
        );
        assert_eq!(ignored(), 1, "the ignored credentials must be counted");

        let same = run(
            &middleware,
            Request::get(&format!("https://intruder:{intruder}@example.com/page"))?,
        )
        .await?;
        assert!(
            authorization(&same) == Some(basic(&format!("reader:{seed}")).as_str()),
            "a signed-in origin must be sent the start URL's sign-in, not the URL's credentials"
        );
        assert_eq!(
            ignored(),
            2,
            "other credentials for a signed-in origin are ignored too"
        );

        let again = run(
            &middleware,
            Request::get(&format!("https://reader:{seed}@example.com/again"))?,
        )
        .await?;
        assert!(
            !again.url.as_str().contains('@'),
            "the origin's own sign-in written into a URL must leave it as well"
        );
        assert_eq!(
            ignored(),
            2,
            "the origin's own sign-in is what the request is sent with, so nothing is ignored"
        );
        Ok(())
    }

    /// Proves the warning about ignored credentials remembers at most
    /// `IGNORED_ORIGINS_NAMED` origins, however many a crawl meets, while the
    /// count goes on.
    #[test]
    fn the_origins_named_for_ignored_credentials_are_bounded() -> Result<()> {
        let password = generated("pw");
        let (stats, sign_ins) = table();
        let origins = IGNORED_ORIGINS_NAMED * 3;
        for host in 0..origins {
            let mut url = Url::parse(&format!("https://reader:{password}@host{host}.test/"))?;
            assert!(sign_ins.ignore_in(&mut url), "the URL held credentials");
        }
        let ignored = sign_ins.ignored();
        assert_eq!(
            ignored.warned.len(),
            IGNORED_ORIGINS_NAMED,
            "the origins named must stop at the cap"
        );
        assert!(
            ignored.unnamed_warned,
            "past the cap, the warning that the rest go unnamed must have been given"
        );
        assert_eq!(
            stats.get_int(URL_CREDENTIALS_IGNORED),
            i64::try_from(origins).map_err(|err| Error::other(err.to_string()))?,
            "every ignored URL must be counted, named or not"
        );
        assert!(sign_ins.is_empty(), "none of them signs in");
        Ok(())
    }

    /// Proves `Debug` of the table names the origins and not the credentials.
    #[test]
    fn debug_of_the_table_shows_origins_only() -> Result<()> {
        let password = generated("pw");
        let (_, sign_ins) = table();
        let mut url = Url::parse(&format!("https://reader:{password}@example.com/"))?;
        sign_ins.take_from(&mut url);
        let shown = format!("{sign_ins:?}");
        assert!(
            shown.contains("https://example.com"),
            "Debug of the table must name the origin it signs in to: {shown}"
        );
        let token = BASE64.encode(format!("reader:{password}"));
        for secret in [password.as_str(), "reader", token.as_str()] {
            assert!(
                !shown.contains(secret),
                "Debug of the table printed a credential"
            );
        }
        Ok(())
    }
}
