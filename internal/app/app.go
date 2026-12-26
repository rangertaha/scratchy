// Package app runs the microservices this process was asked to run.
package app

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"

	"github.com/coreos/go-systemd/v22/daemon"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/micro"
	api "github.com/rangertaha/scratchy/internal/services/api/service"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
	embedder "github.com/rangertaha/scratchy/internal/services/embedder/service"
	exporter "github.com/rangertaha/scratchy/internal/services/exporter/service"
	htmlspider "github.com/rangertaha/scratchy/internal/services/htmlspider/service"
	instrumentationclient "github.com/rangertaha/scratchy/internal/services/instrumentation/client"
	instrumentation "github.com/rangertaha/scratchy/internal/services/instrumentation/service"
	job "github.com/rangertaha/scratchy/internal/services/job/service"
	managerclient "github.com/rangertaha/scratchy/internal/services/manager/client"
	manager "github.com/rangertaha/scratchy/internal/services/manager/service"
	operator "github.com/rangertaha/scratchy/internal/services/operator/service"
	pipeline "github.com/rangertaha/scratchy/internal/services/pipeline/service"
	scheduler "github.com/rangertaha/scratchy/internal/services/scheduler/service"
	storeservice "github.com/rangertaha/scratchy/internal/services/store/service"
	webdriver "github.com/rangertaha/scratchy/internal/services/webdriver/service"
	xmlspider "github.com/rangertaha/scratchy/internal/services/xmlspider/service"
	"github.com/rangertaha/scratchy/internal/store"
)

var services = map[string]micro.Run{
	"store": storeservice.Run, "api": api.Run, "job": job.Run, "scheduler": scheduler.Run, "downloader": downloader.Run,
	"htmlspider": htmlspider.Run, "xmlspider": xmlspider.Run, "pipeline": pipeline.Run, "webdriver": webdriver.Run, "exporter": exporter.Run,
	"instrumentation": instrumentation.Run, "manager": manager.Run, "operator": operator.Run, "embedder": embedder.Run,
}

// Register adds a service, before Run. All instances of it have its name.
func Register(name string, run micro.Run) error {
	if err := config.AddService(name); err != nil {
		return err
	}
	services[name] = run
	return nil
}

const beat = 3 * time.Second

// Run runs the services in cfg until ctx ends or one of them fails. reload is
// sent on to read the job files again.
func Run(ctx context.Context, cfg *config.Config, version string, log *slog.Logger, reload <-chan struct{}) error {
	return run(ctx, cfg, version, log, reload, services)
}

// Join runs one service with the scratchy whose NATS server is at the URL.
func Join(ctx context.Context, url, token, name string, service micro.Run, version string, log *slog.Logger) error {
	cfg, err := config.Joining(url, token, name)
	if err != nil {
		return err
	}
	return run(ctx, cfg, version, log, nil, map[string]micro.Run{name: service})
}

func run(ctx context.Context, cfg *config.Config, version string, log *slog.Logger, reload <-chan struct{}, services map[string]micro.Run) error {
	if !cfg.NATS.Join {
		if err := os.MkdirAll(cfg.DataDir, 0o750); err != nil {
			return err
		}
	}
	b, err := bus.Open(ctx, cfg.NATS, cfg.DataDir, log)
	if err != nil {
		return err
	}
	defer b.Close()
	runs := func(names ...string) bool {
		return slices.ContainsFunc(names, func(n string) bool { return slices.Contains(cfg.Services, n) })
	}
	var db *store.Store
	if runs("store") {
		if db, err = store.Open(cfg.Database, cfg.DataDir); err != nil {
			return err
		}
		defer func() { _ = db.Close() }()
		if err := db.AddTopics(ctx, cfg.TopicsDir); err != nil {
			log.Error("read the topics; none was added", "dir", cfg.TopicsDir, "error", err)
		}
	}
	embedding, err := embed.Open(cfg.Embedding)
	if err != nil {
		return err
	}
	var fs, cache *files.Store
	own := len(cfg.Own()) > 0
	if cfg.Storage != nil && (own || runs("exporter")) {
		if fs, err = files.Open(ctx, cfg.Storage, filepath.Join(cfg.DataDir, "files")); err != nil {
			return err
		}
		defer func() { _ = fs.Close() }()
	}
	if cfg.Cache != nil && (own || runs("downloader", "api")) {
		if cache, err = files.Open(ctx, cfg.Cache, filepath.Join(cfg.DataDir, "cache")); err != nil {
			return fmt.Errorf("cache: %w", err)
		}
		defer func() { _ = cache.Close() }()
	}

	asked := ctx // ends when the caller wants to stop
	ctx, cancel := context.WithCancelCause(ctx)
	defer cancel(nil)
	var wg, up sync.WaitGroup
	for _, name := range cfg.Services {
		env := &micro.Env{
			Bus: b, Config: cfg, Log: log.With("service", name), Meter: &bus.Meter{}, Metrics: metrics.New(name), Version: version,
			Store: db, Files: fs, Cache: cache, Embed: embedding, Reload: reload, Settings: cfg.Service(name),
		}
		up.Add(1)
		started := sync.OnceFunc(up.Done)
		env.Up = started
		m := env.Meter
		env.Metrics.Common("messages_total", "Messages an instance has handled.", true, func() float64 { return float64(m.Handled.Load()) })
		env.Metrics.Common("errors_total", "Messages an instance failed to handle.", true, func() float64 { return float64(m.Errors.Load()) })
		env.Metrics.Common("busy", "Messages an instance is handling.", false, func() float64 { return float64(m.Busy.Load()) })
		env.Metrics.Common("uptime_seconds", "How long an instance has run.", false, func() func() float64 {
			start := time.Now()
			return func() float64 { return time.Since(start).Seconds() }
		}())
		wg.Go(func() {
			defer started()
			err := services[name](ctx, env, sync.OnceFunc(func() {
				started()
				wg.Go(func() { announce(ctx, env, name) })
			}))
			if err != nil && ctx.Err() == nil {
				cancel(fmt.Errorf("%s: %w", name, err))
			}
		})
	}
	go func() {
		up.Wait()
		if ctx.Err() == nil {
			log.Info("scratchy is ready", "services", len(cfg.Services), "instance", b.Instance)
			_, _ = daemon.SdNotify(false, daemon.SdNotifyReady)
		}
	}()
	<-ctx.Done()
	_, _ = daemon.SdNotify(false, daemon.SdNotifyStopping)
	log.Info("stopping")
	wg.Wait()
	if asked.Err() != nil {
		return nil
	}
	return context.Cause(ctx) // the service that failed
}

// announce tells the manager and instrumentation about a service until it stops.
func announce(ctx context.Context, env *micro.Env, name string) {
	m, i := managerclient.New(env.Bus), instrumentationclient.New(env.Bus)
	me := managerclient.Instance{
		Service: name, Instance: env.Bus.Instance, Version: env.Version, PID: os.Getpid(), Started: time.Now().UTC(),
	}
	t := time.NewTicker(beat)
	defer t.Stop()
	for {
		me.Seen = time.Now().UTC()
		me.Leaving = ctx.Err() != nil
		if err := m.Heartbeat(me); err != nil {
			env.Log.Warn("heartbeat", "error", err)
		}
		if me.Leaving {
			return
		}
		text, err := env.Metrics.Text()
		if err == nil {
			err = i.Push(instrumentationclient.Sample{Service: name, Instance: me.Instance, Text: text})
		}
		if err != nil {
			env.Log.Warn("push metrics", "error", err)
		}
		select {
		case <-ctx.Done():
		case <-t.C:
		}
	}
}
