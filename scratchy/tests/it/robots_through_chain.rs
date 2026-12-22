//! `robots.txt` is fetched through the downloader middlewares after the
//! robots middleware, the way a page is, and is still not a page.
//!
//! # Why this file exists
//!
//! The robots middleware once fetched `robots.txt` with the bare downloader.
//! Everything the chain gives a request (the proxy, the user agent, default
//! headers, the timeout, credentials) reached pages and never reached
//! `robots.txt`. Behind a proxy that was the whole of robots compliance gone:
//! the fetch went around the proxy, failed on a network only the proxy can
//! leave, and a failed fetch allows everything, so the crawl fetched through
//! the proxy exactly the pages the site had disallowed. It is its own file
//! because the tests need their own servers, and `crawl.rs` is shared by every
//! branch.

use crate::wait;
use scratchy::mock_site::MockSite;

use std::sync::{Arc, Mutex, PoisonError};

// A fetch that re-entered the robots middleware would wait on its own
// unfinished verdict for ever; the deadline turns that into a failure.
use wait::DEADLINE;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use scratchy::middleware::{CRAWL_DELAY_ASKED, HttpAuthMiddleware, HttpProxyMiddleware};
use scratchy::prelude::*;
use scratchy::request::{CRAWL_DELAY_KEY, DONT_REDIRECT_KEY, IGNORE_ROBOTS_KEY};
use scratchy::spiders::LinkSpider;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

/// The rules every test serves.
const RULES: &str = "User-agent: *\nDisallow: /private\n";

/// Collects the `url` of every item, which `LinkSpider` gives one per page.
#[derive(Default, Clone)]
struct Urls(Arc<Mutex<Vec<String>>>);

impl Urls {
    fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|url| url::Url::parse(url).ok())
            .map(|url| url.path().to_owned())
            .collect();
        paths.sort();
        paths
    }
}

#[async_trait]
impl ItemPipeline for Urls {
    fn name(&self) -> &str {
        "urls"
    }
    async fn process_item(&self, item: Item, _spider: &dyn Spider) -> Result<PipelineFlow> {
        if let Some(url) = item.get("url").and_then(|v| v.as_str()) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(url.to_owned());
        }
        Ok(PipelineFlow::Continue(item))
    }
}

/// Crawl settings for a local site: fast heartbeats, short timeouts.
fn settings() -> Settings {
    Settings {
        log_stats_interval_secs: 1,
        download_timeout_secs: 5,
        ..Settings::default()
    }
}

/// An HTML response with `body`.
fn html(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html; charset=utf-8")
}

/// Proves `robots.txt` goes out through the proxy a program installed, and
/// its rules are obeyed.
///
/// The site's host name does not resolve, so only a request sent through the
/// proxy can reach it, which is the situation on a network where the proxy is
/// the only way out. The proxy is a small HTTP server that answers every
/// request itself and records the target it was asked for.
#[tokio::test(flavor = "multi_thread")]
async fn robots_txt_goes_through_the_proxy_a_page_does() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                    }
                }
                // A proxied request line names the absolute URL:
                // `GET http://site.invalid/robots.txt HTTP/1.1`.
                let text = String::from_utf8_lossy(&buffer);
                let target = text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or_default()
                    .to_owned();
                log.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(target.clone());
                let (content_type, body) = if target.ends_with("/robots.txt") {
                    ("text/plain", RULES.to_owned())
                } else if target.ends_with("/private") {
                    ("text/html", "<title>Private</title>".to_owned())
                } else {
                    (
                        "text/html",
                        r#"<title>Home</title><a href="/private">p</a>"#.to_owned(),
                    )
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let urls = Urls::default();
    let crawler = Crawler::builder(LinkSpider::new(&["http://site.invalid/"])?)
        .settings(settings())
        .downloader_middleware(HttpProxyMiddleware::new(format!("http://{address}")))
        .pipeline(urls.clone())
        .build()?;
    let stats = crawler.stats();
    let report = tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;
    let through_proxy = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();

    assert_eq!(report.reason, CloseReason::Finished);
    assert!(
        through_proxy
            .iter()
            .any(|t| t == "http://site.invalid/robots.txt"),
        "robots.txt must be fetched through the proxy a page is fetched through; the proxy saw \
         only {through_proxy:?}, robotstxt/error_count {}",
        stats.get_int("robotstxt/error_count")
    );
    assert_eq!(
        urls.paths(),
        ["/"],
        "the rules fetched through the proxy must keep the crawl out of /private; the proxy saw \
         {through_proxy:?}"
    );
    assert!(
        !through_proxy.iter().any(|t| t.ends_with("/private")),
        "a disallowed page must not be fetched at all: {through_proxy:?}"
    );
    assert_eq!(stats.get_int("robotstxt/forbidden"), 1);
    assert_eq!(stats.get_int("robotstxt/error_count"), 0);
    Ok(())
}

/// What a downloader middleware registered by the program saw.
#[derive(Default, Clone)]
struct Spy(Arc<Mutex<Vec<(String, bool, bool)>>>);

#[async_trait]
impl DownloaderMiddleware for Spy {
    fn name(&self) -> &str {
        "spy"
    }
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push((
            request.url.path().to_owned(),
            request.meta_flag(IGNORE_ROBOTS_KEY),
            request.meta_flag(DONT_REDIRECT_KEY),
        ));
        Ok(RequestFlow::Continue(request))
    }
}

/// Proves the `robots.txt` fetch passes the rest of the chain once, does not
/// come back into the robots middleware, and is not a page.
///
/// A fetch that re-entered the robots middleware would wait on the very
/// verdict it is fetching, and the crawl would hang. A fetch that reached the
/// engine's page path would be scraped as an item, counted as a received
/// response, and counted against the page limit.
#[tokio::test]
async fn the_robots_fetch_does_not_recurse_and_is_not_a_page() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RULES))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(
            r#"<a href="/a">a</a><a href="/b">b</a><a href="/private">p</a>"#,
        ))
        .mount(&server)
        .await;
    for page in ["/a", "/b", "/private"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }

    let urls = Urls::default();
    let spy = Spy::default();
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            // The limit is exactly the pages there are, so the crawl ends on
            // the limit either way. Were the robots fetch counted as a page,
            // it would end one page short, which the paths below would show.
            close_spider_page_count: 3,
            ..settings()
        })
        .downloader_middleware(spy.clone())
        .pipeline(urls.clone())
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| {
            Error::other(
                "the crawl hung: the robots.txt fetch came back into the robots middleware",
            )
        })??;

    let fetched = server.received_requests().await.unwrap_or_default();
    let robots_fetches = fetched
        .iter()
        .filter(|request| request.url.path() == "/robots.txt")
        .count();
    assert_eq!(robots_fetches, 1, "one robots.txt fetch for the one origin");
    assert_eq!(
        urls.paths(),
        ["/", "/a", "/b"],
        "robots.txt must not reach the spider or use up the page limit, and its rules must apply"
    );
    assert_eq!(
        stats.get_int("response_received_count"),
        3,
        "only pages count as received responses"
    );
    assert_eq!(
        stats.get_int("downloader/response_count"),
        4,
        "robots.txt is a download, as it is in Scrapy: three pages and one robots.txt"
    );
    assert_eq!(stats.get_int("robotstxt/request_count"), 1);
    let seen = spy.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let robots: Vec<_> = seen.iter().filter(|(p, ..)| p == "/robots.txt").collect();
    assert_eq!(
        robots,
        [&("/robots.txt".to_owned(), true, true)],
        "a middleware after robotstxt must see the fetch once, exempt from robots checks and \
         not to be redirected by the chain: {seen:?}"
    );
    Ok(())
}

/// A statistic as a count, for comparing with how many requests a server saw.
fn count(stats: &Stats, key: &str) -> usize {
    usize::try_from(stats.get_int(key)).unwrap_or(usize::MAX)
}

/// Proves a `robots.txt` download counts in the download statistics, the
/// middlewares' and the engine's alike, and in no page statistic.
///
/// The site's `robots.txt` answers 408, which the retry middleware retries
/// and which, as a 4xx other than 429, allows every page once the retries are
/// spent. The middlewares count whatever passes them, and did; the engine's
/// `downloader/*` counters left `robots.txt` out. A crawl in which no page
/// was retried then reported `retry/max_reached` once per page next to a
/// `downloader/response_count` of pages only, which reads as pages given up
/// on.
#[tokio::test]
async fn a_robots_txt_download_counts_as_a_download_and_not_as_a_page() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(408))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(r#"<a href="/a">a</a><a href="/b">b</a>"#))
        .mount(&server)
        .await;
    for page in ["/a", "/b"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }

    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(Settings {
            concurrent_requests: 1,
            ..settings()
        })
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let fetched = server.received_requests().await.unwrap_or_default();
    let robots = fetched
        .iter()
        .filter(|request| request.url.path() == "/robots.txt")
        .count();
    let pages = fetched.len() - robots;
    assert_eq!(pages, 3, "every page is fetched once: {fetched:?}");
    assert!(robots > 0, "robots.txt was never fetched");
    assert_eq!(
        count(&stats, "downloader/response_status_count/408"),
        robots,
        "every robots.txt download counts as a download"
    );
    assert_eq!(count(&stats, "downloader/response_count"), pages + robots);
    assert_eq!(
        count(&stats, "retry/reason_count/408"),
        count(&stats, "retry/count"),
        "only robots.txt was retried"
    );
    assert_eq!(
        count(&stats, "retry/count") + count(&stats, "retry/max_reached"),
        robots,
        "each robots.txt download is either retried or the last attempt"
    );
    assert_eq!(
        count(&stats, "response_received_count"),
        pages,
        "robots.txt is not a page"
    );
    assert_eq!(count(&stats, "item_scraped_count"), pages);
    Ok(())
}

/// Proves a `robots.txt` that keeps failing is fetched once, with the chain's
/// retries, and not again for every request to its origin, and that it
/// disallows every one of them.
///
/// A failed verdict used to be forgotten at once, so each page fetched the
/// file again, and through the chain each fetch is `retry_times + 1`
/// downloads: a site whose `robots.txt` answered 503 was sent 33 requests for
/// it while eleven pages were crawled one at a time. The same forgetting made
/// every request wait out a `robots.txt` that never answered. The eleven are
/// start URLs, so each is a request the middleware judges although none is
/// fetched.
#[tokio::test]
async fn a_failing_robots_txt_is_fetched_once_and_not_for_every_request() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/p[0-9]+$"))
        .respond_with(html("<title>page</title>"))
        .mount(&server)
        .await;
    let seeds: Vec<String> = (0..11)
        .map(|page| format!("{}/p{page}", server.uri()))
        .collect();

    let urls = Urls::default();
    let crawler = Crawler::builder(LinkSpider::new(seeds.as_slice())?)
        .settings(Settings {
            concurrent_requests: 1,
            ..settings()
        })
        .pipeline(urls.clone())
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let fetched = server.received_requests().await.unwrap_or_default();
    let robots = fetched
        .iter()
        .filter(|request| request.url.path() == "/robots.txt")
        .count();
    let attempts = usize::try_from(Settings::default().retry_times)
        .map_err(|err| Error::other(err.to_string()))?
        + 1;
    assert_eq!(
        robots, attempts,
        "one fetch of robots.txt, with the chain's retries, for all eleven pages"
    );
    assert_eq!(count(&stats, "robotstxt/request_count"), 1);
    assert!(
        urls.paths().is_empty(),
        "an unreachable robots.txt disallows every page: {:?}",
        urls.paths()
    );
    assert_eq!(fetched.len(), robots, "no page is fetched");
    assert_eq!(count(&stats, "robotstxt/forbidden_undecided"), 11);
    Ok(())
}

/// Proves credentials reach `robots.txt` where they would reach a page, and
/// do not follow it to another host.
///
/// The site's `robots.txt` on `localhost` redirects to the rules on
/// `127.0.0.1`: the same server, a different host. Credentials are for
/// `localhost`. The first fetch must carry them, as a page there would. The
/// hop must not: the auth middleware would not add them for that host, and it
/// cannot take off a header that came along from the previous one. The hop
/// also leaves the spider's allowed domains, which the robots middleware
/// follows anyway, as RFC 9309 asks, so the rules are still found.
#[tokio::test]
async fn credentials_follow_the_auth_rules_on_every_robots_hop() -> Result<()> {
    let server = MockSite::start().await;
    let port = server.address().port();
    let rules = format!("http://127.0.0.1:{port}/rules.txt");
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", rules.as_str()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/rules.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RULES))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(r#"<a href="/private">p</a><a href="/open">o</a>"#))
        .mount(&server)
        .await;
    for page in ["/private", "/open"] {
        Mock::given(method("GET"))
            .and(path(page))
            .respond_with(html("<title>page</title>"))
            .mount(&server)
            .await;
    }

    let urls = Urls::default();
    let crawler = Crawler::builder(LinkSpider::new(&[format!("http://localhost:{port}/")])?)
        .settings(settings())
        // The test server has no TLS, hence `allow_insecure`; the host rule
        // under test is the same either way.
        .downloader_middleware(HttpAuthMiddleware::new("user", "s3cret", "localhost")?.allow_insecure())
        .pipeline(urls.clone())
        .build()?;
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let fetched = server.received_requests().await.unwrap_or_default();
    let authorised = |wanted: &str| {
        fetched
            .iter()
            .filter(|request| request.url.path() == wanted)
            .map(|request| request.headers.contains_key("authorization"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        authorised("/robots.txt"),
        [true],
        "robots.txt on the credentials' host must get them, as a page there does"
    );
    assert_eq!(
        authorised("/rules.txt"),
        [false],
        "the hop to another host must not carry the previous host's credentials"
    );
    assert_eq!(
        urls.paths(),
        ["/", "/open"],
        "the rules behind the off-site redirect must apply"
    );
    Ok(())
}

/// A password no real account has, different on every run, and the
/// `Authorization` value basic authentication sends for `reader` with it.
fn generated_sign_in() -> (String, String) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let password = format!("pw-generated-{nanos}");
    let signed = format!("Basic {}", BASE64.encode(format!("reader:{password}")));
    (password, signed)
}

/// Mounts the site both sign-in tests crawl on `server`: `/` linking to
/// `/private` and `/open`, served only to a request carrying `signed`, and a
/// 401 for anything else, `robots.txt` included.
async fn signed_in_site(server: &MockSite, signed: &str) {
    Mock::given(method("GET"))
        .and(path("/"))
        .and(header("authorization", signed))
        .respond_with(html(r#"<a href="/private">p</a><a href="/open">o</a>"#))
        .mount(server)
        .await;
    for page in ["/private", "/open"] {
        Mock::given(method("GET"))
            .and(path(page))
            .and(header("authorization", signed))
            .respond_with(html("<title>page</title>"))
            .mount(server)
            .await;
    }
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(10)
        .mount(server)
        .await;
}

/// Proves `robots.txt` on the origin a start URL signs in to is fetched
/// signed in, as a browser's request to that origin would be, and its rules
/// are obeyed.
///
/// The site refuses every request without the sign-in, `robots.txt`
/// included, and a `robots.txt` that cannot be read allows everything: a
/// fetch without the sign-in would let the crawl into `/private`.
#[tokio::test]
async fn robots_txt_is_fetched_with_the_sign_in_its_origin_has() -> Result<()> {
    let (password, signed) = generated_sign_in();
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .and(header("authorization", signed.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_string(RULES))
        .mount(&server)
        .await;
    signed_in_site(&server, &signed).await;

    let urls = Urls::default();
    let start = format!("http://reader:{password}@{}/", server.address());
    let crawler = Crawler::builder(LinkSpider::new(&[start])?)
        .settings(settings())
        .pipeline(urls.clone())
        .build()?;
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let fetched = server.received_requests().await.unwrap_or_default();
    let unsigned: Vec<String> = fetched
        .iter()
        .filter(|request| {
            request
                .headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                != Some(signed.as_str())
        })
        .map(|request| request.url.path().to_owned())
        .collect();
    assert!(
        unsigned.is_empty(),
        "every request to the signed-in origin, robots.txt included, must carry its sign-in; \
         these did not: {unsigned:?}"
    );
    assert_eq!(
        urls.paths(),
        ["/", "/open"],
        "the rules only a signed-in robots.txt fetch can read must keep the crawl out of /private"
    );
    Ok(())
}

/// Proves a `robots.txt` redirect from the origin a start URL signs in to,
/// to another origin, is followed without the sign-in, and the rules found
/// there still apply.
///
/// The other origin is another server, on another port of the same host: the
/// sign-in is for one exact origin, and a port is part of it.
#[tokio::test]
async fn a_robots_txt_redirect_to_another_origin_does_not_carry_the_sign_in() -> Result<()> {
    let (password, signed) = generated_sign_in();
    let rules = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/rules.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RULES))
        .mount(&rules)
        .await;
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .and(header("authorization", signed.as_str()))
        .respond_with(
            ResponseTemplate::new(301)
                .insert_header("location", format!("{}/rules.txt", rules.uri()).as_str()),
        )
        .mount(&server)
        .await;
    signed_in_site(&server, &signed).await;

    let urls = Urls::default();
    let start = format!("http://reader:{password}@{}/", server.address());
    let crawler = Crawler::builder(LinkSpider::new(&[start])?)
        .settings(settings())
        .pipeline(urls.clone())
        .build()?;
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let hop = rules.received_requests().await.unwrap_or_default();
    assert_eq!(
        hop.iter()
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>(),
        ["/rules.txt"],
        "the redirect of robots.txt must have been followed to the other origin"
    );
    assert!(
        hop.iter()
            .all(|request| !request.headers.contains_key("authorization")),
        "the hop to another origin must not carry the sign-in of the origin it left"
    );
    assert_eq!(
        urls.paths(),
        ["/", "/open"],
        "the rules behind the redirect must apply"
    );
    Ok(())
}

/// Proves every `robots.txt` fetch that ends in a response counts in
/// `robotstxt/response_status_count/<code>` by that response's status, a 200
/// as much as a 404 or a 503, and that one ending in no response counts as an
/// error and under no status.
///
/// The counter's help says "by HTTP status code", but it was written only in
/// the arm for a response that was not a success, so a crawl whose every
/// `robots.txt` answered 200 showed none. Five origins, each its own server:
/// rules (200), none (404), a server error (503, retried), a `robots.txt`
/// slower than the download timeout, and a redirect to rules, which counts
/// under the status it ends in and not the 301.
#[tokio::test(flavor = "multi_thread")]
async fn every_robots_txt_response_counts_by_its_status() -> Result<()> {
    let robots = [
        ResponseTemplate::new(200).set_body_string(RULES),
        ResponseTemplate::new(404),
        ResponseTemplate::new(503),
        ResponseTemplate::new(200)
            .set_body_string(RULES)
            .set_delay(std::time::Duration::from_secs(3)),
    ];
    let mut servers = Vec::new();
    for answer in robots {
        let server = MockSite::start().await;
        Mock::given(method("GET"))
            .and(path("/robots.txt"))
            .respond_with(answer)
            .mount(&server)
            .await;
        servers.push(server);
    }
    let moved = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/rules.txt"))
        .mount(&moved)
        .await;
    Mock::given(method("GET"))
        .and(path("/rules.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RULES))
        .mount(&moved)
        .await;
    servers.push(moved);
    for server in &servers {
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html("<title>Home</title>"))
            .mount(server)
            .await;
    }
    let seeds: Vec<String> = servers.iter().map(|server| server.uri()).collect();

    let crawler = Crawler::builder(LinkSpider::new(seeds.as_slice())?)
        .settings(Settings {
            download_timeout_secs: 1,
            ..settings()
        })
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let statuses: Vec<(String, usize)> = stats
        .snapshot()
        .into_keys()
        .filter_map(|key| {
            let code = key.strip_prefix("robotstxt/response_status_count/")?;
            Some((code.to_owned(), count(&stats, &key)))
        })
        .collect();
    assert_eq!(
        statuses,
        [
            ("200".to_owned(), 2),
            ("404".to_owned(), 1),
            ("503".to_owned(), 1)
        ],
        "each robots.txt fetch that ends in a response counts once, by the status it ends in, \
         a 200 included"
    );
    assert_eq!(count(&stats, "robotstxt/request_count"), 5);
    assert_eq!(count(&stats, "robotstxt/response_count"), 4);
    assert_eq!(
        count(&stats, "robotstxt/error_count"),
        1,
        "the robots.txt that timed out has no status and is an error"
    );
    assert_eq!(count(&stats, "robotstxt/redirect_loop"), 0);
    assert_eq!(
        count(&stats, "robotstxt/forbidden_undecided"),
        1,
        "the 503 disallows its page"
    );
    assert_eq!(
        count(&stats, "robotstxt/unreachable_allowed"),
        1,
        "the timed-out origin, where nothing answered, is allowed without rules"
    );
    #[cfg(feature = "prometheus")]
    {
        let mismatches = scratchy::metrics::breakdown_mismatches(&stats.snapshot());
        assert!(mismatches.is_empty(), "{mismatches:?}");
    }
    Ok(())
}

/// A request's path and its `crawl_delay_ms` meta value.
type Delay = (String, Option<u64>);

/// What a downloader middleware after the robots middleware saw of each
/// request's `Crawl-delay`.
#[derive(Default, Clone)]
struct Delays(Arc<Mutex<Vec<Delay>>>);

#[async_trait]
impl DownloaderMiddleware for Delays {
    fn name(&self) -> &str {
        "delays"
    }
    async fn process_request(&self, request: Request, _spider: &dyn Spider) -> Result<RequestFlow> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push((
            request.url.path().to_owned(),
            request.meta_value::<u64>(CRAWL_DELAY_KEY),
        ));
        Ok(RequestFlow::Continue(request))
    }
}

/// Proves a site's `robots.txt` `Crawl-delay` reaches the downloader on
/// every page the crawl fetches from it, through the chain, as the delay
/// its per-host slot keeps, and not on the `robots.txt` fetch itself.
#[tokio::test]
async fn the_crawl_delay_reaches_the_downloader_with_every_page() -> Result<()> {
    let server = MockSite::start().await;
    Mock::given(method("GET"))
        .and(path("/robots.txt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("User-agent: *\nCrawl-delay: 0.05\n"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(html(r#"<a href="/a">a</a>"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/a"))
        .respond_with(html("<title>a</title>"))
        .mount(&server)
        .await;

    let delays = Delays::default();
    let crawler = Crawler::builder(LinkSpider::new(&[server.uri()])?)
        .settings(settings())
        .downloader_middleware(delays.clone())
        .build()?;
    let stats = crawler.stats();
    tokio::time::timeout(DEADLINE, crawler.run())
        .await
        .map_err(|_| Error::other("the crawl hung"))??;

    let mut seen = delays
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    seen.sort();
    assert_eq!(
        seen,
        [
            ("/".to_owned(), Some(50)),
            ("/a".to_owned(), Some(50)),
            ("/robots.txt".to_owned(), None),
        ]
    );
    assert_eq!(
        stats.get_int(CRAWL_DELAY_ASKED),
        50,
        "the longest Crawl-delay asked"
    );
    Ok(())
}
