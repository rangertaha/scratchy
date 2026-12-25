package service

import (
	"context"
	"errors"
	"maps"
	"net/http"
	"slices"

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
// its own may get a page that others should not see.
func (r *Request) key() string {
	if r.URL == r.fetch.URL && len(r.Header) == 0 {
		return r.fetch.FP
	}
	k := r.URL
	for _, name := range slices.Sorted(maps.Keys(r.Header)) {
		for _, v := range r.Header[name] {
			k += "\n" + name + ": " + v
		}
	}
	return weburl.Fingerprint(k)
}
