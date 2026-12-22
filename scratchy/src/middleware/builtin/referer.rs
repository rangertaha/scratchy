//! Sets the `Referer` header on follow-up requests.
//!
//! # What lives here
//!
//! `RefererMiddleware`, a spider middleware installed by default (between
//! `offsite` and `urllength`) when `referer_enabled` is on. It works in
//! `process_output`, where it can see both the page that was just parsed and
//! the requests the spider extracted from it.
//!
//! # What it changes
//!
//! Each new request gets a `Referer` header naming the page it was found on,
//! the way a browser would when a user clicks a link. Many sites serve
//! different content (or refuse) without it. The policy is
//! `no-referrer-when-downgrade`, the historical browser default:
//!
//! * an `https` page never leaks its URL to an `http` link (the "downgrade"),
//! * the fragment (`#section`) and any `user:password@` are stripped,
//! * a request that already carries a `Referer` keeps it, so a spider can
//!   override the value per request.
//!
//! # Settings and stats
//!
//! * `referer_enabled` (setting): whether the middleware is installed.
//! * No stats.

use async_trait::async_trait;
use http::{HeaderValue, header};

use crate::error::Result;
use crate::middleware::spider::SpiderMiddleware;
use crate::response::Response;
use crate::spider::{Output, Spider};

/// Sets the `Referer` header on follow-up requests to the page they were
/// found on, with the `no-referrer-when-downgrade` policy: nothing is sent
/// from an `https` page to an `http` link, and fragments and credentials are
/// stripped. Requests that already carry a `Referer` keep it.
///
/// This is a unit struct (no fields) because the middleware has no state or
/// configuration; `RefererMiddleware` on its own is the one and only value.
pub struct RefererMiddleware;

impl RefererMiddleware {
    /// Creates the middleware.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Builds the header value to send when following a link from `from` to
    /// `to`, or `None` when the policy says to send nothing (or the cleaned
    /// URL cannot be a header value).
    fn referer(from: &url::Url, to: &url::Url) -> Option<HeaderValue> {
        // The "downgrade" rule: secure page to insecure link sends nothing.
        if from.scheme() == "https" && to.scheme() != "https" {
            return None;
        }
        // `from` is only borrowed (`&url::Url`), so clone it before editing.
        let mut referer = from.clone();
        referer.set_fragment(None);
        // `set_username`/`set_password` return `Err` for URLs that cannot
        // carry credentials (such as `mailto:`). `.ok()?` turns that `Result`
        // into an `Option` and returns `None` early on failure; there is no
        // sensible referer to send in that case.
        referer.set_username("").ok()?;
        referer.set_password(None).ok()?;
        // A header value must be visible ASCII; a URL always is, but the
        // conversion is still fallible in the type system.
        HeaderValue::try_from(referer.as_str()).ok()
    }
}

/// `Default` exists so the middleware can be built with `Default::default()`
/// like the other stateless ones; clippy also asks for it whenever there is
/// a `new()` with no arguments.
impl Default for RefererMiddleware {
    fn default() -> Self {
        Self::new()
    }
}

// `#[async_trait]` is explained in `httperror.rs`.
#[async_trait]
impl SpiderMiddleware for RefererMiddleware {
    /// The name shown in logs and in the middleware chain listing.
    fn name(&self) -> &str {
        "referer"
    }

    /// Adds a `Referer` to every new request that does not already have one.
    async fn process_output(
        &self,
        response: &Response,
        outputs: Vec<Output>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        // `map` transforms every element one-to-one; nothing is dropped here,
        // unlike `filter` in the other middlewares.
        Ok(outputs
            .into_iter()
            .map(|output| match output {
                // A match guard (`if ...` after the pattern) narrows this arm
                // to requests without a hand-set `Referer`. Requests that have
                // one fall through to the `other` arm and pass unchanged.
                Output::Request(mut request) if !request.headers.contains_key(header::REFERER) => {
                    if let Some(value) = Self::referer(&response.url, &request.url) {
                        request.headers.insert(header::REFERER, value);
                    }
                    Output::Request(request)
                }
                // Items, and requests that already carry a `Referer`.
                other => other,
            })
            .collect())
    }
}

/// Unit tests; `#[cfg(test)]` and `use super::*` are explained in
/// `httperror.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::builtin::testing::{html_response, spider};
    use crate::request::Request;

    /// Proves the three rules at once from one page whose URL has both
    /// credentials and a fragment: a same-scheme link gets the cleaned URL,
    /// an `https` to `http` link gets nothing, and a request with its own
    /// `Referer` keeps it.
    #[tokio::test]
    async fn referer_is_set_with_downgrade_protection() -> Result<()> {
        let middleware = RefererMiddleware::new();
        let spider = spider()?;
        // `user:pw@` and `#top` must both be stripped from what is sent.
        let page = html_response("https://user:pw@example.com/list#top", "")?;
        let outputs = vec![
            Output::Request(Request::get("https://example.com/item")?),
            Output::Request(Request::get("http://plain.test/")?),
            Output::Request(
                Request::get("https://example.com/x")?.with_header("referer", "custom")?,
            ),
        ];
        let out = middleware.process_output(&page, outputs, &spider).await?;
        // Pull the `Referer` of each output into a `Vec<Option<String>>` so a
        // single `assert_eq!` can check all three. `and_then` chains a second
        // fallible step (header bytes to `&str`), `map(ToOwned::to_owned)`
        // copies the borrowed `&str` into an owned `String`.
        let referers: Vec<Option<String>> = out
            .iter()
            .map(|o| match o {
                Output::Request(r) => r
                    .headers
                    .get(header::REFERER)
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned),
                Output::Item(_) => None,
            })
            .collect();
        assert_eq!(
            referers,
            [
                Some("https://example.com/list".to_owned()),
                None,
                Some("custom".to_owned())
            ]
        );
        Ok(())
    }
}
