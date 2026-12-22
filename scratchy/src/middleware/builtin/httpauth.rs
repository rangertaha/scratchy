//! HTTP basic authentication for one domain.
//!
//! # What lives here
//!
//! `HttpAuthMiddleware`, a downloader middleware that is available but not
//! installed by default; a program adds it with
//! `CrawlerBuilder::downloader_middleware`. It implements `process_request`
//! only.
//!
//! # What it changes
//!
//! Requests to the hosts the configured domain names (`example.com` exactly,
//! `*.example.com` for its subdomains) over `https` get
//! an `Authorization: Basic <base64 user:password>` header. Requests to any
//! other host are left alone, which is the whole point of binding the
//! credentials to a domain: a crawl that follows a link off-site must not
//! hand the password to a stranger. A request that already carries an
//! `Authorization` header keeps it.
//!
//! # Why the scheme is checked
//!
//! Basic authentication is base64, not encryption, so sending it over
//! `http` puts the password on the wire in a form anybody on the path can
//! read. Two ordinary things make that happen without anyone choosing it: a
//! site that redirects `https://example.com/x` to `http://example.com/x`,
//! and a link to a plain-`http` page on the same domain.
//!
//! `Request::reset_for_hop` already strips `Authorization` when a redirect
//! changes the origin, but the rescheduled hop comes back through this
//! middleware, which would put it straight back on. Matching the host alone
//! is therefore not enough; the scheme has to be checked here, at the point
//! the header is added.
//!
//! A crawl of an internal site that genuinely has no TLS can opt in with
//! [`HttpAuthMiddleware::allow_insecure`]. Withholding is the default
//! because the cost of being wrong is asymmetric: the opt-in costs one
//! method call, while the default leaks a password.
//!
//! # Next to credentials written in a URL
//!
//! A user name and password in a request URL sign the crawl in to that URL's
//! exact origin, through `SignInMiddleware` (`signin.rs`), which every crawl
//! runs before the middlewares a program adds. That middleware puts its
//! header on first, and this one leaves a request with an `Authorization`
//! header alone, so on that origin the URL's credentials are sent, and on
//! every other host of this domain these are. The URL names one origin and
//! was written for it; this middleware covers a whole domain.
//!
//! # Settings and stats
//!
//! * No settings; the credentials and domain are constructor arguments so
//!   they never end up in a settings file by accident.
//! * No stats.

use async_trait::async_trait;
// The `Engine` trait provides `.encode()`; `as _` imports it for its methods
// only. `STANDARD` is the padded base64 alphabet RFC 7617 requires.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use http::{HeaderValue, header};
use tracing::warn;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::{RedactedUrl, Request};
use crate::spider::Spider;

/// Adds HTTP basic authentication to requests for the hosts one configured
/// domain names (`example.com` exactly, `*.example.com` its subdomains; see
/// `crate::host`). Requests to other hosts are never given the credentials.
pub struct HttpAuthMiddleware {
    /// The domain the credentials belong to, as configured: `matches_domain`
    /// reads it as a host (case, dots, Unicode) on every comparison.
    domain: String,
    /// The ready-made `Authorization` header value. Built once in `new` so
    /// the base64 work is not repeated for every request.
    header: HeaderValue,
    /// Whether the credentials may be sent over a scheme other than `https`.
    /// `false` unless the caller asked for it; see the module documentation.
    allow_insecure: bool,
    /// Hosts already warned about, so an intranet crawl over plain `http`
    /// says so once rather than once per page. A `std::sync::Mutex` is
    /// enough: it is held for a set lookup and never across an `await`.
    warned: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl HttpAuthMiddleware {
    /// Creates the middleware for `user`/`password` on `domain`.
    ///
    /// Returns `Result` (so no `#[must_use]`, `Result` already is) because
    /// the header value is checked to be valid header bytes, and `domain` to
    /// name a host: an empty one, left by an unset setting, is refused rather
    /// than held as a domain whose meaning depends on the comparison.
    pub fn new(user: &str, password: &str, domain: &str) -> Result<Self> {
        if let Err(refusal) = crate::host::check_domain(domain) {
            return Err(crate::error::Error::Config(format!(
                "httpauth: the domain {}",
                crate::shown::shown(&refusal)
            )));
        }
        // Basic auth is literally `base64("user:password")`.
        let encoded = BASE64.encode(format!("{user}:{password}"));
        let mut header = HeaderValue::try_from(format!("Basic {encoded}"))?;
        // A sensitive header value is hidden from `Debug` output and, in
        // HTTP/2, excluded from the header compression table, so the
        // password does not show up in logs or leak through compression.
        header.set_sensitive(true);
        Ok(Self {
            domain: domain.to_owned(),
            header,
            allow_insecure: false,
            warned: std::sync::Mutex::new(std::collections::HashSet::new()),
        })
    }

    /// Allows the credentials to be sent over a scheme other than `https`.
    ///
    /// Only for a host that genuinely has no TLS, such as an internal
    /// service or a test server on localhost. Basic authentication is
    /// base64, not encryption, so this puts the password on the wire in a
    /// readable form.
    ///
    /// ```no_run
    /// # use scratchy::middleware::HttpAuthMiddleware;
    /// # fn main() -> scratchy::Result<()> {
    /// let middleware =
    ///     HttpAuthMiddleware::new("user", "password", "intranet.test")?.allow_insecure();
    /// # let _ = middleware;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn allow_insecure(mut self) -> Self {
        self.allow_insecure = true;
        self
    }

    /// Whether `host` is one the configured domain names.
    ///
    /// Same rule the offsite middleware applies, from `host.rs`:
    /// `example.com` names only itself, `*.example.com` its subdomains, and
    /// `notexample.com` never matches either.
    fn applies_to(&self, host: &str) -> bool {
        // Shared with the offsite and redirect middlewares; see
        // `crate::host` for why the rule is not written out here.
        crate::host::matches_domain(host, &self.domain)
    }
}

// `#[async_trait]` is explained in `cookies.rs`.
#[async_trait]
impl DownloaderMiddleware for HttpAuthMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "httpauth"
    }

    /// Adds the `Authorization` header to matching requests without one.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        // Three conditions must hold: nothing set by hand, the host is ours,
        // and the connection protects what is sent. `domain()` is `None` for
        // host-less URLs, treated as "no".
        if request.headers.contains_key(header::AUTHORIZATION)
            || !request.domain().is_some_and(|host| self.applies_to(host))
        {
            return Ok(RequestFlow::Continue(request));
        }
        if !self.allow_insecure && request.url.scheme() != "https" {
            // Warn rather than fail: the crawl can carry on and will simply
            // be told it is unauthorised, which is a far better outcome than
            // a password in cleartext. The URL is safe to log; the header is
            // marked sensitive and never printed.
            // Once per host: a whole crawl of a plain-`http` intranet would
            // otherwise put one warning line in the log for every page.
            let host = request.domain().unwrap_or_default().to_owned();
            let first = self
                .warned
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(host);
            if first {
                warn!(
                    url = %RedactedUrl(&request.url),
                    "withholding basic credentials from a non-https URL; call allow_insecure() if this host really has no TLS"
                );
            }
            return Ok(RequestFlow::Continue(request));
        }
        // `HeaderValue` is cheap to clone (reference-counted bytes), and the
        // middleware keeps its own copy for the next request. Recorded as this
        // attempt's, so a hop or a queue drops it and the next attempt gets the
        // credentials of the crawl that sends it.
        request.fill_header(header::AUTHORIZATION, self.header.clone());
        Ok(RequestFlow::Continue(request))
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::run;

    /// Proves the domain rule over a table of hosts (exact, a subdomain
    /// only a pattern names, and the two look-alikes that must not match),
    /// then checks the exact header bytes against the RFC 7617 example
    /// encoding of `user:s3cret`.
    #[tokio::test]
    async fn auth_applies_to_the_hosts_its_domain_names_only() -> Result<()> {
        let middleware = HttpAuthMiddleware::new("user", "s3cret", "example.com")?;
        let subdomains = HttpAuthMiddleware::new("user", "s3cret", "*.example.com")?;
        // A table-driven loop: each tuple is one case, and the `"{url}"`
        // message names the failing case if an assertion trips.
        for (url, exact, pattern) in [
            ("https://example.com/", true, false),
            ("https://api.example.com/", false, true),
            ("https://notexample.com/", false, false),
            ("https://example.com.evil/", false, false),
        ] {
            let request = run(&subdomains, Request::get(url)?).await?;
            assert_eq!(
                request.headers.contains_key(header::AUTHORIZATION),
                pattern,
                "*.example.com: {url}"
            );
            let expected = exact;
            let request = run(&middleware, Request::get(url)?).await?;
            assert_eq!(
                request.headers.contains_key(header::AUTHORIZATION),
                expected,
                "{url}"
            );
        }
        let request = run(&middleware, Request::get("https://example.com/")?).await?;
        // `map(HeaderValue::as_bytes)` compares raw bytes, sidestepping the
        // sensitive flag that would hide the value from `Debug`. `&b".."[..]`
        // turns the fixed-size byte array into a slice for `assert_eq!`.
        assert_eq!(
            request
                .headers
                .get(header::AUTHORIZATION)
                .map(HeaderValue::as_bytes),
            Some(&b"Basic dXNlcjpzM2NyZXQ="[..])
        );
        Ok(())
    }

    /// Proves an empty domain, what an unset setting leaves, is refused, and
    /// that a host spelled with a trailing dot is still the configured one
    /// and nothing else.
    ///
    /// Held as typed, `""` matched every host written with a trailing dot,
    /// so a page linking to `https://attacker.test./` was sent the password.
    #[tokio::test]
    async fn an_empty_domain_is_refused_and_a_trailing_dot_changes_nothing() -> Result<()> {
        for domain in ["", ".", " ", "example.com:443", "*.com", "ex*.com"] {
            assert!(
                HttpAuthMiddleware::new("user", "s3cret", domain).is_err(),
                "{domain:?} names no host"
            );
        }
        let middleware = HttpAuthMiddleware::new("user", "s3cret", ".Example.com.")?;
        for (url, expected) in [
            ("https://example.com./", true),
            ("https://api.example.com/", false),
            ("https://attacker.test./", false),
        ] {
            let request = run(&middleware, Request::get(url)?).await?;
            assert_eq!(
                request.headers.contains_key(header::AUTHORIZATION),
                expected,
                "{url}"
            );
        }
        Ok(())
    }

    /// Proves the credentials are withheld from a non-https URL, and sent
    /// again once the caller opts in.
    ///
    /// The scheme has to be checked here rather than only in
    /// `Request::reset_for_hop`, because a redirect that downgrades the
    /// origin comes back through this middleware, which would otherwise put
    /// the header the reset just removed straight back on.
    #[tokio::test]
    async fn credentials_are_withheld_from_a_non_https_url() -> Result<()> {
        let middleware = HttpAuthMiddleware::new("user", "s3cret", "example.com")?;
        for url in [
            "http://example.com/",
            "http://api.example.com/",
            "ftp://example.com/",
        ] {
            let request = run(&middleware, Request::get(url)?).await?;
            assert!(
                !request.headers.contains_key(header::AUTHORIZATION),
                "a password must not go out in the clear: {url}"
            );
        }

        // The opt-in exists for an internal host that genuinely has no TLS.
        let permitted = HttpAuthMiddleware::new("user", "s3cret", "example.com")?.allow_insecure();
        let request = run(&permitted, Request::get("http://example.com/")?).await?;
        assert!(
            request.headers.contains_key(header::AUTHORIZATION),
            "allow_insecure must restore the old behaviour"
        );
        Ok(())
    }

    /// Proves the downgrade path end to end: a request that has been through
    /// `reset_for_hop` for an https-to-http redirect does not get the header
    /// back when it re-enters the chain.
    #[tokio::test]
    async fn a_downgrading_redirect_does_not_get_the_header_back() -> Result<()> {
        let middleware = HttpAuthMiddleware::new("user", "s3cret", "example.com")?;
        let secure = run(&middleware, Request::get("https://example.com/")?).await?;
        assert!(
            secure.headers.contains_key(header::AUTHORIZATION),
            "the https request must be authenticated, or this test proves nothing"
        );

        // What the redirect middleware does to build the next hop.
        let mut hop = secure;
        let target = url::Url::parse("http://example.com/x")?;
        hop.reset_for_hop(&target);
        hop.url = target;
        assert!(
            !hop.headers.contains_key(header::AUTHORIZATION),
            "reset_for_hop drops it on an origin change"
        );

        let again = run(&middleware, hop).await?;
        assert!(
            !again.headers.contains_key(header::AUTHORIZATION),
            "and the middleware must not put it back on the downgraded hop"
        );
        Ok(())
    }
}
