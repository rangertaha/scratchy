//! Helpers shared by the middleware unit tests.
//!
//! This file is compiled only under `cargo test` (see the `#[cfg(test)]` on
//! its `mod` line in `builtin/mod.rs`), so nothing here ships in the
//! library. Its job is to keep each middleware's test module short: instead
//! of building a `Request`, a `HeaderMap` and a `Response` by hand every
//! time, a test calls `response(..)`, `redirect(..)` or `html_response(..)`
//! and gets a ready-made value.
//!
//! Every builder returns `Result` so a test can use `?` on it and stay
//! readable; a malformed test URL then fails the test with a clear error
//! instead of a panic inside a helper.
//!
//! No settings or stats are involved. The spider is a `LinkSpider` allowed on
//! `example.com`, because most middleware tests need "a spider with one
//! allowed domain" and nothing more.

use bytes::Bytes;
use http::{HeaderMap, StatusCode, header};

use crate::error::{Error, Result};
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::Request;
use crate::response::Response;
use crate::spiders::LinkSpider;

/// A spider allowed on `example.com` and its subdomains (`*.example.com`).
///
/// Tests that need different allowed domains call
/// `spider()?.with_allowed_domains(..)` on the result.
pub(crate) fn spider() -> Result<LinkSpider> {
    Ok(LinkSpider::new(&["https://example.com/"])?
        .with_allowed_domains(vec!["example.com".to_owned(), "*.example.com".to_owned()]))
}

/// An empty response with the given status.
pub(crate) fn response(url: &str, status: StatusCode) -> Result<Response> {
    // `?` propagates a URL parse failure to the test as an `Err`.
    let request = Request::get(url)?;
    // The response keeps its own copy of the request (`clone()`) and also
    // records the final URL. `request.url` is moved out of `request` here,
    // which is fine because `request` is not used afterwards.
    Ok(Response::new(
        request.clone(),
        request.url,
        status,
        HeaderMap::new(),
        Bytes::new(),
    ))
}

/// A redirect response pointing at `location`.
///
/// `location` may be relative; the redirect middleware is expected to
/// resolve it against `from`.
pub(crate) fn redirect(from: &str, status: StatusCode, location: &str) -> Result<Response> {
    let request = Request::get(from)?;
    let mut headers = HeaderMap::new();
    // `location.parse()?` converts the `&str` into a `HeaderValue`, failing
    // if it contains bytes a header may not hold.
    headers.insert(header::LOCATION, location.parse()?);
    Ok(Response::new(
        request.clone(),
        request.url,
        status,
        headers,
        Bytes::new(),
    ))
}

/// A 200 `text/html` response with `body`.
///
/// The `Content-Type` matters: the meta-refresh middleware skips a response
/// that declares a type other than HTML, XHTML or XML.
pub(crate) fn html_response(url: &str, body: &str) -> Result<Response> {
    let request = Request::get(url)?;
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "text/html; charset=utf-8".parse()?);
    Ok(Response::new(
        request.clone(),
        request.url,
        StatusCode::OK,
        headers,
        // `Bytes` is an immutable, cheaply clonable byte buffer; copying the
        // test body into one mirrors what the downloader hands back.
        Bytes::copy_from_slice(body.as_bytes()),
    ))
}

/// Runs `process_request` and expects the request to continue.
///
/// Takes `&dyn DownloaderMiddleware` so any middleware can be passed without
/// the helper being generic. Returns the request the hook handed back, so a
/// test can assert on the headers or metadata it set.
pub(crate) async fn run(
    middleware: &dyn DownloaderMiddleware,
    request: Request,
) -> Result<Request> {
    match middleware.process_request(request, &spider()?).await? {
        RequestFlow::Continue(request) => Ok(request),
        // A `Respond` or `Drop` here means the middleware under test did
        // something the test did not expect, so surface it as an error.
        _ => Err(Error::other("expected continue")),
    }
}
