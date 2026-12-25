// Package service is the pipeline service: it checks extracted items and
// gives each an id that stays the same however often it is seen.
package service

import (
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"slices"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/middleware"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
	analyzerclient "github.com/rangertaha/scratchy/services/analyzer/client"
	exporterclient "github.com/rangertaha/scratchy/services/exporter/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
	pipelineclient "github.com/rangertaha/scratchy/services/pipeline/client"
)

type pipeline struct {
	jobs     *jobclient.View
	next     Handler
	exporter *exporterclient.Client
	events   *analyzerclient.Client
	items    *prometheus.CounterVec
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	jobs, err := jobclient.New(env.Bus).Watch(ctx)
	if err != nil {
		return err
	}
	p := pipeline{jobs, nil, exporterclient.New(env.Bus), analyzerclient.New(env.Bus), env.Metrics.Counter("items_total", "Items accepted or rejected.", "result")}
	if p.next, err = Middleware.Wrap(env.Config.Middleware, p.accept); err != nil {
		return err
	}
	return bus.Work(ctx, env.Bus, bus.Worker[pipelineclient.Raw]{
		Kind: pipelineclient.KindItem, Workers: env.Config.Workers.Pipeline, Timeout: 30 * time.Second, Meter: env.Meter,
		Handle: p.item, Dead: func(context.Context, pipelineclient.Raw, error) error { return nil },
	}, ready)
}

func (p pipeline) item(ctx context.Context, r pipelineclient.Raw) error {
	job, ok, err := p.jobs.Get(ctx, r.Job)
	if err != nil {
		return err
	}
	// An item queued again after its job completed still counts.
	if !ok || job.State == model.Cancelled {
		return nil
	}
	i := &Item{Job: job, Extractor: r.Item, URL: r.URL, FetchedAt: r.FetchedAt, Values: r.Values, raw: r}
	_, err = p.next(ctx, i)
	if why, ok := middleware.Reason(err); ok {
		return p.record(ctx, i, analyzerclient.Event{Kind: analyzerclient.Rejected, Error: why})
	}
	return err
}

// accept is the end of the middlewares.
func (p pipeline) accept(ctx context.Context, i *Item) (struct{}, error) {
	none := struct{}{}
	n := slices.IndexFunc(i.Job.Spec.Extractors, func(e model.Extractor) bool { return e.Name == i.raw.Item })
	e := &model.Extractor{Name: i.raw.Item}
	if n >= 0 {
		e = &i.Job.Spec.Extractors[n]
	} else if i.raw.Item != model.EverythingExtractor {
		return none, fmt.Errorf("job %s has no extractor %q", i.raw.Job, i.raw.Item)
	}
	id, reason := check(e, i)
	if reason != "" {
		return none, middleware.Ignore("%s", reason)
	}
	if err := p.exporter.Export(ctx, model.Record{
		ID: id, Job: i.raw.Job, Item: i.raw.Item, URL: i.URL, FetchedAt: i.FetchedAt, Data: i.Values,
	}); err != nil {
		return none, err
	}
	err := p.record(ctx, i, analyzerclient.Event{Kind: analyzerclient.Accepted})
	i.calls++
	return none, err
}

func (p pipeline) record(ctx context.Context, i *Item, e analyzerclient.Event) error {
	e.FP = i.raw.FP
	e.Item, e.Props = i.raw.Item, slices.Sorted(maps.Keys(i.Values))
	p.items.WithLabelValues(e.Kind).Inc()
	id := fmt.Sprintf("%s.%s.%d", i.raw.FP, i.raw.Item, i.raw.Index)
	if i.calls > 0 {
		id += fmt.Sprintf(".%d", i.calls)
	}
	return p.events.Record(ctx, i.raw.Job, id, e)
}

// check returns the item's id, or why it is refused.
func check(e *model.Extractor, i *Item) (id, reason string) {
	for _, p := range e.Props {
		if _, ok := i.Values[p.Name]; p.Required && !ok {
			return "", "no " + p.Name
		}
	}
	parts := []any{i.raw.Job, i.raw.Item}
	for _, u := range e.Unique {
		v, ok := i.Values[u]
		if !ok {
			return "", "no " + u
		}
		parts = append(parts, v)
	}
	if len(e.Unique) == 0 {
		parts = append(parts, i.raw.FP, i.raw.Index)
		if i.calls > 0 {
			parts = append(parts, i.calls)
		}
	}
	key, err := json.Marshal(parts)
	if err != nil {
		return "", err.Error()
	}
	return weburl.Fingerprint(string(key)), ""
}
