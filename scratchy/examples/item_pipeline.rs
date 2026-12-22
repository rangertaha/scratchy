//! Item pipelines that clean and drop items, and a feed that writes the rest.
//!
//! Every item a spider yields goes through the item pipelines in the order
//! they were added, and each one hands the item on, possibly changed, or
//! drops it with a reason. Only the items every pipeline let through reach the
//! exporters. This example adds two:
//!
//! 1. `CleanPrice` turns a price such as `$12.50` into the number `12.5`, and
//!    drops an item whose price is not a number, such as `Sold out`.
//! 2. `DropDuplicates` drops an item whose URL an earlier item already had, as
//!    happens when a product is listed on two category pages.
//!
//! What survives is written to a CSV file by a feed exporter, which the example
//! then prints. The spider is a `RuleSpider` that sends every category page to
//! a `listing` callback yielding one raw item per `<li class="product">`.
//!
//! Run it against a site you are allowed to crawl, such as a local one,
//! optionally naming the CSV file:
//!
//! ```text
//! cargo run -p crawl --example item_pipeline -- http://127.0.0.1:8000/ items.csv
//! ```
//!
//! The file defaults to `item_pipeline.csv` in the system's temporary
//! directory. On a shop with `/category/…` listing pages it prints something
//! like this, with rows in the order the pages were fetched:
//!
//! ```text
//! name,price,url
//! Widget 1,12.5,http://127.0.0.1:8000/product/widget-1.html
//! Widget 2,8.0,http://127.0.0.1:8000/product/widget-2.html
//! crawl finished in 0.84s: 5 items written, 2 dropped, to /tmp/item_pipeline.csv
//! ```
//!
//! With no argument it crawls `https://example.com/`, which has no listings, so
//! the file holds only its header. The crawl obeys `robots.txt` and stops after
//! 20 pages.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use scratchy::prelude::*;
use scratchy::spiders::{Rule, RuleSpider};
use serde_json::{Value, json};

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

/// Turns the price into a number, or drops the item when it has none.
struct CleanPrice;

#[async_trait]
impl ItemPipeline for CleanPrice {
    fn name(&self) -> &str {
        "clean_price"
    }

    /// The item arrives by value and leaves inside the `PipelineFlow`, so one
    /// stage owns it at a time.
    async fn process_item(
        &self,
        mut item: Item,
        _spider: &dyn Spider,
    ) -> scratchy::Result<PipelineFlow> {
        let price = item
            .get("price")
            .and_then(Value::as_str)
            .and_then(|text| text.trim().trim_start_matches('$').parse::<f64>().ok());
        let Some(price) = price else {
            return Ok(PipelineFlow::Drop {
                item,
                reason: "no price".to_owned(),
            });
        };
        item.insert("price", price);
        Ok(PipelineFlow::Continue(item))
    }
}

/// Drops an item whose URL an earlier item already had.
#[derive(Default)]
struct DropDuplicates {
    /// The URLs seen so far. The pipeline is shared by every worker, so the
    /// set is behind a lock; it is never held across an `.await`.
    seen: Mutex<HashSet<String>>,
}

#[async_trait]
impl ItemPipeline for DropDuplicates {
    fn name(&self) -> &str {
        "drop_duplicates"
    }

    async fn process_item(
        &self,
        item: Item,
        _spider: &dyn Spider,
    ) -> scratchy::Result<PipelineFlow> {
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // `insert` returns `false` when the set already held the URL. A lock
        // poisoned by a panic elsewhere still holds a usable set.
        let first = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(url);
        if first {
            Ok(PipelineFlow::Continue(item))
        } else {
            Ok(PipelineFlow::Drop {
                item,
                reason: "duplicate".to_owned(),
            })
        }
    }
}

/// The `listing` callback: one raw, uncleaned item per product on the page.
fn listing(response: &Response) -> scratchy::Result<Vec<Output>> {
    let doc = response.html();
    let name = css("a.name")?;
    let price = css(".price")?;
    // What a relative `href` resolves against: the page's `<base href>`
    // when it declares one, else its URL.
    let base = response.base_in(&doc);
    let mut outputs = Vec::new();
    for product in doc.select(&css("li.product")?) {
        let Some(link) = product.select(&name).next() else {
            continue;
        };
        let url = link
            .attr_string("href")
            .map(|href| scratchy::host::join(&base, &href))
            .transpose()?;
        outputs.push(Output::item(&json!({
            "name": link.inner_text(),
            "price": product.select(&price).next().map(|element| element.inner_text()),
            "url": url.as_ref().map(Url::as_str),
        }))?);
    }
    Ok(outputs)
}

#[tokio::main]
async fn main() -> scratchy::Result<()> {
    let mut args = std::env::args().skip(1);
    let start = args.next().unwrap_or_else(|| DEFAULT_START.to_owned());
    let path = args.next().map_or_else(
        || std::env::temp_dir().join("item_pipeline.csv"),
        PathBuf::from,
    );

    let spider = RuleSpider::builder("shop_pipeline")
        .start_urls([start.as_str()])?
        .rule(
            Rule::new(
                LinkExtractor::new()
                    .allow([r"/category/"])?
                    .deny([r"[?&]sort="])?,
            )
            .callback("listing")
            // A rule with a callback stops at the pages it reaches unless told
            // to follow, and the next listing page is linked from this one.
            .follow(true),
        )
        .callback("listing", |response| listing(&response))
        .build()?;

    let settings = Settings {
        robotstxt_obey: true,
        close_spider_page_count: 20,
        download_delay_ms: 100,
        ..Settings::default()
    };

    let report = Crawler::builder(spider)
        .settings(settings)
        // In the order items pass through them.
        .pipeline(CleanPrice)
        .pipeline(DropDuplicates::default())
        // Emptied when the crawl opens it; the columns fix the header's order.
        .exporter(FeedExporter::file(
            CsvFormat::with_columns(["name", "price", "url"]),
            path.clone(),
        ))
        .build()?
        .run()
        .await?;

    // The exporter has flushed and closed the file by the time `run` returns.
    print!("{}", std::fs::read_to_string(&path)?);
    eprintln!(
        "crawl {} in {:.2?}: {} items written, {} dropped, to {}",
        report.reason,
        report.elapsed,
        stat(&report, "item_scraped_count"),
        stat(&report, "item_dropped_count"),
        path.display(),
    );
    if let CloseReason::Error(message) = report.reason {
        return Err(Error::other(message));
    }
    Ok(())
}

/// One statistic from the report, or `0` when the crawl never recorded it.
fn stat(report: &CrawlReport, key: &str) -> String {
    report
        .stats
        .get(key)
        .map_or_else(|| "0".to_owned(), ToString::to_string)
}
