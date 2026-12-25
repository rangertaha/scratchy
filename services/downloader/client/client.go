// Package client is how other services use the downloader.
package client

import (
	"context"
	"fmt"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/model"
)

// Service is the downloader's name.
const Service = "downloader"

// KindFetch is the work of downloading a page.
const KindFetch = "fetch"

// Fetch asks for one page.
type Fetch struct {
	Job     string `json:"job"`
	URL     string `json:"url"`
	FP      string `json:"fp"`
	Depth   int    `json:"depth"`
	Attempt int    `json:"attempt"`
	// Redrive is the dead letter this comes from when its run has finished.
	// The page's items are stored then, but its links are not followed.
	Redrive uint64 `json:"redrive,omitempty"`
}

// MethodTry applies a spec to one page.
const MethodTry = "try"

// Try asks what a job spec makes of one page.
type Try struct {
	File   string `json:"file,omitempty"`
	Source string `json:"source"`
	// URL is the page; empty means the spec's first start URL.
	URL string `json:"url,omitempty"`
}

// Tried is what the spec made of it.
type Tried struct {
	URL         string           `json:"url"`
	Status      int              `json:"status"`
	ContentType string           `json:"content_type,omitempty"`
	Location    string           `json:"location,omitempty"`
	RuleApplies bool             `json:"rule_applies"`
	Records     []extract.Record `json:"records,omitempty"`
	Links       []string         `json:"links,omitempty"`
}

// ID names one attempt at one page.
func (f Fetch) ID() string {
	if f.Redrive != 0 {
		return fmt.Sprintf("%s.%d.redrive.%d", f.FP, f.Attempt, f.Redrive)
	}
	return fmt.Sprintf("%s.%d", f.FP, f.Attempt)
}

// For reports whether a job still has a use for the page.
func (f Fetch) For(j model.Job) bool {
	return !j.State.Terminal() || (f.Redrive != 0 && j.State != model.Cancelled)
}

// Client queues work for the downloader.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Try applies a spec to one page without starting a job.
func (c *Client) Try(ctx context.Context, t Try) (Tried, error) {
	return bus.CallSlow[Try, Tried](ctx, c.b, Service, MethodTry, t)
}

// Fetch queues a page for download.
func (c *Client) Fetch(ctx context.Context, f Fetch) error {
	return c.b.Send(ctx, KindFetch, f.Job, f.ID(), f)
}
