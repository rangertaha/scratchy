package service

import (
	"context"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	"github.com/rangertaha/scratchy/internal/tune"
)

const (
	maxKeys  = 200  // of each table of a report; what does not fit counts as "other"
	maxPages = 5000 // of a run, to sum up by the shape of their URL
)

// report counts the events of each run. The instances share the runs out between them.
func (s jobs) report(ctx context.Context) error {
	client := jobclient.New(s.Bus)
	runs, err := client.Watch(ctx)
	if err != nil {
		return err
	}
	s.Bus.Own(ctx, jobclient.Service, func() []string { return runs.Wanted(jobclient.Service, s.Config.Scheduler.ConcurrentJobs) },
		func(ctx context.Context, id string) error {
			r := model.Report{Job: id}
			if _, err := s.Bus.GetJSON(ctx, bus.ReportsBucket, id, &r); err != nil {
				return err
			}
			// Shapes of a part of a run, as after a crash, would mislead.
			pages, whole := map[string]tune.Page{}, r.Seq == 0
			at := &sites{env: s.Env, last: time.Now()}
			var over time.Time
			stop := func() bool {
				if j, ok, err := runs.Get(ctx, id); err != nil || (ok && !j.State.Terminal()) {
					return false
				}
				// Events may still be on their way from a job just cancelled.
				if over.IsZero() {
					over = time.Now()
				}
				return time.Since(over) > time.Second
			}
			err := bus.Events(ctx, s.Bus, jobclient.Service, id, stop,
				func(ctx context.Context, events []jobclient.Event, seqs []uint64) error {
					for i, e := range events {
						if seqs[i] <= r.Seq { // counted before a crash
							continue
						}
						add(&r, e)
						addSite(&r, e)
						if whole = whole && len(pages) < maxPages; whole {
							addPage(pages, e)
						}
						at.changed = true
						r.Seq = seqs[i]
						s.events.WithLabelValues(e.Kind).Inc()
					}
					s.Meter.Handled.Add(int64(len(events)))
					if err := s.Bus.PutJSON(ctx, bus.ReportsBucket, id, r); err != nil {
						return err
					}
					at.write(ctx, r.Sites, false)
					return nil
				})
			at.write(ctx, r.Sites, true)
			if err != nil {
				return err
			}
			if whole && len(pages) > 0 {
				r.Shapes = tune.Shapes(pages)
				if err := s.Bus.PutJSON(ctx, bus.ReportsBucket, id, r); err != nil {
					return err
				}
			}
			return client.Release(ctx, id, jobclient.Service)
		})
	return nil
}

// addPage notes what a page is and how many items it gave.
func addPage(pages map[string]tune.Page, e jobclient.Event) {
	if e.FP == "" {
		return
	}
	k := tune.Key(e.FP)
	p := pages[k]
	switch e.Kind {
	case jobclient.Read:
		p.URL = e.URL
	case jobclient.Accepted:
		p.Items++
	default:
		return
	}
	pages[k] = p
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

func add(r *model.Report, e jobclient.Event) {
	switch e.Kind {
	case jobclient.Fetched:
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
	case jobclient.Rendered:
		r.Rendered++
		r.Bytes += int64(e.Bytes)
	case jobclient.PageLost:
		count(&r.Errors, e.Error)
	case jobclient.PageSkipped:
		count(&r.Skips, e.Error)
	case jobclient.Accepted, jobclient.Rejected:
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
		if e.Kind == jobclient.Accepted {
			it.Accepted++
		} else {
			it.Rejected++
			count(&it.Reasons, e.Error)
		}
	}
}
