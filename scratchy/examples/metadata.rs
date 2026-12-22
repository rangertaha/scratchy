//! Structured metadata from every page, with no parsing code of your own.
//!
//! `MetaSpider` records what each page publishes about itself: Open Graph and
//! other prefixed `<meta>` tags, JSON-LD, microdata and `RDFa`. It emits one
//! item per page that publishes any of them, and nothing for a page that does
//! not. Which links it follows is up to the `LinkExtractor` it is given; this
//! one keeps to category and product pages and skips the `?sort=` copies.
//!
//! Run it against a site you are allowed to crawl, such as a local one:
//!
//! ```text
//! cargo run -p crawl --example metadata -- http://127.0.0.1:8000/
//! ```
//!
//! It prints one JSON line per page with metadata, shaped like this (shortened):
//!
//! ```text
//! {"url":"http://127.0.0.1:8000/product/widget-1.html","meta":[{"property":"og:title",…}],"json_ld":[{"@type":"Product","name":"Widget 1",…}],…}
//! ```
//!
//! and then `crawl finished in …` on standard error. With no argument it crawls
//! `https://example.com/`, which publishes no metadata, so it prints no items.
//! The crawl obeys `robots.txt` and stops after 20 pages.

use scratchy::prelude::*;
use scratchy::spiders::MetaSpider;

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

#[tokio::main]
async fn main() -> scratchy::Result<()> {
    let start = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_START.to_owned());

    // The start page is always fetched; the extractor decides what follows it.
    let spider = MetaSpider::new(&[start.as_str()])?.with_link_extractor(
        LinkExtractor::new()
            .allow([r"/category/", r"/product/"])?
            .deny([r"[?&]sort="])?,
    );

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
    eprintln!("crawl {} in {:.2?}", report.reason, report.elapsed);
    if let CloseReason::Error(message) = report.reason {
        return Err(Error::other(message));
    }
    Ok(())
}
