// Package service is the downloader service: it fetches pages and hands
// them to the spider that reads their content type.
package service

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"slices"
	"sync/atomic"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	htmlclient "github.com/rangertaha/scratchy/internal/services/htmlspider/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	schedulerclient "github.com/rangertaha/scratchy/internal/services/scheduler/client"
	webdriverclient "github.com/rangertaha/scratchy/internal/services/webdriver/client"
	xmlclient "github.com/rangertaha/scratchy/internal/services/xmlspider/client"
	"github.com/rangertaha/scratchy/internal/spider"
	"github.com/rangertaha/scratchy/internal/weburl"
)

type downloader struct {
	*micro.Env
	d         Downloader
	next      Handler
	reader    spider.Reader
	robots    *robots
	cache     cache
	jobs      *jobclient.View
	html      *htmlclient.Client
	xml       *xmlclient.Client
	scheduler *schedulerclient.Client
	events    *jobclient.Client
	browsers  *webdriverclient.Client
	// noBrowser is until when none is asked for, in Unix nanoseconds.
	noBrowser atomic.Int64

	responses, bytes, lookups, refused, failures, rendered *prometheus.CounterVec
	took, waited                                           *prometheus.HistogramVec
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
		cache: cache{env.Cache}, jobs: jobs,
		html: htmlclient.New(env.Bus), xml: xmlclient.New(env.Bus), scheduler: schedulerclient.New(env.Bus), events: jobclient.New(env.Bus), browsers: webdriverclient.New(env.Bus),
		responses: env.Metrics.Counter("responses_total", "Responses by class of HTTP status.", "class"),
		bytes:     env.Metrics.Counter("response_bytes_total", "Bytes downloaded."),
		lookups:   env.Metrics.Counter("cache_total", "Pages looked for in the cache.", "result"),
		refused:   env.Metrics.Counter("robots_refused_total", "Pages robots.txt forbids."),
		failures:  env.Metrics.Counter("failures_total", "Downloads that got no response."),
		rendered:  env.Metrics.Counter("rendered_total", "Pages for a browser: rendered, failed, or kept as they were sent.", "result"),
		took:      env.Metrics.Seconds("fetch_seconds", "Time taken to download a page."),
		waited:    env.Metrics.Seconds("throttle_seconds", "Time a download was held back by the throttle."),
	}
	get := Handler(s.get)
	if !slices.ContainsFunc(env.Config.Middleware, func(m *config.Middleware) bool { return m.Stage == "downloader" && m.Name == "throttle" }) {
		get = heed(get)
	}
	if s.next, err = Middleware.Wrap(env.Config.Middleware, get); err != nil {
		return err
	}
	if s.reader, err = spider.NewReader(env.Config); err != nil {
		return err
	}
	if err := bus.ServeSlow(ctx, env.Bus, env.Meter, downloaderclient.Service, downloaderclient.MethodTry, s.try); err != nil {
		return err
	}
	if err := bus.ServeSlow(ctx, env.Bus, env.Meter, downloaderclient.Service, downloaderclient.MethodProbe, s.probe); err != nil {
		return err
	}
	swept := make(chan struct{})
	go func() {
		defer close(swept)
		s.sweep(ctx)
	}()
	defer func() { <-swept }()
	return bus.Work(ctx, env.Bus, bus.Worker[downloaderclient.Fetch]{
		Kind: downloaderclient.KindFetch, Workers: env.Config.Workers.Downloader,
		// A page may need robots.txt first, and a browser after.
		Timeout: 2*env.Config.Downloader.FetchTimeout() + 80*time.Second,
		Meter:   env.Meter, Handle: s.fetch, Dead: s.dead,
	}, ready)
}

// try fetches one page and applies a spec to it, without starting a job.
func (s *downloader) try(ctx context.Context, t downloaderclient.Try) (downloaderclient.Tried, error) {
	out := downloaderclient.Tried{URL: t.URL}
	// The API has filled in what it uses of the types and the library.
	spec, err := model.DecodeSpec(t.File, []byte(t.Source))
	if err != nil {
		return out, err
	}
	if err := spec.Normalize(); err != nil {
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
	return preview(ctx, s, s.next, s.reader, spec, rules, out.URL)
}

// Preview applies a spec to one page without a server. It does not read
// robots.txt.
func Preview(ctx context.Context, cfg *config.Config, spec model.Spec, rules *extract.Rules, pageURL string) (downloaderclient.Tried, error) {
	d, err := Open(cfg.Downloader)
	if err != nil {
		return downloaderclient.Tried{}, err
	}
	next, err := Middleware.Wrap(cfg.Middleware, func(ctx context.Context, r *Request) (Response, error) { return r.ask(ctx, d) })
	if err != nil {
		return downloaderclient.Tried{}, err
	}
	reader, err := spider.NewReader(cfg)
	if err != nil {
		return downloaderclient.Tried{}, err
	}
	return preview(ctx, nil, next, reader, spec, rules, pageURL)
}

func preview(ctx context.Context, s *downloader, next Handler, reader spider.Reader, spec model.Spec, rules *extract.Rules, pageURL string) (downloaderclient.Tried, error) {
	out := downloaderclient.Tried{URL: pageURL}
	job := model.Job{Spec: spec}
	res, err := next(ctx, &Request{Job: job, URL: pageURL, Header: http.Header{}, svc: s})
	if why, ok := middleware.Reason(err); ok {
		if why == robotsTxt {
			why = "robots.txt forbids " + pageURL
		}
		return out, model.Errorf(model.KindConflict, "%s", why)
	}
	if err != nil {
		return out, model.Errorf(model.KindUnavailable, "fetch %s: %s", pageURL, reason(err))
	}
	out.Status, out.ContentType, out.Location = res.Status, res.ContentType, res.Location
	parse := map[string]spider.Parse{"html": (*extract.Rules).HTML, "xml": (*extract.Rules).XML}[extract.Readable(res.ContentType)]
	if res.Status/100 != 2 || parse == nil {
		return out, nil
	}
	found, err := reader.Read(ctx, rules, parse, spider.Response{Job: job, URL: pageURL, ContentType: res.ContentType, Body: res.Body})
	if why, ok := middleware.Reason(err); ok {
		return out, model.Errorf(model.KindConflict, "%s", why)
	}
	out.RuleApplies, out.Links = found.Matched, found.Links
	for _, r := range found.Records {
		one := downloaderclient.Record{Extractor: r.Extractor, Values: r.Values}
		for _, e := range spec.Extractors {
			for _, p := range e.Props {
				if _, ok := r.Values[p.Name]; e.Name == r.Extractor && p.Required && !ok {
					one.Missing = append(one.Missing, p.Name)
				}
			}
		}
		out.Records = append(out.Records, one)
	}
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
	res, err := s.next(ctx, &Request{Job: job, URL: f.URL, Header: http.Header{}, Depth: f.Depth, Attempt: f.Attempt, fetch: f, svc: s})
	if err != nil {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if why, ok := middleware.Reason(err); ok {
			o := schedulerclient.For(f, schedulerclient.Skipped, why)
			o.Cached = why == byteLimit // the site was not asked
			return report(o)
		}
		if own := new(ownError); errors.As(err, own) {
			return own.error
		}
		if l := new(later); errors.As(err, l) {
			o := schedulerclient.For(f, schedulerclient.Deferred, l.Error())
			o.RetryAfter, o.Pace = l.wait, l.pace
			return report(o)
		}
		result := schedulerclient.Retry
		if errors.As(err, new(permanent)) {
			result = schedulerclient.Failed
		}
		return report(schedulerclient.For(f, result, reason(err)))
	}

	o := schedulerclient.For(f, schedulerclient.Done, "")
	o.CrawlDelay, o.Pace, o.Cached = res.crawlDelay, res.pace, res.Cached
	switch {
	case res.Status/100 == 2:
	case res.Status/100 == 3 && res.Location != "":
		if base, err := url.Parse(f.URL); err == nil {
			if to, ok := weburl.Resolve(base, res.Location); ok {
				o.Links, o.Redirect = []string{to}, true
			}
		}
		return report(o)
	case res.Status == 408 || res.Status == 429 || res.Status >= 500:
		o.Result, o.Error, o.RetryAfter = schedulerclient.Retry, fmt.Sprintf("http %d", res.Status), res.RetryAfter
		return report(o)
	default:
		o.Result, o.Error = schedulerclient.Failed, fmt.Sprintf("http %d", res.Status)
		return report(o)
	}
	parse := map[string]func(context.Context, spider.Page) error{
		htmlclient.Kind: s.html.Parse, xmlclient.Kind: s.xml.Parse,
	}[extract.Readable(res.ContentType)]
	if parse == nil { // nothing reads it, so the page is finished
		return report(o)
	}
	if res.fetched.IsZero() {
		res.fetched = time.Now().UTC()
	}
	body, err := res.compressed()
	if err != nil {
		return err
	}
	err = parse(ctx, spider.Page{
		Fetch: f, ContentType: res.ContentType, FetchedAt: res.fetched, CrawlDelay: res.crawlDelay, Pace: res.pace, Cached: res.Cached, Body: body,
	})
	if errors.Is(err, bus.ErrTooLarge) {
		o.Result, o.Error = schedulerclient.Failed, reason(err)
		return report(o)
	}
	return err
}

// robotsTxt is why a page was skipped that robots.txt forbids.
const robotsTxt = "robots.txt"

// ownError is a failure of ours and not of the site: the message is handled
// again, and the page does not lose a try.
type ownError struct{ error }

// get is the end of the middlewares. It asks robots.txt, then the cache, then
// the site.
func (s *downloader) get(ctx context.Context, r *Request) (Response, error) {
	var res Response
	settings := r.Job.Spec.Settings
	if *settings.ObeyRobots {
		allowed, delay, err := s.robots.allowed(ctx, r.URL, r.turn)
		if err != nil {
			return res, err
		}
		if !allowed {
			s.refused.WithLabelValues().Inc()
			return res, middleware.Ignore(robotsTxt)
		}
		r.crawlDelay = delay
	}
	return s.page(ctx, r)
}

// cached looks a page up in the cache, and counts it if it is there.
func (s *downloader) cached(ctx context.Context, r *Request, key string, ttl time.Duration) (res Response, ok bool, err error) {
	p, ok := s.cache.get(ctx, key, ttl)
	if most := r.Job.Spec.Settings.PageBytes(); p.Cut && (most == 0 || most > int64(p.Size)) {
		ok = false // this job wants more of the page
	}
	if !ok {
		return res, false, nil
	}
	body, err := unpack(p.Body)
	if err != nil {
		return res, false, nil // it is fetched again
	}
	f := r.fetch
	s.lookups.WithLabelValues("hit").Inc()
	event := jobclient.Event{Kind: jobclient.Fetched, Host: weburl.Host(r.URL), Depth: f.Depth, Cached: true, Status: 200, Bytes: p.Size}
	if err := s.events.Record(ctx, f.Job, f.ID(), event); err != nil {
		return res, false, ownError{err}
	}
	return Response{
		Status: 200, ContentType: p.ContentType, Header: http.Header{}, Cached: true, fetched: p.FetchedAt, crawlDelay: r.crawlDelay,
		Body: body, same: body, packed: p.Body,
	}, true, nil
}

// plain gets a page as the site sends it.
func (s *downloader) plain(ctx context.Context, r *Request) (Response, error) {
	f := r.fetch
	if f.Job == "" { // a try or a file is neither cached nor counted here
		return s.ask(ctx, r)
	}
	ttl, key := r.Job.Spec.Settings.CacheTime(), r.key()
	if ttl > 0 {
		if res, ok, err := s.cached(ctx, r, key, ttl); ok || err != nil {
			return res, err
		}
		s.lookups.WithLabelValues("miss").Inc()
	}
	res, err := s.ask(ctx, r)
	if _, ok := middleware.Reason(err); ok {
		return res, err
	}
	if errors.As(err, new(later)) || errors.As(err, new(ownError)) || ctx.Err() != nil {
		return res, err
	}
	s.took.WithLabelValues().Observe(res.Took.Seconds())
	if err != nil {
		s.failures.WithLabelValues().Inc()
		return res, err
	}
	res.crawlDelay, res.fetched = r.crawlDelay, time.Now().UTC()
	event := jobclient.Event{
		Kind: jobclient.Fetched, Host: weburl.Host(r.URL), Depth: f.Depth, Status: res.Status, Bytes: len(res.Body), Millis: res.Took.Milliseconds(),
	}
	s.responses.WithLabelValues(metrics.Class(res.Status)).Inc()
	s.bytes.WithLabelValues().Add(float64(len(res.Body)))
	if err := s.events.Record(ctx, f.Job, f.ID(), event); err != nil {
		return res, ownError{err}
	}
	if res.Status/100 == 2 && ttl > 0 {
		if res.packed, err = compress(res.Body); err != nil {
			return res, ownError{err}
		}
		res.same = res.Body
		p := downloaderclient.Cached{URL: r.URL, ContentType: res.ContentType, FetchedAt: res.fetched, Size: len(res.Body), Cut: res.Cut, Body: res.packed}
		if err := s.cache.put(ctx, key, p, ttl); err != nil {
			s.Log.Warn("cache a page", "url", r.URL, "error", err)
		}
	}
	return res, nil
}

// compressed packs the body, unless it is still the one that was packed for
// the cache.
func (r *Response) compressed() ([]byte, error) {
	if r.packed != nil && len(r.same) == len(r.Body) && (len(r.Body) == 0 || &r.same[0] == &r.Body[0]) {
		return r.packed, nil
	}
	return compress(r.Body)
}

func unpack(b []byte) ([]byte, error) {
	r, err := gzip.NewReader(bytes.NewReader(b))
	if err != nil {
		return nil, err
	}
	return io.ReadAll(r)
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
