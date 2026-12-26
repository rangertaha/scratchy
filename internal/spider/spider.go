// Package spider is what the HTML and XML spider services share: they apply a
// job's rules to a page, and send on the links and items found.
package spider

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"io"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	pipelineclient "github.com/rangertaha/scratchy/internal/services/pipeline/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	"github.com/rangertaha/scratchy/internal/tune"
)

type spider struct {
	*micro.Env
	parse     Parse
	reader    Reader
	jobs      *jobclient.View
	pipeline  *pipelineclient.Client
	scheduler *schedulerclient.Client

	pages, links, records, dropped *prometheus.CounterVec
	took                           *prometheus.HistogramVec

	mu     sync.Mutex
	rules  map[string]*extract.Rules
	events *jobclient.Client
}

// Run runs the spider service that reads one kind of page.
func Run(ctx context.Context, env *micro.Env, ready func(), kind string, parse Parse) error {
	reader, err := NewReader(env.Config)
	if err != nil {
		return err
	}
	jobs, err := jobclient.New(env.Bus).Watch(ctx)
	if err != nil {
		return err
	}
	s := &spider{
		Env: env, parse: parse, reader: reader, jobs: jobs, rules: map[string]*extract.Rules{}, events: jobclient.New(env.Bus),
		pipeline: pipelineclient.New(env.Bus), scheduler: schedulerclient.New(env.Bus),
		pages:   env.Metrics.Counter("pages_total", "Pages read: ok, unmatched by any rule, ignored by a middleware, or broken.", "result"),
		links:   env.Metrics.Counter("links_total", "Links found that a rule applies to."),
		records: env.Metrics.Counter("records_total", "Records extracted."),
		dropped: env.Metrics.Counter("records_dropped_total", "Records too large to store."),
		took:    env.Metrics.Seconds("parse_seconds", "Time taken to read a page."),
	}
	return bus.Work(ctx, env.Bus, bus.Worker[Page]{
		Kind: kind, Workers: env.Config.Workers.Spider, Timeout: time.Minute, Meter: env.Meter,
		Handle: s.page, Dead: s.dead,
	}, ready)
}

func (s *spider) dead(ctx context.Context, p Page, err error) error {
	if p.Redrive != 0 {
		return nil // the run is over
	}
	reason, _, _ := strings.Cut(err.Error(), "\n")
	return s.scheduler.Report(ctx, p.Fetch, schedulerclient.For(p.Fetch, schedulerclient.Failed, "spider: "+reason))
}

func (s *spider) compiled(j model.Job) (*extract.Rules, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if r := s.rules[j.ID]; r != nil {
		return r, nil
	}
	r, err := extract.Compile(&j.Spec)
	if err != nil {
		return nil, err
	}
	if len(s.rules) >= 256 {
		clear(s.rules)
	}
	s.rules[j.ID] = r
	return r, nil
}

func (s *spider) page(ctx context.Context, p Page) error {
	job, ok, err := s.jobs.Get(ctx, p.Job)
	if err != nil {
		return err
	}
	if !ok || !p.For(job) {
		return nil
	}
	rules, err := s.compiled(job)
	if err != nil {
		return err
	}
	zr, err := gzip.NewReader(bytes.NewReader(p.Body))
	if err != nil {
		return err
	}
	body, err := io.ReadAll(zr)
	if err != nil {
		return err
	}
	start := time.Now()
	found, err := s.reader.Read(ctx, rules, s.parse, Response{Job: job, URL: p.URL, ContentType: p.ContentType, Depth: p.Depth, Body: body})
	s.took.WithLabelValues().Observe(time.Since(start).Seconds())
	if why, ok := middleware.Reason(err); ok {
		s.pages.WithLabelValues("ignored").Inc()
		return s.scheduler.Report(ctx, p.Fetch, schedulerclient.For(p.Fetch, schedulerclient.Skipped, why))
	}
	if err != nil && !errors.As(err, new(broken)) {
		return err // of a middleware, and perhaps only for now
	}
	if err != nil {
		s.pages.WithLabelValues("broken").Inc()
		return s.scheduler.Report(ctx, p.Fetch, schedulerclient.For(p.Fetch, schedulerclient.Failed, "parse: "+err.Error()))
	}
	if !found.Matched && len(found.Links)+len(found.Records) == 0 {
		s.pages.WithLabelValues("unmatched").Inc()
		return s.scheduler.Report(ctx, p.Fetch, schedulerclient.For(p.Fetch, schedulerclient.Skipped, "no rule applies"))
	}
	s.pages.WithLabelValues("ok").Inc()
	if p.Depth == 0 {
		found.Links = append(found.Links, found.Feeds...)
	}
	s.links.WithLabelValues().Add(float64(len(found.Links)))
	s.records.WithLabelValues().Add(float64(len(found.Records)))
	for i, it := range found.Records {
		if err := s.pipeline.Submit(ctx, pipelineclient.Raw{
			Job: p.Job, Item: it.Extractor, URL: p.URL, FP: p.FP, Index: i, FetchedAt: p.FetchedAt, Values: it.Values,
		}); errors.Is(err, bus.ErrTooLarge) {
			s.dropped.WithLabelValues().Inc()
			s.Log.Warn("a record is too large to store", "job", p.Job, "url", p.URL, "extractor", it.Extractor)
		} else if err != nil {
			return err
		}
	}
	if tune.Wants(&job.Spec) && p.Redrive == 0 {
		s.note(ctx, p)
	}
	// Last, so that a job is not drained before its items are queued.
	o := schedulerclient.For(p.Fetch, schedulerclient.Done, "")
	o.CrawlDelay, o.Pace, o.Cached = p.CrawlDelay, p.Pace, p.Cached
	o.Links, o.Items = found.Links, whole(&job.Spec, found.Records)
	err = s.scheduler.Report(ctx, p.Fetch, o)
	for errors.Is(err, bus.ErrTooLarge) && len(o.Links) > 0 {
		o.Links = o.Links[:len(o.Links)/2]
		s.Log.Warn("a page has more links than fit in a message", "job", p.Job, "url", p.URL, "kept", len(o.Links))
		err = s.scheduler.Report(ctx, p.Fetch, o)
	}
	return err
}

// whole counts the records that have all that their extractor requires.
func whole(s *model.Spec, records []extract.Record) (n int) {
	for _, r := range records {
		i := slices.IndexFunc(s.Extractors, func(e model.Extractor) bool { return e.Name == r.Extractor })
		if i < 0 || !slices.ContainsFunc(s.Extractors[i].Props, func(p model.Prop) bool { return p.Required && r.Values[p.Name] == nil }) {
			n++
		}
	}
	return n
}

// note says that a page was read, for the report. The crawl does not depend on it, so it
// goes on when this fails.
func (s *spider) note(ctx context.Context, p Page) {
	if err := s.events.Record(ctx, p.Job, p.FP, jobclient.Event{Kind: jobclient.Read, FP: p.FP, URL: p.URL}); err != nil {
		s.Log.Warn("report a page", "job", p.Job, "error", err)
	}
}
