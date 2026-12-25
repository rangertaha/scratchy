// Package client is how other services use the scheduler.
package client

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	downloaderclient "github.com/rangertaha/scratchy/services/downloader/client"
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
	// Cached says the site was not asked, so its delay need not pass.
	Cached     bool          `json:"cached,omitempty"`
	RetryAfter time.Duration `json:"retry_after,omitempty"`
	CrawlDelay time.Duration `json:"crawl_delay,omitempty"`
}

// For starts the outcome of a fetch.
func For(f downloaderclient.Fetch, result, reason string) Outcome {
	return Outcome{Job: f.Job, FP: f.FP, Attempt: f.Attempt, Result: result, Error: reason}
}

// Client reports to the scheduler.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Report queues an outcome for the instance that owns the job.
func (c *Client) Report(ctx context.Context, f downloaderclient.Fetch, o Outcome) error {
	return c.b.Send(ctx, KindOutcome, o.Job, f.ID()+"."+o.Result, o)
}
