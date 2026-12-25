// Package client is how other services use the manager.
package client

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
)

// Service is the manager's name.
const Service = "manager"

// Signals and methods.
const (
	SignalHeartbeat = "heartbeat"
	MethodServices  = "services"
)

// Instance is one running copy of a service.
type Instance struct {
	Service  string    `json:"service"`
	Instance string    `json:"instance"`
	Version  string    `json:"version"`
	PID      int       `json:"pid"`
	Started  time.Time `json:"started"`
	Seen     time.Time `json:"seen"`
	Leaving  bool      `json:"leaving,omitempty"`
}

// Overview is every live instance, and the services that have none.
type Overview struct {
	Instances []Instance `json:"instances"`
	Missing   []string   `json:"missing,omitempty"`
}

// Client talks to the manager.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Heartbeat says an instance is alive.
func (c *Client) Heartbeat(i Instance) error { return c.b.Signal(Service, SignalHeartbeat, i) }

// Services lists the live instances.
func (c *Client) Services(ctx context.Context) (Overview, error) {
	return bus.Call[struct{}, Overview](ctx, c.b, Service, MethodServices, struct{}{})
}
