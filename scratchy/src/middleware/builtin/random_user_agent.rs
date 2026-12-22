//! Sends a `User-Agent` drawn from a list instead of the crawl's one.
//!
//! A request-side middleware, like `user_agent`, and installed by default
//! right after it. With `Settings::user_agents` empty, the default, it
//! changes nothing and the fixed `user_agent` is sent; the crate ships no
//! strings of its own, so a crawl rotates only through what its settings
//! list.
//!
//! When it does draw, `Settings::user_agent_rotation` says how often:
//!
//! * `host` (the default): one string per host, the same for every request
//!   to that host in the crawl, so a site sees one browser and not a new one
//!   on every page;
//! * `request`: a fresh draw for every request;
//! * `crawl`: one draw for the whole crawl.
//!
//! The `host` and `crawl` draws are per crawl identity, shared by every
//! instance and every resume of one crawl. The identity is
//! `Settings::crawl_key` (the service's run id): the host key and the crawl
//! pick are derived from it with `blake3::derive_key`, so several instances
//! working one queue, and a crawl resumed after its instance died, send a
//! host the same string. Without one, both are drawn from the operating
//! system when the middleware is built, and hold for that build only.
//!
//! The per-host choice is not kept in a map. A host's string is the one its
//! keyed `blake3` hash points at: the same for a host every time it is
//! asked, and nothing that grows with the hosts a long crawl reaches.
//!
//! It replaces only a header a middleware filled in (`user_agent`'s, which
//! `Request::is_filled_header` tells apart) or a missing one. A spider that
//! sets its own `User-Agent` on a request keeps it. What it sends is filled
//! in the same way (`Request::fill_header`), so a retry, a redirect and a
//! queue drop it and the next attempt draws again by the same rule.
//!
//! The `robots.txt` middleware matches rules by `Settings::robots_agent`,
//! the crawler's own token, whatever string this sends. Its own fetch of a
//! site's `robots.txt` passes through this middleware, so it carries the
//! host's string like any page. It records no stats.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use http::{HeaderValue, header};
use rand::RngExt as _;
use rand::rngs::StdRng;

use crate::error::Result;
use crate::middleware::downloader::{DownloaderMiddleware, RequestFlow};
use crate::request::Request;
use crate::settings::{Rotation, check_user_agents};
use crate::spider::Spider;

/// The `blake3::derive_key` context the host key is derived under from a
/// crawl key.
const HOST_KEY_CONTEXT: &str = "gns crawl random_user_agent host key";

/// The `blake3::derive_key` context the crawl pick is derived under from a
/// crawl key.
const CRAWL_PICK_CONTEXT: &str = "gns crawl random_user_agent crawl pick";

/// Sets `User-Agent` to a string drawn from a list, by a [`Rotation`].
pub struct RandomUserAgentMiddleware {
    /// The strings drawn from, parsed once at construction. Empty makes the
    /// middleware inert.
    agents: Vec<HeaderValue>,
    /// When a string is drawn.
    rotation: Rotation,
    /// The key a host's name is hashed with under [`Rotation::Host`]:
    /// derived from the crawl key, so every instance and resume of a crawl
    /// share it, or drawn at build without one.
    host_key: [u8; 32],
    /// The index used under [`Rotation::Crawl`], made the same way.
    crawl_pick: usize,
    /// The generator [`Rotation::Request`] draws from. Locked only for one
    /// draw, never across an `await`.
    rng: Mutex<StdRng>,
}

impl RandomUserAgentMiddleware {
    /// Creates the middleware for `agents` and `rotation`. `crawl_key` is
    /// the crawl's identity (`Settings::crawl_key`): the host key and the
    /// crawl pick are derived from it, so every middleware built under it
    /// draws alike. `None` draws them from the operating system.
    ///
    /// # Errors
    ///
    /// What [`check_user_agents`] refuses, so the problem surfaces at
    /// start-up rather than on the first request.
    pub fn new(agents: &[String], rotation: Rotation, crawl_key: Option<&str>) -> Result<Self> {
        check_user_agents(agents)?;
        let agents = agents
            .iter()
            .map(|agent| Ok(HeaderValue::try_from(agent.as_str())?))
            .collect::<Result<Vec<_>>>()?;
        let mut rng: StdRng = rand::make_rng();
        let (host_key, crawl_seed) = match crawl_key {
            Some(key) => (
                blake3::derive_key(HOST_KEY_CONTEXT, key.as_bytes()),
                blake3::derive_key(CRAWL_PICK_CONTEXT, key.as_bytes()),
            ),
            None => (rng.random(), rng.random()),
        };
        let crawl_pick = index(&crawl_seed, agents.len());
        Ok(Self {
            agents,
            rotation,
            host_key,
            crawl_pick,
            rng: Mutex::new(rng),
        })
    }

    /// The index of the string a request to `host` is sent with. `agents`
    /// is not empty.
    fn pick(&self, host: &str) -> usize {
        let len = self.agents.len();
        match self.rotation {
            Rotation::Crawl => self.crawl_pick,
            Rotation::Request => self
                .rng
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .random_range(0..len),
            Rotation::Host => index(
                blake3::keyed_hash(&self.host_key, host.as_bytes()).as_bytes(),
                len,
            ),
        }
    }
}

/// The index into a list of `len` strings that the 32 random `bytes` point
/// at: their first 8 as a number, modulo `len`; 0 for an empty list.
fn index(bytes: &[u8; 32], len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let mut first = [0; 8];
    first.copy_from_slice(&bytes[..8]);
    // A 64-bit value reduced modulo a list of a few strings: the bias is a
    // few parts in 2^64, nothing a site could see.
    let value = u64::from_le_bytes(first);
    let len = u64::try_from(len).unwrap_or(u64::MAX);
    usize::try_from(value % len).unwrap_or_default()
}

#[async_trait]
impl DownloaderMiddleware for RandomUserAgentMiddleware {
    /// The name shown in logs and in `DownloaderMiddlewareChain::names`.
    fn name(&self) -> &str {
        "random_user_agent"
    }

    /// Replaces a filled-in or missing `User-Agent` with a drawn one, then
    /// passes the request on.
    async fn process_request(
        &self,
        mut request: Request,
        _spider: &dyn Spider,
    ) -> Result<RequestFlow> {
        let spiders_own = request.headers.contains_key(header::USER_AGENT)
            && !request.is_filled_header(&header::USER_AGENT);
        if !self.agents.is_empty() && !spiders_own {
            let host = request.url.host_str().unwrap_or_default();
            let agent = self.agents[self.pick(host)].clone();
            request.fill_header(header::USER_AGENT, agent);
        }
        Ok(RequestFlow::Continue(request))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::error::Error;
    use crate::middleware::builtin::UserAgentMiddleware;
    use crate::middleware::builtin::testing::run;

    /// Two strings to rotate through.
    fn two() -> Vec<String> {
        vec!["Agent-A/1".to_owned(), "Agent-B/1".to_owned()]
    }

    /// The default chain's `user_agent` and `random_user_agent`, built once
    /// for a test, as the crawl runs them.
    struct Chain {
        /// `user_agent`, sending its fixed string first.
        fixed: UserAgentMiddleware,
        /// The middleware under test.
        random: RandomUserAgentMiddleware,
    }

    impl Chain {
        /// `user_agent` with `crawl/test`, then `random_user_agent` over
        /// `agents` by `rotation`, under `crawl_key`.
        fn new(agents: &[String], rotation: Rotation, crawl_key: Option<&str>) -> Result<Self> {
            Ok(Self {
                fixed: UserAgentMiddleware::new("crawl/test")?,
                random: RandomUserAgentMiddleware::new(agents, rotation, crawl_key)?,
            })
        }

        /// The `User-Agent` a request to `url` leaves the two with.
        async fn sent(&self, url: &str) -> Result<String> {
            let request = run(&self.fixed, Request::get(url)?).await?;
            let request = run(&self.random, request).await?;
            let value = request
                .headers
                .get(header::USER_AGENT)
                .ok_or_else(|| Error::other("no User-Agent was sent"))?;
            let text = value
                .to_str()
                .map_err(|err| Error::other(err.to_string()))?;
            Ok(text.to_owned())
        }

        /// The string each of 32 hosts is sent, in host order.
        async fn per_host(&self) -> Result<Vec<String>> {
            let mut sent = Vec::new();
            for site in 0..32 {
                sent.push(self.sent(&format!("https://site{site}.example/")).await?);
            }
            Ok(sent)
        }
    }

    /// Proves `host` keeps one string per host across requests, and that
    /// with two strings the hosts do not all get the same one.
    #[tokio::test]
    async fn host_keeps_one_string_per_host() -> Result<()> {
        let chain = Chain::new(&two(), Rotation::Host, Some("run-7"))?;
        let mut seen = BTreeSet::new();
        for site in 0..32 {
            let first = chain.sent(&format!("https://site{site}.example/")).await?;
            for page in 0..4 {
                let again = chain
                    .sent(&format!("https://site{site}.example/{page}"))
                    .await?;
                assert_eq!(again, first, "site{site} changed its user agent");
            }
            seen.insert(first);
        }
        assert_eq!(seen.len(), 2, "32 hosts all got one string: {seen:?}");
        Ok(())
    }

    /// Proves `request` draws again for every request, so one host is sent
    /// both strings.
    #[tokio::test]
    async fn request_draws_per_request() -> Result<()> {
        let chain = Chain::new(&two(), Rotation::Request, None)?;
        let mut seen = BTreeSet::new();
        for page in 0..32 {
            seen.insert(chain.sent(&format!("https://example.com/{page}")).await?);
        }
        assert_eq!(seen.len(), 2, "32 requests all got one string: {seen:?}");
        Ok(())
    }

    /// Proves `crawl` draws once: every request to every host gets the same
    /// string, one of the list.
    #[tokio::test]
    async fn crawl_draws_once() -> Result<()> {
        let chain = Chain::new(&two(), Rotation::Crawl, None)?;
        let seen: BTreeSet<String> = chain.per_host().await?.into_iter().collect();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(seen.iter().all(|agent| two().contains(agent)));
        Ok(())
    }

    /// Proves two middlewares built under one crawl key, as every instance
    /// and every resume of one crawl are, send each host the same string
    /// in `host` mode and the same one string in `crawl` mode.
    #[tokio::test]
    async fn one_crawl_key_draws_the_same_strings() -> Result<()> {
        for rotation in [Rotation::Host, Rotation::Crawl] {
            let first = Chain::new(&two(), rotation, Some("run-7"))?;
            let second = Chain::new(&two(), rotation, Some("run-7"))?;
            assert_eq!(
                first.per_host().await?,
                second.per_host().await?,
                "{rotation:?}"
            );
        }
        Ok(())
    }

    /// Proves different crawl keys draw differently: over 32 hosts some
    /// host is sent another string, and over 32 keys `crawl` mode lands on
    /// both strings.
    #[tokio::test]
    async fn different_crawl_keys_draw_differently() -> Result<()> {
        let first = Chain::new(&two(), Rotation::Host, Some("run-7"))?;
        let second = Chain::new(&two(), Rotation::Host, Some("run-8"))?;
        assert_ne!(first.per_host().await?, second.per_host().await?);
        let mut seen = BTreeSet::new();
        for key in 0..32 {
            let chain = Chain::new(&two(), Rotation::Crawl, Some(&format!("run-{key}")))?;
            seen.insert(chain.sent("https://example.com/").await?);
        }
        assert_eq!(seen.len(), 2, "32 crawl keys all drew one string");
        Ok(())
    }

    /// Proves an empty list leaves the header to `user_agent`.
    #[tokio::test]
    async fn an_empty_list_leaves_the_user_agent() -> Result<()> {
        for rotation in [Rotation::Host, Rotation::Request, Rotation::Crawl] {
            let chain = Chain::new(&[], rotation, Some("run-7"))?;
            assert_eq!(chain.sent("https://example.com/").await?, "crawl/test");
        }
        Ok(())
    }

    /// Proves a spider's own `User-Agent` is kept, and that what the
    /// middleware sends is recorded as filled in, so a queue drops it.
    #[tokio::test]
    async fn a_spiders_own_header_is_kept() -> Result<()> {
        let middleware = RandomUserAgentMiddleware::new(&two(), Rotation::Request, None)?;
        let own = Request::get("https://example.com/")?.with_header("user-agent", "Own/1")?;
        let request = run(&middleware, own).await?;
        assert_eq!(request.headers[header::USER_AGENT], "Own/1");
        let drawn = run(&middleware, Request::get("https://example.com/")?).await?;
        assert!(drawn.is_filled_header(&header::USER_AGENT));
        Ok(())
    }

    /// Proves an empty or malformed entry is refused by its index, unquoted.
    #[test]
    fn a_bad_entry_is_refused_by_index() {
        for (agents, reason) in [
            (vec!["A/1".to_owned(), String::new()], "is empty"),
            (
                vec!["A/1".to_owned(), "Bad\nAgent".to_owned()],
                "is not a valid header value",
            ),
        ] {
            match RandomUserAgentMiddleware::new(&agents, Rotation::Host, None) {
                Err(Error::Config(message)) => {
                    assert_eq!(message, format!("user_agents[1] {reason}"));
                }
                Err(other) => panic!("refused with {other:?}"),
                Ok(_) => panic!("user_agents[1] must be refused: {reason}"),
            }
        }
    }
}
