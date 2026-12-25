// Package client is how other services use the exporter.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
)

// Service is the exporter's name.
const Service = "exporter"

// KindExport is the work of storing an item.
const KindExport = "export"

// Client queues work for the exporter.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Export queues a record to be stored.
func (c *Client) Export(ctx context.Context, r model.Record) error {
	return c.b.Send(ctx, KindExport, r.Job, r.ID, r)
}
