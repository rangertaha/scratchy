// Package client is how other services use instrumentation.
package client

import (
	"context"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/metrics"
)

// Service is the instrumentation service's name.
const Service = "instrumentation"

// Signals and methods.
const (
	SignalSample  = "sample"
	MethodMetrics = "metrics"
	MethodValues  = "values"
)

// Sample is the metrics of one instance of a service at one moment.
type Sample struct {
	Service  string `json:"service"`
	Instance string `json:"instance"`
	// Text is in the Prometheus text format.
	Text string `json:"text"`
}

// Client talks to the instrumentation service.
type Client struct{ b *bus.Bus }

// New returns a client.
func New(b *bus.Bus) *Client { return &Client{b} }

// Push sends an instance's metrics. Every service does so every few seconds.
func (c *Client) Push(s Sample) error { return c.b.Signal(Service, SignalSample, s) }

// Metrics returns the metrics of all services in the Prometheus text format.
func (c *Client) Metrics(ctx context.Context) (string, error) {
	return bus.Call[struct{}, string](ctx, c.b, Service, MethodMetrics, struct{}{})
}

// Values returns the metrics of all services one by one, or of the one named.
func (c *Client) Values(ctx context.Context, service string) ([]metrics.Value, error) {
	return bus.Call[string, []metrics.Value](ctx, c.b, Service, MethodValues, service)
}
