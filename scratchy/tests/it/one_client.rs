//! Every client the downloader makes carries the program's configuration,
//! and no other code builds a client.
//!
//! # Why this file exists
//!
//! `HttpDownloader::with_client` took a finished `reqwest::Client`. A request
//! naming a proxy in its meta got a client the downloader built itself from
//! the settings, so everything the program had configured on its own client
//! was dropped for proxied requests alone: a default header reached a direct
//! request and not the same request through a proxy, and custom TLS roots,
//! client certificates, `https_only` and the redirect policy went the same
//! way. The documentation recommended `with_client` for exactly proxies and
//! TLS. `with_redirects` was split the same way: its proxied clients never
//! followed a redirect.
//!
//! The downloader now takes the program's configuration as a function over a
//! `reqwest::ClientBuilder` and applies it in the one routine that builds
//! every client, `ClientRecipe::client` in `downloader/http.rs`. This file
//! holds that in place from both sides:
//!
//! * the fetch tests build a downloader whose configuration a local server
//!   can see, a default header and a redirect policy, and send a request down
//!   every path a client comes from: the shared client, a proxy's client, a
//!   second proxy's, and clients rebuilt after the proxy cache evicted them;
//! * the scan reads every workspace member's `src` but those [`NOT_SCANNED`]
//!   names for any other construction
//!   of a client, which would be a second recipe free to drift from the one,
//!   and holds every builder it allows to stating its redirect policy
//!   (`unstated_redirects`), passing through `scratchy::hermetic::guard`
//!   (`unguarded`), which in a test build lets it resolve loopback names
//!   only, and sitting in a file that asks `scratchy::hermetic::refuse_ip` of
//!   a request's host (`unchecked_sends`), since an address is never
//!   resolved;
//! * every workspace crate's tests are built with that `hermetic` feature,
//!   through a dev-dependency on `crawl` (`every_crate_s_tests_are_hermetic`),
//!   and a downloader built so refuses a real host, by name or by address
//!   (`a_test_build_refuses_a_real_host`).
//!
//! # What the scan cannot see
//!
//! A constructor reached under a name it does not know, such as `Client`
//! imported as something else or `<Client as Default>::default()`, and a
//! client another crate builds inside itself (the Google Cloud Storage feed
//! has one, which uploads the export and fetches no page).

use crate::source;
use crate::wait;
use scratchy::mock_site::MockSite;

use anyhow::{Context as _, ensure};
use scratchy::downloader::http::MAX_PROXY_CLIENTS;
use scratchy::prelude::*;
use scratchy::request::PROXY_KEY;
use reqwest::header::{HeaderMap, HeaderValue};
use source::{NotScanned, Token, enclosing_function, is_at, render, workspace_sources};

/// The workspace directories this scan does not read, each with why; every
/// other member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];
use wiremock::matchers::path_regex;
use wiremock::{Mock, ResponseTemplate};

/// The header the program's configuration adds to every request.
const HEADER: &str = "x-configured-by-program";

/// The value it gives that header.
const VALUE: &str = "yes";

/// A program's own client options, each one a local server can see: a
/// default header, and a redirect policy that follows redirects where the
/// crawl's follows none.
fn program(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let mut headers = HeaderMap::new();
    headers.insert(HEADER, HeaderValue::from_static(VALUE));
    builder
        .default_headers(headers)
        .redirect(reqwest::redirect::Policy::limited(2))
}

/// A server that answers `…/hop` with a redirect to `…/landed` beside it, and
/// `…/landed` with a page. It serves any host a request names, so it is a
/// site and an HTTP proxy at once: a proxied request names the absolute URL
/// of a site whose host does not resolve.
async fn site() -> MockSite {
    let server = MockSite::start().await;
    Mock::given(path_regex("/hop$"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "landed"))
        .mount(&server)
        .await;
    Mock::given(path_regex("/landed$"))
        .respond_with(ResponseTemplate::new(200).set_body_string("landed"))
        .mount(&server)
        .await;
    server
}

/// One way a request reaches a site: through no proxy or through one.
struct Row {
    /// What the failure calls it.
    name: String,
    /// The proxy named in request meta, if any.
    proxy: Option<String>,
    /// The origin the request is for.
    origin: String,
    /// The first segment of the path, unique to the row, so the server's
    /// record of it is told apart from every other row's.
    slug: String,
    /// The server that receives it: the site, or the proxy.
    server: usize,
}

/// Fetches `…/hop` for `row` and returns what was lost on the way: the
/// redirect not followed, or the header missing from a request the server
/// received. `header` is whether the downloader was configured with it.
async fn problems(
    downloader: &HttpDownloader,
    servers: &[MockSite],
    row: &Row,
    header: bool,
) -> anyhow::Result<Vec<String>> {
    let mut request = Request::get(&format!("{}/{}/hop", row.origin, row.slug))?;
    if let Some(proxy) = &row.proxy {
        request = request.with_meta(PROXY_KEY, proxy)?;
    }
    let what = format!("the download {}", row.name);
    let response = wait::within(&what, downloader.fetch(&request))
        .await?
        .with_context(|| format!("fetching {}", row.name))?;
    let mut lost = Vec::new();
    if response.status != 200 || !response.url.path().ends_with("/landed") {
        lost.push(format!(
            "{}: the redirect policy was lost: `/{}/hop` answered {} at `{}` where the redirect \
             to `landed` should have been followed",
            row.name,
            row.slug,
            response.status,
            response.url.path()
        ));
    }
    let server = servers.get(row.server).context("a row names no server")?;
    let prefix = format!("/{}/", row.slug);
    let received = server.received_requests().await.unwrap_or_default();
    let mine: Vec<_> = received
        .iter()
        .filter(|seen| seen.url.path().starts_with(&prefix))
        .collect();
    if mine.is_empty() {
        lost.push(format!("{}: the server received nothing", row.name));
    }
    for seen in mine {
        let carried = seen
            .headers
            .get(HEADER)
            .and_then(|value| value.to_str().ok());
        if header && carried != Some(VALUE) {
            lost.push(format!(
                "{}: `{}` arrived without the `{HEADER}: {VALUE}` header the program configured \
                 its client with",
                row.name,
                seen.url.path()
            ));
        }
    }
    Ok(lost)
}

/// Every path a request's client comes from, over the servers `site()` made:
/// server 0 is the site and the first proxy, server 1 the second proxy.
fn rows(servers: &[MockSite]) -> anyhow::Result<Vec<Row>> {
    let [first, second] = servers else {
        anyhow::bail!("the rows need two servers");
    };
    let proxied = |name: &str, proxy: String, slug: String, server: usize| Row {
        name: name.to_owned(),
        proxy: Some(proxy),
        origin: format!("http://{slug}.invalid"),
        slug,
        server,
    };
    let mut rows = vec![
        Row {
            name: "direct".to_owned(),
            proxy: None,
            origin: first.uri(),
            slug: "direct".to_owned(),
            server: 0,
        },
        proxied("through a proxy", first.uri(), "first-proxy".to_owned(), 0),
        proxied(
            "through a second proxy",
            second.uri(),
            "second-proxy".to_owned(),
            1,
        ),
    ];
    // Twice as many proxies as the cache holds, twice over. Every client built
    // once the cache is full is built after an eviction, and on the second
    // pass at least all but `MAX_PROXY_CLIENTS` of them are rebuilds of a
    // client the cache evicted. A proxy URL's path is not part of where it
    // connects, so each is a distinct cache entry for the same server.
    for pass in 1..=2 {
        for index in 0..MAX_PROXY_CLIENTS * 2 {
            rows.push(proxied(
                &format!("through proxy {index} of a rotating list, pass {pass}"),
                format!("{}/rotating-{index}", first.uri()),
                format!("rotating-{index}-pass-{pass}"),
                0,
            ));
        }
    }
    rows.push(proxied(
        "through the first proxy again, after the cache turned over",
        first.uri(),
        "first-proxy-again".to_owned(),
        0,
    ));
    rows.push(proxied(
        "through the second proxy again, after the cache turned over",
        second.uri(),
        "second-proxy-again".to_owned(),
        1,
    ));
    Ok(rows)
}

/// Proves every request carries what the program configured its client with,
/// whichever client sends it: the shared one, a proxy's, a second proxy's, and
/// a proxy's rebuilt after the cache evicted it.
///
/// The configuration adds a default header and follows redirects, and the
/// server sees both: the header on each request, and the second request of a
/// followed redirect. A client built from the settings alone sends neither.
#[tokio::test(flavor = "multi_thread")]
async fn every_client_carries_the_programs_configuration() -> anyhow::Result<()> {
    let servers = vec![site().await, site().await];
    let downloader = HttpDownloader::with_client_config(&Settings::default(), program)?;
    let mut lost = Vec::new();
    for row in rows(&servers)? {
        lost.extend(problems(&downloader, &servers, &row, true).await?);
    }
    ensure!(
        lost.is_empty(),
        "a request lost the program's client configuration:\n{}",
        lost.join("\n")
    );
    Ok(())
}

/// Proves a downloader from `with_redirects` follows redirects on every path,
/// a proxied one included, where its proxied clients followed none.
#[tokio::test(flavor = "multi_thread")]
async fn with_redirects_follows_redirects_through_every_client() -> anyhow::Result<()> {
    let servers = vec![site().await, site().await];
    let downloader = HttpDownloader::with_redirects(&Settings::default())?;
    let mut lost = Vec::new();
    for row in rows(&servers)? {
        lost.extend(problems(&downloader, &servers, &row, false).await?);
    }
    ensure!(
        lost.is_empty(),
        "a request was not followed through its redirect:\n{}",
        lost.join("\n")
    );
    Ok(())
}

/// Proves the crawl's own downloader follows no redirect on any path, so the
/// check above is not passing because redirects are followed everywhere.
#[tokio::test(flavor = "multi_thread")]
async fn the_crawls_downloader_follows_no_redirect_on_any_path() -> anyhow::Result<()> {
    let servers = vec![site().await, site().await];
    let downloader = HttpDownloader::new(&Settings::default())?;
    for row in rows(&servers)?.iter().take(3) {
        let lost = problems(&downloader, &servers, row, false).await?;
        ensure!(
            lost.len() == 1 && lost.iter().all(|line| line.contains("redirect policy")),
            "{}: the crawl's downloader must hand the 3xx back, and the check must say so: \
             {lost:?}",
            row.name
        );
    }
    Ok(())
}

/// Calls that build a `reqwest` client: the type (or crate) and each of its
/// functions that does.
const CONSTRUCTORS: &[(&str, &[&str])] = &[
    // `trusting`/`with_http` are not `reqwest::Client`
    // constructors — they are `client::Client`'s, and this scan has never
    // told the two apart by name (see `ALLOWED`'s `client/src/connect.rs`
    // row). They are listed so that a `cli` or `crawl` routine reaching
    // for one still has to say so here, the same as `Client::new` always
    // did: each builds a `reqwest::Client` underneath.
    (
        "Client",
        &[
            "builder",
            "new",
            "default",
            "with_http",
            "trusting",
            "pinned",
        ],
    ),
    ("ClientBuilder", &["new", "default"]),
    // `reqwest::get` builds a client of its own for the one request.
    ("reqwest", &["get"]),
];

/// Where a client may be built: the file, the function, and why.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "scratchy/src/downloader/http.rs",
        "client",
        "`ClientRecipe::client`, the one recipe every client of the downloader is built by",
    ),
    (
        "scratchy/src/hermetic.rs",
        "connect",
        "`GcsConnector`, the Google Cloud Storage feed's client in a test build only: the one \
         `object_store` would build, through `hermetic::guard`, so a test cannot reach a bucket. \
         It fetches no page, so none of the downloader's crawl configuration applies to it",
    ),
];

/// Each construction of a client in `tokens`: the index of its first token
/// and the call as written.
fn constructions(tokens: &[Token]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let Some(word) = token.word() else {
            continue;
        };
        let Some((_, functions)) = CONSTRUCTORS.iter().find(|(named, _)| *named == word) else {
            continue;
        };
        if is_at(tokens, at + 1, ":")
            && is_at(tokens, at + 2, ":")
            && let Some(function) = tokens.get(at + 3).and_then(Token::word)
            && functions.contains(&function)
            && is_at(tokens, at + 4, "(")
        {
            found.push((at, render(&tokens[at..at + 5])));
        }
    }
    found
}

/// Why the builder a construction at `at` starts leaves its redirect policy
/// to `reqwest`'s default, or `None` when it states one, or when `call` is
/// no builder.
///
/// The default follows up to ten redirects, and follows a `303` to any
/// change (and a `301` or `302` to a `POST`) with a `GET`: the service
/// API's client read the unchanged record the `GET` fetched as the answer
/// to its `PATCH`. A
/// builder states its policy with `.redirect(..)` in the routine that makes
/// it.
fn unstated_redirects(tokens: &[Token], at: usize, call: &str) -> Option<String> {
    let (start, end) = builder_routine(tokens, at, call)?;
    let states = (start..end.saturating_sub(2)).any(|index| {
        is_at(tokens, index, ".")
            && is_at(tokens, index + 1, "redirect")
            && is_at(tokens, index + 2, "(")
    });
    (!states).then(|| {
        format!(
            "builds a client with `{call}` and never says `.redirect(..)`; reqwest's default \
             follows redirects, turning a PATCH answered 303 into a GET, so state the \
             policy where the client is built"
        )
    })
}

/// Why the builder a construction at `at` starts never passes through
/// `scratchy::hermetic::guard`, or `None` when it does, or when `call` is no
/// builder.
///
/// In a test build the guard makes the client resolve loopback names only;
/// a builder without it lets a test that names a real host reach it.
fn unguarded(tokens: &[Token], at: usize, call: &str) -> Option<String> {
    let (start, end) = builder_routine(tokens, at, call)?;
    let guarded = (start..end.saturating_sub(1))
        .any(|index| is_at(tokens, index, "guard") && is_at(tokens, index + 1, "("));
    (!guarded).then(|| {
        format!(
            "builds a client with `{call}` and never passes it through \
             `scratchy::hermetic::guard`, so a test through it can reach the network; guard the \
             builder where the client is built"
        )
    })
}

/// Why the file a builder construction at `at` is in never asks
/// `scratchy::hermetic::refuse_ip`, or `None` when it does, or when `call` is
/// no builder.
///
/// The resolver `guard` installs judges a name, but an address written as
/// an IP literal is never resolved: the code that sends through the client,
/// beside where it is built, asks `refuse_ip` of each request's host.
fn unchecked_sends(tokens: &[Token], at: usize, call: &str) -> Option<String> {
    builder_routine(tokens, at, call)?;
    let checks = (0..tokens.len().saturating_sub(1))
        .any(|index| is_at(tokens, index, "refuse_ip") && is_at(tokens, index + 1, "("));
    (!checks).then(|| {
        format!(
            "builds a client with `{call}`, and nothing in the file asks \
             `scratchy::hermetic::refuse_ip` of a request's host, so a test through it can reach \
             an address off the machine, which no resolver is asked about; ask it where the \
             client sends"
        )
    })
}

/// The token range of the routine around a builder construction at `at`,
/// or `None` when `call` is no builder.
fn builder_routine(tokens: &[Token], at: usize, call: &str) -> Option<(usize, usize)> {
    let builder = call.ends_with("builder(") || call.starts_with("ClientBuilder::");
    if !builder {
        return None;
    }
    let (_, start, end) = source::functions(tokens)
        .into_iter()
        .filter(|(_, start, end)| *start < at && at < *end)
        .max_by_key(|(_, start, _)| *start)?;
    Some((start, end))
}

/// Proves no code in a scanned member's `src` builds a client outside the
/// downloader's one recipe, and that the recipe still builds one.
///
/// A second place that builds a client is a second recipe: a client from it
/// lacks whatever the program configured, which is how proxied requests lost
/// it.
#[test]
fn no_code_builds_a_client_outside_the_one_recipe() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for file in workspace_sources(NOT_SCANNED)? {
        for (at, call) in constructions(&file.tokens) {
            let function = enclosing_function(&file.tokens, at).unwrap_or("");
            let allowed = ALLOWED
                .iter()
                .position(|(path, named, _)| *path == file.path && *named == function);
            if let Some(index) = allowed {
                used[index] = true;
                for problem in [
                    unstated_redirects(&file.tokens, at, &call),
                    unguarded(&file.tokens, at, &call),
                    unchecked_sends(&file.tokens, at, &call),
                ]
                .into_iter()
                .flatten()
                {
                    problems.push(format!("{}:{} {problem}", file.path, file.tokens[at].line));
                }
            } else {
                problems.push(format!(
                    "{}:{} builds a client with `{call}` in `{function}`. Every client comes \
                     from `ClientRecipe::client` in `crawl/src/downloader/http.rs`, which \
                     applies the program's configuration; build it there, or add a row to \
                     `ALLOWED` saying why this one needs none of it",
                    file.path, file.tokens[at].line
                ));
            }
        }
    }
    for ((path, function, why), used) in ALLOWED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "{path}: `{function}` ({why}) builds no client any more; remove its row or \
                 point it at the routine that does"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves the scan finds each way it knows to build a client, and nothing in
/// a comment, a string or a test.
#[test]
fn the_client_scan_finds_each_way_to_build_a_client() -> anyhow::Result<()> {
    let fixture = r#"
        // Client::builder() in a comment is not code.
        fn make() {
            let a = reqwest::Client::builder().build();
            let b = Client::new();
            let c = ClientBuilder::default();
            let d = reqwest::get(url);
            let e = "Client::new()";
            let f = NotAClient::new();
        }
        #[cfg(test)]
        mod tests {
            fn built_in_a_test() { let g = Client::new(); }
        }
    "#;
    let tokens = source::tokens(fixture)?;
    let found: Vec<String> = constructions(&tokens)
        .into_iter()
        .map(|(_, call)| call)
        .collect();
    assert_eq!(
        found,
        [
            "Client::builder(",
            "Client::new(",
            "ClientBuilder::default(",
            "reqwest::get(",
        ]
    );
    Ok(())
}

/// Proves the redirect check tells a builder that states its policy from
/// one that leaves it to `reqwest`, and leaves a call that is no builder
/// alone.
#[test]
fn the_redirect_check_finds_a_builder_that_states_no_policy() -> anyhow::Result<()> {
    let fixture = r"
        fn silent() { let a = reqwest::Client::builder().timeout(t).build(); }
        fn stated() { let b = reqwest::Client::builder().redirect(Policy::none()).build(); }
        fn plain() { let c = Client::new(); }
    ";
    let tokens = source::tokens(fixture)?;
    let found: Vec<(String, bool)> = constructions(&tokens)
        .into_iter()
        .map(|(at, call)| {
            let flagged = unstated_redirects(&tokens, at, &call).is_some();
            (call, flagged)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("Client::builder(".to_owned(), true),
            ("Client::builder(".to_owned(), false),
            ("Client::new(".to_owned(), false),
        ]
    );
    Ok(())
}

/// Proves the guard check tells a builder that passes through
/// `hermetic::guard` from one that does not.
#[test]
fn the_guard_check_finds_a_builder_left_unguarded() -> anyhow::Result<()> {
    let fixture = r"
        fn open() { let a = reqwest::Client::builder().build(); }
        fn closed() { let b = scratchy::hermetic::guard(reqwest::Client::builder()).build(); }
        fn plain() { let c = Client::new(); }
    ";
    let tokens = source::tokens(fixture)?;
    let found: Vec<(String, bool)> = constructions(&tokens)
        .into_iter()
        .map(|(at, call)| {
            let flagged = unguarded(&tokens, at, &call).is_some();
            (call, flagged)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("Client::builder(".to_owned(), true),
            ("Client::builder(".to_owned(), false),
            ("Client::new(".to_owned(), false),
        ]
    );
    Ok(())
}

/// Proves the send check tells a file that asks `hermetic::refuse_ip` of
/// its requests from one that does not.
#[test]
fn the_send_check_finds_a_file_that_never_refuses_an_address() -> anyhow::Result<()> {
    let open = source::tokens(
        "fn build() { let a = guard(reqwest::Client::builder()).build(); }\n\
         fn send(c: &Client) { c.get(url).send(); }",
    )?;
    let closed = source::tokens(
        "fn build() { let a = guard(reqwest::Client::builder()).build(); }\n\
         fn send(c: &Client) { scratchy::hermetic::refuse_ip(host)?; c.get(url).send(); }",
    )?;
    let flagged = |tokens: &[Token]| -> Vec<bool> {
        constructions(tokens)
            .into_iter()
            .map(|(at, call)| unchecked_sends(tokens, at, &call).is_some())
            .collect()
    };
    assert_eq!(flagged(&open), [true]);
    assert_eq!(flagged(&closed), [false]);
    Ok(())
}

/// The `[dependencies]` and `[dev-dependencies]` tables of a manifest,
/// each by name.
fn dependency_tables(manifest: &toml::Table) -> [Option<&toml::Table>; 2] {
    ["dependencies", "dev-dependencies"]
        .map(|table| manifest.get(table).and_then(toml::Value::as_table))
}

/// Proves every workspace crate that reaches `crawl`, directly or through
/// another member, builds its tests with `crawl`'s `hermetic` feature: a
/// dev-dependency on `crawl` naming it.
///
/// Cargo turns a dev-dependency's features on only for the crate's own
/// tests (and a binary built beside them), so this is how a test build
/// resolves loopback names alone while `cargo build` does not. A crate
/// without the line would run its tests against the real network, and
/// nothing else would say so.
#[test]
fn every_crate_s_tests_are_hermetic() -> anyhow::Result<()> {
    let root = source::workspace_root();
    let mut manifests = Vec::new();
    for member in source::members()? {
        let path = root.join(&member).join("Cargo.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let manifest: toml::Table = text
            .parse()
            .with_context(|| format!("parsing {}", path.display()))?;
        let name = manifest
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml::Value::as_str)
            .with_context(|| format!("{member}/Cargo.toml names no package"))?
            .to_owned();
        manifests.push((member, name, manifest));
    }
    // The members that reach `crawl`: `crawl`, and each that depends on one
    // that does, until no more are found.
    let mut reaching = std::collections::BTreeSet::from(["scratchy".to_owned()]);
    loop {
        let before = reaching.len();
        for (_, name, manifest) in &manifests {
            let depends = dependency_tables(manifest)
                .into_iter()
                .flatten()
                .any(|table| table.keys().any(|dep| reaching.contains(dep)));
            if depends {
                reaching.insert(name.clone());
            }
        }
        if reaching.len() == before {
            break;
        }
    }
    let mut problems = Vec::new();
    for (member, name, manifest) in &manifests {
        if !reaching.contains(name) {
            continue;
        }
        let [_, dev] = dependency_tables(manifest);
        let hermetic = dev
            .and_then(|dev| dev.get("scratchy"))
            .and_then(|crawl| crawl.get("features"))
            .and_then(toml::Value::as_array)
            .is_some_and(|features| {
                features
                    .iter()
                    .any(|feature| feature.as_str() == Some("hermetic"))
            });
        if !hermetic {
            problems.push(format!(
                "{member}/Cargo.toml: `{name}` reaches `crawl`, and its [dev-dependencies] has \
                 no `crawl = {{ workspace = true, features = [\"hermetic\"] }}`, so its tests \
                 resolve real hosts; add the line"
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Proves a downloader in a test build refuses a real host before any
/// connection, saying a test tried to reach the network: a name, which its
/// resolver refuses, and an address, which no resolver is asked about,
/// sent directly, through a proxy, or reached by a redirect the client
/// follows itself.
#[tokio::test]
async fn a_test_build_refuses_a_real_host() -> anyhow::Result<()> {
    // Checked first: without the feature, the fetches below would go out.
    ensure!(
        scratchy::HERMETIC,
        "crawl's integration tests must be built with its `hermetic` feature"
    );
    let downloader = HttpDownloader::new(&Settings::default())?;
    for url in [
        "http://example.com/",
        "http://203.0.113.7/",
        "http://[2001:db8::1]/",
    ] {
        refused(&downloader, &Request::get(url)?, url).await?;
    }
    let proxied =
        Request::get("http://127.0.0.1:9/")?.with_meta(PROXY_KEY, &"http://203.0.113.7:3128")?;
    refused(&downloader, &proxied, "a proxy at 203.0.113.7").await?;
    // A client that follows redirects itself refuses a hop to an address,
    // which never comes back through `fetch`.
    let server = MockSite::start().await;
    Mock::given(path_regex("/away$"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "http://203.0.113.7/"))
        .mount(&server)
        .await;
    let following = HttpDownloader::with_redirects(&Settings::default())?;
    let hop = Request::get(&format!("{}/away", server.uri()))?;
    refused(&following, &hop, "a redirect to 203.0.113.7").await?;
    Ok(())
}

/// Fails unless `downloader` refuses `request`, saying a test tried to
/// reach the network; `what` names the case.
async fn refused(downloader: &HttpDownloader, request: &Request, what: &str) -> anyhow::Result<()> {
    let fetched = wait::within("the refusal", downloader.fetch(request)).await?;
    let Err(err) = fetched else {
        anyhow::bail!("{what} must be refused in a test build");
    };
    let mut chain = Vec::new();
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&err);
    while let Some(current) = cause {
        chain.push(current.to_string());
        cause = current.source();
    }
    ensure!(
        chain
            .iter()
            .any(|message| message.contains("a test tried to reach the network")),
        "{what}: the refusal must say why: {chain:?}"
    );
    Ok(())
}
