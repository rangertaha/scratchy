// Package weburl normalizes URLs so the same page is crawled once.
package weburl

import (
	"crypto/sha256"
	"encoding/hex"
	"net"
	"net/url"
	"path"
	"regexp"
	"slices"
	"strings"
	"unicode"

	"golang.org/x/net/idna"
	"golang.org/x/net/publicsuffix"
)

// Canonical returns u in a normal form: lower-case scheme and host, no
// default port or fragment, dot segments resolved and the query sorted. It
// reports false for anything but http and https.
func Canonical(u *url.URL) (string, bool) {
	c := *u
	c.Scheme = strings.ToLower(c.Scheme)
	if (c.Scheme != "http" && c.Scheme != "https") || c.Hostname() == "" {
		return "", false
	}
	host := ASCII(strings.TrimSuffix(c.Hostname(), "."))
	port := c.Port()
	if (c.Scheme == "http" && port == "80") || (c.Scheme == "https" && port == "443") {
		port = ""
	}
	switch {
	case port != "":
		c.Host = net.JoinHostPort(host, port)
	case strings.Contains(host, ":"):
		c.Host = "[" + host + "]"
	default:
		c.Host = host
	}
	c.User = nil
	c.Fragment, c.RawFragment = "", ""
	c.ForceQuery = false
	if c.Path == "" {
		c.Path, c.RawPath = "/", ""
	} else if strings.Contains(c.Path, "/.") && c.RawPath == "" {
		p := path.Clean(c.Path)
		if strings.HasSuffix(c.Path, "/") && p != "/" {
			p += "/"
		}
		c.Path = p
	}
	c.RawQuery = sortQuery(c.RawQuery)
	return c.String(), true
}

// ASCII returns a host in lower case, and an international one as it is
// written in the DNS.
func ASCII(host string) string {
	host = strings.ToLower(host)
	if strings.IndexFunc(host, func(r rune) bool { return r > unicode.MaxASCII }) < 0 {
		return host
	}
	if a, err := idna.Lookup.ToASCII(host); err == nil {
		return a
	}
	return host
}

// sortQuery orders a query by key and escapes it one way. ?a and ?a= stay
// apart, as some sites answer only one of them. A query that does not parse
// is kept as it is.
func sortQuery(raw string) string {
	if raw == "" || strings.Contains(raw, ";") {
		return raw
	}
	type pair struct{ key, text string }
	var pairs []pair
	for part := range strings.SplitSeq(raw, "&") {
		if part == "" {
			continue
		}
		k, v, has := strings.Cut(part, "=")
		key, err := url.QueryUnescape(k)
		if err != nil {
			return raw
		}
		text := url.QueryEscape(key)
		if has {
			value, err := url.QueryUnescape(v)
			if err != nil {
				return raw
			}
			text += "=" + url.QueryEscape(value)
		}
		pairs = append(pairs, pair{key, text})
	}
	slices.SortStableFunc(pairs, func(a, b pair) int { return strings.Compare(a.key, b.key) })
	out := make([]string, len(pairs))
	for i, p := range pairs {
		out[i] = p.text
	}
	return strings.Join(out, "&")
}

// Resolve resolves ref against base and returns its canonical form.
func Resolve(base *url.URL, ref string) (string, bool) {
	// Browsers drop line breaks and tabs inside a link.
	r, err := url.Parse(strings.NewReplacer("\n", "", "\r", "", "\t", "").Replace(strings.TrimSpace(ref)))
	if err != nil {
		return "", false
	}
	return Canonical(base.ResolveReference(r))
}

// Fingerprint is a short name for a canonical URL.
func Fingerprint(canonical string) string {
	h := sha256.Sum256([]byte(canonical))
	return hex.EncodeToString(h[:16])
}

// Host returns the host and port of a canonical URL.
func Host(raw string) string {
	u, err := url.Parse(raw)
	if err != nil {
		return ""
	}
	return u.Host
}

// Domains is a set of domains, each standing for its subdomains too.
type Domains map[string]struct{}

// NewDomains makes a set.
func NewDomains(names []string) Domains {
	d := make(Domains, len(names))
	for _, n := range names {
		d[n] = struct{}{}
	}
	return d
}

// Add puts a domain in the set.
func (d Domains) Add(name string) { d[name] = struct{}{} }

// Has reports whether a host is in the set or below a domain in it.
func (d Domains) Has(host string) bool {
	for host = strings.ToLower(host); host != ""; _, host, _ = strings.Cut(host, ".") {
		if _, ok := d[host]; ok {
			return true
		}
	}
	return false
}

// HasURL reports whether a URL's host is in the set.
func (d Domains) HasURL(raw string) bool {
	u, err := url.Parse(raw)
	return err == nil && d.Has(u.Hostname())
}

// Site is the domain a host belongs to: the part of its name that someone
// registered, or all of it for an address.
func Site(host string) string {
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	if net.ParseIP(host) != nil {
		return host
	}
	if d, err := publicsuffix.EffectiveTLDPlusOne(host); err == nil {
		return d
	}
	return host
}

// Platform is what a host shares with others that one company serves: the
// site it is part of, or the service that gives each user a name under its
// own, such as blogspot.com.
func Platform(host string) string {
	if s, icann := publicsuffix.PublicSuffix(host); !icann && strings.Contains(s, ".") {
		return s
	}
	return Site(host)
}

// ParseDomain reads a domain as people list them, a URL included, and
// returns it in lower-case ASCII.
func ParseDomain(s string) (string, bool) {
	s = strings.TrimSpace(s)
	if _, rest, ok := strings.Cut(s, "://"); ok {
		s = rest
	}
	if i := strings.IndexAny(s, "/?#:"); i >= 0 {
		s = s[:i]
	}
	s = strings.TrimSuffix(strings.TrimPrefix(s, "*."), ".")
	h, err := idna.Lookup.ToASCII(s)
	if err != nil || !strings.Contains(h, ".") || len(h) > 253 {
		return "", false
	}
	for l := range strings.SplitSeq(h, ".") {
		if l == "" || len(l) > 63 || strings.Trim(l, "abcdefghijklmnopqrstuvwxyz0123456789-") != "" {
			return "", false
		}
	}
	return h, true
}

var (
	tokens  = regexp.MustCompile(`\\d|\[[^\]]*\]|\(\?[a-z:]*|\\.`)
	letters = regexp.MustCompile(`\pL+`)
)

// PatternText is the words that every URL of a pattern has.
func PatternText(pattern string) string {
	return strings.Join(letters.FindAllString(tokens.ReplaceAllString(pattern, " "), -1), " ")
}

// URLText is the words in a URL's path and the names of its parameters.
func URLText(raw string) string {
	u, err := url.Parse(raw)
	if err != nil {
		return ""
	}
	t := u.Path
	for k := range u.Query() {
		t += " " + k
	}
	return PatternText(t)
}
