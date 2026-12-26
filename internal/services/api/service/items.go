package service

import (
	"cmp"
	"math"
	"net/http"
	"slices"
	"strconv"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// types lists the item types with how many items there are of each.
func (a *api) types(r *http.Request) (any, error) {
	l, err := a.db.Types(r.Context())
	if err != nil {
		return nil, err
	}
	for i := range l {
		n, err := a.items.Count(r.Context(), items.Filter{Type: l[i].Name})
		if err != nil {
			return nil, err
		}
		l[i].Items = int64(n)
	}
	return l, nil
}

// item returns an item, by its number or its id, with the types of its props and what was
// corrected in the extractor that found it.
func (a *api) item(r *http.Request) (any, error) {
	ctx, id := r.Context(), r.PathValue("id")
	var out model.Reviewed
	if n, err := strconv.ParseUint(id, 10, 63); err == nil {
		if out.Record, err = a.items.Get(ctx, n); err != nil {
			return nil, err
		}
	} else {
		l, err := a.items.Latest(ctx, items.Filter{ID: id}, 0, 1)
		if err != nil {
			return nil, err
		}
		if len(l) == 0 {
			return nil, model.Errorf(model.KindNotFound, "no item %q", id)
		}
		out.Record = l[0]
	}
	j, err := a.db.SavedJob(ctx, out.JobName)
	if model.AsError(err).Kind == model.KindNotFound {
		return out, nil
	}
	if err != nil {
		return nil, err
	}
	out.Types = map[string]string{}
	for _, e := range j.Spec.Extractors {
		if e.Name == out.Item {
			for _, p := range e.Props {
				out.Types[p.Name] = cmp.Or(p.Type, "string")
			}
		}
	}
	if out.Type != "" {
		t, err := a.db.Type(ctx, out.Type)
		if err != nil && model.AsError(err).Kind != model.KindNotFound {
			return nil, err
		}
		for _, p := range t.Props {
			if out.Types[p.Name] == "" {
				out.Types[p.Name] = cmp.Or(p.Type, "string")
			}
		}
	}
	l, err := a.db.Corrections(ctx, j.ID, 200)
	if err != nil {
		return nil, err
	}
	for _, c := range l {
		if c.Extractor == out.Item && len(out.Corrections) < 20 {
			out.Corrections = append(out.Corrections, c)
		}
	}
	return out, nil
}

const (
	page   = 500 // items looked at in one go
	rounds = 20
)

// toReview lists items to look at, the latest first or, for odd, those least like the rest
// of their site. What several runs found alike is there once.
func (a *api) toReview(r *http.Request) (any, error) {
	ctx, q := r.Context(), r.URL.Query()
	n, err := number(r, "limit", 20, 200)
	if err != nil {
		return nil, err
	}
	from, err := number(r, "before", 0, math.MaxInt64)
	if err != nil {
		return nil, err
	}
	before := uint64(from)
	limit, problems := max(int(n), 1), q.Get("problems") == "true"
	f := items.Filter{Job: q.Get("job"), Extractor: q.Get("item"), Type: q.Get("type")}
	if d := q.Get("domain"); d != "" {
		f.Site = weburl.Site(d)
	}
	seen := map[string]bool{}
	wanted := func(x model.Record) bool {
		if seen[x.ID] || problems && x.Problems == "" {
			return false
		}
		seen[x.ID] = true
		return true
	}
	if q.Get("odd") == "true" {
		if a.Embed == nil {
			return nil, model.Invalid("finding odd items needs vectors, which are off")
		}
		l, err := a.items.Latest(ctx, f, before, page)
		if err != nil {
			return nil, err
		}
		odd, err := a.odd(r, l)
		odd = slices.DeleteFunc(odd, func(x model.Hit) bool { return !wanted(x.Record) })
		return odd[:min(len(odd), limit)], err
	}
	out := []model.Hit{}
	for range rounds {
		size := limit
		if problems {
			size = page // most have none
		}
		l, err := a.items.Latest(ctx, f, before, size)
		if err != nil {
			return nil, err
		}
		for _, x := range l {
			if len(out) < limit && wanted(x) {
				out = append(out, model.Hit{Record: x})
			}
		}
		if len(out) == limit || len(l) == 0 {
			break
		}
		before = l[len(l)-1].Seq
	}
	return out, nil
}

// odd sorts items by how little they are like the others of their site. Their vectors are
// made for this and not kept.
func (a *api) odd(r *http.Request, l []model.Record) ([]model.Hit, error) {
	sites := map[string][][]float32{}
	vectors := make([][]float32, 0, len(l))
	site := func(x model.Record) string { return weburl.Site(weburl.Host(x.URL)) }
	for part := range slices.Chunk(l, 64) {
		texts := make([]string, len(part))
		for i, x := range part {
			texts[i] = embed.ItemText(x.Data)
		}
		v, err := a.Embed.Embed(r.Context(), texts, false)
		if err != nil {
			return nil, err
		}
		for i, x := range part {
			if v[i] != nil {
				sites[site(x)] = append(sites[site(x)], v[i])
			}
		}
		vectors = append(vectors, v...)
	}
	middle := map[string][]float32{}
	for s, v := range sites {
		middle[s] = embed.Blend(nil, v)
	}
	out := []model.Hit{}
	for i, x := range l {
		if vectors[i] != nil {
			out = append(out, model.Hit{Score: embed.Dot(middle[site(x)], embed.Unit(vectors[i])), Record: x})
		}
	}
	slices.SortStableFunc(out, func(a, b model.Hit) int { return cmp.Compare(a.Score, b.Score) })
	return out, nil
}
