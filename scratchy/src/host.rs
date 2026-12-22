//! Host matching: the one place that decides whether a host belongs to a
//! domain.
//!
//! # Why this module exists
//!
//! Several parts of a crawl ask the same question, "is this host one the
//! domains I was configured with name?": the offsite spider
//! middleware filtering extracted links, the redirect middleware deciding
//! whether a hop leaves the allowed domains, and the HTTP auth middleware
//! deciding whether to attach credentials.
//!
//! That rule used to be written out twice, and the copies drifted. One
//! lower-cased both sides and the other compared them verbatim, so a spider
//! whose `allowed_domains` contained an upper-case letter matched nothing at
//! all: `Url` always reports a lower-case host, so `"example.com" ==
//! "Example.com"` was false and every link was dropped as offsite, silently.
//!
//! So the rule lives here, once. **New code that needs it calls
//! `matches_domain` or `matches_any` rather than writing the comparison
//! again**, which is what keeps the two answers from disagreeing.
//!
//! # The rule
//!
//! A configured domain is a pattern of dot-separated labels:
//!
//! * a plain name, `example.com`, matches that host exactly;
//! * a `*` label stands for one or more whole labels: `*.example.com`
//!   matches `www.example.com` and `a.b.example.com`, never
//!   `example.com` itself; `example.*` matches `example.co.uk`;
//! * an IP address matches only itself.
//!
//! Comparison is ASCII case-insensitive, and the configured side is read as
//! `Url` reads a host (see [`check_domain`]). A pattern [`check_domain`]
//! refuses matches nothing: a `*` inside a label (`*example.com`), a bare
//! `*`, more than [`MOST_WILDCARDS`] `*` labels, or one that fixes no label
//! but a public suffix (`*.com`, `*.co.uk`), which would admit a whole
//! slice of the web.
//!
//! # The domains a spider stays on
//!
//! The policy that picks those domains when a spider names none,
//! `default_allowed_domains`, lives here for the same reason: it was written
//! out once per ready-made spider.

/// The most `*` labels a domain pattern may hold: enough for any site,
/// and few enough that matching a host stays cheap on every link.
pub const MOST_WILDCARDS: usize = 4;

/// Why [`check_domain`] refuses a configured domain. Its words never quote
/// the domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DomainRefusal {
    /// Empty, or not a host name or address (a scheme, port or path).
    #[error("is not a host name, address or pattern (no scheme, port or path)")]
    NotAHost,
    /// A `*` inside a label, not standing for a whole one.
    #[error("has a `*` inside a label; a `*` stands for whole labels (`*.example.com`)")]
    WildcardInLabel,
    /// Every label a `*`.
    #[error("is only `*`, which would match every host")]
    OnlyWildcards,
    /// More than [`MOST_WILDCARDS`] `*` labels.
    #[error("has more than four `*` labels")]
    TooManyWildcards,
    /// No fixed label but a public suffix.
    #[error("fixes no label but a public suffix (`*.com`), which would match much of the web")]
    PublicSuffix,
}

impl DomainRefusal {
    /// The refusal in fixed words, the same as its `Display`, for a caller
    /// that builds a finding from it.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NotAHost => "is not a host name, address or pattern (no scheme, port or path)",
            Self::WildcardInLabel => {
                "has a `*` inside a label; a `*` stands for whole labels (`*.example.com`)"
            }
            Self::OnlyWildcards => "is only `*`, which would match every host",
            Self::TooManyWildcards => "has more than four `*` labels",
            Self::PublicSuffix => {
                "fixes no label but a public suffix (`*.com`), which would match much of the web"
            }
        }
    }
}

/// Whether `host` matches the configured domain `domain` (see the module
/// doc for the patterns).
///
/// Both sides are compared without regard to ASCII case, because `Url`
/// lower-cases the hosts it parses while a configured domain is whatever
/// the user typed. The configured side is read the way `Url` reads a host,
/// so `.example.com`, `example.com.` and a Unicode name match the hosts
/// they name. A trailing dot on `host` is the same name as without it
/// (`example.com.` is fully qualified), so it is dropped before comparing:
/// kept, it slipped `attacker.com.` past `httpauth`'s domain.
///
/// A domain [`check_domain`] refuses matches nothing.
///
/// ```
/// use scratchy::host::matches_domain;
///
/// assert!(matches_domain("example.com", "example.com"));
/// assert!(!matches_domain("www.example.com", "example.com"));
/// assert!(matches_domain("www.example.com", "*.Example.COM"));
/// assert!(!matches_domain("example.com", "*.example.com"));
/// assert!(matches_domain("example.co.uk", "example.*"));
/// assert!(!matches_domain("anything.com", "*.com"));
/// assert!(!matches_domain("attacker.com.", ""));
/// ```
#[must_use]
pub fn matches_domain(host: &str, domain: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    match configured(domain) {
        Ok(Configured::Name(name)) => host.eq_ignore_ascii_case(&name),
        Ok(Configured::Pattern(labels)) => {
            let host: Vec<&str> = host.split('.').collect();
            matches_labels(&host, &labels)
        }
        Ok(Configured::Address(address)) => host.eq_ignore_ascii_case(&address),
        Err(_) => false,
    }
}

/// Whether `domain` is a domain [`matches_domain`] reads, and if not, why.
///
/// # Errors
///
/// The [`DomainRefusal`] saying what is wrong with it.
pub fn check_domain(domain: &str) -> Result<(), DomainRefusal> {
    configured(domain).map(|_| ())
}

/// A configured domain as `Url` would spell the hosts it names.
enum Configured<'a> {
    /// A domain name with no `*`: it matches only itself.
    Name(std::borrow::Cow<'a, str>),
    /// A name with `*` labels.
    Pattern(Vec<Label<'a>>),
    /// An IPv4 or bracketed IPv6 address: it matches only itself.
    Address(String),
}

/// One label of a [`Configured::Pattern`].
enum Label<'a> {
    /// `*`: one or more whole labels.
    Any,
    /// A label as `Url` spells it.
    Exact(std::borrow::Cow<'a, str>),
}

/// Reads a configured domain the way `Url` reads a host: leading dots and
/// one trailing dot dropped, lower-cased, a Unicode name in its `xn--` form,
/// each `*` label kept as a wildcard; or why it is refused.
///
/// This is the one reading every configured domain list gets (a spider's
/// allowed domains, the `httpauth` domain), because each of them reaches
/// the comparison through [`matches_domain`].
fn configured(domain: &str) -> Result<Configured<'_>, DomainRefusal> {
    let trimmed = domain.trim().trim_start_matches('.');
    let trimmed = trimmed.strip_suffix('.').unwrap_or(trimmed);
    if !trimmed.contains('*') {
        return configured_host(trimmed).ok_or(DomainRefusal::NotAHost);
    }
    let mut labels = Vec::new();
    for label in trimmed.split('.') {
        labels.push(match label {
            "*" => Label::Any,
            _ if label.contains('*') => return Err(DomainRefusal::WildcardInLabel),
            _ => Label::Exact(configured_label(label).ok_or(DomainRefusal::NotAHost)?),
        });
    }
    let wildcards = labels
        .iter()
        .filter(|label| matches!(label, Label::Any))
        .count();
    if wildcards == labels.len() {
        return Err(DomainRefusal::OnlyWildcards);
    }
    if wildcards > MOST_WILDCARDS {
        return Err(DomainRefusal::TooManyWildcards);
    }
    if fixes_only_a_public_suffix(&labels) {
        return Err(DomainRefusal::PublicSuffix);
    }
    Ok(Configured::Pattern(labels))
}

/// Whether `labels` fix no label but a public suffix: the labels after the
/// last `*`, when they are a public suffix (or none), are all the fixed
/// labels there are. `*.co.uk` and `*.*.com` do; `*.example.com`,
/// `example.*` and `www.*.com` do not.
fn fixes_only_a_public_suffix(labels: &[Label<'_>]) -> bool {
    let last_any = labels
        .iter()
        .rposition(|label| matches!(label, Label::Any))
        .unwrap_or(0);
    let tail: Vec<&str> = labels[last_any + 1..]
        .iter()
        .filter_map(|label| match label {
            Label::Exact(text) => Some(text.as_ref()),
            Label::Any => None,
        })
        .collect();
    let before = labels[..last_any]
        .iter()
        .any(|label| matches!(label, Label::Exact(_)));
    let tail_is_suffix = tail.is_empty() || {
        let joined = tail.join(".");
        psl::suffix(joined.as_bytes()).is_some_and(|suffix| suffix.as_bytes() == joined.as_bytes())
    };
    tail_is_suffix && !before
}

/// One label of a pattern as `Url` spells it, or `None` when it is not a
/// host label. A label of digits is kept as it is: alone, `Url` would read
/// it as an IPv4 address.
fn configured_label(label: &str) -> Option<std::borrow::Cow<'_, str>> {
    if label.is_empty() {
        return None;
    }
    if label
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Some(std::borrow::Cow::Borrowed(label));
    }
    match url::Host::parse(label).ok()? {
        url::Host::Domain(name) if !name.is_empty() && !name.contains('.') => {
            Some(std::borrow::Cow::Owned(name))
        }
        _ => None,
    }
}

/// Whether the labels of `host` match `pattern`, a `*` taking one or more
/// of them.
///
/// Dynamic programming over the pattern, one label at a time: `reached[i]`
/// says whether the pattern so far matches the first `i` labels of the
/// host. An exact label moves each reached position on by one label that
/// equals it; a `*` reaches every position past the first one reached. So
/// a match is one pass over the host per pattern label, linear in the
/// host's labels, never a backtracking search: tried `*`-split by
/// `*`-split, `*.*.*.example.com` against a link whose host holds four
/// thousand labels took some 10^10 steps, a crawl stalled by one link.
fn matches_labels(host: &[&str], pattern: &[Label<'_>]) -> bool {
    matches_labels_by(host, pattern, |host, label| {
        host.eq_ignore_ascii_case(label)
    })
}

/// [`matches_labels`] with `same` comparing a host label with a pattern's,
/// which a test counts the calls of.
fn matches_labels_by(
    host: &[&str],
    pattern: &[Label<'_>],
    mut same: impl FnMut(&str, &str) -> bool,
) -> bool {
    let mut reached = vec![false; host.len() + 1];
    reached[0] = true;
    for label in pattern {
        match label {
            Label::Any => {
                // Every position after the first reached one: a `*` takes
                // one label or more.
                let first = reached.iter().position(|&at| at);
                for (at, slot) in reached.iter_mut().enumerate() {
                    *slot = first.is_some_and(|first| at > first);
                }
            }
            Label::Exact(label) => {
                // Backwards, so each position reads the one before it as it
                // was before this label.
                for at in (1..=host.len()).rev() {
                    reached[at] = reached[at - 1] && same(host[at - 1], label);
                }
                reached[0] = false;
            }
        }
    }
    reached[host.len()]
}

/// Reads a configured name with no `*` the way `Url` reads a host. `None`
/// when it is not a host.
fn configured_host(trimmed: &str) -> Option<Configured<'_>> {
    // The common case, a plain lower-case ASCII name, is borrowed as it is:
    // `matches_domain` runs once per link per configured domain. A name whose
    // last label is a number is not plain: `Url` reads it as an IPv4 address
    // (`0.0.1`, or `1`), which matches only itself.
    let last_label_is_a_number = trimmed
        .rsplit('.')
        .next()
        .is_some_and(|label| !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_digit()));
    let plain = !trimmed.is_empty()
        && !last_label_is_a_number
        && trimmed.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'.'
        })
        && !trimmed.contains("..");
    if plain {
        return Some(Configured::Name(std::borrow::Cow::Borrowed(trimmed)));
    }
    match url::Host::parse(trimmed).ok()? {
        url::Host::Domain(name) if !name.is_empty() => {
            Some(Configured::Name(std::borrow::Cow::Owned(name)))
        }
        url::Host::Domain(_) => None,
        address @ (url::Host::Ipv4(_) | url::Host::Ipv6(_)) => {
            Some(Configured::Address(address.to_string()))
        }
    }
}

/// The name of the site `url` is on: its registrable domain (the public
/// suffix and one label before it, by `psl`), so `https://www.abc.net.au/`
/// is `abc.net.au`. A host with no registrable domain (an IP address,
/// `localhost`) is its host, with `:port` when the URL gives one, so two
/// sites a machine serves on two ports are two names. `None` for a URL
/// with no host.
///
/// ```
/// use scratchy::host::site_name;
/// use url::Url;
///
/// # fn main() -> Result<(), url::ParseError> {
/// assert_eq!(site_name(&Url::parse("https://www.abc.net.au/news")?).as_deref(), Some("abc.net.au"));
/// assert_eq!(site_name(&Url::parse("http://127.0.0.1:8088/")?).as_deref(), Some("127.0.0.1:8088"));
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn site_name(url: &url::Url) -> Option<String> {
    let host = url.host()?;
    // An unknown suffix (`.example`, `.test`) counts as one label, as the
    // list's implicit `*` rule reads it: `www.news.example` is
    // `news.example`.
    if let url::Host::Domain(name) = &host
        && let Some(domain) = psl::domain(name.as_bytes())
    {
        return std::str::from_utf8(domain.as_bytes())
            .ok()
            .map(str::to_owned);
    }
    let host = host.to_string();
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// Whether the downloader can fetch this URL at all.
///
/// # Why this lives here
///
/// `http` and `https` are the only schemes the downloader speaks, and that
/// one fact was written out five times: twice in `response.rs`, once each in
/// the redirect, meta-refresh and robots middlewares. Five copies of a rule
/// is five chances for one of them to be missing, and one of them was:
/// `Response::follow`, which the README quick start and the tutorial both
/// tell spider authors to call, built a request for
/// `href="javascript:void(0)"` while `links_in` two hundred lines away
/// filtered it. Each such request cost a throttle slot and a crawl error.
///
/// This module already exists to hold the URL rules that were duplicated
/// once before, so it holds this one too. **New code that needs the question
/// asked calls this rather than writing the comparison again.**
#[must_use]
pub fn is_fetchable(url: &url::Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// The longest URL, in bytes, that [`join`] builds from a page's reference.
///
/// Past what any server accepts in a request line (8 KiB is the common
/// ceiling), and far past `urllength_limit`'s default of 2083, so no URL a
/// crawl could fetch is refused by it.
pub const MAX_URL_BYTES: usize = 8 * 1024;

/// Resolves `reference`, as a page or a response header gives it, against
/// `base`: [`url::Url::join`], refused when the result would be longer than
/// [`MAX_URL_BYTES`].
///
/// # Why every join goes through this
///
/// `Url::join` copies the base's scheme, host and path into every URL it
/// builds, and a page chooses both sides: its `<base href>` and its links.
/// A page of a 1 MB `<base href>` and 20,000 `<a href=?N>`, 1.3 MB in all,
/// had the link extractor build 20,000 URLs of 1 MB each, 20 GB, on the
/// async worker, before `urllength_limit` saw any of them. The same join
/// resolved `Location`, meta refresh targets and microdata and `RDFa` URL
/// values, each written out where it was needed. The bound lives here, and
/// `crawl/clippy.toml` refuses `Url::join` anywhere else in the crate, so a
/// new place that resolves a reference cannot leave it out.
///
/// The length is checked before the join, on the base and the reference
/// together, so an oversized input costs nothing, and again on the result,
/// which percent-encoding can make longer than its parts.
///
/// # Errors
///
/// [`Error::Url`](crate::Error::Url) when the reference does not resolve,
/// and [`Error::Other`](crate::Error::Other) when the result would be longer
/// than [`MAX_URL_BYTES`]. Neither quotes the reference, which may carry
/// credentials.
pub fn join(base: &url::Url, reference: &str) -> crate::Result<url::Url> {
    let too_long = || {
        crate::Error::other(format!(
            "a reference resolves to a URL longer than {MAX_URL_BYTES} bytes"
        ))
    };
    if base.as_str().len().saturating_add(reference.len()) > MAX_URL_BYTES {
        return Err(too_long());
    }
    // The one call the crate's lint allows: this is the bounded join.
    #[allow(clippy::disallowed_methods)]
    let joined = base.join(reference)?;
    if joined.as_str().len() > MAX_URL_BYTES {
        return Err(too_long());
    }
    Ok(joined)
}

/// The name of the statistic bumped whenever a request is dropped for being
/// off-site, so the two places that drop one cannot spell it differently.
pub const OFFSITE_FILTERED: &str = "offsite/filtered";

/// The name of the statistic bumped when a redirect is allowed off-site
/// because its chain began at a start request.
///
/// A seed's redirect chain is exempt from the domain rule, because a start
/// URL has to be able to reach whatever it canonicalises to. That exemption
/// is what lets `http://www.example.com` settle on `https://example.com`,
/// and it is also what lets a consent interstitial on somebody else's
/// domain be followed. Both are wanted; leaving either unrecorded is not.
/// Counting them means a crawl that ended up somewhere unexpected says so
/// in its report instead of quietly returning pages from another site.
pub const OFFSITE_SEED_ALLOWED: &str = "offsite/seed_allowed";

/// Whether a crawl restricted to `domains` is allowed to fetch `url`.
///
/// This is the whole offsite policy, not just the comparison: an empty
/// `domains` list means the spider named no domains and every host is
/// allowed, and a URL with no host (a `data:` URL, say) is not.
///
/// Extracting only `matches_any` left this half written out twice, in the
/// offsite spider middleware and in the redirect middleware, and the second
/// copy is where the "every `dont_filter` request is exempt" bug lived: it
/// exempted retries as well as seeds. Callers now share the decision and
/// keep only their own exemption and what they do with a `false`.
#[must_use]
pub fn is_onsite(url: &url::Url, domains: &[String]) -> bool {
    if domains.is_empty() {
        return true;
    }
    url.host_str()
        .is_some_and(|host| matches_any(host, domains))
}

/// Whether `host` matches any of `domains`.
///
/// An empty `domains` list returns `false` here, because this function
/// answers only "does the host match", not "is the crawl allowed to go
/// there". Use `is_onsite` for the latter.
#[must_use]
pub fn matches_any(host: &str, domains: &[String]) -> bool {
    domains
        .iter()
        .any(|domain| matches_domain(host, domain.as_str()))
}

/// The domains a spider stays on when it was not told any: the hosts of its
/// seeds, sorted and de-duplicated.
///
/// # Why this is the default
///
/// A spider pointed at `https://example.com/` nearly always means "crawl
/// that site". With no domains the offsite middleware allows every host, so
/// the first link to somewhere else would take the crawl off across the
/// web. Deriving the domains from the seeds makes staying on the site the
/// thing that happens unless the spider asks for something else.
///
/// # Why this lives here
///
/// `LinkSpider`, `MetaSpider` and `RuleSpider` each wrote this out, and
/// `MetaSpider`'s copy said in a comment that it copied `LinkSpider`'s.
/// Copies of a policy drift the way the two copies of `matches_domain` did:
/// one gains a fix (say, for an IP-literal seed) and the others do not, and
/// then two spiders given the same seeds crawl different sites. **A spider
/// that derives its domains from its seeds calls this.** The test
/// `spiders::tests::the_spiders_derive_the_same_allowed_domains_from_the_same_seeds`
/// checks that the ready-made ones do.
///
/// # What comes out
///
/// - The host alone. `https://a.test:8443/x` gives `a.test`, so seeds that
///   differ only in scheme, port or path give one entry; the offsite rule
///   compares hosts and never ports.
/// - Spelled as `Url` spells it: lower-case for `http` and `https`, an
///   internationalised name in its `xn--` form, an IPv6 address in brackets.
///   So `HTTPS://A.test/` and `https://a.test/` are one entry.
/// - Nothing for a seed with no host, such as `mailto:` or `data:`.
/// - Sorted, so the list does not depend on the order the seeds came in.
///
/// # What an empty result means
///
/// `is_onsite` reads an empty list as "the spider named no domains" and
/// allows every host. So a spider with no seeds, or whose seeds all lack a
/// host, is unrestricted rather than confined to nothing. Such a spider
/// has no page to find links on (only `http` and `https` are fetchable, see
/// `is_fetchable`, and those always have a host), but one that means to be
/// restricted should name its domains rather than rely on this.
///
/// # The signature
///
/// `I: IntoIterator<Item = &'a Url>` accepts anything that yields borrowed
/// URLs: `&Vec<Url>` directly, or an adapter such as
/// `requests.iter().map(|request| &request.url)`, without collecting a
/// vector first. `'a` names how long those borrows last; the function only
/// reads them during the call and returns owned `String`s, so the result
/// outlives them.
///
/// ```
/// use scratchy::host::default_allowed_domains;
/// use url::Url;
///
/// # fn main() -> Result<(), url::ParseError> {
/// let seeds = [
///     Url::parse("https://www.example.com/")?,
///     Url::parse("http://WWW.example.com:8080/about")?,
///     Url::parse("mailto:hello@example.com")?,
/// ];
/// assert_eq!(default_allowed_domains(&seeds), ["www.example.com"]);
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn default_allowed_domains<'a, I>(seeds: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a url::Url>,
{
    // `filter_map` keeps only URLs that have a host (a `mailto:` URL has
    // none) and converts the borrowed `&str` host into an owned `String`.
    // `ToOwned::to_owned` is passed as a function instead of writing a
    // closure `|h| h.to_owned()`.
    let mut domains: Vec<String> = seeds
        .into_iter()
        .filter_map(|url| url.host_str().map(ToOwned::to_owned))
        .collect();
    // `dedup` only removes adjacent duplicates, so the list must be sorted
    // first; sorting also gives a stable order for tests.
    domains.sort();
    domains.dedup();
    domains
}

/// `host` without the brackets a URL writes an IPv6 address in.
pub(crate) fn unbracketed(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host)
}

/// Whether `ip` is anywhere but the public internet: loopback
/// (`127.0.0.0/8`, `::1`), link-local (`169.254.0.0/16`, `fe80::/10`), a
/// private range (RFC 1918's `10.0.0.0/8`, `172.16.0.0/12` and
/// `192.168.0.0/16`; `fc00::/7`; the old site-local `fec0::/10`), the
/// shared range a carrier, a cloud's pods and its metadata server use
/// (`100.64.0.0/10`), the protocol and benchmark ranges (`192.0.0.0/24`,
/// `198.18.0.0/15`), `0.0.0.0/8`, multicast (`224.0.0.0/4`, `ff00::/8`)
/// and the reserved top of IPv4 (`240.0.0.0/4`, broadcast included). An
/// IPv4 address written inside IPv6 is judged as the IPv4 address it is:
/// mapped (`::ffff:10.0.0.1`), compatible (`::10.0.0.1`), NAT64
/// (`64:ff9b::/96`) and 6to4 (`2002::/16`).
///
/// The one range check behind every refusal of a private address: a
/// service validating a spider's hosts, and the downloader refusing an
/// address after its name resolved (`downloader::public`). A
/// cloud's metadata server (`169.254.169.254`, `100.100.100.200`) is
/// among them.
#[must_use]
pub fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            v4.is_loopback()
                || v4.is_link_local()
                || v4.is_private()
                // 0.0.0.0/8, "this network", the unspecified address in it.
                || a == 0
                // 100.64.0.0/10, shared address space (RFC 6598).
                || (a == 100 && b & 0xc0 == 64)
                // 192.0.0.0/24, protocol assignments (RFC 6890).
                || (a == 192 && b == 0 && c == 0)
                // 198.18.0.0/15, benchmarking (RFC 2544).
                || (a == 198 && b & 0xfe == 18)
                // 224.0.0.0/4 multicast and 240.0.0.0/4 reserved.
                || a >= 224
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = embedded_ipv4(v6) {
                return is_private_ip(std::net::IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                // fc00::/7, unique local addresses.
                || first & 0xfe00 == 0xfc00
                // fe80::/10 link-local and fec0::/10 site-local unicast.
                || first & 0xff80 == 0xfe80
                // ff00::/8, multicast.
                || first & 0xff00 == 0xff00
        }
    }
}

/// The IPv4 address `v6` carries, when it is one written inside IPv6:
/// mapped (`::ffff:a.b.c.d`), compatible (`::a.b.c.d`, but not `::` or
/// `::1`, which are IPv6's own), NAT64's well-known prefix
/// (`64:ff9b::/96`, RFC 6052) or 6to4 (`2002:AABB:CCDD::/48`, RFC 3056).
fn embedded_ipv4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    let segments = v6.segments();
    let last = || {
        let [a, b] = segments[6].to_be_bytes();
        let [c, d] = segments[7].to_be_bytes();
        std::net::Ipv4Addr::new(a, b, c, d)
    };
    match segments {
        [0, 0, 0, 0, 0, 0, high, low] if high != 0 || low > 1 => Some(last()),
        [0x64, 0xff9b, 0, 0, 0, 0, _, _] => Some(last()),
        [0x2002, high, low, ..] => {
            let [a, b] = high.to_be_bytes();
            let [c, d] = low.to_be_bytes();
            Some(std::net::Ipv4Addr::new(a, b, c, d))
        }
        _ => None,
    }
}

/// Whether `host`, as a URL or a spider's allowed hosts write it, names a
/// private address without being resolved: an IP literal
/// [`is_private_ip`] holds private (brackets and all), or `localhost` or a
/// name under it (`site.localhost`, RFC 6761), in any case, with or without
/// a trailing dot. Any other name is judged only once it resolves.
#[must_use]
pub fn is_private_host(host: &str) -> bool {
    let bare = unbracketed(host.trim());
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return is_private_ip(ip);
    }
    let name = bare
        .strip_suffix('.')
        .unwrap_or(bare)
        .trim_start_matches('.')
        .to_ascii_lowercase();
    name == "localhost" || name.ends_with(".localhost")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves a plain name matches only itself, and a `*` label stands for
    /// one or more whole labels, never none and never part of one:
    /// `notexample.com` and `example.com.evil` match no pattern of
    /// `example.com`.
    #[test]
    fn a_name_matches_itself_and_a_pattern_its_labels() {
        let rows: &[(&str, &str, bool)] = &[
            ("example.com", "example.com", true),
            ("www.example.com", "example.com", false),
            ("www.example.com", "*.example.com", true),
            ("deep.www.example.com", "*.example.com", true),
            ("example.com", "*.example.com", false),
            ("notexample.com", "*.example.com", false),
            ("example.com.evil", "*.example.com", false),
            ("example.co.uk", "example.*", true),
            ("example.com", "example.*", true),
            ("example", "example.*", false),
            ("www.a.example.com", "www.*.example.com", true),
            ("www.example.com", "www.*.example.com", false),
            ("a.b.example.com", "*.*.example.com", true),
            ("a.example.com", "*.*.example.com", false),
            ("www.example.com", "*.EXAMPLE.com", true),
            ("www.xn--e1afmkfd.com", "*.пример.com", true),
            ("", "example.com", false),
            ("", "*.example.com", false),
        ];
        for &(host, domain, expected) in rows {
            assert_eq!(
                matches_domain(host, domain),
                expected,
                "matches_domain({host:?}, {domain:?})"
            );
        }
    }

    /// Proves matching a host is bounded by its labels times the pattern's,
    /// whatever the `*`s: a link host of four thousand labels, which `Url`
    /// accepts within [`MAX_URL_BYTES`], against a pattern of the most `*`s,
    /// matched and not matched.
    ///
    /// Each `*` tried every split of the labels left, so
    /// `*.*.*.example.com` against such a host was some 10^10 comparisons:
    /// one link on a page stalled the crawl.
    #[test]
    fn a_long_host_is_matched_in_one_pass_per_pattern_label() -> crate::error::Result<()> {
        let many = "a.".repeat(4_000);
        // `Url` accepts such a host: nothing but the URL's length bounds it.
        let url = url::Url::parse(&format!("http://{many}example.net/"))?;
        assert!(url.as_str().len() <= MAX_URL_BYTES);
        for (host, domain, expected) in [
            (format!("{many}example.com"), "*.*.*.*.example.com", true),
            (format!("{many}example.net"), "*.*.*.*.example.com", false),
            (format!("{many}example.net"), "*.*.*.example.com", false),
            (format!("x.{many}y.z"), "x.*.*.y.z", true),
            (format!("x.{many}y"), "x.*.*.y.z", false),
        ] {
            let labels: Vec<&str> = host.split('.').collect();
            let Ok(Configured::Pattern(pattern)) = configured(domain) else {
                return Err(crate::error::Error::other(format!("{domain} is a pattern")));
            };
            // Asked at each comparison, so a search past the bound fails
            // at once rather than running for hours.
            let bound = labels.len() * pattern.len();
            let mut comparisons = 0_usize;
            let matched = matches_labels_by(&labels, &pattern, |host, label| {
                comparisons += 1;
                assert!(
                    comparisons <= bound,
                    "{domain}: past {bound} comparisons over {} labels",
                    labels.len()
                );
                host.eq_ignore_ascii_case(label)
            });
            assert_eq!(matched, expected, "{domain}");
            assert_eq!(matches_domain(&host, domain), expected, "{domain}");
        }
        Ok(())
    }

    /// Proves each pattern `check_domain` refuses, and that a refused one
    /// matches nothing: a `*` inside a label, only `*`s, too many `*`s, and
    /// a pattern fixing no label but a public suffix, which would admit a
    /// slice of the web.
    #[test]
    fn a_pattern_that_says_too_little_is_refused_and_matches_nothing() {
        let rows: &[(&str, DomainRefusal)] = &[
            ("", DomainRefusal::NotAHost),
            ("example.com:8080", DomainRefusal::NotAHost),
            ("*.exa mple.com", DomainRefusal::NotAHost),
            ("*example.com", DomainRefusal::WildcardInLabel),
            ("www.ex*.com", DomainRefusal::WildcardInLabel),
            ("*", DomainRefusal::OnlyWildcards),
            ("*.*", DomainRefusal::OnlyWildcards),
            ("*.*.*.*.*.example.com", DomainRefusal::TooManyWildcards),
            ("*.com", DomainRefusal::PublicSuffix),
            ("*.co.uk", DomainRefusal::PublicSuffix),
            ("*.*.com", DomainRefusal::PublicSuffix),
        ];
        for &(domain, refusal) in rows {
            assert_eq!(check_domain(domain), Err(refusal), "{domain:?}");
            assert!(!matches_domain("www.example.com", domain), "{domain:?}");
        }
        for good in [
            "example.com",
            "*.example.com",
            "example.*",
            "www.*.com",
            "*.*.*.*.example.com",
            "127.0.0.1",
        ] {
            assert_eq!(check_domain(good), Ok(()), "{good:?}");
        }
    }

    /// Proves the comparison ignores ASCII case on both sides. This is the
    /// defect that made the rule worth centralising: `Url` lower-cases the
    /// host it parses, so a configured domain with any capital letter used
    /// to match nothing and drop every link as offsite.
    #[test]
    fn comparison_ignores_case_on_both_sides() {
        assert!(matches_domain("example.com", "Example.com"));
        assert!(matches_domain("example.com", "EXAMPLE.COM"));
        assert!(matches_domain("WWW.Example.com", "www.example.com"));
        assert!(matches_any(
            "www.example.com",
            &["Other.test".to_owned(), "*.EXAMPLE.com".to_owned()]
        ));
    }

    /// Proves an empty domain list matches nothing, and that a non-ASCII
    /// host neither panics nor matches what it does not name.
    #[test]
    fn handles_empty_lists_and_non_ascii_hosts() {
        assert!(!matches_any("example.com", &[]));
        // A configured Unicode domain is read in its `xn--` form, the form
        // `Url` gives the host.
        assert!(matches_domain("xn--e1afmkfd.com", "пример.com"));
        assert!(!matches_domain("пример", "мер"));
        assert!(!matches_domain("пример.com", "*.мер.com"));
    }

    /// Proves every spelling of a configured domain is read the way `Url`
    /// reads a host, and that one naming no host matches nothing.
    ///
    /// Each row was a way a configured list went wrong while the domain was
    /// compared as typed: a leading dot matched nothing (every link dropped
    /// as offsite), a trailing dot on the page's host slipped past a domain
    /// filter, and an empty domain matched any host written with a trailing
    /// dot, which sent `httpauth` credentials to it.
    #[test]
    fn a_configured_domain_is_read_as_a_host() -> crate::Result<()> {
        let rows: &[(&str, &str, bool)] = &[
            ("example.com", ".example.com", true),
            ("example.com", "example.com.", true),
            ("www.example.com.", "www.example.com", true),
            ("example.com.", "example.com", true),
            ("example.com", " Example.com ", true),
            ("www.example.com", ".*.example.com", true),
            ("xn--e1afmkfd.test", "ПРИМЕР.test", true),
            ("attacker.com.", "", false),
            ("attacker.com.", ".", false),
            ("attacker.com", "", false),
            ("attacker.com.", "..", false),
            ("example.com", "example.com:8080", false),
            ("example.com", "https://example.com", false),
            ("127.0.0.1", "127.0.0.1", true),
            ("10.0.0.1", "0.0.1", false),
            ("[::1]", "[::1]", true),
            ("[::1]", "::1]", false),
            ("www.example123.com", "*.example123.com", true),
            ("10.0.0.1", "1", false),
            ("0.0.0.1", "1", true),
        ];
        for &(host, domain, expected) in rows {
            assert_eq!(
                matches_domain(host, domain),
                expected,
                "matches_domain({host:?}, {domain:?})"
            );
        }
        assert!(!is_onsite(
            &url::Url::parse("https://evil.test./")?,
            &[String::new()]
        ));
        Ok(())
    }

    /// Proves the one rule about which schemes the downloader speaks.
    ///
    /// It was written out five times, and one copy was missing: the method
    /// the README quick start tells spider authors to call built a request
    /// for `javascript:void(0)` while the link extractor filtered it. This
    /// test is what the five sites now share.
    #[test]
    fn only_http_and_https_are_fetchable() -> crate::Result<()> {
        for good in ["http://example.com/", "https://example.com/a?b#c"] {
            assert!(is_fetchable(&url::Url::parse(good)?), "{good}");
        }
        for bad in [
            "javascript:void(0)",
            "mailto:a@example.com",
            "data:text/plain,hi",
            "ftp://example.com/f",
            "file:///etc/passwd",
            "about:blank",
        ] {
            assert!(!is_fetchable(&url::Url::parse(bad)?), "{bad}");
        }
        Ok(())
    }

    /// Proves the policy half: no configured domains allows everything, a
    /// hostless URL is never on-site, and the suffix rule still applies.
    #[test]
    fn the_offsite_policy_treats_an_empty_list_as_unrestricted() -> crate::Result<()> {
        // The test returns `Result` so `?` can replace `unwrap`, which the
        // crate's lints forbid outside of error handling.
        let page = url::Url::parse("https://www.example.com/a")?;
        assert!(is_onsite(&page, &[]));
        assert!(is_onsite(&page, &["*.Example.com".to_owned()]));
        assert!(!is_onsite(&page, &["Example.com".to_owned()]));
        assert!(!is_onsite(&page, &["other.test".to_owned()]));
        // A URL with no host, such as `data:`, is never on-site when the
        // spider named domains, but is not filtered when it named none.
        let hostless = url::Url::parse("data:text/plain,hi")?;
        assert!(!is_onsite(&hostless, &["example.com".to_owned()]));
        assert!(is_onsite(&hostless, &[]));
        Ok(())
    }

    /// Proves the default-domains policy on the seeds that make it more than
    /// "collect the hosts": a port, a scheme and a case that differ on one
    /// host collapse to one entry, a Unicode host in two cases collapses to
    /// its `xn--` form, IP literals keep `Url`'s spelling, hostless seeds add
    /// nothing, and the order given does not matter.
    #[test]
    fn default_domains_are_the_seeds_hosts_sorted_and_unique() -> crate::Result<()> {
        let seeds = [
            "https://b.test:8443/x",
            "http://B.TEST/",
            "mailto:someone@c.test",
            "https://ПРИМЕР.test/",
            "https://пример.test/a",
            "http://[::1]:8080/",
            "http://127.0.0.1/",
            "https://a.test/",
            "data:text/plain,hi",
        ]
        .iter()
        .map(|seed| url::Url::parse(seed))
        .collect::<Result<Vec<_>, _>>()?;

        let derived = default_allowed_domains(&seeds);
        assert_eq!(
            derived,
            [
                "127.0.0.1",
                "[::1]",
                "a.test",
                "b.test",
                "xn--e1afmkfd.test"
            ],
            "one entry per host, as `Url` spells it, sorted"
        );
        // `rev` walks the same seeds backwards.
        assert_eq!(
            default_allowed_domains(seeds.iter().rev()),
            derived,
            "the seeds' order does not change the list"
        );

        // No seeds, or only hostless ones, derive nothing, and the offsite
        // policy reads nothing as "every host": unrestricted, not blocked.
        {
            let default_allowed_domains = default_allowed_domains(std::iter::empty());
            assert!(
                default_allowed_domains.is_empty(),
                "{default_allowed_domains:?}"
            );
        }
        let hostless =
            default_allowed_domains(seeds.iter().filter(|seed| seed.host_str().is_none()));
        assert!(hostless.is_empty(), "a seed with no host adds no domain");
        assert!(is_onsite(
            &url::Url::parse("https://anywhere.test/")?,
            &hostless
        ));
        Ok(())
    }

    /// Proves every range the guard refuses is refused, however it is
    /// written, and a public address or name is not.
    #[test]
    fn private_hosts_are_told_from_public_ones() {
        for host in [
            "127.0.0.1",
            "127.8.9.10",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "::1",
            "[::1]",
            "::",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "[::ffff:10.0.0.1]",
            "100.64.0.1",
            "100.100.100.200",
            "192.0.0.8",
            "198.18.0.1",
            "224.0.0.251",
            "240.0.0.1",
            "255.255.255.255",
            "fec0::1",
            "ff02::1",
            "[::10.0.0.1]",
            "[64:ff9b::a9fe:a9fe]",
            "[2002:a9fe:a9fe::1]",
            "100.64.0.10",
            "100.127.255.255",
            "198.19.255.255",
            "64:ff9b::a00:1",
            "[64:ff9b::7f00:1]",
            "localhost",
            "LOCALHOST.",
            "site.localhost",
        ] {
            assert!(is_private_host(host), "{host} is private");
        }
        for host in [
            "203.0.113.7",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "198.17.0.1",
            "198.20.0.1",
            "64:ff9b::808:808",
            "8.8.8.8",
            "2001:db8::1",
            "[2606:4700::1111]",
            "100.63.255.255",
            "100.128.0.1",
            "[64:ff9b::808:808]",
            "[2002:808:808::1]",
            "example.com",
            "localhost.example",
        ] {
            assert!(!is_private_host(host), "{host} is public");
        }
    }
}
