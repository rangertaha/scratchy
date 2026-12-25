package service

import (
	"context"
	"fmt"
	"net/url"
	"path"
	"regexp"
	"runtime/debug"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Request is a link, or a start URL, that may join a job's queue. A middleware
// may change it before it calls next, and may call next more than once to
// queue several pages.
type Request struct {
	Job   model.Job
	URL   string
	Depth int
	// Redirect is set when another page redirects to this one.
	Redirect bool
	// Priority puts a page before those of its host with a lower one.
	Priority int

	link  string // as it was found, and already canonical
	hops  int
	f     *frontier
	fresh []*entry
}

// JobName is the name of the link's job.
func (r *Request) JobName() string { return r.Job.Spec.Name }

// Handler queues a link and says whether it was new and within the job's
// domains and limits.
type Handler = middleware.Handler[*Request, bool]

// Middleware runs around each link before the scheduler looks whether it is
// new. A job's links are handled one after the other, so it must be quick. A
// link it fails on is dropped.
var Middleware = middleware.For[*Request, bool]("scheduler")

func init() {
	Middleware.Register("url_length", urlLength)
	Middleware.Register("strip_params", stripParams)
	Middleware.Register("priority", priority)
}

func enqueue(_ context.Context, r *Request) (bool, error) {
	link := r.URL
	if link != r.link {
		var ok bool
		if link, ok = weburl.Resolve(emptyBase, link); !ok {
			return false, fmt.Errorf("%q is not a web address", r.URL)
		}
	}
	e := r.f.admit(link, r.Depth, r.hops)
	if e == nil {
		return false, nil
	}
	e.Priority = r.Priority
	r.fresh = append(r.fresh, e)
	return true, nil
}

// admit takes a link through the middlewares into the frontier, and returns
// the pages that are new.
func (s scheduler) admit(ctx context.Context, f *frontier, link string, depth, hops int) []*entry {
	r := &Request{Job: f.job, URL: link, Depth: depth, Redirect: hops > 0, link: link, hops: hops, f: f}
	err := func() (err error) {
		defer func() {
			if p := recover(); p != nil {
				err = fmt.Errorf("panic: %v\n%s", p, debug.Stack())
			}
		}()
		_, err = s.enqueue(ctx, r)
		return err
	}()
	if err != nil {
		s.dropped.WithLabelValues().Inc()
		if _, ok := middleware.Reason(err); !ok {
			s.Log.Warn("a link was dropped", "job", f.job.ID, "url", link, "error", err)
		}
	}
	return r.fresh
}

// urlLength drops long URLs, as Scrapy's UrlLengthMiddleware does. They are
// often a sign of a site that links to itself without end.
func urlLength(b *config.Middleware) (func(Handler) Handler, error) {
	cfg := struct {
		Max int `hcl:"max,optional"`
	}{2083}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (bool, error) {
			if len(r.URL) > cfg.Max {
				return false, middleware.Ignore("the URL is longer than %d", cfg.Max)
			}
			return next(ctx, r)
		}
	}, nil
}

// stripParams removes query parameters that do not change the page, so it is
// crawled once.
func stripParams(b *config.Middleware) (func(Handler) Handler, error) {
	cfg := struct {
		Params []string `hcl:"params,optional"`
	}{[]string{"utm_*", "fbclid", "gclid"}}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	for _, p := range cfg.Params {
		if _, err := path.Match(p, ""); err != nil {
			return nil, fmt.Errorf("params: %q is not a pattern", p)
		}
	}
	drop := func(part string) bool {
		k, _, _ := strings.Cut(part, "=")
		if u, err := url.QueryUnescape(k); err == nil {
			k = u
		}
		return slices.ContainsFunc(cfg.Params, func(p string) bool { ok, _ := path.Match(p, k); return ok })
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (bool, error) {
			if base, query, ok := strings.Cut(r.URL, "?"); ok {
				r.URL = base
				if kept := slices.DeleteFunc(strings.Split(query, "&"), drop); len(kept) > 0 {
					r.URL += "?" + strings.Join(kept, "&")
				}
			}
			return next(ctx, r)
		}
	}, nil
}

// priority has pages crawled earlier, or later when it is negative. The first
// pattern that matches the URL counts.
func priority(b *config.Middleware) (func(Handler) Handler, error) {
	var cfg struct {
		Match []struct {
			Pattern  string `hcl:"pattern,label"`
			Priority int    `hcl:"priority"`
		} `hcl:"match,block"`
	}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	patterns := make([]*regexp.Regexp, len(cfg.Match))
	for i, m := range cfg.Match {
		var err error
		if patterns[i], err = regexp.Compile(m.Pattern); err != nil {
			return nil, err
		}
	}
	return func(next Handler) Handler {
		return func(ctx context.Context, r *Request) (bool, error) {
			for i, p := range patterns {
				if p.MatchString(r.URL) {
					r.Priority = cfg.Match[i].Priority
					break
				}
			}
			return next(ctx, r)
		}
	}, nil
}
