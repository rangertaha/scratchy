package service

import (
	"context"
	"encoding/json"
	"net/http"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	"github.com/rangertaha/scratchy/internal/tune"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// review changes a job so that it finds the right values of a page.
func (a *api) review(r *http.Request) (any, error) {
	var in model.Review
	d := json.NewDecoder(http.MaxBytesReader(nil, r.Body, 4<<20))
	d.DisallowUnknownFields()
	if err := d.Decode(&in); err != nil {
		return nil, model.Invalid("read the review: %v", err)
	}
	var err error
	if in.By, err = author(r); err != nil {
		return nil, err
	}
	return a.correct(r.Context(), in)
}

func renderOf(s model.Spec) string {
	if s.Settings == nil {
		return ""
	}
	return s.Settings.Render
}

// alike is how many other pages of a job a review is tried on.
const alike = 30

// correct changes a job so that it finds the values that a page should have given. All it
// needs is in the review, in the cache and in the job's latest items; those do not change.
func (a *api) correct(ctx context.Context, in model.Review) (out model.Fixed, err error) {
	if in.Job == "" || in.URL == "" || len(in.Values) == 0 {
		return out, model.Invalid("give a job, the URL of a page and the right value of at least one prop")
	}
	j, err := a.db.SavedJob(ctx, in.Job)
	if err != nil {
		return out, err
	}
	out.Job, out.Revision = j.Name, j.Revision
	if in.Item == "" {
		if len(j.Spec.Extractors) != 1 {
			return out, model.Invalid("job %q has %d extractors of its own: say which one", j.Name, len(j.Spec.Extractors))
		}
		in.Item = j.Spec.Extractors[0].Name
	}
	render := renderOf(j.Spec)
	pages := downloaderclient.FromCache(ctx, a.Cache, render, []string{in.URL}, 1)
	if len(pages) == 0 {
		return out, model.Errorf(model.KindConflict, "%s is not in the cache, so no selector can be looked for; run job %q again first", in.URL, j.Name)
	}
	past, err := a.items.Latest(ctx, items.Filter{Job: j.Name, Extractor: in.Item}, 0, pastItems)
	if err != nil {
		return out, err
	}
	var urls []string
	for _, x := range past {
		if weburl.Fingerprint(x.URL) != weburl.Fingerprint(in.URL) {
			urls = append(urls, x.URL)
		}
	}
	shared := func(s *model.Spec) (model.Library, error) { return a.db.Library(ctx, s) }
	res, err := tune.Correct(j.Spec, shared, in.Item, pages[0], in.Values, downloaderclient.FromCache(ctx, a.Cache, render, urls, alike))
	if err != nil || len(res.Changes) == 0 {
		return out, err
	}
	if _, err := extract.Check(j.Name, model.EncodeSpec(res.Spec), shared); err != nil {
		return out, err
	}
	saved, err := a.db.SaveJob(ctx, res.Spec, j.Revision, in.By)
	if err != nil {
		return out, err
	}
	out.Revision, out.Changes = saved.Revision, res.Changes
	return out, nil
}
