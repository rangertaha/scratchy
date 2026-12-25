package service

import (
	"context"
	"errors"
	"maps"
	"math/rand/v2"
	"net/http"
	"slices"
	"time"

	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/middleware"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
	downloaderclient "github.com/rangertaha/scratchy/services/downloader/client"
)

// Request is a page to download. A middleware may change URL and Header before
// it calls next; the page keeps the address it was found under.
type Request struct {
	Job     model.Job
	URL     string
	Header  http.Header
	Depth   int
	Attempt int

	// fetch is the message the request is for; it is empty when a spec is
	// only tried.
	fetch downloaderclient.Fetch
	svc   *downloader
	// crawlDelay is what robots.txt asks for, once that is known.
	crawlDelay time.Duration
	before     []func(context.Context) error
}

// Before has fn called right before the site is asked, which it is not for a
// page from the cache. An error from fn takes the place of the download.
func (r *Request) Before(fn func(context.Context) error) { r.before = append(r.before, fn) }

// ask downloads the page.
func (r *Request) ask(ctx context.Context, d Downloader) (Response, error) {
	for _, fn := range r.before {
		if err := fn(ctx); err != nil {
			return Response{}, err
		}
	}
	start := time.Now()
	res, err := d.Download(ctx, r.URL, r.Header)
	res.Took = time.Since(start)
	return res, err
}

// JobName is the name of the page's job.
func (r *Request) JobName() string { return r.Job.Spec.Name }

// Handler downloads a page.
type Handler = middleware.Handler[*Request, Response]

// Middleware runs around each download. robots.txt and the cache come after
// the middlewares, so they go by the URL that is really asked for. To change
// a page set Body to a new slice. An error has the page tried again later,
// unless it is Permanent or made with middleware.Ignore.
var Middleware = middleware.For[*Request, Response]("downloader")

// Permanent marks an error that trying again will not fix.
func Permanent(err error) error { return permanent{err} }

func init() {
	Middleware.Register("headers", headers)
	Middleware.Register("http_auth", httpAuth)
	Middleware.Register("random_user_agent", randomAgent)
}

// headers sets request headers, as Scrapy's DefaultHeadersMiddleware does.
func headers(b *config.Middleware) (func(Handler) Handler, error) {
	var cfg struct {
		Headers map[string]string `hcl:"headers"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (Response, error) {
			for k, v := range cfg.Headers {
				if r.Header.Get(k) == "" {
					r.Header.Set(k, v)
				}
			}
			return next(ctx, r)
		}
	}, nil
}

// browsers are common user agents. They age: a list of your own can replace
// them.
var browsers = []string{
	"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36",
	"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36",
	"Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
	"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0",
	"Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:143.0) Gecko/20100101 Firefox/143.0",
	"Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:143.0) Gecko/20100101 Firefox/143.0",
	"Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0",
	"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Safari/605.1.15",
}

// randomAgent sends a different user agent with each request. robots.txt is
// still asked for, and obeyed, under the crawler's own name.
func randomAgent(b *config.Middleware) (func(Handler) Handler, error) {
	cfg := struct {
		Agents []string `hcl:"agents,optional"`
	}{browsers}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	if len(cfg.Agents) == 0 {
		return nil, errors.New("agents is empty")
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (Response, error) {
			if r.Header.Get("User-Agent") == "" {
				r.Header.Set("User-Agent", cfg.Agents[rand.IntN(len(cfg.Agents))])
			}
			return next(ctx, r)
		}
	}, nil
}

// httpAuth logs in to some domains with HTTP basic authentication. The
// domains are required, so that no other site is sent the password.
func httpAuth(b *config.Middleware) (func(Handler) Handler, error) {
	var cfg struct {
		Domains  []string `hcl:"domains"`
		User     string   `hcl:"user"`
		Password string   `hcl:"password"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	if len(cfg.Domains) == 0 {
		return nil, errors.New("domains is empty")
	}
	domains := weburl.NewDomains(cfg.Domains)
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (Response, error) {
			if domains.HasURL(r.URL) {
				req := http.Request{Header: r.Header}
				req.SetBasicAuth(cfg.User, cfg.Password)
			}
			return next(ctx, r)
		}
	}, nil
}

// key names a request in the cache all jobs share. A request with headers of
// its own may get a page that others should not see; the user agent does not
// count, or random ones would leave the cache useless.
func (r *Request) key() string {
	h := r.Header.Clone()
	h.Del("User-Agent")
	if r.URL == r.fetch.URL && len(h) == 0 {
		return r.fetch.FP
	}
	k := r.URL
	for _, name := range slices.Sorted(maps.Keys(h)) {
		for _, v := range h[name] {
			k += "\n" + name + ": " + v
		}
	}
	return weburl.Fingerprint(k)
}
