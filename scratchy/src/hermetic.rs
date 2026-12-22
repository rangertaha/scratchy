//! Tests never reach off the machine.
//!
//! A test that names a real host by mistake (a site in a fixture, a start
//! URL a schedule fires on, a `robots.txt` origin) used to resolve it
//! through the system resolver and fetch it: the suite depended on the
//! network, and sent requests to hosts nobody had asked. With the
//! `hermetic` cargo feature on, every client the workspace makes can reach
//! loopback names only, and refuses any other name saying a test tried to
//! reach the network.
//!
//! The feature is for tests alone. Every workspace crate turns it on
//! through a dev-dependency on `crawl`, which Cargo enables only when it
//! builds that crate's tests (`tests/it/one_client.rs` fails on a crate that
//! does not); a program built with it cannot crawl anything but `localhost`.
//! A build that compiles tests alongside a binary (`cargo build
//! --all-targets`, `cargo test`) builds that binary with it too, which is
//! what keeps a `gns` a CLI test spawns hermetic.
//!
//! # What it covers
//!
//! * Every `reqwest` client the workspace builds: the downloader's
//!   (`ClientRecipe::client`), the service API's (`client::Client`) and,
//!   with the `gcs` feature, the Google Cloud Storage feed's
//!   (`GcsConnector`). Each passes its builder through [`guard`], which
//!   installs [`LoopbackOnly`] as the resolver; `tests/it/one_client.rs` fails
//!   on a builder that does not.
//! * An address written as an IP literal, which no resolver is asked about:
//!   `http://203.0.113.7/` is refused by [`refuse_ip`], which each of those
//!   clients asks where it sends a request (the downloader's `fetch`, and a
//!   redirect it follows itself through [`redirects`]; `client::Client`'s
//!   `send`; the feed's `GcsConnector`, which is how Google's metadata
//!   server at `169.254.169.254` stays out of reach). `tests/it/one_client.rs`
//!   fails on a file that builds a client and never asks it.
//! * The NATS feed, whose client resolves names itself: it asks
//!   [`refuse_off_machine`] before it connects.
//!
//! Loopback addresses are on the machine, and so is an address a test
//! harness [`admit`]s: the end-to-end harness admits each container it
//! starts, on a Docker network of the test's own that reaches nothing else.
//!
//! # What it cannot see
//!
//! A redirect a program's own client configuration follows (a policy it
//! sets through `HttpDownloader::with_client_config` replaces the crawl's),
//! to an IP literal. Nor a name the configuration resolves itself
//! (`ClientBuilder::resolve`), which no resolver is asked about: the
//! end-to-end harness names the site container that way, to the address it
//! admits (`e2e::Site::resolver`). Tests name loopback literals
//! (`127.0.0.1`) or loopback names, and a proxy through which a request for
//! a made-up host reaches a local server.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{PoisonError, RwLock};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{ClientBuilder, redirect};

use crate::host::unbracketed;

/// `builder` with [`LoopbackOnly`] as its resolver in a hermetic build, and
/// unchanged otherwise.
///
/// Every `reqwest` client the workspace builds goes through this, last
/// before `build()`, so a resolver the program configured cannot replace
/// it in a test.
pub fn guard(builder: ClientBuilder) -> ClientBuilder {
    if crate::HERMETIC {
        builder.dns_resolver(LoopbackOnly)
    } else {
        builder
    }
}

/// Refuses `host` in a hermetic build unless it is a loopback name or an
/// address on this machine (loopback, or [`admit`]ted); always accepts it
/// otherwise.
///
/// For a client that resolves names itself, which [`guard`] cannot reach:
/// the NATS feed's.
///
/// # Errors
///
/// [`OffMachine`], as an [`Error::Other`](crate::Error::Other), in a
/// hermetic build for any other host.
pub fn refuse_off_machine(host: &str) -> crate::Result<()> {
    if !crate::HERMETIC || loopback(host).is_some() {
        return Ok(());
    }
    Err(OffMachine {
        name: host.to_owned(),
    }
    .into())
}

/// Refuses `host`, the host of a URL a request is about to be sent to, in a
/// hermetic build when it is an IP address off this machine: neither
/// loopback nor [`admit`]ted. A name is left to the resolver [`guard`]
/// installs, which judges it if the client connects to it.
///
/// An address is never resolved, so no resolver sees it: every client
/// [`guard`] covers asks this where it sends a request.
///
/// # Errors
///
/// [`OffMachine`] naming the address, in a hermetic build.
pub fn refuse_ip(host: &str) -> Result<(), OffMachine> {
    match unbracketed(host).parse::<IpAddr>() {
        Ok(ip) if crate::HERMETIC && !on_machine(ip) => Err(OffMachine {
            name: host.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// The redirect policy that follows up to `max` redirects, and none for 0.
///
/// In a hermetic build each hop is held to [`refuse_ip`] as the first
/// request is, since a redirect `reqwest` follows never comes back through
/// the code that sent the request; without the feature it is
/// `Policy::limited(max)`.
#[must_use]
pub fn redirects(max: usize) -> redirect::Policy {
    if max == 0 {
        return redirect::Policy::none();
    }
    if !crate::HERMETIC {
        return redirect::Policy::limited(max);
    }
    redirect::Policy::custom(move |attempt| {
        let refused = attempt.url().host_str().map(refuse_ip);
        if let Some(Err(refused)) = refused {
            attempt.error(refused)
        } else if attempt.previous().len() > max {
            // `previous` holds the first URL too, as `Policy::limited`
            // counts it.
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

/// Lets a hermetic build reach `ip`, an address on this machine that is not
/// loopback: a container a test harness started, on a network of the
/// test's own that reaches nothing off the machine. Does nothing without
/// the feature.
///
/// For a test harness alone; the end-to-end harness calls it with each
/// container's address as it learns it.
pub fn admit(ip: IpAddr) {
    if crate::HERMETIC {
        ADMITTED
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(ip);
    }
}

/// The addresses [`admit`] was given.
static ADMITTED: RwLock<BTreeSet<IpAddr>> = RwLock::new(BTreeSet::new());

/// Whether `ip` is on this machine: loopback, or [`admit`]ted.
fn on_machine(ip: IpAddr) -> bool {
    ip.is_loopback()
        || ADMITTED
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&ip)
}

/// A resolver that answers loopback names only.
///
/// `localhost` and every name under it (`site.localhost`, RFC 6761) resolve
/// to `127.0.0.1` and `::1`, without asking the system; a loopback address
/// written as a name resolves to itself. Every other name fails with
/// [`OffMachine`].
#[derive(Clone, Copy, Debug, Default)]
pub struct LoopbackOnly;

impl Resolve for LoopbackOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let answer: Result<Addrs, Box<dyn std::error::Error + Send + Sync>> =
            match loopback(name.as_str()) {
                Some(addresses) => Ok(Box::new(addresses.into_iter())),
                None => Err(Box::new(OffMachine {
                    name: name.as_str().to_owned(),
                })),
            };
        Box::pin(std::future::ready(answer))
    }
}

/// The addresses of `host` when it is a loopback name or an address on this
/// machine ([`on_machine`]), port 0
/// (the client puts the URL's own port in).
fn loopback(host: &str) -> Option<Vec<SocketAddr>> {
    let bare = unbracketed(host);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return on_machine(ip).then(|| vec![SocketAddr::new(ip, 0)]);
    }
    let name = bare.strip_suffix('.').unwrap_or(bare).to_ascii_lowercase();
    (name == "localhost" || name.ends_with(".localhost")).then(|| {
        vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0),
        ]
    })
}

/// What a refusal says, whatever name was refused.
///
/// An HTTP error is shown without its causes (`shown.rs`), since they quote
/// the URL; this fixed text is what it shows of an [`OffMachine`] beneath it.
pub(crate) const REFUSED: &str = "a test tried to reach the network, and a build with crawl's \
                                  `hermetic` feature reaches only `localhost`, `*.localhost` and \
                                  loopback addresses";

/// Whether an [`OffMachine`] is among the causes of `err`.
pub(crate) fn refused_beneath(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = err.source();
    while let Some(current) = cause {
        if current.is::<OffMachine>() {
            return true;
        }
        cause = current.source();
    }
    false
}

/// A name a hermetic build refused to resolve, or an address it refused
/// to connect to.
#[derive(Debug, thiserror::Error)]
#[error(
    "{}: `{name}` is not a loopback name or address; serve the test from 127.0.0.1, or send the request \
     through a local proxy",
    REFUSED
)]
pub struct OffMachine {
    /// The name that was refused.
    name: String,
}

/// A refusal as the crate's error, an [`Error::Other`](crate::Error::Other)
/// holding its text: the name or address it quotes is one a test wrote.
impl From<OffMachine> for crate::Error {
    fn from(refused: OffMachine) -> Self {
        Self::other(refused.to_string())
    }
}

/// The Google Cloud Storage feed's HTTP client in a hermetic build: the
/// client `object_store` would build, through [`guard`].
///
/// The store's own client options (timeouts, a proxy) are not applied; a
/// test that reaches a bucket at all has already failed.
#[cfg(all(feature = "hermetic", feature = "gcs"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct GcsConnector;

#[cfg(all(feature = "hermetic", feature = "gcs"))]
impl object_store::client::HttpConnector for GcsConnector {
    fn connect(
        &self,
        _options: &object_store::client::ClientOptions,
    ) -> object_store::Result<object_store::client::HttpClient> {
        let builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let client = guard(builder)
            .build()
            .map_err(|err| object_store::Error::Generic {
                store: "GCS",
                source: Box::new(err),
            })?;
        Ok(object_store::client::HttpClient::new(GcsService(client)))
    }
}

/// The Google Cloud Storage feed's client in a hermetic build, which asks
/// [`refuse_ip`] before it sends each request: the metadata server the
/// Google client asks for credentials is `169.254.169.254`, an address no
/// resolver sees.
#[cfg(all(feature = "hermetic", feature = "gcs"))]
#[derive(Debug)]
struct GcsService(reqwest::Client);

#[cfg(all(feature = "hermetic", feature = "gcs"))]
#[async_trait::async_trait]
impl object_store::client::HttpService for GcsService {
    async fn call(
        &self,
        request: object_store::client::HttpRequest,
    ) -> Result<object_store::client::HttpResponse, object_store::client::HttpError> {
        if let Some(host) = request.uri().host() {
            refuse_ip(host).map_err(|refused| {
                object_store::client::HttpError::new(
                    object_store::client::HttpErrorKind::Unknown,
                    refused,
                )
            })?;
        }
        self.0.call(request).await
    }
}

// `crawl`'s own tests are built hermetic, by its dev-dependency on itself
// with the feature. Without it the tests below would still pass while every
// other test of the crate resolved names for real, so its absence stops the
// build instead.
#[cfg(all(test, not(feature = "hermetic")))]
compile_error!(
    "crawl's tests must be built with its `hermetic` feature: crawl/Cargo.toml's \
     dev-dependency on itself turns it on"
);

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use super::*;

    /// What `LoopbackOnly` answers for `host`, as addresses or the error's
    /// text.
    async fn resolve(host: &str) -> Result<Vec<SocketAddr>, String> {
        let name = Name::from_str(host).map_err(|err| err.to_string())?;
        LoopbackOnly
            .resolve(name)
            .await
            .map(Iterator::collect)
            .map_err(|err| err.to_string())
    }

    /// Proves a real host's name is refused, saying why.
    #[tokio::test]
    async fn a_real_host_is_refused() {
        for host in [
            "example.com",
            "news.example",
            "robots.invalid",
            "localhost.example",
        ] {
            let answer = resolve(host).await;
            let Err(message) = answer else {
                panic!("{host} must be refused: {answer:?}");
            };
            assert!(
                message.contains("a test tried to reach the network") && message.contains(host),
                "{message}"
            );
        }
    }

    /// Proves `localhost`, the names under it and loopback addresses resolve
    /// to loopback, however they are written.
    #[tokio::test]
    async fn loopback_names_resolve_to_loopback() -> Result<(), String> {
        for host in [
            "localhost",
            "LOCALHOST.",
            "site.localhost",
            "127.0.0.1",
            "::1",
        ] {
            let addresses = resolve(host).await?;
            assert!(
                !addresses.is_empty() && addresses.iter().all(|at| at.ip().is_loopback()),
                "{host}: {addresses:?}"
            );
        }
        Ok(())
    }

    /// Proves an address off the machine is refused, saying why, however it
    /// is written, and that a loopback address is not.
    #[test]
    fn an_address_off_the_machine_is_refused() {
        for host in [
            "203.0.113.7",
            "2001:db8::1",
            "[2001:db8::1]",
            "169.254.169.254",
        ] {
            let Err(refused) = refuse_ip(host) else {
                panic!("{host} must be refused");
            };
            let message = refused.to_string();
            assert!(
                message.contains("a test tried to reach the network") && message.contains(host),
                "{message}"
            );
        }
        for host in ["127.0.0.1", "127.8.9.10", "::1", "[::1]"] {
            assert!(refuse_ip(host).is_ok(), "{host}");
        }
    }

    /// Proves a name is left to the resolver: the check is for addresses,
    /// which no resolver is asked about.
    #[test]
    fn a_name_is_left_to_the_resolver() {
        for host in ["example.com", "localhost", "site.localhost"] {
            assert!(refuse_ip(host).is_ok(), "{host}");
        }
    }

    /// Proves an address a harness admits is reached, and resolves, as a
    /// loopback one is; no other test names it.
    #[tokio::test]
    async fn an_admitted_address_is_on_the_machine() -> Result<(), String> {
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77));
        assert!(refuse_ip("198.51.100.77").is_err());
        admit(ip);
        assert!(refuse_ip("198.51.100.77").is_ok());
        assert!(refuse_off_machine("198.51.100.77").is_ok());
        assert_eq!(resolve("198.51.100.77").await?, [SocketAddr::new(ip, 0)]);
        Ok(())
    }

    /// Proves the Google Cloud Storage feed's client refuses an address off
    /// the machine, its metadata server's among them, before it connects.
    #[cfg(feature = "gcs")]
    #[tokio::test]
    async fn the_gcs_client_refuses_an_address() -> Result<(), String> {
        use object_store::client::{HttpConnector as _, HttpRequest};
        let client = GcsConnector
            .connect(&object_store::client::ClientOptions::default())
            .map_err(|err| err.to_string())?;
        let mut request = HttpRequest::new(String::new().into());
        *request.uri_mut() = "http://169.254.169.254/computeMetadata/v1/"
            .parse()
            .map_err(|err: http::uri::InvalidUri| err.to_string())?;
        let Err(err) = client.execute(request).await else {
            return Err("169.254.169.254 must be refused".to_owned());
        };
        let mut chain = Vec::new();
        let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&err);
        while let Some(current) = cause {
            chain.push(current.to_string());
            cause = current.source();
        }
        assert!(
            chain
                .iter()
                .any(|message| message.contains("a test tried to reach the network")),
            "{chain:?}"
        );
        Ok(())
    }

    /// Proves a client that does not resolve through `reqwest`, the NATS
    /// feed's, is held to the same rule.
    #[test]
    fn a_client_resolving_itself_is_held_to_loopback() {
        for host in ["127.0.0.1", "[::1]", "localhost", "nats.localhost"] {
            assert!(refuse_off_machine(host).is_ok(), "{host}");
        }
        for host in ["nats.example", "10.0.0.1", "[2001:db8::1]"] {
            assert!(refuse_off_machine(host).is_err(), "{host}");
        }
    }
}
