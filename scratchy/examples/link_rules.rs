//! A crawl described by rules instead of hand-written branching.
//!
//! `RuleSpider` is this crate's version of Scrapy's `CrawlSpider`. Each `Rule`
//! pairs a `LinkExtractor`, which says which links it wants through `allow`
//! and `deny` patterns, with what to do about them. Rules are tried in order
//! and the first one that accepts a link claims it:
//!
//! 1. Product links go to the `product` callback, which scrapes the page. A
//!    rule with a callback does not follow the links on the pages it reaches.
//! 2. Category links, except the `?sort=` copies of the same page, are only
//!    walked through, and their links are run through the rules again.
//!
//! A link neither rule claims, such as the "About" page, is never requested.
//!
//! Run it against a site you are allowed to crawl, such as a local one:
//!
//! ```text
//! cargo run -p crawl --example link_rules -- http://127.0.0.1:8000/
//! ```
//!
//! With no argument it crawls `https://example.com/`, which has no product
//! links, so only the summary line is printed. On a shop with
//! `/category/…` and `/product/…` pages it prints one JSON line per product
//! page, carrying the text of the link it was found through:
//!
//! ```text
//! {"name":"Widget 1","price":"$12.50","link_text":"Widget 1","url":"http://127.0.0.1:8000/product/widget-1.html"}
//! ```
//!
//! and then `crawl finished in …` on standard error. The crawl obeys
//! `robots.txt`, stays on the start URL's host and stops after 20 pages.

use scratchy::prelude::*;
use scratchy::spiders::rule::LINK_TEXT_KEY;
use scratchy::spiders::{Rule, RuleSpider};
use serde::Serialize;

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

/// What the `product` callback records about a product page.
#[derive(Serialize)]
struct Product {
    /// The page's main heading.
    name: String,
    /// The price as the page writes it.
    price: String,
    /// The anchor text of the link that led here, which the rule stored on the
    /// request; absent when the link had no text.
    link_text: Option<String>,
    /// The page's URL.
    url: String,
}

/// The `product` callback: scrapes one product page into one item.
fn product(response: &Response) -> scratchy::Result<Vec<Output>> {
    let doc = response.html();
    let text = |selector: &str| -> scratchy::Result<String> {
        Ok(doc
            .select(&css(selector)?)
            .next()
            .map(|element| element.inner_text())
            .unwrap_or_default())
    };
    let item = Product {
        name: text("h1")?,
        price: text(".price")?,
        link_text: response.request.meta_value(LINK_TEXT_KEY),
        url: response.url.to_string(),
    };
    Ok(vec![Output::item(&item)?])
}

#[tokio::main]
async fn main() -> scratchy::Result<()> {
    let start = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_START.to_owned());

    let spider = RuleSpider::builder("shop_rules")
        .start_urls([start.as_str()])?
        // Narrow rules first: a product link is claimed here and never reaches
        // the rule below.
        .rule(Rule::new(LinkExtractor::new().allow([r"/product/"])?).callback("product"))
        // No callback, so these pages are walked through, and followed.
        .rule(Rule::new(
            LinkExtractor::new()
                .allow([r"/category/"])?
                .deny([r"[?&]sort="])?,
        ))
        // A rule naming a callback never registered is refused by `build`; a
        // callback registered and named by no rule is accepted.
        .callback("product", |response| product(&response))
        .build()?;

    let settings = Settings {
        robotstxt_obey: true,
        close_spider_page_count: 20,
        download_delay_ms: 100,
        ..Settings::default()
    };

    let report = Crawler::builder(spider)
        .settings(settings)
        .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
        .build()?
        .run()
        .await?;
    eprintln!(
        "crawl {} in {:.2?}: {} pages, {} items",
        report.reason,
        report.elapsed,
        // Responses that reached the spider; `downloader/response_count`
        // also counts the `robots.txt` fetch.
        stat(&report, "response_received_count"),
        stat(&report, "item_scraped_count"),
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
