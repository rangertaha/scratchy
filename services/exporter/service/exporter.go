// Package service is the exporter service: it stores items in the database
// and, for the jobs that ask, writes them to the file store.
package service

import (
	"bufio"
	"context"
	"encoding/json"
	"io"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/middleware"
	"github.com/rangertaha/scratchy/pkg/model"
	exporterclient "github.com/rangertaha/scratchy/services/exporter/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
)

type exporter struct {
	*micro.Env
	client *jobclient.Client
	files  *prometheus.CounterVec
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	e := exporter{env, jobclient.New(env.Bus), env.Metrics.Counter("files_total", "Files written of finished jobs.")}
	stored := env.Metrics.Counter("items_stored_total", "Items stored in the database.")
	took := env.Metrics.Seconds("store_seconds", "Time taken to store an item.")
	jobs, err := e.client.Watch(ctx)
	if err != nil {
		return err
	}
	next, err := Middleware.Wrap(env.Config.Middleware, func(ctx context.Context, r *Record) (struct{}, error) {
		start := time.Now()
		err := env.Store.AddItem(ctx, r.Record)
		took.WithLabelValues().Observe(time.Since(start).Seconds())
		if err == nil {
			stored.WithLabelValues().Inc()
		}
		return struct{}{}, err
	})
	if err != nil {
		return err
	}
	done := make(chan struct{})
	go func() {
		defer close(done)
		env.Bus.Own(ctx, exporterclient.Service, func() []string { return jobs.Finished(exporterclient.Service) }, e.file)
	}()
	defer func() { <-done }()
	return bus.Work(ctx, env.Bus, bus.Worker[model.Record]{
		Kind: exporterclient.KindExport, Workers: env.Config.Workers.Exporter, Timeout: 30 * time.Second, Meter: env.Meter,
		Handle: func(ctx context.Context, r model.Record) error {
			job, _, err := jobs.Get(ctx, r.Job)
			if err != nil {
				return err
			}
			_, err = next(ctx, &Record{job, r})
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
	for after := uint64(0); ; {
		items, err := e.Store.Items(ctx, job, "", after, 500)
		if err != nil {
			return err
		}
		if len(items) == 0 {
			return b.Flush()
		}
		for _, it := range items {
			after = it.Seq
			if err := enc.Encode(it); err != nil {
				return err
			}
		}
	}
}
