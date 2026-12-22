//! `scratchy::discover` on fixed pages: the feeds a page advertises,
//! resolved and deduplicated, and what a hostile page costs; which
//! addresses read like an article's, which section an address is filed
//! under and whether it is a live blog's; and which links sit in a page's
//! chrome.

use std::fmt::Write as _;

use anyhow::{Result, ensure};
use scratchy::discover::{
    MAX_FEEDS, article_like, feeds, in_navigation, is_live_name, live_segment, section_of,
};
use scratchy::reexports::scraper::{Html, Selector};
use scratchy::reexports::url::Url;

fn page() -> Result<Url> {
    Ok(Url::parse("https://news.example/section/")?)
}

/// Two feed links and a stylesheet give exactly the two feeds, absolute.
#[test]
fn a_page_with_two_feeds_and_a_stylesheet_gives_the_two_feeds() -> Result<()> {
    let html = r#"<html><head>
        <link rel="stylesheet" href="/a.css">
        <link rel="alternate" type="application/rss+xml" href="/feed.xml">
        <link rel="ALTERNATE" type="application/atom+xml; charset=utf-8"
              href="atom.xml">
        <link rel="alternate" type="text/html" href="/fr/">
        <link rel="alternate" type="application/rss+xml" href="/feed.xml">
        <link rel="alternate" type="application/feed+json" href="mailto:x@y">
        </head><body></body></html>"#;
    let found = feeds(html, &page()?);
    let found: Vec<&str> = found.iter().map(Url::as_str).collect();
    ensure!(
        found
            == [
                "https://news.example/feed.xml",
                "https://news.example/section/atom.xml"
            ],
        "got {found:?}"
    );
    Ok(())
}

/// A feed's relative `href` resolves against the page's `<base href>`, as a
/// browser resolves it, not against the page's own URL; a `<base>` inside a
/// `<template>` is no base.
///
/// Measured before: `/section/` declaring `<base href="/kept/">` gave its
/// `kept.xml` as `/section/kept.xml`.
#[test]
fn a_feed_resolves_against_the_page_base() -> Result<()> {
    let html = r#"<head><template><base href="/hidden/"></template>
        <base href="/kept/">
        <link rel="alternate" type="application/rss+xml" href="kept.xml"></head>"#;
    let found = feeds(html, &page()?);
    let found: Vec<&str> = found.iter().map(Url::as_str).collect();
    ensure!(
        found == ["https://news.example/kept/kept.xml"],
        "got {found:?}"
    );
    Ok(())
}

/// A JSON Feed is found by its media type, or by `application/json` and a
/// feed-like address.
#[test]
fn json_feeds_are_found() -> Result<()> {
    let html = r#"<link rel="alternate" type="application/feed+json" href="/a.json">
        <link rel="alternate" type="application/json" href="/feed.json">
        <link rel="alternate" type="application/json" href="/data.json">"#;
    ensure!(feeds(html, &page()?).len() == 2);
    Ok(())
}

/// A megabyte of `<link>` tags yields at most the cap.
#[test]
fn a_link_flood_is_capped() -> Result<()> {
    let one = r#"<link rel="alternate" type="application/rss+xml" href="/f/1">"#;
    let flood = one.repeat((1 << 20) / one.len());
    ensure!(feeds(&flood, &page()?).len() == 1);
    let mut many = String::new();
    for n in 0..100_000 {
        write!(
            many,
            r#"<link rel="alternate" type="application/rss+xml" href="/f/{n}">"#
        )?;
    }
    ensure!(feeds(&many, &page()?).len() == MAX_FEEDS);
    Ok(())
}

/// Malformed, truncated, empty and non-HTML input never panics.
#[test]
fn malformed_input_gives_nothing_and_does_not_panic() -> Result<()> {
    let page = page()?;
    let deep = "<div>".repeat(100_000);
    let multibyte = "é".repeat(1 << 20);
    for html in [
        "",
        "<link rel=alternate type=application/rss+xml href=",
        "<link rel=\"alternate\" type=\"application/rss+xml\" href=\"http://[bad\">",
        "\u{0}\u{1}<<<>>>",
        "{\"json\": true}",
        deep.as_str(),
        multibyte.as_str(),
    ] {
        ensure!(feeds(html, &page).len() <= MAX_FEEDS);
    }
    Ok(())
}

/// The addresses of cnn.com's and www.bbc.com's articles read like
/// articles, and their sections, listings and account pages, which a
/// learn's sample once spent itself on, do not.
#[test]
fn article_addresses_are_told_from_navigation() -> Result<()> {
    for article in [
        "https://www.cnn.com/2026/11/04/politics/senate-vote-budget",
        "https://www.cnn.com/2026/11/04/politics/senate-vote/index.html",
        "https://www.cnn.com/2026/11/story-of-the-day",
        "https://www.bbc.com/news/articles/c4g7vq2wz9xo",
        "https://www.bbc.com/sport/football/articles/c9z8y7x6w5vo",
        "https://www.bbc.com/travel/article/20261104-why-rivers-run",
        "https://news.example/world/story-12345678",
        "https://news.example/12345678",
        "https://news.example/world/2026-11-04-river-rises",
        "https://news.example/world/a-storm-moves-north-over-the-coast",
    ] {
        ensure!(article_like(&Url::parse(article)?), "{article}");
    }
    for other in [
        "https://www.cnn.com/",
        "https://www.cnn.com/us",
        "https://www.cnn.com/us/crime-and-justice",
        "https://www.cnn.com/election/2026",
        "https://www.cnn.com/politics/president-donald-trump-47",
        "https://www.cnn.com/politics/fact-check",
        "https://www.cnn.com/account/settings",
        "https://www.cnn.com/follow?iid=fw_var-nav",
        "https://www.cnn.com/subscription/all-access?redirect=%2Fwatch",
        "https://www.cnn.com/business/financial-calculators",
        "https://www.cnn.com/profiles/maribel-aber-profile",
        "https://www.cnn.com/profiles/faces-of-cnn",
        "https://www.bbc.com/news/northern_ireland",
        "https://www.bbc.com/future-planet",
        "https://www.bbc.com/news/articles",
    ] {
        ensure!(!article_like(&Url::parse(other)?), "{other}");
    }
    Ok(())
}

/// A link in the page's header, nav or footer (by tag or landmark role)
/// is in its chrome; one in its content, or in an article's own header,
/// is not.
#[test]
fn links_in_the_chrome_are_told_from_the_content() -> Result<()> {
    let html = Html::parse_document(
        r#"<html><body>
        <header><a id="logo" href="/">Home</a></header>
        <div role="navigation"><a id="menu" href="/world">World</a></div>
        <main><a id="card" href="/2026/11/04/world/story">Story</a>
          <article><header><a id="byline" href="/profiles/jane-doe">Jane</a>
          </header><nav><a id="crumb" href="/world">World</a></nav></article>
        </main>
        <footer><a id="terms" href="/terms">Terms</a></footer>
        </body></html>"#,
    );
    let anchor = |id: &str| -> Result<bool> {
        let selector =
            Selector::parse(&format!("a#{id}")).map_err(|err| anyhow::anyhow!("{err}"))?;
        let element = html
            .select(&selector)
            .next()
            .ok_or_else(|| anyhow::anyhow!("no {id}"))?;
        Ok(in_navigation(element))
    };
    for chrome in ["logo", "menu", "crumb", "terms"] {
        ensure!(anchor(chrome)?, "{chrome} is in the chrome");
    }
    for content in ["card", "byline"] {
        ensure!(!anchor(content)?, "{content} is in the content");
    }
    Ok(())
}

/// An article-like address is filed under the first segment naming a
/// section: not a date, not an article word, never the last.
#[test]
fn an_article_is_filed_under_its_section() -> Result<()> {
    for (url, section) in [
        (
            "https://cnn.example/2026/11/05/politics/a-story",
            Some("politics"),
        ),
        (
            "https://bbc.example/sport/football/articles/c0jq1x2y3zzo",
            Some("sport"),
        ),
        (
            "https://bbc.example/news/articles/c0jq1x2y3zzo",
            Some("news"),
        ),
        (
            "https://bbc.example/future/article/20261104-why-rivers-run",
            Some("future"),
        ),
        ("https://news.example/2026/11/05/a-story", None),
        ("https://news.example/story-12345", None),
        ("https://news.example/", None),
    ] {
        let parsed = Url::parse(url)?;
        ensure!(
            section_of(&parsed) == section,
            "{url}: {:?}",
            section_of(&parsed)
        );
    }
    Ok(())
}

/// A live blog's address is told by a live segment before its last; a
/// section of live pages, or a slug naming `live`, is none.
#[test]
fn a_live_blog_is_told_by_its_address() -> Result<()> {
    for (url, live) in [
        (
            "https://bbc.example/sport/football/live/cm1dwy9dzpqyt",
            Some("live"),
        ),
        (
            "https://cnn.example/2026/11/05/politics/live-news/midterms",
            Some("live-news"),
        ),
        ("https://bbc.example/live", None),
        (
            "https://news.example/2026/11/05/politics/live-music-returns",
            None,
        ),
        (
            "https://news.example/sport/football/articles/c0jq1x2y3zzo",
            None,
        ),
    ] {
        let parsed = Url::parse(url)?;
        ensure!(
            live_segment(&parsed) == live,
            "{url}: {:?}",
            live_segment(&parsed)
        );
    }
    Ok(())
}

/// Proves a name of live coverage is told by its words: a live word
/// (`live`, `live-news`), or `live` among a name's hyphenated words
/// (`/watch-live-news`), any case; a word that holds the letters
/// (`olive`, `delivery`, `lively`) is none.
#[test]
fn a_live_name_is_a_live_word_or_holds_one() {
    for name in [
        "live",
        "Live",
        "live-news",
        "liveblog",
        "watch-live-news",
        "live-tv",
    ] {
        assert!(is_live_name(name), "{name}");
    }
    for name in [
        "olive-oil",
        "delivery",
        "lively",
        "news",
        "world",
        "livestock",
    ] {
        assert!(!is_live_name(name), "{name}");
    }
}
