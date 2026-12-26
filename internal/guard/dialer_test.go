package guard

import (
	"context"
	"errors"
	"net"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestDialer(t *testing.T) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = l.Close() }()
	_, port, _ := net.SplitHostPort(l.Addr().String())
	for name, c := range map[string]struct {
		answers []error // of the resolver, in turn
		asked   int32
		ok      bool
	}{
		"at once":         {[]error{nil}, 1, true},
		"after a failure": {[]error{&net.DNSError{Err: "server misbehaving", IsTemporary: true}, nil}, 2, true},
		"never":           {[]error{errors.New("x"), errors.New("x"), errors.New("x")}, 3, false},
		"no such name":    {[]error{&net.DNSError{Err: "no such host", IsNotFound: true}}, 1, false},
	} {
		var asked atomic.Int32
		d := NewDialer(true)
		d.pause = time.Millisecond
		d.lookup = func(context.Context, string) ([]string, error) {
			err := c.answers[asked.Add(1)-1]
			return []string{"127.0.0.1"}, err
		}
		conn, err := d.DialContext(t.Context(), "tcp", net.JoinHostPort("a.test", port))
		if (err == nil) != c.ok || asked.Load() != c.asked {
			t.Errorf("%s: %v after %d lookups", name, err, asked.Load())
		}
		if name == "no such name" && !Missing(err) {
			t.Errorf("%s: %v is not missing", name, err)
		}
		if conn != nil {
			_ = conn.Close()
		}
	}

	d := NewDialer(false)
	d.lookup = func(context.Context, string) ([]string, error) { return []string{"127.0.0.1"}, nil }
	if _, err := d.DialContext(t.Context(), "tcp", net.JoinHostPort("a.test", port)); !errors.Is(err, ErrPrivate) {
		t.Errorf("a name with a private address: %v", err)
	}
}

func TestLookups(t *testing.T) {
	var now, most atomic.Int32
	d := NewDialer(true)
	d.lookup = func(context.Context, string) ([]string, error) {
		n := now.Add(1)
		for m := most.Load(); n > m && !most.CompareAndSwap(m, n); m = most.Load() {
		}
		time.Sleep(2 * time.Millisecond)
		now.Add(-1)
		return nil, &net.DNSError{IsNotFound: true}
	}
	var wg sync.WaitGroup
	for range 200 {
		wg.Go(func() { _, _ = d.DialContext(t.Context(), "tcp", "a.test:80") })
	}
	wg.Wait()
	if n := most.Load(); n > int32(cap(lookups)) || n < 2 {
		t.Errorf("%d lookups at once", n)
	}
}
