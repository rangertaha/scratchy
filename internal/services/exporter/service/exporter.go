// Package service is the exporter service: it publishes items to their
// stream and, for the jobs that ask, writes them to the file store.
package service

import (
	"bufio"
	"context"
	"encoding/json"
	"io"
	"sync"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	exporterclient "github.com/rangertaha/scratchy/internal/services/exporter/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

type exporter struct {
	*micro.Env
	client *jobclient.Client
	items  *items.Items
	files  *prometheus.CounterVec
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	e := exporter{env, jobclient.New(env.Bus), items.New(env.Bus), env.Metrics.Counter("files_total", "Files written of finished jobs.")}
	stored := env.Metrics.Counter("items_stored_total", "Items stored.")
	took := env.Metrics.Seconds("store_seconds", "Time taken to store an item.")
	jobs, err := e.client.Watch(ctx)
	if err != nil {
		return err
	}
	types := &kinds{db: storeclient.New(env.Bus)}
	next, err := Middleware.Wrap(env.Config.Middleware, func(ctx context.Context, r *Record) (struct{}, error) {
		start := time.Now()
		key, err := types.sort(ctx, &r.Job.Spec, &r.Record)
		if err == nil {
			err = e.items.Add(ctx, key, r.Record)
		}
		took.WithLabelValues().Observe(time.Since(start).Seconds())
		if err == nil {
			stored.WithLabelValues().Inc()
		}
		return struct{}{}, err
	})
	if err != nil {
		return err
	}
	var wg sync.WaitGroup
	wg.Go(func() {
		env.Bus.Own(ctx, exporterclient.Service, func() []string { return jobs.Finished(exporterclient.Service) }, e.file)
	})
	defer wg.Wait()
	return bus.Work(ctx, env.Bus, bus.Worker[model.Record]{
		Kind: exporterclient.KindExport, Workers: env.Config.Workers.Exporter, Timeout: 30 * time.Second, Meter: env.Meter,
		Handle: func(ctx context.Context, x model.Record) error {
			job, ok, err := jobs.Get(ctx, x.Job)
			if err != nil || !ok { // it was deleted
				return err
			}
			x.JobName = job.Spec.Name
			_, err = next(ctx, &Record{job, x})
			if _, ok := middleware.Reason(err); ok {
				return nil
			}
			return err
		},
		Dead: func(context.Context, model.Record, error) error { return nil },
	}, ready)
}

// file writes a finished job's items as one JSON Lines file.
func (e exporter) file(ctx context.Context, job string) error {
	r, w := io.Pipe()
	go func() { w.CloseWithError(e.lines(ctx, job, w)) }()
	name := "exports/" + job + ".jsonl"
	err := e.Files.Write(ctx, name, "application/x-ndjson", r)
	_ = r.CloseWithError(err)
	if err != nil {
		return err
	}
	e.files.WithLabelValues().Inc()
	e.Log.Info("job exported", "job", job, "file", name)
	return e.client.Release(ctx, job, exporterclient.Service)
}

func (e exporter) lines(ctx context.Context, job string, out io.Writer) error {
	b := bufio.NewWriter(out)
	enc := json.NewEncoder(b)
	enc.SetEscapeHTML(false)
	if err := e.items.Read(ctx, []items.Filter{{Run: job}}, 0, func(r model.Record) error { return enc.Encode(r) }); err != nil {
		return err
	}
	return b.Flush()
}
