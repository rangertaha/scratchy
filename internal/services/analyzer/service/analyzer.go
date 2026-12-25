// Package service is the analyzer service: it turns a job's events into a
// report on how the crawl and its extractors are doing, and improves the job's
// rules by it.
package service

import (
	"context"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
)

// maxKeys bounds each table of a report. What does not fit counts as "other".
const maxKeys = 200

// Run runs the service. The instances share the jobs out between them.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	client := jobclient.New(env.Bus)
	jobs, err := client.Watch(ctx)
	if err != nil {
		return err
	}
	seen := env.Metrics.Counter("events_total", "Events added to a job's report.", "kind")
	learned := env.Metrics.Counter("changes_total", "Changes made to the rules of jobs.")
	ready()
	env.Bus.Own(ctx, analyzerclient.Service, func() []string { return jobs.Wanted(analyzerclient.Service, env.Config.Scheduler.ConcurrentJobs) },
		func(ctx context.Context, id string) error {
			r := model.Report{Job: id}
			if _, err := env.Bus.GetJSON(ctx, bus.ReportsBucket, id, &r); err != nil {
				return err
			}
			n := &notes{pages: map[string]learn.Page{}, whole: r.Seq == 0}
			at := &sites{env: env, counts: map[string]model.SiteCounts{}, last: time.Now()}
			var over time.Time
			stop := func() bool {
				if j, ok, err := jobs.Get(ctx, id); err != nil || (ok && !j.State.Terminal()) {
					return false
				}
				// Events may still be on their way from a job just cancelled.
				if over.IsZero() {
					over = time.Now()
				}
				return time.Since(over) > time.Second
			}
			err := bus.Events(ctx, env.Bus, analyzerclient.Service, id, stop,
				func(ctx context.Context, events []analyzerclient.Event, seqs []uint64) error {
					for i, e := range events {
						if seqs[i] > r.Seq { // not counted before a crash
							add(&r, e)
							n.add(e)
							at.add(e)
							r.Seq = seqs[i]
							seen.WithLabelValues(e.Kind).Inc()
						}
					}
					env.Meter.Handled.Add(int64(len(events)))
					if err := env.Bus.PutJSON(ctx, bus.ReportsBucket, id, r); err != nil {
						return err
					}
					at.write(ctx, false)
					return nil
				})
			at.write(ctx, true)
			if err != nil {
				return err
			}
			if n.whole && len(n.pages) > 0 {
				r.Shapes = learn.Shapes(n.pages)
				if err := env.Bus.PutJSON(ctx, bus.ReportsBucket, id, r); err != nil {
					return err
				}
			}
			if job, ok, err := jobs.Get(ctx, id); err == nil && ok && len(r.Learned) == 0 {
				changes, err := improve(ctx, env, job, n)
				if err != nil {
					env.Log.Warn("learn from a run", "job", id, "name", job.Spec.Name, "error", err)
				}
				if len(changes) > 0 {
					learned.WithLabelValues().Add(float64(len(changes)))
					env.Log.Info("a job was improved", "job", id, "name", job.Spec.Name, "changes", changes)
					r.Learned = changes
					if err := env.Bus.PutJSON(ctx, bus.ReportsBucket, id, r); err != nil {
						return err
					}
				}
			}
			return client.Release(ctx, id, analyzerclient.Service)
		})
	return nil
}

func count(m *map[string]int, key string) {
	if *m == nil {
		*m = map[string]int{}
	}
	if _, ok := (*m)[key]; !ok && len(*m) >= maxKeys {
		key = "other"
	}
	(*m)[key]++
}

func add(r *model.Report, e analyzerclient.Event) {
	switch e.Kind {
	case analyzerclient.Fetched:
		r.Fetches++
		count(&r.Statuses, strconv.Itoa(e.Status))
		count(&r.Hosts, e.Host)
		count(&r.Depths, strconv.Itoa(e.Depth))
		if e.Cached {
			r.CacheHits++
			return
		}
		r.Bytes += int64(e.Bytes)
		r.TotalMilli += e.Millis
		r.MaxMillis = max(r.MaxMillis, e.Millis)
		r.AvgMillis = float64(r.TotalMilli) / float64(r.Fetches-r.CacheHits)
	case analyzerclient.Rendered:
		r.Rendered++
		r.Bytes += int64(e.Bytes)
	case analyzerclient.PageLost:
		count(&r.Errors, e.Error)
	case analyzerclient.PageSkipped:
		count(&r.Skips, e.Error)
	case analyzerclient.Accepted, analyzerclient.Rejected:
		if r.Items == nil {
			r.Items = map[string]*model.ItemReport{}
		}
		it := r.Items[e.Item]
		if it == nil {
			it = &model.ItemReport{}
			r.Items[e.Item] = it
		}
		for _, p := range e.Props {
			count(&it.Filled, p)
		}
		if e.Kind == analyzerclient.Accepted {
			it.Accepted++
		} else {
			it.Rejected++
			count(&it.Reasons, e.Error)
		}
	}
}
