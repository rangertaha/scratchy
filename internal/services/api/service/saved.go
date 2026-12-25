package service

import (
	"encoding/json"
	"maps"
	"math"
	"net/http"
	"slices"
	"strconv"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// save keeps a job under its name without running it.
func (a *api) save(r *http.Request) (any, error) {
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	s, err := extract.Check(r.URL.Query().Get("file"), []byte(src), a.shared(r))
	if err != nil {
		return nil, err
	}
	based, err := number(r, "revision", 0, math.MaxInt64)
	if err != nil {
		return nil, err
	}
	by, err := author(r)
	if err != nil {
		return nil, err
	}
	return a.db.SaveJob(r.Context(), s, int64(based), by)
}

// savedJob returns a job with what it takes to improve it: its file, and how
// its latest runs went.
func (a *api) savedJob(r *http.Request) (any, error) {
	j, err := a.db.SavedJob(r.Context(), r.PathValue("name"))
	if err != nil {
		return nil, err
	}
	j.Source = string(model.EncodeSpec(j.Spec))
	j.Runs, err = a.db.Runs(r.Context(), j.ID, 5)
	if err != nil {
		return nil, err
	}
	j.Revisions, err = a.db.Revisions(r.Context(), j.ID, 10)
	return j, err
}

// saveMany keeps the sound ones of many jobs and says what is wrong with the
// others.
func (a *api) saveMany(r *http.Request) (any, error) {
	text, err := body(r)
	if err != nil {
		return nil, err
	}
	var files []apiclient.File
	if err := json.Unmarshal([]byte(text), &files); err != nil {
		return nil, model.Invalid("send a list of files as JSON: %s", err)
	}
	out := apiclient.SavedMany{Errors: map[string]string{}}
	var specs []model.Spec
	for _, f := range files {
		s, err := extract.Check(f.Name, []byte(f.Source), a.shared(r))
		if err != nil {
			out.Errors[f.Name] = err.Error()
			continue
		}
		specs = append(specs, s)
	}
	out.Saved = len(specs)
	return out, a.db.SaveJobs(r.Context(), specs)
}

func (a *api) saved(r *http.Request) (any, error) {
	limit, err := number(r, "limit", 50, 1000)
	if err != nil {
		return nil, err
	}
	v := r.URL.Query()
	q := model.SavedQuery{
		Text: v.Get("q"), Country: v.Get("country"), Topic: v.Get("topic"), Status: v.Get("status"), After: v.Get("after"), Limit: int(limit),
	}
	if e := v.Get("enabled"); e != "" {
		on, err := strconv.ParseBool(e)
		if err != nil {
			return nil, model.Invalid("enabled: %q should be true or false", e)
		}
		q.Enabled = &on
	}
	return a.db.SavedJobs(r.Context(), q)
}

// runMany queues every enabled job that matches.
func (a *api) runMany(r *http.Request) (any, error) {
	v := r.URL.Query()
	n, err := a.db.QueueSaved(r.Context(), model.SavedQuery{Text: v.Get("q"), Country: v.Get("country"), Topic: v.Get("topic")})
	return map[string]int64{"queued": n}, err
}

func (a *api) run(r *http.Request) (any, error) {
	s, err := a.db.SavedJob(r.Context(), r.PathValue("name"))
	if err != nil {
		return nil, err
	}
	if s.Run != "" {
		return nil, model.Errorf(model.KindConflict, "job %q is %s already, as run %s", s.Name, s.Status, s.Run)
	}
	j, err := a.jobs.Create(r.Context(), jobclient.Create{Spec: &s.Spec})
	if err != nil {
		return nil, err
	}
	return j, a.db.PutJob(r.Context(), j)
}

func (a *api) enable(on bool) handler {
	return func(r *http.Request) (any, error) { return a.db.EnableJob(r.Context(), r.PathValue("name"), on) }
}

// crawlList makes a saved job for each domain in a list, named after it and like
// the pattern in the body if there is one, and queues them. A domain that has a
// job keeps it, with whatever its rules have become, unless replace is set.
func (a *api) crawlList(r *http.Request) (any, error) {
	name, replace := r.PathValue("list"), r.URL.Query().Get("replace") == "true"
	l, err := a.jobs.Lists(r.Context(), name)
	if err != nil {
		return nil, err
	}
	src, err := body(r)
	if err != nil {
		return nil, err
	}
	var pattern model.Spec
	if src != "" {
		if pattern, err = model.DecodeSpec(r.URL.Query().Get("file"), []byte(src)); err != nil {
			return nil, err
		}
	}
	if len(pattern.Domains)+len(pattern.StartURLs)+len(pattern.DomainLists) > 0 {
		return nil, model.Invalid("leave out domains, start_urls and domain_lists: each job gets a domain of the list")
	}
	of := func(domain string) model.Spec {
		s := pattern
		s.Name, s.Domains, s.StartURLs = domain, []string{domain}, []string{"https://" + domain + "/"}
		return s
	}
	domains := l[0].Domains
	// The jobs differ in their domain only, so one check does for all.
	if _, err := extract.Check("", model.EncodeSpec(of(domains[0])), a.shared(r)); err != nil {
		return nil, err
	}
	out := apiclient.Crawled{List: name, Jobs: len(domains)}
	for some := range slices.Chunk(domains, 500) {
		fresh := some
		if !replace {
			if fresh, err = a.db.Missing(r.Context(), some); err != nil {
				return nil, err
			}
		}
		specs := make([]model.Spec, len(fresh))
		for i, d := range fresh {
			specs[i] = of(d)
		}
		if err := a.db.SaveJobs(r.Context(), specs); err != nil {
			return nil, err
		}
		out.Saved += len(specs)
		n, err := a.db.QueueSaved(r.Context(), model.SavedQuery{Names: some})
		if err != nil {
			return nil, err
		}
		out.Queued += int(n)
	}
	return out, nil
}

// revert goes back to an earlier revision.
func (a *api) revert(r *http.Request) (any, error) {
	to, err := number(r, "revision", 0, math.MaxInt64)
	if err != nil {
		return nil, err
	}
	return a.db.Revert(r.Context(), r.PathValue("name"), int64(to))
}

// shared looks up what a spec uses of the library.
func (a *api) shared(r *http.Request) func(*model.Spec) (model.Library, error) {
	return func(s *model.Spec) (model.Library, error) { return a.db.Library(r.Context(), s) }
}

// share adds pattern sets, selectors and extractors to the library.
func (a *api) share(r *http.Request) (any, error) {
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	l, err := model.DecodeLibrary(r.URL.Query().Get("file"), []byte(src))
	if err != nil {
		return nil, err
	}
	if err := extract.CheckLibrary(l, a.shared(r)); err != nil {
		return nil, err
	}
	return map[string]int{"saved": len(l.Patterns) + len(l.Selectors) + len(l.Extractors)}, a.db.SaveLibrary(r.Context(), l)
}

// How much is looked at to judge a job's rules.
const (
	pastItems   = 500
	shownItems  = 25
	cachedPages = 60
)

// evidence is what a person or an agent needs to improve a job.
func (a *api) evidence(r *http.Request) (any, error) {
	ctx, name := r.Context(), r.PathValue("name")
	j, err := a.db.SavedJob(ctx, name)
	if err != nil {
		return nil, err
	}
	out := model.Evidence{Revision: j.Revision, Shapes: []model.Shape{}, Items: []model.Found{}, Common: []model.Hint{}, Corrections: []model.CorrectedValue{}}
	runs, err := a.db.Runs(ctx, j.ID, 5)
	if err != nil {
		return nil, err
	}
	for _, v := range runs {
		if v.Report != nil && len(v.Report.Shapes) > 0 {
			out.Shapes = v.Report.Shapes
			break
		}
	}
	items, err := a.db.ItemsOfSaved(ctx, name, shownItems)
	if err != nil {
		return nil, err
	}
	for _, i := range items {
		values, _ := learn.Short(i.Values).(map[string]any)
		out.Items = append(out.Items, model.Found{URL: i.URL, Extractor: i.Extractor, Values: values})
	}
	fixes, err := a.db.Corrections(ctx, j.ID, 50)
	if err != nil {
		return nil, err
	}
	for _, c := range fixes {
		out.Corrections = append(out.Corrections, model.CorrectedValue{URL: c.URL, Extractor: c.Extractor, Prop: c.Prop, Was: learn.Short(c.Was), Now: learn.Short(c.Now)})
	}
	sites := map[string]bool{}
	for _, s := range out.Shapes {
		sites[weburl.Site(weburl.Host(s.Example))] = true
	}
	out.Selectors = []model.Belief{}
	if len(sites) > 0 {
		if out.Selectors, err = a.db.Beliefs(ctx, slices.Sorted(maps.Keys(sites)), 100); err != nil {
			return nil, err
		}
	}
	common, err := a.db.Lessons(ctx, 3, 30)
	for _, c := range common {
		out.Common = append(out.Common, model.Hint(c))
	}
	return out, err
}

// compare tries a changed spec on the pages of the job that are in the cache.
func (a *api) compare(r *http.Request) (any, error) {
	ctx, name := r.Context(), r.PathValue("name")
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	now, err := extract.Check(r.URL.Query().Get("file"), []byte(src), a.shared(r))
	if err != nil {
		return nil, err
	}
	j, err := a.db.SavedJob(ctx, name)
	if err != nil {
		return nil, err
	}
	items, err := a.db.ItemsOfSaved(ctx, name, pastItems)
	if err != nil {
		return nil, err
	}
	urls := make([]string, len(items))
	for i, x := range items {
		urls[i] = x.URL
	}
	return learn.Compare(j.Spec, now, a.shared(r), items, downloaderclient.AddCached(ctx, a.Cache, nil, urls, cachedPages))
}

// author is who makes a change: "agent", or empty for a person.
func author(r *http.Request) (string, error) {
	by := r.URL.Query().Get("by")
	if by != "" && by != model.ByAgent {
		return "", model.Invalid("by should be agent or left out")
	}
	return by, nil
}

// check says how the latest run of a job went and what is wrong with it.
func (a *api) check(r *http.Request) (any, error) {
	ctx, name := r.Context(), r.PathValue("name")
	j, err := a.db.SavedJob(ctx, name)
	if err != nil {
		return nil, err
	}
	out := model.Check{Job: name, Revision: j.Revision, Findings: []model.Finding{}}
	runs, err := a.db.Runs(ctx, j.ID, 1)
	if err != nil {
		return nil, err
	}
	if len(runs) == 0 {
		out.Findings = append(out.Findings, model.Finding{Severity: model.Warning, Problem: "the job has not run yet", Fix: "Run it."})
		return out, nil
	}
	v := runs[0]
	items, err := a.db.Items(ctx, v.ID, "", 0, 200)
	if err != nil {
		return nil, err
	}
	saved, err := a.db.Types(ctx)
	if err != nil {
		return nil, err
	}
	types := make([]model.ItemType, len(saved))
	for i, t := range saved {
		types[i] = t.ItemType
	}
	out.Run, out.State = v.ID, v.State
	out.Final = v.State.Terminal() && len(v.Cleanup) == 0
	if v.Stats != nil {
		out.Pages = v.Stats.Done
	}
	if v.Report != nil {
		out.Learned = v.Report.Learned
		for _, i := range v.Report.Items {
			out.Items += i.Accepted
		}
	}
	sites := map[string]bool{}
	for _, i := range items {
		sites[weburl.Site(weburl.Host(i.URL))] = true
	}
	var known []model.Belief
	if len(sites) > 0 {
		if known, err = a.db.Beliefs(ctx, slices.Sorted(maps.Keys(sites)), 5000); err != nil {
			return nil, err
		}
	}
	fit, err := a.db.Model(ctx, learn.FitModel)
	if err != nil {
		return nil, err
	}
	found, err := learn.Diagnose(j.Spec, a.shared(r), v, items, types, known, fit)
	if err != nil {
		return nil, err
	}
	out.Findings = append(out.Findings, found...)
	out.OK = out.Items > 0 && !slices.ContainsFunc(found, func(f model.Finding) bool { return f.Severity == model.Broken })
	for i := 0; i < len(items) && len(out.Sample) < 3; i += max(1, len(items)/3) {
		items[i].Data, _ = learn.Short(items[i].Data).(map[string]any)
		out.Sample = append(out.Sample, items[i])
	}
	return out, nil
}
