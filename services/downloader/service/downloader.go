// Package service is the downloader service: it fetches pages and hands
// them to the spider that reads their content type.
package service

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"net/url"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/metrics"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/spider"
	"github.com/rangertaha/scratchy/pkg/weburl"
	analyzerclient "github.com/rangertaha/scratchy/services/analyzer/client"
	downloaderclient "github.com/rangertaha/scratchy/services/downloader/client"
	htmlclient "github.com/rangertaha/scratchy/services/htmlspider/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
	schedulerclient "github.com/rangertaha/scratchy/services/scheduler/client"
	xmlclient "github.com/rangertaha/scratchy/services/xmlspider/client"
)

type downloader struct {
	*micro.Env
	d         Downloader
	robots    *robots
	cache     cache
	jobs      *jobclient.View
	html      *htmlclient.Client
	xml       *xmlclient.Client
	scheduler *schedulerclient.Client
	events    *analyzerclient.Client

	responses, bytes, lookups, refused, failures *prometheus.CounterVec
	took                                         *prometheus.HistogramVec
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	d, err := Open(env.Config.Downloader)
	if err != nil {
		return err
	}
	jobs, err := jobclient.New(env.Bus).Watch(ctx)
	if err != nil {
		return err
	}
	s := &downloader{
		Env: env, d: d, robots: newRobots(env.Bus, d, env.Config.Downloader.UserAgent),
		cache: cache{env.Bus, env.Files}, jobs: jobs,
		html: htmlclient.New(env.Bus), xml: xmlclient.New(env.Bus), scheduler: schedulerclient.New(env.Bus), events: analyzerclient.New(env.Bus),
		responses: env.Metrics.Counter("responses_total", "Responses by class of HTTP status.", "class"),
		bytes:     env.Metrics.Counter("response_bytes_total", "Bytes downloaded."),
		lookups:   env.Metrics.Counter("cache_total", "Pages looked for in the cache.", "result"),
		refused:   env.Metrics.Counter("robots_refused_total", "Pages robots.txt forbids."),
		failures:  env.Metrics.Counter("failures_total", "Downloads that got no response."),
		took:      env.Metrics.Seconds("fetch_seconds", "Time taken to download a page."),
	}
	if err := bus.ServeSlow(ctx, env.Bus, env.Meter, downloaderclient.Service, downloaderclient.MethodTry, s.try); err != nil {
		return err
	}
	return bus.Work(ctx, env.Bus, bus.Worker[downloaderclient.Fetch]{
		Kind: downloaderclient.KindFetch, Workers: env.Config.Workers.Downloader,
		// A page may need robots.txt first.
		Timeout: 2*env.Config.Downloader.FetchTimeout() + 30*time.Second,
		Meter:   env.Meter, Handle: s.fetch, Dead: s.dead,
	}, ready)
}

// try fetches one page and applies a spec to it, without starting a job.
func (s *downloader) try(ctx context.Context, t downloaderclient.Try) (downloaderclient.Tried, error) {
	out := downloaderclient.Tried{URL: t.URL}
	spec, err := model.ParseSpec(t.File, []byte(t.Source))
	if err != nil {
		return out, err
	}
	rules, err := extract.Compile(&spec)
	if err != nil {
		return out, err
	}
	if out.URL == "" {
		if len(spec.StartURLs) == 0 {
			return out, model.Invalid("give a url: the spec has no start_urls")
		}
		out.URL = spec.StartURLs[0]
	}
	if !weburl.NewDomains(spec.Domains).HasURL(out.URL) {
		return out, model.Invalid("%q is outside the spec's domains", out.URL)
	}
	if *spec.Settings.ObeyRobots {
		allowed, _, err := s.robots.allowed(ctx, out.URL)
		if err != nil {
			return out, model.Errorf(model.KindUnavailable, "%s", reason(err))
		}
		if !allowed {
			return out, model.Errorf(model.KindConflict, "robots.txt forbids %s", out.URL)
		}
	}
	res, err := s.d.Download(ctx, out.URL)
	if err != nil {
		return out, model.Errorf(model.KindUnavailable, "fetch %s: %s", out.URL, reason(err))
	}
	return Apply(rules, out.URL, res)
}

// Apply shows what a job's rules make of a response.
func Apply(rules *extract.Rules, pageURL string, res Result) (downloaderclient.Tried, error) {
	out := downloaderclient.Tried{URL: pageURL, Status: res.Status, ContentType: res.ContentType, Location: res.Location}
	if res.Status/100 != 2 {
		return out, nil
	}
	var found extract.Found
	var err error
	switch extract.Readable(res.ContentType) {
	case "html":
		found, err = rules.HTML(pageURL, res.ContentType, res.Body)
	case "xml":
		found, err = rules.XML(pageURL, res.ContentType, res.Body)
	}
	out.RuleApplies, out.Records, out.Links = found.Matched, found.Records, found.Links
	return out, err
}

func (s *downloader) dead(ctx context.Context, f downloaderclient.Fetch, err error) error {
	if f.Redrive != 0 {
		return nil // the run is over
	}
	return s.scheduler.Report(ctx, f, schedulerclient.For(f, schedulerclient.Failed, "downloader: "+firstLine(err)))
}

func firstLine(err error) string {
	line, _, _ := bytes.Cut([]byte(err.Error()), []byte("\n"))
	return string(line)
}

func (s *downloader) fetch(ctx context.Context, f downloaderclient.Fetch) error {
	job, ok, err := s.jobs.Get(ctx, f.Job)
	if err != nil {
		return err
	}
	if !ok || !f.For(job) {
		return nil
	}
	report := func(o schedulerclient.Outcome) error { return s.scheduler.Report(ctx, f, o) }
	// failed sorts an error into one to retry and one to give up on.
	failed := func(err error) error {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		result := schedulerclient.Retry
		if errors.As(err, new(permanent)) {
			result = schedulerclient.Failed
		}
		return report(schedulerclient.For(f, result, reason(err)))
	}

	var delay time.Duration
	if *job.Spec.Settings.ObeyRobots {
		allowed, d, err := s.robots.allowed(ctx, f.URL)
		if err != nil {
			return failed(err)
		}
		if delay = d; !allowed {
			s.refused.WithLabelValues().Inc()
			return report(schedulerclient.For(f, schedulerclient.Skipped, "robots.txt"))
		}
	}
	ttl := job.Spec.Settings.CacheTime()
	event := analyzerclient.Event{Kind: analyzerclient.Fetched, Host: weburl.Host(f.URL), Depth: f.Depth}
	var p page
	if ttl > 0 {
		p, event.Cached = s.cache.get(ctx, f.FP, ttl)
		result := "miss"
		if event.Cached {
			result = "hit"
		}
		s.lookups.WithLabelValues(result).Inc()
	}
	if event.Cached {
		event.Status, event.Bytes = 200, p.Size
		if err := s.events.Record(ctx, f.Job, f.ID(), event); err != nil {
			return err
		}
	} else {
		start := time.Now()
		res, err := s.d.Download(ctx, f.URL)
		s.took.WithLabelValues().Observe(time.Since(start).Seconds())
		if err != nil {
			s.failures.WithLabelValues().Inc()
			return failed(err)
		}
		event.Status, event.Bytes, event.Millis = res.Status, len(res.Body), time.Since(start).Milliseconds()
		s.responses.WithLabelValues(metrics.Class(res.Status)).Inc()
		s.bytes.WithLabelValues().Add(float64(len(res.Body)))
		if err := s.events.Record(ctx, f.Job, f.ID(), event); err != nil {
			return err
		}
		switch {
		case res.Status/100 == 2:
		case res.Status/100 == 3 && res.Location != "":
			o := schedulerclient.For(f, schedulerclient.Done, "")
			if base, err := url.Parse(f.URL); err == nil {
				if to, ok := weburl.Resolve(base, res.Location); ok {
					o.Links, o.Redirect = []string{to}, true
				}
			}
			o.CrawlDelay = delay
			return report(o)
		case res.Status == 408 || res.Status == 429 || res.Status >= 500:
			o := schedulerclient.For(f, schedulerclient.Retry, fmt.Sprintf("http %d", res.Status))
			o.RetryAfter, o.CrawlDelay = res.RetryAfter, delay
			return report(o)
		default:
			return report(schedulerclient.For(f, schedulerclient.Failed, fmt.Sprintf("http %d", res.Status)))
		}
		p = page{URL: f.URL, ContentType: res.ContentType, FetchedAt: time.Now().UTC(), Size: len(res.Body)}
		if p.Body, err = compress(res.Body); err != nil {
			return err
		}
		if ttl > 0 {
			if err := s.cache.put(ctx, f.FP, p, ttl); err != nil {
				s.Log.Warn("cache a page", "url", f.URL, "error", err)
			}
		}
	}
	parse := map[string]func(context.Context, spider.Page) error{
		htmlclient.Kind: s.html.Parse, xmlclient.Kind: s.xml.Parse,
	}[extract.Readable(p.ContentType)]
	if parse == nil { // nothing reads it, so the page is finished
		o := schedulerclient.For(f, schedulerclient.Done, "")
		o.CrawlDelay = delay
		return report(o)
	}
	err = parse(ctx, spider.Page{
		Fetch: f, ContentType: p.ContentType, FetchedAt: p.FetchedAt, CrawlDelay: delay, Cached: event.Cached, Body: p.Body,
	})
	if errors.Is(err, bus.ErrTooLarge) {
		return failed(permanent{err})
	}
	return err
}

// reason is an error without the URL, so that errors can be counted.
func reason(err error) string {
	var u *url.Error
	if errors.As(err, &u) {
		if u.Timeout() {
			return "timeout"
		}
		err = u.Err
	}
	return firstLine(err)
}

func compress(b []byte) ([]byte, error) {
	var out bytes.Buffer
	w, _ := gzip.NewWriterLevel(&out, gzip.BestSpeed)
	if _, err := w.Write(b); err != nil {
		return nil, err
	}
	if err := w.Close(); err != nil {
		return nil, err
	}
	return out.Bytes(), nil
}
