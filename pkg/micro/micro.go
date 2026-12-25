// Package micro is what every microservice is given to run.
package micro

import (
	"context"
	"log/slog"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/files"
	"github.com/rangertaha/scratchy/pkg/metrics"
	"github.com/rangertaha/scratchy/pkg/store"
)

// Env is what one instance of a service works with.
type Env struct {
	Bus    *bus.Bus
	Config *config.Config
	Log    *slog.Logger
	Meter  *bus.Meter
	// Metrics is where the service adds the metrics it emits.
	Metrics *metrics.Set
	// Store is only set for the services that use the database.
	Store   *store.Store
	Version string
	// Files is the file store, for the services that use it.
	Files *files.Store
	// Cache is where the downloader keeps pages.
	Cache *files.Store
	// Reload is sent on when the configuration should be read again.
	Reload <-chan struct{}
}

// Run runs a service until ctx ends. It calls ready once it takes work.
type Run func(ctx context.Context, env *Env, ready func()) error
