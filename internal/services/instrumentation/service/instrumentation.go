// Package service is the instrumentation service: it collects the metrics
// that every instance of every service emits, and adds the jobs' progress.
package service

import (
	"context"
	"encoding/json"
	"errors"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/services/instrumentation/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
)

// Run runs the service. The samples are kept in a bucket whose entries expire,
// so any instance can answer, and one that dies drops out by itself.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	jobs, err := jobclient.New(env.Bus).Watch(ctx)
	if err != nil {
		return err
	}
	samples := env.Metrics.Counter("samples_total", "Samples collected.", "from")
	err = errors.Join(
		bus.OnSignal(ctx, env.Bus, env.Meter, client.Service, client.SignalSample, func(ctx context.Context, s client.Sample) error {
			samples.WithLabelValues(s.Service).Inc()
			return env.Bus.PutJSON(ctx, bus.MetricsBucket, s.Service+"."+s.Instance, s)
		}),
		bus.Serve(ctx, env.Bus, env.Meter, client.Service, client.MethodMetrics, func(ctx context.Context, _ struct{}) (string, error) {
			m, err := collect(ctx, env, jobs, "")
			if err != nil {
				return "", err
			}
			return metrics.Encode(m.Families())
		}),
		bus.Serve(ctx, env.Bus, env.Meter, client.Service, client.MethodValues, func(ctx context.Context, service string) ([]metrics.Value, error) {
			m, err := collect(ctx, env, jobs, service)
			return m.Values(), err
		}),
	)
	if err != nil {
		return err
	}
	ready()
	<-ctx.Done()
	return nil
}

func collect(ctx context.Context, env *micro.Env, jobs *jobclient.View, service string) (metrics.Merged, error) {
	out := metrics.Merged{}
	err := env.Bus.Each(ctx, bus.MetricsBucket, func(data []byte) {
		var s client.Sample
		if json.Unmarshal(data, &s) != nil || (service != "" && s.Service != service) {
			return
		}
		if err := out.Add(s.Text, map[string]string{"service": s.Service, "instance": s.Instance}); err != nil {
			env.Log.Warn("read a sample", "from", s.Service, "error", err)
		}
	})
	if err != nil || service != "" {
		return out, err
	}
	set := metrics.New("job")
	pages := set.Gauge("pages", "Pages of an unfinished job by state.", "job", "name", "state")
	for _, id := range jobs.Wanted("", env.Config.Scheduler.ConcurrentJobs) {
		j, ok, err := jobs.Get(ctx, id)
		if err != nil {
			return out, err
		}
		var s model.Stats
		if found, err := env.Bus.GetJSON(ctx, bus.StatsBucket, id, &s); err != nil || !found || !ok {
			continue
		}
		for state, n := range map[string]int{"queued": s.Queued, "in_flight": s.InFlight, "done": s.Done, "failed": s.Failed, "skipped": s.Skipped} {
			pages.WithLabelValues(id, j.Spec.Name, state).Set(float64(n))
		}
	}
	queues, err := env.Bus.Queues(ctx)
	if err != nil {
		return out, err
	}
	queued := set.Gauge("queue", "Messages by kind of work, those that wait and those being handled.", "kind", "state")
	for kind, q := range queues {
		queued.WithLabelValues(kind, "waiting").Set(float64(q.Waiting))
		queued.WithLabelValues(kind, "working").Set(float64(q.Working))
	}
	text, err := set.Text()
	if err != nil {
		return out, err
	}
	return out, out.Add(text, nil)
}
