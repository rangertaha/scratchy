//! Ready-made spiders.
//!
//! Most users write their own `Spider` (see `spider.rs`), but a few generic
//! ones are useful as-is and as worked examples. Each lives in its own
//! submodule; the names a caller is likely to want are re-exported here so
//! `scratchy::spiders::LinkSpider` works without naming the submodule.
//!
//! This file is a `mod.rs`: Rust treats `spiders/mod.rs` as the body of the
//! `spiders` module and each `pub mod` line below as a child module read
//! from a sibling file in the same directory.
//!
//! There are three. `link` is the generic link-following spider the
//! command-line tool runs when no custom spider is given: it follows
//! everything and decides nothing. `rule` is the one for a crawl that wants
//! different things from different links — the equivalent of Scrapy's
//! `CrawlSpider` — and is where a hand-written `parse` goes when it starts
//! growing an `if` per kind of link. `meta` records the structured metadata
//! each page publishes about itself and follows what a `LinkExtractor`
//! allows.

/// A spider that follows links and records every page it visits.
pub mod link;
/// A spider that records the structured metadata of every page it visits.
pub mod meta;
/// A spider whose crawl is described by a list of rules.
pub mod rule;

// Re-exports: the types are defined in the submodules; this only shortens
// the path callers use to reach them.
pub use link::{LinkSpider, PageItem};
pub use meta::MetaSpider;
pub use rule::{Callback, Rule, RuleSpider, RuleSpiderBuilder};

#[cfg(test)]
mod tests {
    use super::{LinkSpider, MetaSpider, RuleSpider};
    use crate::spider::Spider;

    /// Proves the three ready-made spiders stay on the same sites when given
    /// the same seeds.
    ///
    /// Each derives its default `allowed_domains` from its seeds, and each
    /// used to do so with its own copy of the rule. A copy that drifts, by
    /// gaining a fix the others lack, makes two spiders pointed at the same
    /// URLs crawl different sites with no error anywhere. The seeds are the
    /// awkward ones, because that is where a differing copy differs: one
    /// host under two ports, schemes and cases, a Unicode host in two cases,
    /// an IP literal, and a seed with no host.
    ///
    /// It lives here, beside all three spiders, rather than in any one of
    /// them. A new spider that derives its domains from its seeds belongs in
    /// this test too; that is what stops its copy drifting.
    #[test]
    fn the_spiders_derive_the_same_allowed_domains_from_the_same_seeds() -> crate::Result<()> {
        const SEEDS: [&str; 7] = [
            "https://b.test:8443/x",
            "http://B.TEST/",
            "mailto:someone@c.test",
            "https://ПРИМЕР.test/",
            "https://пример.test/a",
            "http://[::1]:8080/",
            "https://a.test/",
        ];

        let link = LinkSpider::new(&SEEDS)?.allowed_domains();
        let meta = MetaSpider::new(&SEEDS)?.allowed_domains();
        let rule = RuleSpider::builder("rule")
            .start_urls(SEEDS)?
            .build()?
            .allowed_domains();

        assert!(
            !link.is_empty(),
            "the seeds have hosts, so an empty list means LinkSpider derived nothing"
        );
        assert_eq!(
            link, meta,
            "LinkSpider and MetaSpider derive different allowed domains from the same seeds; \
             one of them is not using host::default_allowed_domains"
        );
        assert_eq!(
            link, rule,
            "LinkSpider and RuleSpider derive different allowed domains from the same seeds; \
             one of them is not using host::default_allowed_domains"
        );
        Ok(())
    }
}
