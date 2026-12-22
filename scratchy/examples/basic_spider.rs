//! A hand-written spider: this crate's version of the Scrapy tutorial.
//!
//! It implements the `Spider` trait directly. `start_requests` names the first
//! page, and `parse` turns every page into one item per product listed on it
//! plus a request for each page worth visiting next: the site navigation and
//! the "next page" link. A feed exporter writes the items to standard output as
//! JSON lines, and the crawl report goes to standard error.
//!
//! Run it against a site you are allowed to crawl, such as a local one:
//!
//! ```text
//! cargo run -p crawl --example basic_spider -- http://127.0.0.1:8000/
//! ```
//!
//! With no argument it crawls `https://example.com/`, which lists no products,
//! so only the report is printed. On a shop whose listing pages mark products up
//! as `<li class="product">` holding an `a.name` link and a `.price`, it prints
//! one line per product, in the order the pages were fetched:
//!
//! ```text
//! {"name":"Widget 1","price":"$12.50","url":"http://127.0.0.1:8000/product/widget-1.html"}
//! ```
//!
//! followed on standard error by `crawl finished in …` and the statistics. The
//! crawl obeys `robots.txt` and stops after 20 pages, so it cannot hammer a site.

use scratchy::prelude::*;
use serde::Serialize;

/// Where the crawl starts when no URL is given on the command line.
const DEFAULT_START: &str = "https://example.com/";

/// One product, as a listing page shows it.
///
/// Any `Serialize` type can become an item; the field names become the keys.
#[derive(Serialize)]
struct Product {
    /// The product's name: the text of its link.
    name: String,
    /// The price exactly as the page writes it. The `item_pipeline` example
    /// shows how to clean it up.
    price: String,
    /// The product's own page, resolved against the listing's URL.
    url: String,
}

/// Walks a shop's listing pages from one start URL.
struct ShopSpider {
    /// The page the crawl starts from.
    start: Url,
}

#[async_trait]
impl Spider for ShopSpider {
    fn name(&self) -> &str {
        "shop"
    }

    /// Keeps the crawl on the start URL's host: the offsite middleware drops a
    /// request for any other host, such as a link to a partner site.
    fn allowed_domains(&self) -> Vec<String> {
        self.start
            .host_str()
            .map(str::to_owned)
            .into_iter()
            .collect()
    }

    fn start_requests(&self) -> scratchy::Result<Vec<Request>> {
        Ok(vec![Request::from_url(self.start.clone())])
    }

    /// Called for every downloaded page. It does no I/O of its own: it only
    /// reads the page and says what to do next.
    async fn parse(&self, response: Response) -> scratchy::Result<Vec<Output>> {
        let doc = response.html();
        let name = css("a.name")?;
        let price = css(".price")?;
        // What a relative `href` resolves against: the page's `<base href>`
        // when it declares one, else its URL.
        let base = response.base_in(&doc);
        let mut outputs = Vec::new();

        for product in doc.select(&css("li.product")?) {
            // A listing entry without a link is not a product we can name.
            let Some(link) = product.select(&name).next() else {
                continue;
            };
            let Some(href) = link.attr_string("href") else {
                continue;
            };
            let item = Product {
                name: link.inner_text(),
                price: product
                    .select(&price)
                    .next()
                    .map(|element| element.inner_text())
                    .unwrap_or_default(),
                url: scratchy::host::join(&base, &href)?.to_string(),
            };
            outputs.push(Output::item(&item)?);
        }

        // Every page the navigation or the pager links to. The scheduler's
        // duplicate filter drops the ones already seen, so following the same
        // navigation from every page costs nothing.
        let hrefs: Vec<String> = doc
            .select(&css("nav a, a.next")?)
            .filter_map(|anchor| anchor.attr_string("href"))
            .collect();
        outputs.extend(
            response
                .follow_all(hrefs.iter().map(String::as_str))
                .into_iter()
                .map(Output::from),
        );
        Ok(outputs)
    }
}

#[tokio::main]
async fn main() -> scratchy::Result<()> {
    let start = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_START.to_owned());
    let spider = ShopSpider {
        start: Url::parse(&start)?,
    };

    let settings = Settings {
        // On by default; spelt out because an example should never be the
        // thing that ignores a site's wishes.
        robotstxt_obey: true,
        // Stop after this many pages, however large the site is.
        close_spider_page_count: 20,
        // Wait between two requests to the same host.
        download_delay_ms: 100,
        ..Settings::default()
    };

    let report = Crawler::builder(spider)
        .settings(settings)
        .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
        .build()?
        .run()
        .await?;
    eprint!("{report}");

    // `run` returns `Ok` even for a crawl that failed part-way, so that the
    // report can still be printed; the reason says how it ended.
    if let CloseReason::Error(message) = report.reason {
        return Err(Error::other(message));
    }
    Ok(())
}
