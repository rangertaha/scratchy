// Package client is how other services use the operator.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/model"
)

// Service is the operator's name.
const Service = "operator"

// Signals and methods.
const (
	SignalProgress = "progress"
	MethodDead     = "dead"
	MethodRedrive  = "redrive"
)

// Client talks to the operator.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Progress tells the operator how a job is doing.
func (c *Client) Progress(s model.Stats) error { return c.b.Signal(Service, SignalProgress, s) }

// Dead lists the oldest messages that kept failing.
func (c *Client) Dead(ctx context.Context) ([]bus.Letter, error) {
	return bus.Call[struct{}, []bus.Letter](ctx, c.b, Service, MethodDead, struct{}{})
}

// Redrive queues failed messages again, of one job or of all when job is
// empty, and returns how many.
func (c *Client) Redrive(ctx context.Context, job string) (int, error) {
	return bus.Call[string, int](ctx, c.b, Service, MethodRedrive, job)
}
