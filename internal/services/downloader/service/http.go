package service

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/guard"
)

// Response is a downloaded response.
type Response struct {
	Status      int
	ContentType string
	Location    string
	RetryAfter  time.Duration
	Header      http.Header
	Body        []byte
	// Cut is set when the page goes on after Body, and Size is its length if
	// the site gave it.
	Cut  bool
	Size int64
	// Cached is set when the site was not asked.
	Cached bool
	// Took is how long the site needed.
	Took time.Duration

	// pace is how far apart the throttle wants requests to the host.
	pace       time.Duration
	fetched    time.Time
	crawlDelay time.Duration
	// same and packed are the body as it was downloaded, and compressed.
	same, packed []byte
}

// Downloader fetches one URL, sending the header along. HTTPDownloader is the default; another, such as
// one that drives a browser, can take its place.
type Downloader interface {
	Download(ctx context.Context, url string, header http.Header) (Response, error)
}

// New makes a downloader from the daemon's settings.
type New func(*config.Downloader) (Downloader, error)

var downloaders = map[string]New{
	"http": func(c *config.Downloader) (Downloader, error) { return NewHTTP(c), nil },
}

// Register adds a downloader under the name that the downloader block's type
// gives. Call it before Run, as from an init function.
func Register(name string, n New) { downloaders[name] = n }

// Open makes the downloader the settings name.
func Open(cfg *config.Downloader) (Downloader, error) {
	n := downloaders[cfg.Type]
	if n == nil {
		return nil, fmt.Errorf("there is no downloader %q", cfg.Type)
	}
	return n(cfg)
}

// permanent is an error that trying again will not fix.
type permanent struct{ error }

func (p permanent) Unwrap() error { return p.error }

// HTTPDownloader fetches over HTTP. It does not follow redirects: they go
// back to the scheduler, which applies the job's domains and limits to them.
type HTTPDownloader struct {
	client *http.Client
	agent  string
	max    int64
}

// NewHTTP returns an HTTP downloader.
func NewHTTP(cfg *config.Downloader) *HTTPDownloader {
	d := guard.NewDialer(cfg.AllowPrivate)
	return &HTTPDownloader{
		agent: cfg.UserAgent, max: cfg.MaxBody,
		client: &http.Client{
			Timeout: cfg.FetchTimeout(),
			Transport: &http.Transport{
				// No proxy: the address check would only see the proxy's.
				Proxy: nil, DialContext: d.DialContext, ForceAttemptHTTP2: true,
				MaxIdleConns: 256, MaxIdleConnsPerHost: 8, IdleConnTimeout: 60 * time.Second,
				TLSHandshakeTimeout: 10 * time.Second, MaxResponseHeaderBytes: 1 << 20,
			},
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		},
	}
}

// Download fetches url.
func (h *HTTPDownloader) Download(ctx context.Context, url string, header http.Header) (Response, error) {
	var r Response
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return r, permanent{err}
	}
	req.Header.Set("User-Agent", h.agent)
	req.Header.Set("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.5")
	for k, v := range header {
		req.Header[k] = v
	}
	resp, err := h.client.Do(req)
	if errors.Is(err, guard.ErrPrivate) || guard.Missing(err) {
		return r, permanent{err}
	}
	if err != nil {
		return r, err
	}
	defer func() { _ = resp.Body.Close() }()
	r.Status, r.Header = resp.StatusCode, resp.Header
	r.ContentType = resp.Header.Get("Content-Type")
	r.Location = resp.Header.Get("Location")
	r.RetryAfter = retryAfter(resp.Header.Get("Retry-After"))
	if resp.StatusCode/100 != 2 {
		return r, nil
	}
	r.Size = max(resp.ContentLength, 0)
	want, asked := Wanted(ctx)
	if asked && !want.Any && !text(r.ContentType) {
		return r, nil // nothing reads it, so it is left where it is
	}
	if want.Bytes > 0 && want.Bytes < h.max && (want.Any || extract.Readable(r.ContentType) == "html") {
		r.Body, err = io.ReadAll(io.LimitReader(resp.Body, want.Bytes+1))
		if r.Cut = int64(len(r.Body)) > want.Bytes; r.Cut {
			r.Body = r.Body[:want.Bytes]
		}
	} else {
		r.Body, err = readMax(resp.Body, h.max)
	}
	if err != nil {
		return r, err
	}
	if bytes.HasPrefix(r.Body, []byte{0x1f, 0x8b}) { // sitemap.xml.gz
		zr, err := gzip.NewReader(bytes.NewReader(r.Body))
		if err != nil {
			return r, permanent{err}
		}
		if r.Body, err = readMax(zr, h.max); r.Cut {
			err = nil // what there is of it
		}
		if err != nil {
			return r, permanent{err}
		}
		r.ContentType = ""
	}
	if r.ContentType == "" {
		r.ContentType = http.DetectContentType(r.Body)
	}
	return r, nil
}

func readMax(in io.Reader, limit int64) ([]byte, error) {
	b, err := io.ReadAll(io.LimitReader(in, limit+1))
	if err == nil && int64(len(b)) > limit {
		return nil, permanent{fmt.Errorf("it is larger than %d bytes", limit)}
	}
	return b, err
}

func retryAfter(v string) time.Duration {
	var d time.Duration
	if n, err := strconv.Atoi(v); err == nil {
		d = time.Duration(min(n, 3600)) * time.Second
	} else if t, err := http.ParseTime(v); err == nil {
		d = time.Until(t)
	}
	return max(0, min(d, 5*time.Minute))
}
