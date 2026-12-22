//! Item pipelines: validation, cleaning, deduplication, enrichment.
//!
//! A spider turns a page into zero or more `Item`s (loosely typed JSON
//! objects, see `item.rs`). Before an item leaves the crawler it passes
//! through a chain of `ItemPipeline`s in a fixed order, and each stage may
//! change it, pass it on unchanged, or drop it with a reason. This mirrors
//! Scrapy's `ITEM_PIPELINES` setting exactly.
//!
//! # Where this sits in a crawl
//!
//! The engine opens the chain once before the first request, through
//! `PipelineChain::open_each`, calls `PipelineChain::process` for every item
//! a spider yields, and, once the last worker finishes and the exporters have
//! closed, closes each pipeline whose open began, through
//! `PipelineChain::close_each`. A dropped item produces an `item_dropped`
//! signal; a surviving one goes on to the exporters, and produces an
//! `item_scraped` signal only if they take it. The engine never looks inside
//! an item itself.
//!
//! # Where exporting went
//!
//! Writing items out is **not** a pipeline. It used to be, and the mismatch
//! showed: two destinations became two links in a chain, running one after
//! the other, each able to drop the item before the other saw it. Exporters
//! are their own stage now, running after this one and concurrently with
//! each other; see the `export` module. A pipeline that writes somewhere as
//! a side effect is still perfectly legal, but if it is only writing items
//! out it belongs there instead. Such writes are outside the crawl's
//! delivery guarantee: on a persistent queue the engine flushes exporters,
//! not pipelines, before it acknowledges a page, so they can be lost if the
//! crawl is killed. Output that must survive that goes through an exporter.
//!
//! # Files in this directory
//!
//! * This file: the `ItemPipeline` trait, the `PipelineFlow` verdict, and
//!   the `PipelineChain` that runs stages in order.
//!
//! # Rust notes for newcomers
//!
//! `#[async_trait]` and `Send + Sync` are explained in `scheduler/mod.rs`.
//! The new idiom here is ownership passing through a chain: `process_item`
//! takes the `Item` by value and gives it back inside the `PipelineFlow`,
//! so exactly one owner exists at every step and no stage can keep a stale
//! copy by accident.

use std::sync::Arc;

use async_trait::async_trait;

use crate::error::Result;
use crate::item::Item;
use crate::spider::Spider;

/// What a pipeline decided about an item.
///
/// The item travels inside the enum in both cases so that ownership is
/// handed back to the caller: the chain needs it to feed the next stage,
/// and the engine needs it to include in the `item_dropped` signal.
#[derive(Debug)]
pub enum PipelineFlow {
    /// Pass the (possibly modified) item to the next pipeline.
    Continue(Item),
    /// Discard the item.
    Drop {
        /// The discarded item.
        item: Item,
        /// Why it was discarded.
        reason: String,
    },
    /// Discard the item and stop the crawl.
    ///
    /// For a destination that cannot take any more items, as opposed to an
    /// item this stage does not want. The difference matters: a crawl whose
    /// output has gone is doing no useful work, and without a way to say so
    /// it kept fetching. A program piping its items into `head -1` had the
    /// pipe closed after one line, and the crawler went on to download every remaining page of the
    /// site, spending the operator's bandwidth and the site's, with nobody
    /// left to read a single item.
    ///
    /// The engine cancels the crawl, which lets in-flight work finish and
    /// the pipelines close in order, so whatever was already gathered is
    /// still flushed. Use `Drop` for a bad item and `Err` for a failure that
    /// concerns only this item.
    Stop {
        /// The item that was not processed.
        item: Item,
        /// Why the crawl should stop.
        reason: String,
    },
}

/// A processing stage for scraped items.
///
/// `open` and `close` have default no-op bodies so a stateless pipeline
/// only needs to implement `name` and `process_item`. The spider is passed
/// to every method (as `&dyn Spider`, a borrowed trait object) so a
/// pipeline can read the spider's name or settings, for example to pick an
/// output file per spider.
#[async_trait]
pub trait ItemPipeline: Send + Sync {
    /// Name used in logs.
    fn name(&self) -> &str;

    /// Called once before the crawl starts.
    async fn open(&self, _spider: &dyn Spider) -> Result<()> {
        Ok(())
    }

    /// Called once after the crawl stops, if the engine began to call this
    /// pipeline's `open`: a crawl whose opening failed before it reached this
    /// pipeline, an earlier pipeline's `open` included, does not close it.
    async fn close(&self, _spider: &dyn Spider) -> Result<()> {
        Ok(())
    }

    /// Processes one item.
    ///
    /// Takes the item by value (a move): the stage owns it while working
    /// and must return it, modified or not, inside the `PipelineFlow`.
    /// Returning `Err` aborts processing of this item and is reported as an
    /// error, which is different from a deliberate `Drop`. Both concern one
    /// item; return [`PipelineFlow::Stop`] when it is the destination rather
    /// than the item that is finished, and the crawl should end.
    async fn process_item(&self, item: Item, spider: &dyn Spider) -> Result<PipelineFlow>;
}

/// An ordered set of item pipelines.
///
/// `#[derive(Clone)]` works because the only field is a `Vec` of `Arc`s;
/// cloning the chain bumps reference counts rather than copying pipelines,
/// so the engine and the crawler can each hold a handle cheaply.
#[derive(Default, Clone)]
pub struct PipelineChain {
    /// The stages, in the order items pass through them.
    items: Vec<Arc<dyn ItemPipeline>>,
}

impl PipelineChain {
    /// Creates an empty chain.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a pipeline.
    ///
    /// Takes `&mut self`, an exclusive borrow, because it mutates the
    /// vector; this is the only method that does, and it is called while
    /// the crawler is still being built, before anything is shared.
    pub fn push(&mut self, pipeline: Arc<dyn ItemPipeline>) {
        self.items.push(pipeline);
    }

    /// Names of the pipelines in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        // Iterator chain: borrow each pipeline, ask its name, collect the
        // borrowed strings into a new vector. The `&str`s borrow from
        // `self`, which is why the result cannot outlive the chain.
        self.items.iter().map(|item| item.name()).collect()
    }

    /// Number of pipelines.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the chain is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Opens every pipeline in order.
    ///
    /// Stops at the first failure: a pipeline that cannot open the resource
    /// it needs would drop or mangle every item, so the crawl should not
    /// start at all.
    pub async fn open(&self, spider: &dyn Spider) -> Result<()> {
        self.open_each(|_, pipeline| async move { pipeline.open(spider).await })
            .await
    }

    /// Opens every pipeline in order through `open`, which is given each
    /// pipeline's position and decides how it is opened, stopping at the
    /// first failure.
    ///
    /// The engine opens through this so it can record which pipelines it
    /// began to open, and close those alone, keeping the order and the
    /// stopping rule [`PipelineChain::open`] has, which live here once.
    pub(crate) async fn open_each<F, Fut>(&self, mut open: F) -> Result<()>
    where
        F: FnMut(usize, Arc<dyn ItemPipeline>) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        // `enumerate` pairs each pipeline with its position, which is how the
        // closure tells them apart.
        for (index, pipeline) in self.items.iter().enumerate() {
            // `?` returns early with the error if `open` failed; otherwise
            // it unwraps the `Ok(())` and the loop continues.
            open(index, Arc::clone(pipeline)).await?;
        }
        Ok(())
    }

    /// Closes every pipeline in reverse order, returning the first error
    /// after attempting all of them.
    ///
    /// Unlike `open`, this does *not* stop at the first failure, because
    /// every pipeline must get its chance to flush and release resources
    /// (a de-duplication index written to disk, say) even if an earlier one
    /// failed.
    pub async fn close(&self, spider: &dyn Spider) -> Result<()> {
        self.close_each(|_, pipeline| async move { pipeline.close(spider).await })
            .await
    }

    /// Closes every pipeline in reverse order through `close`, which is given
    /// each pipeline's position and decides how it is closed, or whether it
    /// is, returning the first error after attempting all of them.
    ///
    /// The engine closes through this so it can wait for each pipeline no
    /// longer than a limit, and close only those whose open it entered, and
    /// still keep the order and the error rule [`PipelineChain::close`] has,
    /// which lives here once.
    pub(crate) async fn close_each<F, Fut>(&self, mut close: F) -> Result<()>
    where
        F: FnMut(usize, Arc<dyn ItemPipeline>) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let mut first_error = None;
        // Reverse order mirrors `open`, like nested resources being torn
        // down inside-out. `enumerate` before `rev`, so each position is the
        // one `open_each` gave the pipeline.
        for (index, pipeline) in self.items.iter().enumerate().rev() {
            if let Err(err) = close(index, Arc::clone(pipeline)).await {
                // `get_or_insert` only stores when the option is still
                // `None`, so the first error wins and later ones are dropped.
                first_error.get_or_insert(err);
            }
        }
        // `Option::map_or(default, f)`: `None` becomes `Ok(())`, `Some(err)`
        // becomes `Err(err)`. Passing the `Err` constructor itself as the
        // function is a common shorthand for `|err| Err(err)`.
        first_error.map_or(Ok(()), Err)
    }

    /// Runs an item through every pipeline in order.
    ///
    /// `mut item` because the binding is reassigned each time a stage hands
    /// back a (possibly modified) item; the item itself is moved into the
    /// stage and moved back out.
    pub async fn process(&self, mut item: Item, spider: &dyn Spider) -> Result<PipelineFlow> {
        for pipeline in &self.items {
            match pipeline.process_item(item, spider).await? {
                // Take ownership back for the next iteration.
                PipelineFlow::Continue(next) => item = next,
                // `name @ pattern` binds the whole matched value to `dropped`
                // while still checking that it is the `Drop` variant, so the
                // verdict can be returned as-is without rebuilding it.
                dropped @ PipelineFlow::Drop { .. } => return Ok(dropped),
                // Same shape as `Drop`: the verdict travels straight back to
                // the engine, which acts on it.
                stop @ PipelineFlow::Stop { .. } => return Ok(stop),
            }
        }
        Ok(PipelineFlow::Continue(item))
    }
}
