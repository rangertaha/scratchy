// Package client is how other services use the files service.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Service is the files service's name.
const Service = "files"

// KindFile is the work of getting a file that an item points to.
const KindFile = "file"

// Want asks for a file.
type Want struct {
	Job  string `json:"job"`
	Item string `json:"item"` // the item's id
	Prop string `json:"prop"`
	URL  string `json:"url"`
	// Image has the images service look at it too.
	Image bool `json:"image,omitempty"`
}

// Client queues work for the files service.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Get queues a file to be downloaded and linked to its item.
func (c *Client) Get(ctx context.Context, w Want) error {
	return c.b.Send(ctx, KindFile, w.Job, w.Item+"."+weburl.Fingerprint(w.Prop+"\n"+w.URL), w)
}
