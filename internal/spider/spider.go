// Package spider is what the HTML and XML spider services share: they apply a
// job's rules to a page, and send on the links and items found.
package spider

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"io"
	"strings"
	"sync"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	pipelineclient "github.com/rangertaha/scratchy/internal/services/pipeline/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	"github.com/rangertaha/scratchy/internal/weburl"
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
	taken  map[string]map[string]int // samples by job and shape
	events *analyzerclient.Client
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
		Env: env, parse: parse, reader: reader, jobs: jobs, rules: map[string]*extract.Rules{}, taken: map[string]map[string]int{}, events: analyzerclient.New(env.Bus),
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
	r.Rank(learn.Ranker(j.Ranks))
	if len(s.rules) >= 256 {
		clear(s.rules)
		clear(s.taken)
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
	if analyzerclient.Learns(s.Config, &job.Spec) && p.Redrive == 0 {
		s.note(ctx, p, found)
	}
	// Last, so that a job is not drained before its items are queued.
	o := schedulerclient.For(p.Fetch, schedulerclient.Done, "")
	o.CrawlDelay, o.Pace, o.Cached = p.CrawlDelay, p.Pace, p.Cached
	o.Links = found.Links
	err = s.scheduler.Report(ctx, p.Fetch, o)
	for errors.Is(err, bus.ErrTooLarge) && len(o.Links) > 0 {
		o.Links = o.Links[:len(o.Links)/2]
		s.Log.Warn("a page has more links than fit in a message", "job", p.Job, "url", p.URL, "kept", len(o.Links))
		err = s.scheduler.Report(ctx, p.Fetch, o)
	}
	return err
}

// How many pages of a run are kept for the analyzer: in all, of one shape with
// records, and of one without.
const (
	maxSamples  = 48
	withRecords = 24
	without     = 4
)

// note tells the analyzer what a page held, and keeps some whole. The crawl does
// not depend on it, so it goes on when this fails.
func (s *spider) note(ctx context.Context, p Page, found extract.Found) {
	e := analyzerclient.Event{Kind: analyzerclient.Read, FP: p.FP, URL: p.URL}
	for _, l := range found.Links[:min(len(found.Links), 500)] {
		e.Links = append(e.Links, learn.Key(weburl.Fingerprint(l)))
	}
	if err := s.events.Record(ctx, p.Job, p.FP, e); err != nil {
		s.Log.Warn("tell the analyzer about a page", "job", p.Job, "error", err)
		return
	}
	shape, most := learn.Shape(p.URL), without
	if len(found.Records) > 0 {
		shape, most = "+"+shape, withRecords
	}
	s.mu.Lock()
	taken := s.taken[p.Job]
	if taken == nil {
		taken = map[string]int{}
		s.taken[p.Job] = taken
	}
	take := taken[shape] < most && taken[""] < maxSamples && len(p.Body) < 512<<10
	if take {
		taken[shape]++
		taken[""]++
	}
	s.mu.Unlock()
	if take {
		// A full bucket is no matter: there is less to learn from.
		_ = s.Bus.PutJSON(ctx, bus.SamplesBucket, p.Job+"."+learn.Key(p.FP), learn.Sample{URL: p.URL, ContentType: p.ContentType, Body: p.Body})
	}
}
