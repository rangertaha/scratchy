// Package service is the files service: it gets the files that items point to
// and links them to the items. The downloader fetches them, by the same rules
// as pages, and files that hold the same are kept once.
package service

import (
	"context"
	"errors"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	filesclient "github.com/rangertaha/scratchy/internal/services/files/client"
	imagesclient "github.com/rangertaha/scratchy/internal/services/images/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

const (
	// unused is how old a file is that is removed when no item has it.
	unused = 24 * time.Hour
	tidy   = time.Hour
)

type service struct {
	*micro.Env
	jobs    *jobclient.View
	web     *downloaderclient.Client
	images  *imagesclient.Client
	db      *storeclient.Client
	results *prometheus.CounterVec
	bytes   *prometheus.CounterVec
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	jobs, err := jobclient.New(env.Bus).Watch(ctx)
	if err != nil {
		return err
	}
	s := service{env, jobs, downloaderclient.New(env.Bus), imagesclient.New(env.Bus), storeclient.New(env.Bus),
		env.Metrics.Counter("files_total", "Files asked for, by what came of it.", "result"),
		env.Metrics.Counter("file_bytes_total", "Bytes of the files downloaded.")}
	done := make(chan struct{})
	go func() {
		defer close(done)
		env.Bus.Own(ctx, filesclient.Service, func() []string { return []string{"tidy"} }, s.tidy)
	}()
	defer func() { <-done }()
	return bus.Work(ctx, env.Bus, bus.Worker[filesclient.Want]{
		Kind: filesclient.KindFile, Workers: env.Config.Workers.Files, Timeout: 2 * time.Minute, Meter: env.Meter,
		Handle: s.get, Dead: s.dead,
	}, ready)
}

func (s service) get(ctx context.Context, w filesclient.Want) error {
	job, ok, err := s.jobs.Get(ctx, w.Job)
	if err != nil {
		return err
	}
	if !ok || job.State == model.Cancelled {
		return nil
	}
	a := model.Attached{Item: w.Item, Job: w.Job, Prop: w.Prop, URL: w.URL}
	result := "known"
	if ttl := job.Spec.Settings.CacheTime(); ttl > 0 {
		if a.File, err = s.db.FileAt(ctx, w.URL, time.Now().Add(-ttl)); err != nil {
			return err
		}
	}
	fresh := a.File == nil
	if fresh {
		f, err := s.web.Save(ctx, downloaderclient.Save{Job: w.Job, URL: w.URL, Most: s.Config.Files.MaxSize})
		switch e := model.AsError(err); {
		case err == nil:
			a.File, result = &f, "downloaded"
			s.bytes.WithLabelValues().Add(float64(f.Size))
		case e.Kind == model.KindInvalid || e.Kind == model.KindNotFound:
			// Asking again will not help.
			a.Error, result = e.Message, "refused"
		default:
			return err
		}
	}
	if err := s.db.Attach(ctx, a, fresh && a.File != nil); err != nil {
		return err
	}
	s.results.WithLabelValues(result).Inc()
	// One whose size is known was looked at before.
	if w.Image && a.File != nil && a.File.Width == 0 {
		return s.images.Read(ctx, imagesclient.Image{Job: w.Job, File: a.File.ID})
	}
	return nil
}

// dead notes that a file could not be had.
func (s service) dead(ctx context.Context, w filesclient.Want, why error) error {
	s.results.WithLabelValues("failed").Inc()
	return s.db.Attach(ctx, model.Attached{Item: w.Item, Job: w.Job, Prop: w.Prop, URL: w.URL, Error: model.AsError(why).Message}, false)
}

// tidy removes the files that no item has any more, now and then.
func (s service) tidy(ctx context.Context, _ string) error {
	t := time.NewTicker(tidy)
	defer t.Stop()
	for {
		if err := s.sweep(ctx); err != nil && ctx.Err() == nil {
			s.Log.Warn("remove unused files", "error", err)
		}
		select {
		case <-ctx.Done():
			return nil
		case <-t.C:
		}
	}
}

func (s service) sweep(ctx context.Context) error {
	for n := 0; ; {
		ids, err := s.db.ForgetFiles(ctx, time.Now().Add(-unused), 200)
		if err != nil {
			return err
		}
		if len(ids) == 0 {
			if n > 0 {
				s.Log.Info("removed files that no item has", "files", n)
			}
			return nil
		}
		var failed error
		for _, id := range ids {
			for _, name := range []string{model.FileName(id), model.ThumbnailName(id)} {
				if err := s.Files.Delete(ctx, name); err != nil && !s.Files.Missing(err) {
					failed = errors.Join(failed, err)
				}
			}
		}
		if failed != nil {
			return failed
		}
		n += len(ids)
	}
}
