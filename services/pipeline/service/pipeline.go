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
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
	analyzerclient "github.com/rangertaha/scratchy/services/analyzer/client"
	exporterclient "github.com/rangertaha/scratchy/services/exporter/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
	pipelineclient "github.com/rangertaha/scratchy/services/pipeline/client"
)

type pipeline struct {
	jobs     *jobclient.View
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
	p := pipeline{jobs, exporterclient.New(env.Bus), analyzerclient.New(env.Bus), env.Metrics.Counter("items_total", "Items accepted or rejected.", "result")}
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
	i := slices.IndexFunc(job.Spec.Extractors, func(e model.Extractor) bool { return e.Name == r.Item })
	e := &model.Extractor{Name: r.Item}
	if i >= 0 {
		e = &job.Spec.Extractors[i]
	} else if r.Item != model.EverythingExtractor {
		return fmt.Errorf("job %s has no extractor %q", r.Job, r.Item)
	}
	id, reason := check(e, r)
	event := analyzerclient.Event{Kind: analyzerclient.Accepted, Item: r.Item, Props: slices.Sorted(maps.Keys(r.Values))}
	if reason != "" {
		event.Kind, event.Error = analyzerclient.Rejected, reason
	} else if err := p.exporter.Export(ctx, model.Record{
		ID: id, Job: r.Job, Item: r.Item, URL: r.URL, FetchedAt: r.FetchedAt, Data: r.Values,
	}); err != nil {
		return err
	}
	p.items.WithLabelValues(event.Kind).Inc()
	return p.events.Record(ctx, r.Job, fmt.Sprintf("%s.%s.%d", r.FP, r.Item, r.Index), event)
}

// check returns the item's id, or why it is refused.
func check(e *model.Extractor, r pipelineclient.Raw) (id, reason string) {
	for _, p := range e.Props {
		if _, ok := r.Values[p.Name]; p.Required && !ok {
			return "", "no " + p.Name
		}
	}
	parts := []any{r.Job, r.Item}
	for _, u := range e.Unique {
		v, ok := r.Values[u]
		if !ok {
			return "", "no " + u
		}
		parts = append(parts, v)
	}
	if len(e.Unique) == 0 {
		parts = append(parts, r.FP, r.Index)
	}
	key, err := json.Marshal(parts)
	if err != nil {
		return "", err.Error()
	}
	return weburl.Fingerprint(string(key)), ""
}
