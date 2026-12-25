// Package client is how other services tell the analyzer what happened.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/pkg/bus"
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
}

// Client records events.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Record records an event. The id makes a repeat of the same event count once.
func (c *Client) Record(ctx context.Context, job, id string, e Event) error {
	return c.b.Emit(ctx, job, e.Kind+"."+id, e)
}
