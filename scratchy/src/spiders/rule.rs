//! A spider driven by a list of rules rather than by hand-written branching.
//!
//! # Why this module exists
//!
//! [`LinkExtractor`](crate::linkextractor::LinkExtractor) answers "which
//! links on this page do I want?", but a
//! real crawl wants several different answers on the same page and a
//! different thing done with each: the paging links are followed and produce
//! nothing, the product links produce an item and are not followed out of,
//! the printable copies are ignored entirely.
//!
//! Written by hand in `parse`, that becomes a chain of `if` over three or
//! four extractors, and every spider grows its own slightly different copy.
//! The copies share one bug: a link that matches two of the extractors is
//! scheduled twice, once per branch, because nothing remembers that an
//! earlier branch already claimed it. The scheduler's duplicate filter hides
//! it — the second request is dropped — which is exactly why it survives:
//! the only visible symptom is a counter, and the callback the page reaches
//! is whichever branch happened to be written first, not the one meant.
//!
//! So the branching becomes data. A [`Rule`] pairs an extractor with what to
//! do about what it finds, [`RuleSpider`] holds the rules in order, and the
//! first rule whose extractor accepts a link claims it. That ordering is the
//! whole user interface: putting the narrow rule above the broad one is how
//! you say "products, then everything else", and it reads top to bottom.
//!
//! This is the equivalent of [Scrapy's
//! `CrawlSpider`](https://docs.scrapy.org/en/latest/topics/spiders.html#crawlspider)
//! and uses its vocabulary — `rules`, `callback`, `follow`,
//! `parse_start_url` — so a reader who knows Scrapy can predict what each one
//! does. The differences are noted on the items they affect.
//!
//! # How a response is handled
//!
//! Every response is sorted by the request that fetched it, because that is
//! the one thing that is still there when a request comes back from the
//! scheduler, possibly in a later run:
//!
//! | The request                                   | What runs on the page                      | Rules run? |
//! |-----------------------------------------------|--------------------------------------------|------------|
//! | was built by a rule                           | that rule's callback, if it named one      | if the rule follows |
//! | names no callback and was not built by a rule | [`parse_start_url`], if one is registered  | yes        |
//! | names a callback and was not built by a rule  | that callback                              | no         |
//!
//! The second row is the start URLs, and also any request a callback builds
//! without naming a callback; Scrapy sends both to the same place. The third
//! row is a request a callback built on purpose for one parser — a detail
//! page, an API call — and, as in Scrapy, the rules keep out of it. Running
//! them there would quietly widen a crawl every time a callback followed one
//! link by hand.
//!
//! A request naming a callback nothing is registered under is refused with
//! [`Error::Unhandled`](crate::error::Error::Unhandled): the engine keeps it
//! queued, counts it and reports the crawl as failed. `build` catches such a
//! name in a rule or a seed; this catches the name a queued request carries
//! from an earlier run, such as a callback renamed before a crawl resumed,
//! which `build` cannot see.
//!
//! # What it does not do
//!
//! No filtering of its own. Every allow/deny pattern, domain rule and CSS
//! restriction belongs to the
//! [`LinkExtractor`](crate::linkextractor::LinkExtractor) inside a rule, and
//! staying
//! on-site, depth limits and duplicate detection stay with the middlewares
//! and the scheduler, as they do for any other spider. The requests a rule
//! builds are ordinary requests: not exempt from the duplicate filter, not
//! seeds, and at whatever depth the depth middleware says. That is
//! deliberate. Each of those exemptions exists for a reason that applies to a
//! start request and not to a link, and a spider that hands them out is a
//! spider that crawls in circles.
//!
//! # Example
//!
//! Scrape every book in a shop: walk the "next" buttons, hand each book page
//! to one callback, follow nothing out of a book page.
//!
//! ```no_run
//! use scratchy::prelude::*;
//! use scratchy::spiders::{Rule, RuleSpider};
//!
//! #[derive(serde::Serialize)]
//! struct Book {
//!     title: String,
//!     price: String,
//! }
//!
//! #[tokio::main]
//! async fn main() -> scratchy::Result<()> {
//!     let spider = RuleSpider::builder("books")
//!         .start_urls(["https://books.toscrape.com/"])?
//!         // Each book's title link. Naming a callback makes a book page a
//!         // leaf: it is scraped, and its own links are not followed.
//!         .rule(
//!             Rule::new(LinkExtractor::new().restrict_css(["article.product_pod h3"])?)
//!                 .callback("book"),
//!         )
//!         // The "next" button. No callback, so the page is only walked
//!         // through, and following is on.
//!         .rule(Rule::new(LinkExtractor::new().restrict_css(["li.next"])?))
//!         .callback("book", |response| {
//!             let doc = response.html();
//!             let text = |selector: &str| -> scratchy::Result<String> {
//!                 Ok(doc
//!                     .select(&css(selector)?)
//!                     .next()
//!                     .map(|element| element.inner_text())
//!                     .unwrap_or_default())
//!             };
//!             Ok(vec![Output::item(&Book {
//!                 title: text("h1")?,
//!                 price: text("p.price_color")?,
//!             })?])
//!         })
//!         .build()?;
//!
//!     Crawler::builder(spider)
//!         .exporter(FeedExporter::stdout(JsonLinesFormat::new()))
//!         .build()?
//!         .run()
//!         .await?;
//!     Ok(())
//! }
//! ```
//!
//! # Read next
//!
//! `linkextractor.rs` for the filtering a rule delegates to, `spider.rs` for
//! the trait implemented here, `spiders/link.rs` for the simpler spider, and
//! `markup.rs` for the body guards every spider that reads pages shares.
//!
//! [`parse_start_url`]: RuleSpiderBuilder::parse_start_url

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use url::Url;

use crate::error::{Error, Result};
use crate::linkextractor::{Link, LinkExtractor};
use crate::markup;
use crate::request::{RedactedUrl, Request};
use crate::response::Response;
use crate::spider::{Output, Spider};

/// Metadata key recording whether the rules run on the page a rule's request
/// fetches.
///
/// # Why the decision travels with the request instead of being looked up
///
/// When a response comes back, the spider has to know whether the rule that
/// produced it said `follow`. Scrapy stores the rule's *index* in the request
/// and looks the rule up again on the way back. That cannot work here: the
/// scheduler can persist requests ([`Scheduler::persistent`](crate::scheduler::Scheduler::persistent)), so a crawl
/// resumed after the rule list was edited would read index `2` and find a
/// different rule, or none. A plain boolean means the same thing whenever it
/// is read back.
///
/// Its presence is also how the spider knows a rule built the request at
/// all, which is why a rule writes it even when the answer is `true`; see
/// the table in the module documentation for what an absent key means.
///
/// Deliberately not in [`PER_HOP_META`](crate::request::PER_HOP_META): a
/// product link that redirects is still a product link, so the decision has
/// to survive [`Request::reset_for_hop`].
pub const FOLLOW_KEY: &str = "rule_follow";

/// Metadata key holding the anchor text of the link a request came from.
///
/// [`Link::text`] is usually the only human-readable label an item will ever
/// have, and it lives on the *linking* page, which the callback for the
/// linked page never sees. Without this the callback would have to re-fetch
/// and re-parse the parent to recover it. Absent when the anchor had no
/// text, as for an `<area>` or an anchor wrapping only an image. The name is
/// Scrapy's, so a pipeline ported from there reads the same key.
///
/// Not in [`PER_HOP_META`](crate::request::PER_HOP_META) either, for the
/// same reason as [`FOLLOW_KEY`]: a redirect does not change what the link
/// said.
pub const LINK_TEXT_KEY: &str = "link_text";

/// Handles the responses routed to one callback name.
///
/// # Why this is a trait as well as a closure
///
/// [`RuleSpiderBuilder::callback`] takes an ordinary closure and is what most
/// spiders want: parsing a page is computation, with nothing to wait for.
/// A callback that *does* wait — looking something up in a database, calling
/// an API to enrich an item — is awkward as a closure. It would have to
/// return a future, and that future may not borrow from the closure, so
/// every call would clone the closure's state into an `async move` block
/// first. A type implementing this trait keeps its state in fields, and
/// `call` borrows them across every `.await` like any other method.
///
/// Register an implementation with [`RuleSpiderBuilder::handler`].
///
/// The signature is deliberately [`Spider::parse`]'s, so moving a branch out
/// of a hand-written `parse` and into a callback is a copy, not a rewrite.
/// `Send + Sync + 'static` for the same reason [`Spider`] demands them: the
/// engine calls callbacks from many worker tasks at once.
///
/// ```
/// use scratchy::prelude::*;
/// use scratchy::spiders::{Callback, Rule, RuleSpider};
///
/// /// Tags every product with the shop it came from.
/// struct Product {
///     shop: String,
/// }
///
/// #[async_trait]
/// impl Callback for Product {
///     async fn call(&self, response: Response) -> Result<Vec<Output>> {
///         // Anything awaited here runs on the engine's worker, so it must
///         // be genuinely asynchronous rather than a blocking call.
///         tokio::task::yield_now().await;
///         Ok(vec![Output::item(&serde_json::json!({
///             "shop": self.shop,
///             "url": response.url.as_str(),
///         }))?])
///     }
/// }
///
/// # fn main() -> scratchy::Result<()> {
/// let spider = RuleSpider::builder("shop")
///     .start_urls(["https://example.com/"])?
///     .rule(Rule::new(LinkExtractor::new().allow([r"/product/\d+"])?).callback("product"))
///     .handler("product", Product { shop: "example".to_owned() })
///     .build()?;
/// # let _ = spider;
/// # Ok(())
/// # }
/// ```
#[async_trait]
pub trait Callback: Send + Sync + 'static {
    /// Turns one response into items and further requests.
    ///
    /// The response is taken by value, as in [`Spider::parse`], so the
    /// implementation may move its body out rather than copy it.
    async fn call(&self, response: Response) -> Result<Vec<Output>>;
}

/// Adapts a plain closure to [`Callback`].
///
/// # Why a wrapper, and a second builder method, rather than a blanket impl
///
/// `impl<F: Fn(Response) -> ..> Callback for F` would let one method accept
/// both closures and trait impls, but it would cost every closure its type
/// inference. A closure's argument and return types are inferred from the
/// `Fn` bound of the function it is passed to; a function that only asks for
/// `impl Callback` has no such bound, so every closure would need
/// `|response: Response| -> Result<Vec<Output>>` written out in full.
/// [`RuleSpiderBuilder::callback`] names the `Fn` bound directly, which is
/// what lets the example in the module documentation write `|response|`.
struct FnCallback<F>(F);

#[async_trait]
impl<F> Callback for FnCallback<F>
where
    F: Fn(Response) -> Result<Vec<Output>> + Send + Sync + 'static,
{
    async fn call(&self, response: Response) -> Result<Vec<Output>> {
        // No `.await`: the closure is synchronous. `async_trait` still wraps
        // the result in a future, which resolves immediately.
        (self.0)(response)
    }
}

/// Rejects or rewrites a link a rule claimed, before it becomes a request.
///
/// A type alias only shortens the spelling. `dyn Fn` is "any closure with
/// this signature"; the `Arc` lets a cloned [`Rule`] share one closure rather
/// than needing the closure itself to be cloneable, which most are not.
type LinkPredicate = Arc<dyn Fn(Link) -> Option<Link> + Send + Sync>;

/// One rule: an extractor, plus what to do with the links it finds.
///
/// # Why the parts belong together
///
/// "Which links" and "what happens to them" are one decision. A spider
/// holding a list of extractors and a parallel list of callbacks has two
/// lists to keep in step, and nothing stops them drifting. Holding them in
/// one value means a rule can only be written whole.
///
/// Built in the same consuming-builder style as [`LinkExtractor`]:
///
/// ```
/// use scratchy::prelude::*;
/// use scratchy::spiders::Rule;
///
/// # fn main() -> scratchy::Result<()> {
/// let rule = Rule::new(LinkExtractor::new().allow([r"/product/\d+"])?)
///     .callback("product")
///     // Skip the links the site marks as not to be followed.
///     .process_link(|link| (!link.nofollow).then_some(link));
/// # let _ = rule;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Rule {
    /// Which links this rule claims.
    extractor: LinkExtractor,
    /// The callback name written onto the requests this rule makes. `None`
    /// means the pages are only walked through.
    callback: Option<String>,
    /// Whether the rules run on pages reached through this rule. `None`
    /// means "not set", resolved by [`Rule::follows`]; see [`Rule::follow`]
    /// for why the answer is deferred.
    follow: Option<bool>,
    /// Optional last say over a claimed link.
    process_link: Option<LinkPredicate>,
}

impl Rule {
    /// A rule claiming the links `extractor` accepts.
    ///
    /// With nothing else set the rule names no callback and follows, which
    /// is the "just keep walking this shape of link" rule.
    #[must_use]
    pub fn new(extractor: LinkExtractor) -> Self {
        Self {
            extractor,
            callback: None,
            follow: None,
            process_link: None,
        }
    }

    /// Routes the pages this rule reaches to the callback registered under
    /// `name`.
    ///
    /// # Why a name and not the function itself
    ///
    /// Because the request outlives the call that made it. With a persistent
    /// scheduler a request can sit on disk and be picked up by a later run;
    /// a function pointer or a boxed closure cannot be written to a database
    /// and read back, but `"product"` can. [`Request::callback`] already
    /// exists, is already serialised for exactly this reason, and is what
    /// [`Response::callback`] reads back, so a rule sets that field and the
    /// spider dispatches on it. A second mechanism — a rule index, a table
    /// keyed by URL — would be a second answer to "which parser handles this
    /// page", and the two could disagree about a request that was stored by
    /// one version of a spider and read by the next.
    ///
    /// The cost is that a typo is not a compile error, which is why
    /// [`RuleSpiderBuilder::build`] refuses a name nothing is registered
    /// under.
    #[must_use]
    pub fn callback(mut self, name: impl Into<String>) -> Self {
        self.callback = Some(name.into());
        self
    }

    /// Whether to run the rules again on the pages this rule reaches.
    ///
    /// # Why the default depends on the callback
    ///
    /// Unset, it is `true` for a rule with no callback and `false` for a
    /// rule with one. That is Scrapy's default, and it matches what the two
    /// kinds of rule are for: a rule with no callback produces nothing, so
    /// the only reason to have it is to walk through its pages, and a rule
    /// with a callback names a leaf — a product, an article — whose own links
    /// are mostly the site's navigation. Get the first wrong and paging stops
    /// after one page; get the second wrong and a product crawl becomes a
    /// crawl of the whole site through every product page's footer.
    ///
    /// It is stored as "unset" rather than resolved when called so that the
    /// answer does not depend on the order of the builder calls:
    /// `.callback("x").follow(true)` and `.follow(true).callback("x")` mean
    /// the same thing.
    #[must_use]
    pub fn follow(mut self, follow: bool) -> Self {
        self.follow = Some(follow);
        self
    }

    /// Gives a claimed link one last pass before it becomes a request.
    ///
    /// Returning `None` drops the link; returning a [`Link`] — the same one
    /// or a changed one — requests that. It is the place for the decisions a
    /// pattern cannot express, because they need the anchor text or the
    /// `nofollow` flag, or because they rewrite the URL: stripping a
    /// tracking parameter, swapping a mobile host for the desktop one. A
    /// rewritten URL is claimed too, so a later rule that matches the new
    /// URL as written on the page does not request it a second time.
    ///
    /// # Difference from Scrapy
    ///
    /// Scrapy's `process_links` receives the whole list at once, and a link
    /// it drops can still be claimed by a later rule. Here the predicate
    /// runs per link and a dropped link stays dropped: the rule whose
    /// extractor accepted it has already claimed it. That keeps "the first
    /// matching rule wins" true as written. The alternative makes a
    /// predicate that skips `nofollow` links hand every one of them to the
    /// broad rule underneath, which is the opposite of what it was written
    /// for.
    ///
    /// The closure must be `Send + Sync` because rules are shared between
    /// worker tasks.
    #[must_use]
    pub fn process_link<F>(mut self, predicate: F) -> Self
    where
        F: Fn(Link) -> Option<Link> + Send + Sync + 'static,
    {
        self.process_link = Some(Arc::new(predicate));
        self
    }

    /// Whether the rules run on pages reached through this rule, with the
    /// default from [`Rule::follow`] applied.
    #[must_use]
    pub fn follows(&self) -> bool {
        self.follow.unwrap_or(self.callback.is_none())
    }

    /// Runs the predicate, if there is one, over a link this rule claimed.
    fn process(&self, link: Link) -> Option<Link> {
        // `as_ref` borrows the `Arc` out of the `Option` rather than moving
        // it, so the rule keeps its predicate for the next link.
        match self.process_link.as_ref() {
            Some(predicate) => predicate(link),
            None => Some(link),
        }
    }

    /// Builds the request for a link this rule claimed.
    ///
    /// A plain `GET`, filtered and unmarked. It is *not* given
    /// `without_filter` or a seed mark: those belong to start requests, and a
    /// link carrying either would be fetched again every time a page linked
    /// to it, and exempted from the offsite check on its redirects.
    fn request(&self, link: Link) -> Result<Request> {
        // Struct update syntax: every field not named here is taken from the
        // request `from_url` builds, so this stays correct if `Request` grows
        // a field.
        let mut request = Request {
            callback: self.callback.clone(),
            ..Request::from_url(link.url)
        };
        request.set_meta(FOLLOW_KEY, &self.follows())?;
        if !link.text.is_empty() {
            request.set_meta(LINK_TEXT_KEY, &link.text)?;
        }
        Ok(request)
    }
}

/// Hand-written because a closure has no `Debug`. Reports whether a
/// predicate is set rather than trying to describe it, which is the part a
/// reader debugging "why did this rule not claim that link?" needs.
impl fmt::Debug for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rule")
            .field("extractor", &self.extractor)
            .field("callback", &self.callback)
            .field("follow", &self.follows())
            .field("process_link", &self.process_link.is_some())
            .finish()
    }
}

/// Collects rules, callbacks and seeds, and checks they agree.
///
/// # Why construction is a separate type
///
/// [`RuleSpiderBuilder::build`] is where a rule naming a callback that was
/// never registered is caught. If the builder methods lived on
/// [`RuleSpider`] itself, that check would be skippable — and skipping it
/// costs a silent crawl, where every product page is fetched, handed to
/// nothing, and yields no items, with no error anywhere. A separate type
/// makes the check the only way to obtain a spider.
///
/// Obtained from [`RuleSpider::builder`]; see the module documentation for
/// a worked example.
pub struct RuleSpiderBuilder {
    /// The spider's name, for logs and statistics.
    name: String,
    /// The seeds, in the order given.
    start_requests: Vec<Request>,
    /// `None` until set, meaning "derive from the seeds".
    allowed_domains: Option<Vec<String>>,
    /// The rules, in the order they are tried.
    rules: Vec<Rule>,
    /// Callbacks by the name requests carry.
    callbacks: HashMap<String, Arc<dyn Callback>>,
    /// What runs on a start URL's page; see
    /// [`RuleSpiderBuilder::parse_start_url`].
    start_url_callback: Option<Arc<dyn Callback>>,
}

impl RuleSpiderBuilder {
    /// Adds a rule. Rules are tried in the order they are added, and the
    /// first whose extractor accepts a link claims it, so the narrow rules
    /// go above the broad ones.
    #[must_use]
    pub fn rule(mut self, rule: Rule) -> Self {
        self.rules.push(rule);
        self
    }

    /// Adds several rules at once, keeping their order.
    #[must_use]
    pub fn rules<I: IntoIterator<Item = Rule>>(mut self, rules: I) -> Self {
        self.rules.extend(rules);
        self
    }

    /// Seeds the crawl with these URLs. Calling this twice appends.
    ///
    /// Each becomes a `GET` exempt from the duplicate filter, as start
    /// requests are in Scrapy. The exemption is also what lets the engine
    /// mark it as a seed ([`Request::mark_as_seed`] marks only unfiltered
    /// requests), and the seed mark is what lets a start URL that redirects
    /// to another host still be followed there. Its page is handled by
    /// [`RuleSpiderBuilder::parse_start_url`] and then by the rules.
    ///
    /// # Errors
    ///
    /// Fails on a URL that is not absolute and well-formed, reported here
    /// rather than when the crawl starts.
    pub fn start_urls<I, S>(mut self, urls: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        for url in urls {
            self.start_requests
                .push(Request::get(url.as_ref())?.without_filter());
        }
        Ok(self)
    }

    /// Seeds the crawl with a request built by hand.
    ///
    /// For a seed that needs more than a URL: a `POST`, a header, a login
    /// form. It is used exactly as given, so call
    /// [`Request::without_filter`] on it if it should be treated as a seed
    /// the way [`RuleSpiderBuilder::start_urls`] treats its URLs. A seed
    /// naming a callback is handled by that callback alone, not by the rules;
    /// see the table in the module documentation.
    #[must_use]
    pub fn start_request(mut self, request: Request) -> Self {
        self.start_requests.push(request);
        self
    }

    /// Restricts the crawl to these domains, and their subdomains.
    ///
    /// Feeds [`Spider::allowed_domains`], which the offsite middleware
    /// enforces on every request the rules produce. Left unset, the hosts of
    /// the start requests are used, so a spider does not wander off the
    /// site it was pointed at by accident — the same default as
    /// [`LinkSpider`](crate::spiders::LinkSpider). Pass an empty list to
    /// allow every host.
    #[must_use]
    pub fn allowed_domains<I, S>(mut self, domains: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.allowed_domains = Some(
            domains
                .into_iter()
                .map(|domain| domain.as_ref().to_owned())
                .collect(),
        );
        self
    }

    /// Registers a closure under `name`, for the rules that route to it.
    ///
    /// The closure is synchronous, which covers parsing. See [`Callback`]
    /// for a callback that has to wait for something, and
    /// [`RuleSpiderBuilder::handler`] to register one.
    ///
    /// The response has not been parsed for you: the rules parse the page
    /// for their own use, but a parsed document cannot be handed on to a
    /// callback that is free to hold it across an `.await`. Parse it once,
    /// with [`Response::html`], and reuse the result.
    ///
    /// Registering the same name twice replaces the first, so code that
    /// builds on someone else's spider definition can override one callback.
    #[must_use]
    pub fn callback<F>(mut self, name: impl Into<String>, callback: F) -> Self
    where
        F: Fn(Response) -> Result<Vec<Output>> + Send + Sync + 'static,
    {
        self.callbacks
            .insert(name.into(), Arc::new(FnCallback(callback)));
        self
    }

    /// Registers a [`Callback`] implementation under `name`.
    ///
    /// The way in for a callback that must `.await`, or one whose state — a
    /// database handle, a client — is better kept in a struct than captured
    /// in a closure.
    #[must_use]
    pub fn handler(mut self, name: impl Into<String>, handler: impl Callback) -> Self {
        self.callbacks.insert(name.into(), Arc::new(handler));
        self
    }

    /// Runs `callback` on each start URL's page, before the rules run on it.
    ///
    /// Named after Scrapy's `CrawlSpider.parse_start_url`, and for the same
    /// job: a front page is usually unlike the pages the rules reach, and
    /// without this there is nowhere to scrape it. Optional. Without it a
    /// start page yields no items and is still run through the rules, which
    /// is what a start page in a crawl that only collects products wants.
    ///
    /// It also receives any request a callback built without naming a
    /// callback, because to the spider that is indistinguishable from a
    /// seed, and Scrapy handles the two identically. It does **not** receive
    /// pages reached through a rule that names no callback; those pages
    /// exist only to be walked through.
    #[must_use]
    pub fn parse_start_url<F>(mut self, callback: F) -> Self
    where
        F: Fn(Response) -> Result<Vec<Output>> + Send + Sync + 'static,
    {
        self.start_url_callback = Some(Arc::new(FnCallback(callback)));
        self
    }

    /// Checks the parts agree and produces the spider.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when a rule or a start request names a callback
    /// that was never registered. That is a typo, and it is worth failing
    /// for: the alternative is a crawl that fetches every page it was asked
    /// to, hands each to nothing, and reports success with an empty feed.
    pub fn build(self) -> Result<RuleSpider> {
        for rule in &self.rules {
            self.check_callback(rule.callback.as_deref(), "a rule")?;
        }
        for request in &self.start_requests {
            self.check_callback(request.callback.as_deref(), "a start request")?;
        }
        // `unwrap_or_else` runs the closure only when no list was given, so
        // an explicit empty list ("every host") is kept as it is.
        let allowed_domains = self.allowed_domains.unwrap_or_else(|| {
            // The seeds' hosts, by the rule every ready-made spider shares.
            // `map` hands it each start request's already-parsed URL, so a
            // hand-built seed from `start_request` counts as well as the
            // ones `start_urls` parsed.
            crate::host::default_allowed_domains(
                self.start_requests.iter().map(|request| &request.url),
            )
        });
        Ok(RuleSpider {
            name: self.name,
            start_requests: self.start_requests,
            allowed_domains,
            rules: Arc::new(self.rules),
            callbacks: self.callbacks,
            start_url_callback: self.start_url_callback,
        })
    }

    /// Fails when `name` is set but unregistered. `origin` says what referred
    /// to it, so the message says where to look.
    fn check_callback(&self, name: Option<&str>, origin: &str) -> Result<()> {
        let Some(name) = name else {
            return Ok(());
        };
        if self.callbacks.contains_key(name) {
            return Ok(());
        }
        let known = registered(&self.callbacks);
        Err(Error::Config(format!(
            "{origin} names the callback {name:?}, which was never registered; registered: {known:?}"
        )))
    }
}

/// A spider whose crawl is described by a list of [`Rule`]s.
///
/// Built through [`RuleSpider::builder`]; see the module documentation for
/// what the pieces do and a worked example. The value holds only
/// configuration, behind shared pointers where it is code, so it is
/// `Send + Sync` without any locking and the engine can call into it from
/// every worker at once.
pub struct RuleSpider {
    /// The spider's name, for logs and statistics.
    name: String,
    /// Handed to the engine, which marks them as seeds.
    start_requests: Vec<Request>,
    /// What the offsite middleware enforces.
    allowed_domains: Vec<String>,
    /// The rules, in the order they are tried. Shared so a page's links are
    /// extracted off the async worker without a copy of them per page.
    rules: Arc<Vec<Rule>>,
    /// Callbacks by the name requests carry.
    callbacks: HashMap<String, Arc<dyn Callback>>,
    /// What runs on a start URL's page.
    start_url_callback: Option<Arc<dyn Callback>>,
}

impl RuleSpider {
    /// Starts building a spider called `name`.
    ///
    /// The name is what the logs and the statistics key on, so it should
    /// identify the crawl rather than the crate.
    #[must_use]
    pub fn builder(name: impl Into<String>) -> RuleSpiderBuilder {
        RuleSpiderBuilder {
            name: name.into(),
            start_requests: Vec::new(),
            allowed_domains: None,
            rules: Vec::new(),
            callbacks: HashMap::new(),
            start_url_callback: None,
        }
    }

    /// Decides, from the request alone, what runs on its page and whether the
    /// rules run too. This is the table in the module documentation.
    ///
    /// The returned callback borrows from `self`, not from `request`: with
    /// two references in, Rust's lifetime elision ties the output to
    /// `&self`. That is what lets `parse` move the response into the
    /// callback after reading the request inside it.
    ///
    /// # Errors
    ///
    /// `Error::Unhandled` when the request names a callback nothing is
    /// registered under; `named` says why that is an error.
    fn route(&self, request: &Request) -> Result<(Option<&Arc<dyn Callback>>, bool)> {
        let follow = request.meta_value::<bool>(FOLLOW_KEY);
        Ok(match (request.callback.as_deref(), follow) {
            // Not built by a rule, no callback: a start URL, or a request a
            // callback made without naming one.
            (None, None) => (self.start_url_callback.as_ref(), true),
            // Built by a rule that names no callback: walked through only.
            (None, Some(follow)) => (None, follow),
            // Named. Built by a rule, the rule's follow decision stands; built
            // by hand, the callback runs alone, as in Scrapy.
            (Some(name), follow) => (
                Some(self.named(name, &request.url)?),
                follow.unwrap_or(false),
            ),
        })
    }

    /// Looks up the callback a request names.
    ///
    /// # Errors
    ///
    /// `Error::Unhandled` when nothing is registered under the name.
    ///
    /// # Why a missing name is an error and not a warning
    ///
    /// `build` proved that every rule and seed names a registered callback,
    /// which says nothing about requests already in the queue. The persistent
    /// scheduler stores each request with its callback name, so a crawl
    /// interrupted with rows naming `"product"`, and resumed after that
    /// callback was renamed `"item"`, pops requests this build has no code
    /// for; a callback that builds a request by hand can also misspell the
    /// name. This used to warn and parse such a page into nothing, and the
    /// engine then acknowledged the row, deleting it, while the fingerprint
    /// stayed in the duplicate set: the page was never fetched again and the
    /// crawl reported `finished`. The error makes the engine keep the row and
    /// fail the run, so restoring the name and resuming fetches the page.
    fn named(&self, name: &str, url: &Url) -> Result<&Arc<dyn Callback>> {
        // `ok_or_else` turns the `Option` from `get` into a `Result`, building
        // the error only when there is nothing to return.
        self.callbacks.get(name).ok_or_else(|| {
            Error::unhandled(format!(
                "{} names the callback {name:?}, which is not registered; registered: {:?}",
                RedactedUrl(url),
                registered(&self.callbacks)
            ))
        })
    }

    /// Applies the rules to a page and returns the requests they produce.
    ///
    /// The document is parsed once here and every rule's extractor runs over
    /// it with `extract_in`; parsing per rule would repeat the most expensive
    /// part of handling a page once per rule.
    async fn follow_links(&self, response: &Response) -> Result<Vec<Request>> {
        // The gates every site that reads a page shares, not a copy of them:
        // without the markup test, the bytes `<a href=/evil>` inside an
        // uploaded image become a scheduled request; without the depth
        // guard, one deeply nested page costs minutes of a worker's time.
        //
        // Each rule's links are extracted in one reading of the tree, off the
        // async worker (`markup::read`); deciding what they claim is cheap
        // and stays here.
        let rules = Arc::clone(&self.rules);
        let Some(extracted) = markup::read(response, move |response, doc| {
            rules
                .iter()
                .map(|rule| rule.extractor.extract_in(response, doc))
                .collect::<Vec<_>>()
        })
        .await
        else {
            return Ok(Vec::new());
        };
        // What makes "the first matching rule wins" true. Keyed on the
        // request fingerprint rather than the `Url`, so it agrees with the
        // duplicate filter about what "the same link" means: two rules whose
        // extractors differ only in `canonicalize` produce two spellings of
        // one download, and they must still be one claim.
        let mut claimed = HashSet::new();
        let mut requests = Vec::new();
        for (rule, links) in self.rules.iter().zip(extracted) {
            for link in links {
                let matched = claim_key(&link.url);
                // `insert` returns `false` when the key was already there, so
                // this tests and records in one call. It happens before the
                // predicate: the rule has matched, so the link is this rule's
                // whatever the predicate then decides.
                if !claimed.insert(matched) {
                    continue;
                }
                let Some(link) = rule.process(link) else {
                    continue;
                };
                // A rewritten link is claimed under its new URL too. Tested
                // only when it changed, since inserting the same key again
                // would read as "already claimed" and drop it.
                let target = claim_key(&link.url);
                if target != matched && !claimed.insert(target) {
                    continue;
                }
                requests.push(rule.request(link)?);
            }
        }
        Ok(requests)
    }
}

/// The names callbacks are registered under, sorted, for error messages.
///
/// Sorted because a `HashMap` iterates in an arbitrary order, and a message
/// that changes from run to run is harder to search for.
fn registered(callbacks: &HashMap<String, Arc<dyn Callback>>) -> Vec<&str> {
    let mut names: Vec<&str> = callbacks.keys().map(String::as_str).collect();
    names.sort_unstable();
    names
}

/// What two links must share to be one claim: the fingerprint a plain `GET`
/// for the URL would have, which is what the duplicate filter compares.
fn claim_key(url: &Url) -> blake3::Hash {
    Request::from_url(url.clone()).fingerprint()
}

#[async_trait]
impl Spider for RuleSpider {
    fn name(&self) -> &str {
        &self.name
    }

    /// The trait asks for an owned `Vec`, so the stored list is cloned.
    fn allowed_domains(&self) -> Vec<String> {
        self.allowed_domains.clone()
    }

    /// Cloned, because the trait may be asked more than once and the seeds
    /// have to be the same every time.
    fn start_requests(&self) -> Result<Vec<Request>> {
        Ok(self.start_requests.clone())
    }

    /// Runs the rules and the page's callback.
    ///
    /// The rules run first only because they borrow the response and the
    /// callback takes ownership of it. The callback's outputs still come
    /// first in the result, as they do in Scrapy, which matters only to a
    /// reader of a log: the engine sorts items from requests itself.
    ///
    /// A request naming a callback nothing is registered under fails with
    /// [`Error::Unhandled`] before either
    /// runs, so the rules do not follow links out of a page the engine is
    /// about to keep queued for a later run.
    async fn parse(&self, response: Response) -> Result<Vec<Output>> {
        let (callback, follow) = self.route(&response.request)?;
        let requests = if follow && !self.rules.is_empty() {
            self.follow_links(&response).await?
        } else {
            Vec::new()
        };
        let mut outputs = match callback {
            Some(callback) => callback.call(response).await?,
            None => Vec::new(),
        };
        outputs.extend(requests.into_iter().map(Output::Request));
        Ok(outputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use bytes::Bytes;
    use http::{HeaderMap, StatusCode, header};

    use crate::request::SEED_KEY;

    /// A response to `request` with the given body and `Content-Type`.
    fn respond(request: Request, body: &[u8], content_type: &str) -> Result<Response> {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, content_type.parse()?);
        let url = request.url.clone();
        Ok(Response::new(
            request,
            url,
            StatusCode::OK,
            headers,
            Bytes::copy_from_slice(body),
        ))
    }

    /// An HTML page at `https://example.test/` fetched by a plain request, as
    /// a start URL's page is.
    fn start_page(body: &[u8]) -> Result<Response> {
        respond(Request::get("https://example.test/")?, body, "text/html")
    }

    /// A page linking one product, its reviews and one outbound URL.
    const SHOP: &[u8] = br#"<a href="/product/1">Widget</a>
        <a href="/product/1/reviews">Reviews</a>
        <a href="https://elsewhere.test/">Elsewhere</a>"#;

    /// The requests among `outputs`, as (url, callback name) pairs.
    fn scheduled(outputs: &[Output]) -> Vec<(String, Option<&str>)> {
        outputs
            .iter()
            .filter_map(|output| match output {
                Output::Request(request) => {
                    Some((request.url.to_string(), request.callback.as_deref()))
                }
                Output::Item(_) => None,
            })
            .collect()
    }

    /// The string items among `outputs`, which the test callbacks use as
    /// labels saying which of them ran.
    fn ran(outputs: &[Output]) -> Vec<&str> {
        outputs
            .iter()
            .filter_map(|output| match output {
                Output::Item(item) => item.value().as_str(),
                Output::Request(_) => None,
            })
            .collect()
    }

    /// A callback that yields one string item naming itself.
    fn label(name: &'static str) -> impl Fn(Response) -> Result<Vec<Output>> + Send + Sync {
        move |_| Ok(vec![Output::item(name)?])
    }

    /// Proves a link matching two rules is claimed by the first of them, and
    /// is requested once.
    ///
    /// This is the bug the whole module exists to prevent. Hand-written
    /// branching schedules such a link once per branch; the duplicate filter
    /// then drops all but one, so the only symptom is that the page reaches
    /// whichever branch came first in the code. Here the broad rule is
    /// second, so `/product/1` must be the narrow rule's, and
    /// `/product/1/reviews` — which only the broad rule accepts — must still
    /// be requested.
    #[tokio::test]
    async fn the_first_matching_rule_claims_a_link() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(
                Rule::new(LinkExtractor::new().allow([r"^https://example\.test/product/\d+$"])?)
                    .callback("narrow"),
            )
            .rule(Rule::new(LinkExtractor::new().allow([r"/product/"])?).callback("broad"))
            .callback("narrow", label("narrow"))
            .callback("broad", label("broad"))
            .build()?;

        let outputs = spider.parse(start_page(SHOP)?).await?;
        assert_eq!(
            scheduled(&outputs),
            [
                ("https://example.test/product/1".to_owned(), Some("narrow")),
                (
                    "https://example.test/product/1/reviews".to_owned(),
                    Some("broad")
                ),
            ],
            "a link both rules accept belongs to the first rule, once"
        );
        Ok(())
    }

    /// Proves two spellings of one download are one claim.
    ///
    /// The first rule leaves the query as written and the second sorts it,
    /// so they extract different `Url`s for what the duplicate filter treats
    /// as one request. Claiming by `Url` would request it twice, and the
    /// scheduler would keep whichever it saw first.
    #[tokio::test]
    async fn two_spellings_of_one_download_are_one_claim() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new().allow([r"/list"])?).callback("first"))
            .rule(
                Rule::new(LinkExtractor::new().canonicalize(true).allow([r"/list"])?)
                    .callback("second"),
            )
            .callback("first", label("first"))
            .callback("second", label("second"))
            .build()?;

        let outputs = spider
            .parse(start_page(br#"<a href="/list?b=2&a=1">list</a>"#)?)
            .await?;
        assert_eq!(
            scheduled(&outputs),
            [(
                "https://example.test/list?b=2&a=1".to_owned(),
                Some("first")
            )],
            "one download, claimed once, by the first rule"
        );
        Ok(())
    }

    /// Proves the follow default depends on whether a rule names a callback,
    /// that an explicit `follow` wins, and that the order of the builder
    /// calls does not change the answer.
    ///
    /// Without the default, either every leaf page is crawled onwards —
    /// turning a product crawl into a crawl of the whole site through the
    /// footer — or paging stops after the first page.
    #[test]
    fn follow_defaults_to_whether_the_rule_names_a_callback() {
        assert!(
            Rule::new(LinkExtractor::new()).follows(),
            "a rule with no callback exists to keep walking, so it follows"
        );
        assert!(
            !Rule::new(LinkExtractor::new()).callback("item").follows(),
            "a rule naming a callback names a leaf, so it does not follow"
        );
        assert!(
            Rule::new(LinkExtractor::new())
                .callback("item")
                .follow(true)
                .follows(),
            "an explicit follow(true) survives the callback default"
        );
        assert!(
            Rule::new(LinkExtractor::new())
                .follow(true)
                .callback("item")
                .follows(),
            "and does so whichever order the two are written in"
        );
        assert!(
            !Rule::new(LinkExtractor::new()).follow(false).follows(),
            "an explicit follow(false) survives too"
        );
    }

    /// Proves whether the rules run on a page is decided by the request that
    /// fetched it, round-tripped the way the engine round-trips it.
    ///
    /// Each request below is one the spider itself produced, answered with
    /// the same page, so nothing here depends on how the decision is
    /// encoded. Without this, a `follow(false)` rule is decorative, and a
    /// request a callback builds for one detail page quietly becomes a new
    /// crawl frontier.
    #[tokio::test]
    async fn the_request_decides_whether_the_rules_run_on_its_page() -> Result<()> {
        const PAGE: &[u8] = br#"<a href="/product/1">p</a><a href="/page/2">next</a>"#;
        let spider = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new().allow([r"/product/"])?).callback("item"))
            .rule(Rule::new(LinkExtractor::new().allow([r"/page/"])?))
            .callback("item", label("item"))
            .build()?;
        let requests_from = |outputs: Vec<Output>| -> Vec<Request> {
            outputs
                .into_iter()
                .filter_map(|output| match output {
                    Output::Request(request) => Some(request),
                    Output::Item(_) => None,
                })
                .collect()
        };

        let from_seed = requests_from(spider.parse(start_page(PAGE)?).await?);
        assert_eq!(from_seed.len(), 2, "a start page runs through the rules");
        let [product, paging] = <[Request; 2]>::try_from(from_seed)
            .map_err(|rest| Error::other(format!("expected two requests: {rest:?}")))?;

        let leaf = spider.parse(respond(product, PAGE, "text/html")?).await?;
        assert!(
            scheduled(&leaf).is_empty(),
            "nothing is followed out of a page a callback rule reached: {leaf:?}"
        );
        let walked = spider.parse(respond(paging, PAGE, "text/html")?).await?;
        assert_eq!(
            scheduled(&walked).len(),
            2,
            "a page a rule with no callback reached is followed: {walked:?}"
        );

        let by_hand = Request::get("https://example.test/detail")?.with_callback("item");
        let detail = spider.parse(respond(by_hand, PAGE, "text/html")?).await?;
        assert_eq!(ran(&detail), ["item"], "the named callback runs");
        assert!(
            scheduled(&detail).is_empty(),
            "but a request a callback named by hand is not run through the rules: {detail:?}"
        );
        Ok(())
    }

    /// Proves the response goes to the callback its request names, that the
    /// start-URL callback gets the start pages and only those, and that a
    /// name nothing is registered under is refused as unhandled.
    ///
    /// The last part used to expect an empty result, which was the defect:
    /// the persistent queue stores callback names, so an unregistered name is
    /// what every queued request carries after a callback is renamed between
    /// runs, and an empty result let the engine delete those rows. Refused,
    /// the engine keeps them for a run that registers the name.
    ///
    /// Dispatching on the name is the entire point of reusing
    /// `Request::callback`; if it dispatched on anything else — the first
    /// matching rule, say — a request re-read from a persistent scheduler
    /// would reach the wrong parser. The start-URL callback is the easy one
    /// to over-apply: a rule with no callback also makes requests with no
    /// callback, and those pages are not start pages.
    #[tokio::test]
    async fn the_callback_named_by_the_request_is_the_one_that_runs() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new().allow([r"/page/"])?))
            .callback("item", label("item"))
            .callback("other", label("other"))
            .parse_start_url(label("start"))
            .build()?;
        let named = |name: &str| -> Result<Request> {
            Ok(Request::get("https://example.test/a")?.with_callback(name))
        };

        let other = spider
            .parse(respond(named("other")?, b"", "text/html")?)
            .await?;
        assert_eq!(
            ran(&other),
            ["other"],
            "the named callback runs, not another"
        );

        let seed = spider
            .parse(start_page(br#"<a href="/page/2">2</a>"#)?)
            .await?;
        assert_eq!(
            ran(&seed),
            ["start"],
            "a start page reaches parse_start_url"
        );

        let Some(Output::Request(paging)) = seed.into_iter().last() else {
            return Err(Error::other("the start page must yield its paging link"));
        };
        let walked = spider.parse(respond(paging, b"", "text/html")?).await?;
        assert!(
            ran(&walked).is_empty(),
            "a page a callback-less rule reached is not a start page: {walked:?}"
        );

        let typo = spider
            .parse(respond(named("typo")?, b"", "text/html")?)
            .await;
        assert!(
            matches!(typo, Err(Error::Unhandled(_))),
            "an unregistered name must be refused as unhandled, so the engine keeps the \
             request queued rather than acknowledging a page nothing parsed: {typo:?}"
        );

        // A rule built this one, with following on, before its callback was
        // renamed. Refused before the rules run, so the page's links are not
        // followed out of a page that will be fetched again.
        let mut renamed = Request::get("https://example.test/a")?.with_callback("product");
        renamed.set_meta(FOLLOW_KEY, &true)?;
        let renamed = spider
            .parse(respond(
                renamed,
                br#"<a href="/page/2">2</a>"#,
                "text/html",
            )?)
            .await;
        assert!(
            matches!(renamed, Err(Error::Unhandled(_))),
            "a rule-built request whose callback is gone must be refused too: {renamed:?}"
        );
        Ok(())
    }

    /// Proves a rule or a seed naming a callback nobody registered is
    /// refused when the spider is built.
    ///
    /// Without the check the typo costs a full crawl: every page is fetched,
    /// handed to nothing and yields no item, and the run reports success
    /// with an empty feed.
    #[test]
    fn a_callback_name_nothing_is_registered_under_is_refused() -> Result<()> {
        let rule = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new()).callback("prodcut"))
            .callback("product", label("product"))
            .build();
        match rule {
            Err(Error::Config(message)) => assert!(
                message.contains("\"prodcut\"") && message.contains("\"product\""),
                "the message names the typo and what was registered: {message}"
            ),
            Err(other) => return Err(other),
            Ok(_) => {
                return Err(Error::other(
                    "a rule naming nothing registered must not build",
                ));
            }
        }

        let seed = RuleSpider::builder("shop")
            .start_request(Request::get("https://example.test/")?.with_callback("nope"))
            .build();
        assert!(
            matches!(seed, Err(Error::Config(_))),
            "a start request naming an unregistered callback is refused too"
        );

        // The same spider with the name spelled right builds.
        RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new()).callback("product"))
            .callback("product", label("product"))
            .build()?;
        Ok(())
    }

    /// Proves the predicate can rewrite a claimed link and can drop one, that
    /// a dropped link does not fall through to a later rule, and that a
    /// rewritten link is claimed under its new URL.
    ///
    /// The fall-through is the part worth pinning: allowing it would make a
    /// predicate a second, invisible way to choose a rule. The page links
    /// the printable copy directly as well, and the catch-all rule must not
    /// request it a second time just because the page spelled it out.
    #[tokio::test]
    async fn the_predicate_rewrites_or_drops_a_claimed_link() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(
                Rule::new(LinkExtractor::new().allow([r"/product/\d+(/reviews)?$"])?)
                    .callback("item")
                    .process_link(|mut link| {
                        if link.url.path().ends_with("/reviews") {
                            return None;
                        }
                        link.url.set_query(Some("print=1"));
                        Some(link)
                    }),
            )
            // A later rule that accepts everything the first one saw.
            .rule(Rule::new(LinkExtractor::new()).callback("fallback"))
            .callback("item", label("item"))
            .callback("fallback", label("fallback"))
            .build()?;

        let page = [SHOP, br#"<a href="/product/1?print=1">Print</a>"#].concat();
        let outputs = spider.parse(start_page(&page)?).await?;
        assert_eq!(
            scheduled(&outputs),
            [
                (
                    "https://example.test/product/1?print=1".to_owned(),
                    Some("item")
                ),
                ("https://elsewhere.test/".to_owned(), Some("fallback")),
            ],
            "the rewritten link is requested once, the dropped one not at all"
        );
        Ok(())
    }

    /// Proves the anchor text of the link reaches the callback that handles
    /// the page it points at.
    ///
    /// It is usually the only label an item has, and it lives on the linking
    /// page, which that callback never sees.
    #[tokio::test]
    async fn the_anchor_text_travels_with_the_request() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new().allow([r"/product/1$"])?).callback("item"))
            .callback("item", label("item"))
            .build()?;

        let outputs = spider.parse(start_page(SHOP)?).await?;
        let Some(Output::Request(request)) = outputs.first() else {
            return Err(Error::other(format!("expected a request: {outputs:?}")));
        };
        assert_eq!(
            request.meta_value::<String>(LINK_TEXT_KEY).as_deref(),
            Some("Widget"),
            "the anchor text is carried: {:?}",
            request.meta
        );
        Ok(())
    }

    /// Proves links are not followed out of a body that is not markup.
    ///
    /// The same hole `LinkSpider` guards: the bytes `<a href=/evil>` inside
    /// an uploaded image or a minified script would otherwise become
    /// requests, so anyone able to put a file on the target host could put
    /// URLs into the crawl's frontier.
    #[tokio::test]
    async fn links_are_only_followed_out_of_markup() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .rule(Rule::new(LinkExtractor::new()))
            .build()?;
        let body = b"\x89PNGjunk<a href=/evil>\xff\xfe more";

        let image = respond(Request::get("https://example.test/")?, body, "image/png")?;
        let outputs = spider.parse(image).await?;
        assert!(
            scheduled(&outputs).is_empty(),
            "an image yields no requests: {outputs:?}"
        );

        // The same bytes served as HTML are followed, so the content type is
        // what made the difference and not something else about the body.
        assert_eq!(
            scheduled(&spider.parse(start_page(body)?).await?).len(),
            1,
            "markup is followed as usual"
        );
        Ok(())
    }

    /// Proves the start URLs reach the engine as seeds and the links the
    /// rules find do not.
    ///
    /// The engine marks a start request as a seed only when it is exempt
    /// from the duplicate filter, and the seed mark is what lets a start
    /// URL's redirect leave the allowed domains. A link given the same
    /// exemption would be fetched again every time a page linked to it.
    #[tokio::test]
    async fn start_urls_are_seeds_and_links_are_not() -> Result<()> {
        let spider = RuleSpider::builder("shop")
            .start_urls(["https://example.test/"])?
            .rule(Rule::new(LinkExtractor::new()))
            .build()?;

        for mut request in spider.start_requests()? {
            request.mark_as_seed()?;
            assert!(
                request.meta_flag(SEED_KEY),
                "the engine can mark a start URL as a seed: {request:?}"
            );
        }
        for output in spider.parse(start_page(SHOP)?).await? {
            if let Output::Request(request) = output {
                assert!(
                    !request.dont_filter && !request.meta_flag(SEED_KEY),
                    "a followed link faces the duplicate filter like any other: {request:?}"
                );
            }
        }
        Ok(())
    }

    /// Proves the allowed domains are derived from the seeds when none are
    /// given, and that an explicit list — including an empty one, meaning
    /// every host — replaces them.
    ///
    /// Without the derivation the offsite middleware sees an empty list and
    /// allows every host, so the first outbound link takes the crawl off the
    /// site it was pointed at.
    #[test]
    fn allowed_domains_default_to_the_hosts_of_the_seeds() -> Result<()> {
        let derived = RuleSpider::builder("shop")
            .start_urls(["https://b.test/x", "https://a.test/", "https://b.test/y"])?
            .build()?;
        assert_eq!(derived.allowed_domains(), ["a.test", "b.test"]);
        assert_eq!(derived.start_requests()?.len(), 3);

        let explicit = RuleSpider::builder("shop")
            .start_urls(["https://b.test/"])?
            .allowed_domains(["other.test"])
            .build()?;
        assert_eq!(explicit.allowed_domains(), ["other.test"]);

        let anywhere = RuleSpider::builder("shop")
            .start_urls(["https://b.test/"])?
            .allowed_domains(Vec::<String>::new())
            .build()?;
        assert!(
            anywhere.allowed_domains().is_empty(),
            "an empty list allows every host"
        );
        Ok(())
    }
}
