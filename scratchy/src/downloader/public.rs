//! The public internet only: the downloader's guard, with
//! `allow_private = false`, against a crawl reaching a private network.
//!
//! # Why
//!
//! A crawl fetches what it is told to, and a service crawls what agents and
//! people submit. A start URL of `http://169.254.169.254/` reads a cloud's
//! metadata server, `http://10.0.0.5/admin` a host behind the firewall; a
//! public name can resolve to either. With [`Settings::allow_private`]
//! off, the downloader refuses every request whose host is a private
//! address (see [`crate::host::is_private_ip`]): an address written in the
//! URL before anything is sent, and a name after it resolves, so a public
//! name pointing at a private address is refused too.
//!
//! # How
//!
//! * A name: [`PublicOnly`] is the client's resolver. It resolves the name
//!   as the client would, and answers [`PrivateAddress`] when any address
//!   it got is private, so no connection is made. The downloader reads
//!   that cause beneath `reqwest`'s error back as [`Error::Dropped`].
//! * An address: no resolver is asked about one, so the downloader asks
//!   [`refuse`] of each request's host before it sends, and the redirect
//!   policy of a client that follows redirects itself asks it of each hop.
//!
//! A refusal is a decision, as a `robots.txt` one is, and is shown as one:
//! [`Error::Dropped`] with [`REFUSED`] as its reason.
//!
//! [`Settings::allow_private`]: crate::settings::Settings::allow_private
//! [`Error::Dropped`]: crate::Error::Dropped
//! [`PublicOnly`]: crate::downloader::public::PublicOnly
//! [`PrivateAddress`]: crate::downloader::public::PrivateAddress
//! [`refuse`]: crate::downloader::public::refuse
//! [`REFUSED`]: crate::downloader::public::REFUSED

use std::net::{SocketAddr, ToSocketAddrs as _};
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::host::{is_private_host, is_private_ip};

/// Why a request was refused: the reason of the [`crate::Error::Dropped`]
/// the downloader answers with. Fixed words: the host is the crawl's own
/// input, and may be a credential-bearing URL's.
pub const REFUSED: &str = "a private address (loopback, link-local or a private range), which \
                           this crawl may not reach (allow_private is off)";

/// A name that resolved to a private address, or an address that is one.
#[derive(Debug, thiserror::Error)]
#[error("{REFUSED}")]
pub struct PrivateAddress;

/// Refuses `host`, the host of a URL about to be sent, when it is written
/// as a private address or as `localhost` ([`is_private_host`]). A public
/// name is left to [`PublicOnly`], which judges what it resolves to.
///
/// # Errors
///
/// [`PrivateAddress`].
pub fn refuse(host: &str) -> Result<(), PrivateAddress> {
    if is_private_host(host) {
        Err(PrivateAddress)
    } else {
        Ok(())
    }
}

/// Whether a [`PrivateAddress`] is among the causes of `err`: a name the
/// resolver refused, beneath the client's connect error.
pub(crate) fn refused_beneath(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = err.source();
    while let Some(current) = cause {
        if current.is::<PrivateAddress>() {
            return true;
        }
        cause = current.source();
    }
    false
}

/// A resolver that answers only public addresses: it asks `inner`, and
/// refuses the name with [`PrivateAddress`] when any address it answered
/// is private. One private answer among public ones refuses the name: a
/// client may connect to any of them.
#[derive(Clone)]
pub struct PublicOnly {
    /// What resolves the name: the system's resolver, or, in a hermetic
    /// build, `crate::hermetic::LoopbackOnly`.
    inner: Arc<dyn Resolve>,
}

impl PublicOnly {
    /// Public answers of `inner`.
    pub fn new(inner: Arc<dyn Resolve>) -> Self {
        Self { inner }
    }

    /// Public answers of the resolver a client of this build would use:
    /// the system's, or, in a hermetic build, the loopback-only one, so a
    /// test stays on the machine (and is refused everything, every loopback
    /// address being private).
    #[must_use]
    pub fn of_this_build() -> Self {
        if crate::HERMETIC {
            Self::new(Arc::new(crate::hermetic::LoopbackOnly))
        } else {
            Self::new(Arc::new(System))
        }
    }
}

impl std::fmt::Debug for PublicOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublicOnly").finish_non_exhaustive()
    }
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let asked = self.inner.resolve(name);
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = asked.await?.collect();
            if addresses.iter().any(|address| is_private_ip(address.ip())) {
                return Err(Box::new(PrivateAddress) as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// The system's resolver, `getaddrinfo` on the blocking pool, as `reqwest`'s
/// own default resolves: what [`PublicOnly`] asks outside a hermetic build.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Resolve for System {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = tokio::task::spawn_blocking(move || {
                (host.as_str(), 0)
                    .to_socket_addrs()
                    .map(Iterator::collect::<Vec<_>>)
            })
            .await
            .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?
            .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use super::*;

    /// A resolver answering `addresses` for every name.
    struct Fixed(Vec<SocketAddr>);

    impl Resolve for Fixed {
        fn resolve(&self, _name: Name) -> Resolving {
            let addresses = self.0.clone();
            Box::pin(async move { Ok(Box::new(addresses.into_iter()) as Addrs) })
        }
    }

    /// What `PublicOnly` over `Fixed(addresses)` answers for a public name.
    async fn answer(addresses: &[&str]) -> Result<Vec<SocketAddr>, String> {
        let parsed = addresses
            .iter()
            .map(|text| {
                text.parse::<std::net::IpAddr>()
                    .map(|ip| SocketAddr::new(ip, 0))
                    .map_err(|err| err.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let name = Name::from_str("public.example").map_err(|err| err.to_string())?;
        PublicOnly::new(Arc::new(Fixed(parsed)))
            .resolve(name)
            .await
            .map(Iterator::collect)
            .map_err(|err| err.to_string())
    }

    /// Proves a public name resolving to a private address is refused, as
    /// is one with a private address among public ones, and a public
    /// answer passes whole.
    #[tokio::test]
    async fn a_name_resolving_to_a_private_address_is_refused() -> Result<(), String> {
        for private in [
            &["10.0.0.5"][..],
            &["203.0.113.7", "169.254.169.254"],
            &["::1"],
        ] {
            let Err(message) = answer(private).await else {
                return Err(format!("{private:?} must be refused"));
            };
            assert!(message.contains("allow_private is off"), "{message}");
        }
        assert_eq!(answer(&["203.0.113.7"]).await?.len(), 1);
        Ok(())
    }

    /// Proves an address written as the host is refused before any
    /// resolver is asked, and a name is left to the resolver.
    #[test]
    fn an_address_written_as_the_host_is_refused() {
        for host in ["127.0.0.1", "[::1]", "192.168.0.10", "localhost"] {
            assert!(refuse(host).is_err(), "{host}");
        }
        for host in ["203.0.113.7", "example.com"] {
            assert!(refuse(host).is_ok(), "{host}");
        }
    }
}
