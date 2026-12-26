// Package service is the scheduler service: it keeps each job's frontier,
// drops pages already seen, and hands out the rest at a polite pace.
package service

import (
	"context"
	"encoding/json"
	"fmt"
	"reflect"
	"strings"
	"time"

	"github.com/nats-io/nats.go/jetstream"
	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	operatorclient "github.com/rangertaha/scratchy/internal/services/operator/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const (
	// lostAfter is how long a page may be away before it counts as lost.
	lostAfter = 15 * time.Minute
	maxHops   = 10
	tick      = 20 * time.Millisecond
	statsWait = 500 * time.Millisecond
)

type scheduler struct {
	*micro.Env
	client     *jobclient.Client
	jobs       *jobclient.View
	downloader *downloaderclient.Client
	events     *jobclient.Client
	operator   *operatorclient.Client
	db         *storeclient.Client
	enqueue    Handler
	before     Before

	owned       *prometheus.GaugeVec
	sent, links *prometheus.CounterVec
	outcomes    *prometheus.CounterVec
	dropped     *prometheus.CounterVec
}

// Run runs the service. The instances share the jobs out between them; the
// one that owns a job runs its whole frontier.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	s := scheduler{
		Env: env, client: jobclient.New(env.Bus), downloader: downloaderclient.New(env.Bus),
		events: jobclient.New(env.Bus), operator: operatorclient.New(env.Bus), db: storeclient.New(env.Bus),
		owned:    env.Metrics.Gauge("jobs", "Jobs whose frontier this instance keeps."),
		sent:     env.Metrics.Counter("pages_sent_total", "Pages handed to the downloaders."),
		links:    env.Metrics.Counter("links_queued_total", "New links added to a frontier."),
		outcomes: env.Metrics.Counter("outcomes_total", "What became of pages.", "result"),
		dropped:  env.Metrics.Counter("links_dropped_total", "Links dropped by a middleware."),
	}
	var err error
	if s.before, err = queueNamed(env.Config.Scheduler.Queue); err != nil {
		return err
	}
	if s.enqueue, err = Middleware.Wrap(env.Config.Middleware, enqueue); err != nil {
		return err
	}
	if s.jobs, err = s.client.Watch(ctx); err != nil {
		return err
	}
	due := make(chan struct{})
	go func() {
		defer close(due)
		s.cron(ctx)
	}()
	defer func() { <-due }()
	ready()
	env.Bus.Own(ctx, schedulerclient.Service, func() []string { return s.jobs.Wanted(schedulerclient.Service, env.Config.Scheduler.ConcurrentJobs) }, s.run)
	return nil
}

// run owns one job until it ends or the lease on it is lost.
func (s scheduler) run(ctx context.Context, id string) error {
	job, ok, err := s.jobs.Get(ctx, id)
	if err != nil || !ok {
		return err
	}
	s.owned.WithLabelValues().Inc()
	defer s.owned.WithLabelValues().Dec()
	if !job.State.Terminal() {
		f := newFrontier(job, s.before, s.Config.Scheduler.Queue == ByPriority)
		if err := s.load(ctx, f); err != nil {
			return err
		}
		if err := s.crawl(ctx, f); err != nil {
			return err
		}
	}
	if ctx.Err() != nil {
		return nil
	}
	if err := s.Bus.DropConsumer(ctx, schedulerclient.KindOutcome, id); err != nil {
		return err
	}
	if err := s.Bus.PurgeWork(ctx, id); err != nil {
		return err
	}
	if err := s.Bus.PurgeKeys(ctx, bus.FrontierBucket, id+".*"); err != nil {
		return err
	}
	return s.client.Release(ctx, id, schedulerclient.Service)
}

// load reads what an earlier owner left. What it had handed out is queued
// again: if a copy is still on its way, NATS drops the second one.
func (s scheduler) load(ctx context.Context, f *frontier) error {
	w, err := s.Bus.KV(bus.FrontierBucket).Watch(ctx, f.job.ID+".*", jetstream.IgnoreDeletes())
	if err != nil {
		return err
	}
	defer func() { _ = w.Stop() }()
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case kv, ok := <-w.Updates():
			if !ok {
				return fmt.Errorf("reading the frontier stopped early")
			}
			if kv != nil && strings.HasPrefix(kv.Key(), f.job.ID+"."+hostKey) {
				var h slowHost
				if err := json.Unmarshal(kv.Value(), &h); err != nil {
					return err
				}
				f.slow(h.Host, h.CrawlDelay)
				continue
			}
			if kv != nil {
				e := &entry{}
				if err := json.Unmarshal(kv.Value(), e); err != nil {
					return err
				}
				f.restore(e)
				continue
			}
			var fresh []*entry
			for _, u := range f.job.Spec.StartURLs {
				if c, ok := weburl.Resolve(emptyBase, u); ok {
					fresh = append(fresh, s.admit(ctx, f, c, 0, 0)...)
				}
			}
			if err := s.save(ctx, f, fresh); err != nil {
				return err
			}
			for _, e := range fresh {
				f.push(e)
			}
			return nil
		}
	}
}

func (s scheduler) save(ctx context.Context, f *frontier, entries []*entry) error {
	values := make(map[string]*entry, len(entries))
	for _, e := range entries {
		values[f.job.ID+"."+e.FP] = e
	}
	return bus.PutManyJSON(ctx, s.Bus, bus.FrontierBucket, values)
}

// hostKey starts the keys that hold what a job knows about a host. A page's
// key is a fingerprint, which has no dash.
const hostKey = "host-"

// slowHost is a site that asks for a delay.
type slowHost struct {
	Host       string        `json:"host"`
	CrawlDelay time.Duration `json:"crawl_delay"`
}

type report struct {
	schedulerclient.Outcome
	done chan error
}

// crawl runs the frontier. Everything that touches it happens in this
// goroutine; outcomes come in over a channel.
func (s scheduler) crawl(ctx context.Context, f *frontier) error {
	id := f.job.ID
	wctx, cancel := context.WithCancel(ctx)
	defer cancel()
	reports := make(chan report)
	stopped := make(chan error, 1)
	go func() {
		stopped <- bus.Work(wctx, s.Bus, bus.Worker[schedulerclient.Outcome]{
			Kind: schedulerclient.KindOutcome, Job: id, Workers: 4, Timeout: time.Minute, Meter: s.Meter,
			Handle: func(ctx context.Context, o schedulerclient.Outcome) error {
				r := report{o, make(chan error, 1)}
				select {
				case reports <- r:
				case <-ctx.Done():
					return ctx.Err()
				}
				select {
				case err := <-r.done:
					return err
				case <-ctx.Done():
					return ctx.Err()
				}
			},
		}, nil)
	}()
	t := time.NewTicker(tick)
	defer t.Stop()
	var published, swept time.Time
	last := model.Stats{Queued: -1}
	drained := false
	for {
		select {
		case <-ctx.Done():
			cancel()
			<-stopped
			return nil
		case err := <-stopped:
			return err
		case r := <-reports:
			r.done <- s.outcome(ctx, f, r.Outcome)
		case <-t.C:
		}
		job, ok, err := s.jobs.Get(ctx, id)
		if err != nil {
			return err
		}
		if !ok || job.State.Terminal() {
			cancel()
			<-stopped
			return s.publish(ctx, f.stats())
		}
		now := time.Now()
		if now.Sub(swept) > time.Minute {
			swept = now
			for _, e := range f.lost(now) {
				if err := s.outcome(ctx, f, schedulerclient.Outcome{Job: id, FP: e.FP, Attempt: e.Attempt, Result: schedulerclient.Retry, Error: "lost"}); err != nil {
					return err
				}
			}
		}
		if job.State == model.Running {
			for e := f.next(now); e != nil; e = f.next(now) {
				err := s.downloader.Fetch(ctx, downloaderclient.Fetch{Job: id, URL: e.URL, FP: e.FP, Depth: e.Depth, Attempt: e.Attempt})
				if err != nil {
					return err // the next owner queues it again
				}
				s.sent.WithLabelValues().Inc()
			}
		}
		stats := f.stats()
		if !reflect.DeepEqual(stats, last) && now.Sub(published) > statsWait {
			if err := s.publish(ctx, stats); err != nil {
				return err
			}
			last, published = stats, now
		}
		if !drained && stats.Queued+stats.InFlight == 0 {
			if err := s.publish(ctx, stats); err != nil {
				return err
			}
			if err := s.client.Drained(ctx, stats); err != nil {
				return err
			}
			drained = true
		}
	}
}

func (s scheduler) publish(ctx context.Context, st model.Stats) error {
	if err := s.Bus.PutJSON(ctx, bus.StatsBucket, st.Job, st); err != nil {
		return err
	}
	return s.operator.Progress(st)
}

// outcome records what became of a page. The page's links are stored before
// the page is marked as finished, so a crash in between loses nothing.
func (s scheduler) outcome(ctx context.Context, f *frontier, o schedulerclient.Outcome) error {
	if o.Result == schedulerclient.Reopened {
		return s.reopen(ctx, f, o)
	}
	e := f.seen[o.FP]
	if e == nil || e.State != queued || (o.Attempt < e.Attempt && o.Result != schedulerclient.Done) {
		return nil // reported before
	}
	if f.slow(e.host, o.CrawlDelay) {
		// For the next owner; without it the first answer says so again.
		if err := s.Bus.PutJSON(ctx, bus.FrontierBucket, o.Job+"."+hostKey+weburl.Fingerprint(e.host), slowHost{e.host, o.CrawlDelay}); err != nil {
			s.Log.Warn("store a site's delay", "host", e.host, "error", err)
		}
	}
	if o.Pace > 0 {
		f.hostOf(e.host).pace = o.Pace
	}
	var fresh []*entry
	depth, hops := e.Depth+1, 0
	if o.Redirect {
		depth, hops = e.Depth, e.Hops+1
	}
	for _, l := range f.order(o.Links) {
		fresh = append(fresh, s.admit(ctx, f, l, depth, hops)...)
	}
	next := *e
	var wait time.Duration
	event := jobclient.Event{Host: e.host, Error: o.Error}
	switch o.Result {
	case schedulerclient.Done:
		next.State, next.Moved, next.Gave = done, o.Redirect, o.Items > 0
		if o.Redirect && len(o.Links) == 1 && !f.domains.HasURL(o.Links[0]) {
			next.State, next.Moved = skipped, false
			event.Kind, event.Error = jobclient.PageSkipped, "redirects to "+weburl.Host(o.Links[0])
		}
	case schedulerclient.Skipped:
		next.State, event.Kind = skipped, jobclient.PageSkipped
	case schedulerclient.Deferred:
		next.Attempt++
		next.Deferred++
		wait = o.RetryAfter
	default:
		next.State, event.Kind = failed, jobclient.PageLost
		if o.Result == schedulerclient.Retry && e.Attempt-e.Deferred < *f.job.Spec.Settings.Retries {
			next.State, event.Kind = queued, ""
			next.Attempt++
			wait = max(o.RetryAfter, time.Second<<min(e.Attempt-e.Deferred, 6))
		}
	}
	if next.State == queued {
		next = f.again(next)
		if wait > 0 {
			next.NotBefore = time.Now().Add(wait)
		}
	}
	err := s.save(ctx, f, fresh)
	for err == nil && len(f.gone) > 0 {
		if err = s.Bus.KV(bus.FrontierBucket).Delete(ctx, o.Job+"."+f.gone[0]); err == nil {
			f.gone = f.gone[1:]
		}
	}
	if err == nil {
		err = s.Bus.PutJSON(ctx, bus.FrontierBucket, o.Job+"."+o.FP, next)
	}
	if err == nil && event.Kind != "" {
		err = s.events.Record(ctx, o.Job, o.FP, event)
	}
	if err != nil {
		for _, n := range fresh { // forgotten until the outcome comes again
			f.forget(n)
		}
		return err
	}
	for _, n := range fresh {
		f.push(n)
	}
	s.links.WithLabelValues().Add(float64(len(fresh)))
	s.outcomes.WithLabelValues(string(o.Result)).Inc()
	f.settle(e, next)
	if o.Cached {
		f.soon(e.host)
	}
	return nil
}

// reopen puts a failed page back in the queue and removes its dead letter. The
// letter stays when the page has not been given up yet, or when nothing is
// left to crawl: the job is about to finish then.
func (s scheduler) reopen(ctx context.Context, f *frontier, o schedulerclient.Outcome) error {
	e := f.seen[o.FP]
	if e == nil || e.State == queued || f.waiting+len(f.away) == 0 {
		return nil
	}
	if e.State == failed {
		next := f.again(*e)
		next.Attempt++
		next.NotBefore = time.Time{}
		if err := s.Bus.PutJSON(ctx, bus.FrontierBucket, o.Job+"."+o.FP, next); err != nil {
			return err
		}
		f.finished.Failed--
		*e = next
		f.push(e)
	}
	return s.Bus.DropLetter(ctx, o.Letter)
}
