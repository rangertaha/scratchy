package service

import (
	"encoding/json"
	"math"
	"net/http"
	"slices"
	"strconv"

	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/store"
	apiclient "github.com/rangertaha/scratchy/services/api/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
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
	return a.Store.SaveJob(r.Context(), s, int64(based))
}

// savedJob returns a job with what it takes to improve it: its file, and how
// its latest runs went.
func (a *api) savedJob(r *http.Request) (any, error) {
	j, err := a.Store.SavedJob(r.Context(), r.PathValue("name"))
	if err != nil {
		return nil, err
	}
	j.Source = string(model.EncodeSpec(j.Spec))
	j.Runs, err = a.Store.Runs(r.Context(), j.ID, 5)
	if err != nil {
		return nil, err
	}
	j.Revisions, err = a.Store.Revisions(r.Context(), j.ID, 10)
	for i := range j.Runs {
		j.Runs[i].Spec = model.Spec{Name: j.Name} // the whole of it is above
	}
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
	return out, a.Store.SaveJobs(r.Context(), specs)
}

func (a *api) saved(r *http.Request) (any, error) {
	limit, err := number(r, "limit", 50, 1000)
	if err != nil {
		return nil, err
	}
	v := r.URL.Query()
	q := store.SavedQuery{
		Text: v.Get("q"), Country: v.Get("country"), Topic: v.Get("topic"), Status: v.Get("status"), After: v.Get("after"), Limit: int(limit),
	}
	if e := v.Get("enabled"); e != "" {
		on, err := strconv.ParseBool(e)
		if err != nil {
			return nil, model.Invalid("enabled: %q should be true or false", e)
		}
		q.Enabled = &on
	}
	return a.Store.SavedJobs(r.Context(), q)
}

// runMany queues every enabled job that matches.
func (a *api) runMany(r *http.Request) (any, error) {
	v := r.URL.Query()
	n, err := a.Store.QueueSaved(r.Context(), store.SavedQuery{Text: v.Get("q"), Country: v.Get("country"), Topic: v.Get("topic")})
	return map[string]int64{"queued": n}, err
}

func (a *api) run(r *http.Request) (any, error) {
	s, err := a.Store.SavedJob(r.Context(), r.PathValue("name"))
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
	return j, a.Store.PutJob(r.Context(), j)
}

func (a *api) enable(on bool) handler {
	return func(r *http.Request) (any, error) { return a.Store.EnableJob(r.Context(), r.PathValue("name"), on) }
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
			if fresh, err = a.Store.Missing(r.Context(), some); err != nil {
				return nil, err
			}
		}
		specs := make([]model.Spec, len(fresh))
		for i, d := range fresh {
			specs[i] = of(d)
		}
		if err := a.Store.SaveJobs(r.Context(), specs); err != nil {
			return nil, err
		}
		out.Saved += len(specs)
		n, err := a.Store.QueueSaved(r.Context(), store.SavedQuery{Names: some})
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
	return a.Store.Revert(r.Context(), r.PathValue("name"), int64(to))
}

// shared looks up what a spec uses of the library.
func (a *api) shared(r *http.Request) func(*model.Spec) (model.Library, error) {
	return func(s *model.Spec) (model.Library, error) { return a.Store.Library(r.Context(), s) }
}

// share adds pattern sets and extractors to the library.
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
	return map[string]int{"saved": len(l.Patterns) + len(l.Extractors)}, a.Store.SaveLibrary(r.Context(), l)
}
