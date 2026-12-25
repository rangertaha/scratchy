package spider

import (
	"context"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
)

// Response is a downloaded page on its way to a spider. A middleware may
// change it before it calls next.
type Response struct {
	Job         model.Job
	URL         string
	ContentType string
	Depth       int
	Body        []byte

	rules *extract.Rules
	parse Parse
}

// JobName is the name of the page's job.
func (r *Response) JobName() string { return r.Job.Spec.Name }

// Handler reads a page.
type Handler = middleware.Handler[*Response, extract.Found]

// Middleware runs around the HTML and XML spiders. What it returns has the
// page's links and records, to add to, change or drop. The scheduler still
// holds links to the job's domains and limits.
var Middleware = middleware.For[*Response, extract.Found]("spider")

// Parse reads one kind of page.
type Parse func(r *extract.Rules, url, contentType string, body []byte) (extract.Found, error)

// Reader reads pages through the middlewares.
type Reader struct{ next Handler }

// NewReader makes a reader with the middlewares the settings name.
func NewReader(cfg *config.Config) (Reader, error) {
	h, err := Middleware.Wrap(cfg.Middleware, func(_ context.Context, r *Response) (extract.Found, error) {
		found, err := r.parse(r.rules, r.URL, r.ContentType, r.Body)
		if err != nil {
			return found, broken{err}
		}
		return found, nil
	})
	return Reader{h}, err
}

// Read applies rules to a page.
func (r Reader) Read(ctx context.Context, rules *extract.Rules, parse Parse, p Response) (extract.Found, error) {
	p.rules, p.parse = rules, parse
	return r.next(ctx, &p)
}

// broken is the error of a page that reading again will not help.
type broken struct{ error }

func (b broken) Unwrap() error { return b.error }
