// Package client is how other services use the HTML spider.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/spider"
)

// Service is the HTML spider's name.
const Service = "htmlspider"

// Kind is the work of reading a page.
const Kind = "html"

// Client queues work for the HTML spider.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Parse queues a page.
func (c *Client) Parse(ctx context.Context, p spider.Page) error {
	return c.b.Send(ctx, Kind, p.Job, p.ID(), p)
}
