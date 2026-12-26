// Package client is how other services use the scheduler.
package client

import (
	"context"
	"errors"
	"fmt"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
)

// Service is the scheduler's name.
const Service = "scheduler"

// KindOutcome is the work of recording what became of a page.
const KindOutcome = "outcome"

// Results of a page.
const (
	Done    = "done"
	Skipped = "skipped"
	Failed  = "failed"
	Retry   = "retry"
	// Deferred is a page that has to wait its turn; that is not a try.
	Deferred = "deferred"
	// Reopened asks for a failed page to be tried again.
	Reopened = "reopened"
)

// Outcome is what became of one attempt at one page. The links found on it
// come in the same message, so a job can never look finished in between.
type Outcome struct {
	Job      string   `json:"job"`
	FP       string   `json:"fp"`
	Attempt  int      `json:"attempt"`
	Result   string   `json:"result"`
	Error    string   `json:"error,omitempty"`
	Links    []string `json:"links,omitempty"`
	Redirect bool     `json:"redirect,omitempty"`
	// Items is how many records with all that is required the page gave.
	Items int `json:"items,omitempty"`
	// Cached says the site was not asked, so its delay need not pass.
	Cached     bool          `json:"cached,omitempty"`
	RetryAfter time.Duration `json:"retry_after,omitempty"`
	CrawlDelay time.Duration `json:"crawl_delay,omitempty"`
	// Pace is how far apart the throttle wants requests to the host now.
	Pace time.Duration `json:"pace,omitempty"`
	// Letter is the dead letter a reopened page comes from.
	Letter uint64 `json:"letter,omitempty"`
}

// For starts the outcome of a fetch.
func For(f downloaderclient.Fetch, result, reason string) Outcome {
	return Outcome{Job: f.Job, FP: f.FP, Attempt: f.Attempt, Result: result, Error: reason}
}

// Client reports to the scheduler.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Report queues an outcome for the instance that owns the job. Nobody owns a
// finished one, so there a page that fails again is an error, which sets it
// aside again.
func (c *Client) Report(ctx context.Context, f downloaderclient.Fetch, o Outcome) error {
	if f.Redrive != 0 {
		switch {
		case o.Redirect:
			return errors.New("the page redirects, and its run has finished; run the job again")
		case o.Result == Done || o.Result == Skipped:
			return nil
		}
		return errors.New(o.Error)
	}
	return c.b.Send(ctx, KindOutcome, o.Job, f.ID()+"."+o.Result, o)
}

// Reopen has a failed page of a job that is going on tried again. The
// scheduler removes the letter once it has the page back.
func (c *Client) Reopen(ctx context.Context, f downloaderclient.Fetch, letter uint64) error {
	return c.b.Send(ctx, KindOutcome, f.Job, fmt.Sprintf("redrive.%d", letter), Outcome{Job: f.Job, FP: f.FP, Result: Reopened, Letter: letter})
}
