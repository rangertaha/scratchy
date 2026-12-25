// Package client is how other services use the images service.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
)

// Service is the images service's name.
const Service = "images"

// KindImage is the work of looking at an image.
const KindImage = "image"

// Image is a downloaded file that should be an image.
type Image struct {
	Job  string `json:"job"`
	File string `json:"file"`
}

// Client queues work for the images service.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Read queues an image to be measured and made smaller.
func (c *Client) Read(ctx context.Context, i Image) error {
	return c.b.Send(ctx, KindImage, i.Job, i.File, i)
}
