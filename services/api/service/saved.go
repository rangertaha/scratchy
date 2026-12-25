package service

import (
	"encoding/json"
	"net/http"
	"strconv"

	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/store"
	apiclient "github.com/rangertaha/scratchy/services/api/client"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
)

// checked reads a spec to be saved. It is returned as it was written, once it
// is known to be sound.
func checked(file, src string) (model.Spec, error) {
	if file == "" {
		file = "job.hcl"
	}
	s, err := model.DecodeSpec(file, []byte(src))
	if err != nil {
		return s, err
	}
	full, err := model.ParseSpec(file, []byte(src))
	if err != nil {
		return s, err
	}
	if err := full.CheckSize(); err != nil {
		return s, err
	}
	_, err = extract.Compile(&full)
	return s, err
}

// save keeps a job under its name without running it.
func (a *api) save(r *http.Request) (any, error) {
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	s, err := checked(r.URL.Query().Get("file"), src)
	if err != nil {
		return nil, err
	}
	return a.Store.SaveJob(r.Context(), s)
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
		s, err := checked(f.Name, f.Source)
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
