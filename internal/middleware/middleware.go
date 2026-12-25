// Package middleware lets code of your own run around what a service does, as
// Scrapy's middlewares do. A stage is one such place: a service has one, and
// the settings say which middlewares it uses and in what order.
//
// A middleware is given the next handler and returns one that calls it:
//
//	downloader.Middleware.Register("timer", func(*config.Middleware) (func(downloader.Handler) downloader.Handler, error) {
//		return func(next downloader.Handler) downloader.Handler {
//			return func(ctx context.Context, r *downloader.Request) (downloader.Response, error) {
//				start := time.Now() // Scrapy's process_request
//				res, err := next(ctx, r)
//				log.Println(r.URL, time.Since(start)) // process_response, or process_exception
//				return res, err
//			}
//		}, nil
//	})
//
// One that does not call next answers in its place. Handlers run at the same
// time for different pages, so what they share needs a lock.
package middleware

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"path"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/config"
)

// Handler is what a stage does with one thing, such as a page.
type Handler[In, Out any] func(context.Context, In) (Out, error)

// New makes a middleware from its block. It decodes settings of its own with
// the block's Decode.
type New[H any] func(*config.Middleware) (func(next H) H, error)

// Stage is a place where a service runs middlewares. H is its handler.
type Stage[H any] struct {
	name string
	news map[string]New[H]
	// pick makes a handler that uses one for the jobs whose name matches and
	// the other for the rest. A stage that knows no jobs has none.
	pick func(match func(string) bool, with, without H) H
}

// ofJob is what a stage handles; it belongs to a job.
type ofJob interface{ JobName() string }

// For makes the stage of a service that works on jobs.
func For[In ofJob, Out any](name string) *Stage[Handler[In, Out]] {
	return &Stage[Handler[In, Out]]{
		name: name, news: map[string]New[Handler[In, Out]]{},
		pick: func(match func(string) bool, with, without Handler[In, Out]) Handler[In, Out] {
			return func(ctx context.Context, in In) (Out, error) {
				if match(in.JobName()) {
					return with(ctx, in)
				}
				return without(ctx, in)
			}
		},
	}
}

// ForHTTP makes the stage of an HTTP server.
func ForHTTP(name string) *Stage[http.Handler] {
	return &Stage[http.Handler]{name: name, news: map[string]New[http.Handler]{}}
}

// Register adds a middleware under the second label of its block. Call it
// before the services run, as from an init function.
func (s *Stage[H]) Register(name string, n New[H]) { s.news[name] = n }

// Wrap puts the middlewares the settings name around h. The one with the
// lowest order is on the outside: it is first to see what comes in and last
// to see what comes out.
func (s *Stage[H]) Wrap(blocks []*config.Middleware, h H) (H, error) {
	var mine []*config.Middleware
	for _, b := range blocks {
		if b.Stage == s.name {
			mine = append(mine, b)
		}
	}
	// Blocks with the same order keep the order they are written in.
	slices.SortStableFunc(mine, func(a, b *config.Middleware) int { return cmp.Compare(a.Place(), b.Place()) })
	for _, b := range slices.Backward(mine) { // from the inside out
		fail := func(err error) (H, error) { return h, fmt.Errorf("middleware %q %q: %w", b.Stage, b.Name, err) }
		n := s.news[b.Name]
		if n == nil {
			return fail(fmt.Errorf("there is none by that name; there are: %s", strings.Join(slices.Sorted(maps.Keys(s.news)), ", ")))
		}
		wrap, err := n(b)
		if err != nil {
			return fail(err)
		}
		with := wrap(h)
		if len(b.Jobs) == 0 {
			h = with
			continue
		}
		if s.pick == nil {
			return fail(errors.New("jobs has no meaning here"))
		}
		for _, p := range b.Jobs {
			if _, err := path.Match(p, ""); err != nil {
				return fail(fmt.Errorf("jobs: %q is not a pattern", p))
			}
		}
		h = s.pick(func(job string) bool {
			return slices.ContainsFunc(b.Jobs, func(p string) bool { ok, _ := path.Match(p, job); return ok })
		}, with, h)
	}
	return h, nil
}

// Ignored is why a middleware dropped something.
type Ignored struct{ Reason string }

func (e *Ignored) Error() string { return "ignored: " + e.Reason }

// Ignore drops what is being handled. It is no failure, and is not tried
// again: Scrapy's IgnoreRequest and DropItem.
func Ignore(format string, a ...any) error { return &Ignored{fmt.Sprintf(format, a...)} }

// Reason returns why err ignores something, and whether it does.
func Reason(err error) (string, bool) {
	var i *Ignored
	if errors.As(err, &i) {
		return i.Reason, true
	}
	return "", false
}
