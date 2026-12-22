//! Spider middleware trait and chain.
//!
//! A spider middleware wraps the spider the way a downloader middleware wraps
//! the downloader. It runs at three moments: `process_start_requests` once,
//! over the seed requests before the crawl begins; `process_input` for each
//! response just before the spider's parse callback sees it; and
//! `process_output` over everything the spider yielded for that response
//! (new requests and scraped items alike).
//!
//! Unlike the downloader hooks, these do not return a "flow" enum. Each hook
//! takes the value, edits or filters it, and returns the new value; to drop a
//! response, `process_input` returns an error, and to drop outputs,
//! `process_output` simply leaves them out of the returned `Vec`.
//!
//! `SpiderMiddlewareChain` runs `process_input` and `process_start_requests`
//! in registration order and `process_output` in reverse, keeping the same
//! "first registered is outermost" rule as the downloader chain.
//!
//! This file reads no settings and records no stats; the individual spider
//! middlewares under `builtin`, the offsite filter for one, do that.

use std::sync::Arc;

use async_trait::async_trait;

use crate::error::Result;
use crate::request::Request;
use crate::response::Response;
use crate::spider::{Output, Spider};

/// Hooks around the spider.
///
/// `#[async_trait]` lets the hooks be `async fn` even though the trait is
/// used as `dyn SpiderMiddleware`; see the downloader trait for the longer
/// explanation. `Send + Sync` are required because one instance is shared
/// across all tasks of a multi-threaded runtime.
#[async_trait]
pub trait SpiderMiddleware: Send + Sync {
    /// Name used in logs.
    fn name(&self) -> &str;

    /// Called for every response before the spider parses it. Returning an
    /// error drops the response.
    ///
    /// The response is taken by value and returned by value, so the hook
    /// owns it for the duration and may edit it in place.
    async fn process_input(&self, response: Response, _spider: &dyn Spider) -> Result<Response> {
        Ok(response)
    }

    /// Called with everything the spider produced for `response`.
    ///
    /// The response is only borrowed (`&Response`) because the spider is
    /// finished with it and the hook just needs to read it, for example to
    /// stamp the `Referer` header or the depth onto each new request.
    async fn process_output(
        &self,
        _response: &Response,
        outputs: Vec<Output>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        Ok(outputs)
    }

    /// Called once with the spider's start requests.
    ///
    /// The engine also runs the requests returned by the spider's idle hook
    /// through this hook, so seeds for a later round (a re-polled feed) get
    /// the same treatment as the initial ones. The `Vec` is taken and
    /// returned by value: filter it, extend it, or return it as is.
    async fn process_start_requests(
        &self,
        requests: Vec<Request>,
        _spider: &dyn Spider,
    ) -> Result<Vec<Request>> {
        Ok(requests)
    }
}

/// An ordered set of spider middlewares.
///
/// `#[derive(Default, Clone)]` gives an empty-chain constructor and a cheap
/// clone (each entry is an `Arc`, so only reference counts are copied).
#[derive(Default, Clone)]
pub struct SpiderMiddlewareChain {
    /// The middlewares in registration order, behind `Arc` so the chain can
    /// be cloned and shared across tasks, and `dyn` so one list can hold
    /// different concrete types.
    items: Vec<Arc<dyn SpiderMiddleware>>,
}

impl SpiderMiddlewareChain {
    /// Creates an empty chain.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a middleware.
    pub fn push(&mut self, middleware: Arc<dyn SpiderMiddleware>) {
        self.items.push(middleware);
    }

    /// Names of the middlewares in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.items.iter().map(|item| item.name()).collect()
    }

    /// Number of middlewares.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the chain is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Runs `process_input` in order.
    ///
    /// The `?` after each `.await` returns the first hook error straight to
    /// the caller, which is how a middleware drops a response.
    pub async fn process_input(
        &self,
        mut response: Response,
        spider: &dyn Spider,
    ) -> Result<Response> {
        for middleware in &self.items {
            // Each hook consumes the response and returns the next version,
            // so we reassign the `mut` binding on every pass.
            response = middleware.process_input(response, spider).await?;
        }
        Ok(response)
    }

    /// Runs `process_output` in reverse order.
    pub async fn process_output(
        &self,
        response: &Response,
        mut outputs: Vec<Output>,
        spider: &dyn Spider,
    ) -> Result<Vec<Output>> {
        // Outputs travel outward, so walk the chain backwards: the first
        // registered middleware gets the last word on what leaves the spider.
        for middleware in self.items.iter().rev() {
            outputs = middleware.process_output(response, outputs, spider).await?;
        }
        Ok(outputs)
    }

    /// Runs `process_start_requests` in order.
    pub async fn process_start_requests(
        &self,
        mut requests: Vec<Request>,
        spider: &dyn Spider,
    ) -> Result<Vec<Request>> {
        for middleware in &self.items {
            requests = middleware.process_start_requests(requests, spider).await?;
        }
        Ok(requests)
    }
}
