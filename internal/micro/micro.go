// Package micro is what every microservice is given to run.
package micro

import (
	"context"
	"log/slog"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/store"
)

// Env is what one instance of a service works with.
type Env struct {
	Bus    *bus.Bus
	Config *config.Config
	// Settings is the block of a service that was added: service "name" { ... }.
	Settings *config.Backend
	Log      *slog.Logger
	Meter    *bus.Meter
	// Metrics is where the service adds the metrics it emits.
	Metrics *metrics.Set
	// Store is the database. Only the store service has it; the others ask
	// that, with the client in internal/services/store/client.
	Store   *store.Store
	Version string
	// Up says that the service has started though it may have no work here yet.
	Up func()
	// Embed makes vectors, for the services that use them. It is nil when that
	// is off.
	Embed embed.Embedder
	// Files is the file store, for the services that use it.
	Files *files.Store
	// Cache is where the downloader keeps pages.
	Cache *files.Store
	// Reload is sent on when the configuration should be read again.
	Reload <-chan struct{}
}

// Run runs a service until ctx ends. It calls ready once it takes work.
type Run func(ctx context.Context, env *Env, ready func()) error
