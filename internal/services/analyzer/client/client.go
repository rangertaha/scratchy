// Package client is how other services tell the analyzer what happened.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
)

// Service is the analyzer's name.
const Service = "analyzer"

// Event kinds.
const (
	Fetched     = "fetched"
	PageLost    = "failed"
	PageSkipped = "skipped"
	Accepted    = "accepted"
	Rejected    = "rejected"
	// File is a file that was downloaded for an item.
	File = "file"
	// Rendered is a page that was opened in a browser, after it was fetched.
	Rendered = "rendered"
	// Read is a page as a spider found it, for the analyzer to learn from.
	Read = "read"
)

// Event is one thing that happened in a job.
type Event struct {
	Kind string `json:"kind"`
	Host string `json:"host,omitempty"`
	// Depth is how many links the page is from a start URL.
	Depth  int      `json:"depth,omitempty"`
	Status int      `json:"status,omitempty"`
	Bytes  int      `json:"bytes,omitempty"`
	Millis int64    `json:"millis,omitempty"`
	Cached bool     `json:"cached,omitempty"`
	Error  string   `json:"error,omitempty"`
	Item   string   `json:"item,omitempty"`
	Props  []string `json:"props,omitempty"`
	// FP is the page's fingerprint. URL and Links come with Read, the links as
	// learn.Key shortens them.
	FP    string   `json:"fp,omitempty"`
	URL   string   `json:"url,omitempty"`
	Links []string `json:"links,omitempty"`
}

// Client records events.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Record records an event. The id makes a repeat of the same event count once.
func (c *Client) Record(ctx context.Context, job, id string, e Event) error {
	return c.b.Emit(ctx, job, e.Kind+"."+id, e)
}

// Learns reports whether the analyzer is to improve a job.
func Learns(cfg *config.Config, s *model.Spec) bool {
	on := *cfg.Analyzer.Learn
	if s.Settings != nil && s.Settings.Learn != nil {
		on = *s.Settings.Learn
	}
	return on && learn.Wants(s)
}
