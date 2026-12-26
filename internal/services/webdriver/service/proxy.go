package service

import (
	"io"
	"net"
	"net/http"
	"sync/atomic"
	"time"

	"github.com/rangertaha/scratchy/internal/guard"
)

// maxPage is the most a page may download with all that it loads.
const maxPage = 100 << 20

// proxy is what a browser reaches the network through, and the only way it has.
// A page's scripts can ask for any address, so each is checked here.
type proxy struct {
	l     net.Listener
	srv   *http.Server
	dial  *guard.Dialer
	out   *http.Transport
	bytes atomic.Int64
}

func newProxy(allowPrivate bool) (*proxy, error) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}
	p := &proxy{l: l, dial: guard.NewDialer(allowPrivate)}
	p.out = &http.Transport{DialContext: p.dial.DialContext, DisableCompression: true, IdleConnTimeout: 30 * time.Second, ResponseHeaderTimeout: 30 * time.Second}
	p.srv = &http.Server{Handler: p, ReadHeaderTimeout: 10 * time.Second}
	go func() { _ = p.srv.Serve(l) }()
	return p, nil
}

func (p *proxy) addr() string { return p.l.Addr().String() }

func (p *proxy) close() {
	_ = p.srv.Close()
	p.out.CloseIdleConnections()
}

func (p *proxy) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if r.Method == http.MethodConnect {
		p.tunnel(w, r)
		return
	}
	if r.URL.Scheme != "http" || r.URL.Host == "" {
		panic(http.ErrAbortHandler)
	}
	req := r.Clone(r.Context())
	req.RequestURI = ""
	for _, h := range []string{"Proxy-Connection", "Proxy-Authorization", "Connection", "Keep-Alive", "Te", "Trailer", "Transfer-Encoding", "Upgrade"} {
		req.Header.Del(h)
	}
	res, err := p.out.RoundTrip(req)
	if err != nil {
		// An answer of ours would be taken for the page.
		panic(http.ErrAbortHandler)
	}
	defer func() { _ = res.Body.Close() }()
	for k, v := range res.Header {
		if k != "Connection" && k != "Transfer-Encoding" {
			w.Header()[k] = v
		}
	}
	w.WriteHeader(res.StatusCode)
	if _, err := io.Copy(w, counted{res.Body, p}); err != nil {
		panic(http.ErrAbortHandler)
	}
}

func (p *proxy) tunnel(w http.ResponseWriter, r *http.Request) {
	to, err := p.dial.DialContext(r.Context(), "tcp", r.Host)
	if err != nil {
		http.Error(w, "refused", http.StatusBadGateway)
		return
	}
	defer func() { _ = to.Close() }()
	from, buffered, err := http.NewResponseController(w).Hijack()
	if err != nil {
		return
	}
	defer func() { _ = from.Close() }()
	if _, err := io.WriteString(from, "HTTP/1.1 200 OK\r\n\r\n"); err != nil {
		return
	}
	done := make(chan struct{}, 2)
	go func() { _, _ = io.Copy(to, buffered); done <- struct{}{} }()
	go func() { _, _ = io.Copy(from, counted{to, p}); done <- struct{}{} }()
	<-done // the other ends as both are closed
}

type counted struct {
	io.Reader
	p *proxy
}

func (c counted) Read(b []byte) (int, error) {
	n, err := c.Reader.Read(b)
	if c.p.bytes.Add(int64(n)) > maxPage {
		return n, io.ErrShortBuffer
	}
	return n, err
}
