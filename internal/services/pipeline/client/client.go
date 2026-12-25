// Package client is how other services use the pipeline.
package client

import (
	"context"
	"fmt"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
)

// Service is the pipeline's name.
const Service = "pipeline"

// KindItem is the work of checking an extracted item.
const KindItem = "item"

// Raw is an item as a spider found it.
type Raw struct {
	Job       string         `json:"job"`
	Item      string         `json:"item"`
	URL       string         `json:"url"`
	FP        string         `json:"fp"`
	Index     int            `json:"index"`
	FetchedAt time.Time      `json:"fetched_at"`
	Values    map[string]any `json:"values"`
}

// Client queues work for the pipeline.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Submit queues an item.
func (c *Client) Submit(ctx context.Context, r Raw) error {
	return c.b.Send(ctx, KindItem, r.Job, fmt.Sprintf("%s.%s.%d", r.FP, r.Item, r.Index), r)
}
