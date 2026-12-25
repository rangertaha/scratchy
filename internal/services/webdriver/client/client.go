// Package client is how other services have a page opened in a browser.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
)

// Service is the webdriver service's name.
const Service = "webdriver"

// MethodRender opens a page.
const MethodRender = "render"

// Page is a page to open.
type Page struct {
	URL string `json:"url"`
	// Agent and Language are sent to the site; empty is the browser's own.
	Agent    string `json:"agent,omitempty"`
	Language string `json:"language,omitempty"`
}

// Rendered is a page once its scripts have run.
type Rendered struct {
	// URL is where the browser ended up.
	URL string `json:"url"`
	// Status is what the site answered the browser with, 0 if it does not say.
	Status int `json:"status,omitempty"`
	// HTML is compressed with gzip.
	HTML []byte `json:"html"`
	// Bytes is all that the browser downloaded for it.
	Bytes  int64 `json:"bytes"`
	Millis int64 `json:"millis"`
}

// Client opens pages.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Render opens a page in a browser. An error of kind unavailable means that
// there is no browser.
func (c *Client) Render(ctx context.Context, p Page) (Rendered, error) {
	return bus.CallSlow[Page, Rendered](ctx, c.b, Service, MethodRender, p)
}
