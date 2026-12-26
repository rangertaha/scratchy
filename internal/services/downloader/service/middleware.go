package service

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"math/rand/v2"
	"net/http"
	"slices"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	"github.com/rangertaha/scratchy/internal/uagent"
	"github.com/rangertaha/scratchy/internal/weburl"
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
	// turn waits until the platform that the site is on takes requests.
	turn func(context.Context) error
	// probe is how much is read of a page that is only looked at.
	probe int64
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
	want := Want{Bytes: r.Job.Spec.Settings.PageBytes()}
	if r.probe > 0 {
		want = Want{Bytes: r.probe, Any: true}
	}
	res, err := d.Download(want.in(ctx), r.URL, r.Header)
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

// randomAgent sends a different user agent with each request. robots.txt is
// still asked for, and obeyed, under the crawler's own name.
func randomAgent(b *config.Middleware) (func(Handler) Handler, error) {
	var cfg struct {
		Agents   []string `hcl:"agents,optional"`
		Category string   `hcl:"category,optional"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	switch {
	case cfg.Agents != nil && cfg.Category != "":
		return nil, errors.New("give agents or a category, not both")
	case cfg.Agents != nil:
	case cfg.Category == "" || cfg.Category == "browsers":
		cfg.Agents = uagent.Browsers()
	case cfg.Category == "mobile":
		cfg.Agents = uagent.Mobile()
	case cfg.Category == "recent":
		cfg.Agents = uagent.Recent()
	default:
		return nil, fmt.Errorf("category %q is not browsers, mobile or recent", cfg.Category)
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
