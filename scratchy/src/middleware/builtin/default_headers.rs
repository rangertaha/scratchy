//! Adds fixed headers to requests that lack them.
//!
//! A request-side middleware, like `user_agent`, but for an arbitrary set of
//! headers (`Accept-Language`, a custom `X-Requested-With`, an API key, and so
//! on). For each configured header it fills in the value only when the
//! request does not already carry that header, so per-request overrides set
//! by the spider always win. What it fills in is recorded as the
//! middleware's (`Request::fill_header`), so a retry, a redirect and a queue
//! drop it and the next attempt gets the headers of the crawl that sends it.
//!
//! # Credentials go to one origin
//!
//! Headers given to [`DefaultHeadersMiddleware::new`] go to every host, so a
//! credential is refused there: a header [`is_credential_header`](crate::request::is_credential_header) calls one,
//! a name in `CREDENTIAL_HEADERS` or a value marked sensitive. Given there,
//! an `Authorization` or a sensitive `X-Api-Key` went to every site the crawl
//! followed a link to, and after a redirect to another origin, which
//! `Request::reset_for_hop` stripped it for, this middleware put it straight
//! back on the rescheduled hop. A credential is given with
//! [`DefaultHeadersMiddleware::with_origin_headers`] and the origin it is for
//! (scheme, host and port, as a redirect compares them), and requests to any
//! other origin never carry it; `HttpAuthMiddleware` binds its password to a
//! domain for the same reason.
//!
//! Not installed by default: build one with `DefaultHeadersMiddleware::new`
//! and register it through `CrawlerBuilder::downloader_middleware`. It reads
//! no settings and records no stats. The builder adds it after the default
//! middlewares, so in a crawl with them `user_agent` has already filled in
//! `User-Agent`, and a `User-Agent` entry in its map is not used: set the
//! `user_agent` setting instead.

use async_trait::async_trait;
use http::HeaderMap;
use url::{Origin, Url};

use crate::error::{Error, Result};
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::{Request, is_credential_header};
use crate::shown::shown;
use crate::spider::Spider;

/// Adds fixed headers to every request that does not already set them, and
/// headers bound to an origin, credentials among them, to the requests for
/// that origin alone.
pub struct DefaultHeadersMiddleware {
    /// The headers to add to every request, none of them a credential. A
    /// `HeaderMap` (from the `http` crate) is a multimap keyed by
    /// case-insensitive header name with values already validated as legal
    /// header bytes.
    headers: HeaderMap,
    /// Headers to add only to requests whose URL has the origin they are
    /// paired with, in the order they were given.
    by_origin: Vec<(Origin, HeaderMap)>,
}

impl DefaultHeadersMiddleware {
    /// Creates the middleware from a header map sent to every host.
    ///
    /// # Errors
    ///
    /// `Error::Config` when a header is a credential ([`is_credential_header`]),
    /// naming the header and never its value: give it with
    /// [`with_origin_headers`](Self::with_origin_headers) instead.
    pub fn new(headers: HeaderMap) -> Result<Self> {
        if let Some((name, _)) = headers
            .iter()
            .find(|(name, value)| is_credential_header(name, value))
        {
            return Err(Error::Config(format!(
                "default_headers: `{name}` is a credential, and a default header goes to every \
                 host the crawl reaches; give it with `with_origin_headers` and the origin it is \
                 for"
            )));
        }
        Ok(Self {
            headers,
            by_origin: Vec::new(),
        })
    }

    /// Adds `headers`, credentials among them, to every request whose URL has
    /// the origin of `origin` (its scheme, host and port), and to no other.
    ///
    /// ```
    /// # use scratchy::middleware::DefaultHeadersMiddleware;
    /// # use http::{HeaderMap, HeaderValue};
    /// # fn main() -> scratchy::Result<()> {
    /// let mut key = HeaderValue::from_str(&std::process::id().to_string())?;
    /// key.set_sensitive(true);
    /// let mut scoped = HeaderMap::new();
    /// scoped.insert("x-api-key", key);
    /// let middleware = DefaultHeadersMiddleware::new(HeaderMap::new())?
    ///     .with_origin_headers("https://api.example.com/", scoped)?;
    /// # let _ = middleware;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// `Error::Config` when `origin` is not a URL, or is one with no origin of
    /// its own to compare (`data:`, `file:`), which would match no request.
    pub fn with_origin_headers(mut self, origin: &str, headers: HeaderMap) -> Result<Self> {
        let origin = Url::parse(origin)
            .map_err(|err| {
                Error::Config(format!(
                    "default_headers: the origin is no URL: {}",
                    shown(&err)
                ))
            })?
            .origin();
        if !origin.is_tuple() {
            return Err(Error::Config(
                "default_headers: the origin names no scheme, host and port".to_owned(),
            ));
        }
        self.by_origin.push((origin, headers));
        Ok(self)
    }
}

/// Fills in each header of `headers` that `request` does not already carry.
fn fill_absent(request: &mut Request, headers: &HeaderMap) {
    // Iterating `&HeaderMap` yields `(&HeaderName, &HeaderValue)` pairs.
    for (name, value) in headers {
        // Only an absent header is filled in, which is what keeps a
        // spider-provided header intact, and the first value of a name
        // configured twice. `fill_header` takes an owned name and value,
        // hence the clones, and records the header as this attempt's.
        if !request.headers.contains_key(name) {
            request.fill_header(name.clone(), value.clone());
        }
    }
}

#[async_trait]
impl DownloaderMiddleware for DefaultHeadersMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "default_headers"
    }

    /// Adds each configured header the request does not already carry: first
    /// those bound to the request's origin, then those for every host.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        if !self.by_origin.is_empty() {
            let origin = request.url.origin();
            for (bound, headers) in &self.by_origin {
                if *bound == origin {
                    fill_absent(&mut request, headers);
                }
            }
        }
        fill_absent(&mut request, &self.headers);
        Ok(RequestFlow::Continue(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spiders::LinkSpider;
    use http::{HeaderValue, header};

    /// A header map holding `name: value`, the value marked sensitive when
    /// `sensitive`.
    fn one(name: &'static str, value: &str, sensitive: bool) -> Result<HeaderMap> {
        let mut value = HeaderValue::from_str(value)?;
        value.set_sensitive(sensitive);
        let mut headers = HeaderMap::new();
        headers.insert(name, value);
        Ok(headers)
    }

    /// The request after the middleware.
    async fn through(middleware: &DefaultHeadersMiddleware, request: Request) -> Result<Request> {
        let spider = LinkSpider::new(&["https://api.example.com/"])?;
        match middleware.process_request(request, &spider).await? {
            RequestFlow::Continue(request) => Ok(request),
            _ => Err(Error::other("the middleware must pass the request on")),
        }
    }

    /// Proves a credential given for every host is refused, by name and never
    /// by value, whether the name says so or the value is marked.
    #[test]
    fn a_credential_for_every_host_is_refused() -> Result<()> {
        let secret = crate::export::creds::generated_secret();
        for headers in [
            one("authorization", &format!("Bearer {secret}"), false)?,
            one("x-api-key", &secret, true)?,
        ] {
            let refused = DefaultHeadersMiddleware::new(headers)
                .err()
                .ok_or_else(|| Error::other("a credential for every host must be refused"))?;
            assert!(
                matches!(refused, Error::Config(_)) && !refused.to_string().contains(&secret),
                "the refusal must be a configuration error naming no value: {refused:?}"
            );
        }
        let plain = DefaultHeadersMiddleware::new(one("accept-language", "en", false)?);
        assert!(plain.is_ok(), "an ordinary header is not a credential");
        Ok(())
    }

    /// Proves a header bound to an origin is sent to it, and never to another
    /// origin, however the request got there: a redirect to another host,
    /// to plain `http` on the same host, and to another port, each built as
    /// the redirect middleware builds a hop and sent through the middleware
    /// again, as the engine sends a rescheduled hop.
    ///
    /// Given to `new`, the header went to every host, and after a redirect
    /// that `reset_for_hop` stripped it for, this middleware put it back.
    #[tokio::test]
    async fn a_header_bound_to_an_origin_is_never_sent_to_another_across_a_redirect() -> Result<()>
    {
        let secret = crate::export::creds::generated_secret();
        let middleware = DefaultHeadersMiddleware::new(one("accept-language", "en", false)?)?
            .with_origin_headers("https://api.example.com/", one("x-api-key", &secret, true)?)?;

        let first = through(&middleware, Request::get("https://api.example.com/start")?).await?;
        assert_eq!(
            first
                .headers
                .get("x-api-key")
                .and_then(|value| value.to_str().ok()),
            Some(secret.as_str()),
            "the origin the header is bound to must be sent it"
        );
        for elsewhere in [
            "https://other.example/landed",
            "http://api.example.com/landed",
            "https://api.example.com:8443/landed",
        ] {
            let mut hop = first.clone();
            let target = Url::parse(elsewhere)?;
            hop.reset_for_hop(&target);
            hop.url = target;
            let hop = through(&middleware, hop).await?;
            assert!(
                !hop.headers.contains_key("x-api-key"),
                "a redirect to {elsewhere}, another origin, must not carry the bound header"
            );
            assert_eq!(
                hop.headers.get(header::ACCEPT_LANGUAGE),
                Some(&HeaderValue::from_static("en")),
                "a header for every host still goes to {elsewhere}"
            );
        }
        let mut back = first.clone();
        let target = Url::parse("https://api.example.com/again")?;
        back.reset_for_hop(&target);
        back.url = target;
        let back = through(&middleware, back).await?;
        assert!(
            back.headers.contains_key("x-api-key"),
            "a hop within the origin must still carry it"
        );
        Ok(())
    }

    /// Proves an origin that names no scheme, host and port is refused.
    #[test]
    fn an_origin_that_compares_to_nothing_is_refused() -> Result<()> {
        for origin in ["not a url", "data:text/plain,x"] {
            assert!(
                DefaultHeadersMiddleware::new(HeaderMap::new())?
                    .with_origin_headers(origin, HeaderMap::new())
                    .is_err(),
                "{origin} must be refused"
            );
        }
        Ok(())
    }
}
