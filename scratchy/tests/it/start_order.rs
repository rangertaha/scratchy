//! A crawl fetches its start URLs in the order they are listed.
//!
//! # Why this file exists
//!
//! The queue hands out requests of one priority in the order they were
//! added, and the start requests are added in the order listed, but a crawl
//! once fetched them in another: every start request was handed out at once,
//! each waited for its origin's `robots.txt`, and whichever task the runtime
//! woke first took the host's one slot. A spider listing its feed first, so
//! that the feed's entries are queued before a section page's links, saw
//! the fifth start URL fetched first. The tests run on several worker
//! threads, where the wake-up order is the runtime's, not the queue's.

use crate::wait;
use scratchy::mock_site::MockSite;

use scratchy::prelude::*;
use scratchy::spiders::LinkSpider;
use wait::DEADLINE;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

/// How many start URLs each crawl lists.
const STARTS: usize = 8;

/// The paths `crawl` fetched from a fresh site of `STARTS` pages, each
/// listed as a start URL, other than `robots.txt`, in the order they
/// arrived, with `delay_ms` between two requests to the host and the
/// site's `robots.txt` answered after `robots_ms`.
async fn fetched_in_order(delay_ms: u64, robots_ms: u64) -> Result<Vec<String>> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("User-agent: *\nAllow: /\n")
                .set_delay(std::time::Duration::from_millis(robots_ms)),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/start/[0-9]+$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw("<title>start</title>", "text/html; charset=utf-8"),
        )
        .mount(&server)
        .await;
    let starts: Vec<String> = (0..STARTS)
        .map(|at| format!("{}/start/{at}", server.uri()))
        .collect();
    let crawler = Crawler::builder(LinkSpider::new(&starts)?)
        .settings(Settings {
            concurrent_requests_per_domain: 1,
            download_delay_ms: delay_ms,
            download_timeout_secs: 5,
            log_stats_interval_secs: 1,
            ..Settings::default()
        })
        .build()?;
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;
    Ok(server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| request.url.path().to_owned())
        .filter(|path| path != "/robots.txt")
        .collect())
}

/// Proves the start URLs are fetched in the order listed, with a delay
/// between two requests to the host and without one, crawl after crawl.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn start_urls_are_fetched_in_the_order_listed() -> Result<()> {
    let listed: Vec<String> = (0..STARTS).map(|at| format!("/start/{at}")).collect();
    for delay_ms in [10, 0] {
        for round in 0..4 {
            let fetched = fetched_in_order(delay_ms, 0).await?;
            assert_eq!(
                fetched, listed,
                "crawl {round} with a delay of {delay_ms} ms fetched its start URLs out of order"
            );
        }
    }
    Ok(())
}

/// Proves the order holds when the site's `robots.txt` answers slower than
/// the delay owed between two requests: the delay is counted from when the
/// `robots.txt` fetch completed, not from when it was sent, and every start
/// request's place was reserved in order before it waited. Counted from
/// the send, the delay had passed by the time the start requests woke, and
/// the first the runtime woke went first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn start_urls_keep_their_order_behind_a_slow_robots_txt() -> Result<()> {
    let listed: Vec<String> = (0..STARTS).map(|at| format!("/start/{at}")).collect();
    for round in 0..6 {
        let fetched = fetched_in_order(50, 200).await?;
        assert_eq!(
            fetched, listed,
            "crawl {round}, robots.txt slower than the delay, fetched its start URLs out of order"
        );
    }
    Ok(())
}
