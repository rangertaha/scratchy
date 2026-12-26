// Package guard keeps a crawl off the server's own network.
package guard

import (
	"cmp"
	"context"
	"errors"
	"net"
	"net/netip"
	"syscall"
	"time"
)

// ErrPrivate is why a connection was refused.
var ErrPrivate = errors.New("the address is private; set allow_private to crawl it")

// lookups holds the names being looked up. A crawl of thousands of sites starts
// with as many lookups, and most resolvers drop what they cannot answer.
var lookups = make(chan struct{}, 32)

const (
	tries     = 3 // of a lookup that failed for now
	addresses = 3 // of a name, to connect to
)

// Dialer connects to the addresses of a name.
type Dialer struct {
	dial   net.Dialer
	lookup func(ctx context.Context, host string) ([]string, error)
	pause  time.Duration
}

// NewDialer returns a dialer that connects to public addresses only, unless
// allowPrivate is set.
func NewDialer(allowPrivate bool) *Dialer {
	d := &Dialer{
		dial:   net.Dialer{Timeout: 10 * time.Second, KeepAlive: 30 * time.Second},
		lookup: net.DefaultResolver.LookupHost, pause: time.Second,
	}
	if !allowPrivate {
		// Checked on the resolved address, so a name cannot hide one.
		d.dial.Control = func(_, address string, _ syscall.RawConn) error {
			ap, err := netip.ParseAddrPort(address)
			if err != nil {
				return err
			}
			if !Public(ap.Addr()) {
				return ErrPrivate
			}
			return nil
		}
	}
	return d
}

// DialContext looks the name in address up and connects to the first of its
// addresses that answers.
func (d *Dialer) DialContext(ctx context.Context, network, address string) (net.Conn, error) {
	host, port, err := net.SplitHostPort(address)
	if err != nil {
		return nil, err
	}
	found, err := d.resolve(ctx, host)
	if err != nil {
		return nil, err
	}
	var first error
	for _, a := range found[:min(len(found), addresses)] {
		c, err := d.dial.DialContext(ctx, network, net.JoinHostPort(a, port))
		if err == nil {
			return c, nil
		}
		first = cmp.Or(first, err)
	}
	return nil, cmp.Or(first, error(&net.DNSError{Err: "no address", Name: host, IsNotFound: true}))
}

func (d *Dialer) resolve(ctx context.Context, host string) ([]string, error) {
	if _, err := netip.ParseAddr(host); err == nil {
		return []string{host}, nil
	}
	for i := 1; ; i++ {
		select {
		case lookups <- struct{}{}:
		case <-ctx.Done():
			return nil, ctx.Err()
		}
		found, err := d.lookup(ctx, host)
		<-lookups
		if err == nil || Missing(err) || i == tries {
			return found, err
		}
		select {
		case <-time.After(time.Duration(i) * d.pause):
		case <-ctx.Done():
			return nil, err
		}
	}
}

// Missing reports whether err says that a name does not exist, and not only
// that it could not be looked up for now.
func Missing(err error) bool {
	var d *net.DNSError
	return errors.As(err, &d) && d.IsNotFound
}

var reserved = func() (out []netip.Prefix) {
	for _, p := range []string{
		"0.0.0.0/8", "100.64.0.0/10", "192.0.0.0/24", "192.0.2.0/24", "198.18.0.0/15", "198.51.100.0/24",
		"203.0.113.0/24", "240.0.0.0/4", "64:ff9b::/96", "64:ff9b:1::/48", "2001:db8::/32", "2002::/16",
	} {
		out = append(out, netip.MustParsePrefix(p))
	}
	return out
}()

// Public reports whether an address is on the internet.
func Public(a netip.Addr) bool {
	a = a.Unmap()
	if !a.IsGlobalUnicast() || a.IsPrivate() || a.IsLoopback() || a.IsLinkLocalUnicast() {
		return false
	}
	for _, p := range reserved {
		if p.Contains(a) {
			return false
		}
	}
	return true
}
