package learn

import (
	"cmp"
	"maps"
	"reflect"
	"slices"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const (
	maxShapes  = 40
	maxChanged = 100
)

// Shapes sums up the pages of a run by the shape of their URL.
func Shapes(pages map[string]Page) []model.Shape {
	type kind struct{ site, shape string }
	urls := map[kind][]string{}
	items := map[kind]int{}
	for _, k := range slices.Sorted(maps.Keys(pages)) {
		if p := pages[k]; p.URL != "" {
			key := kind{weburl.Site(weburl.Host(p.URL)), Shape(p.URL)}
			urls[key] = append(urls[key], p.URL)
			items[key] += p.Items
		}
	}
	var out []model.Shape
	for _, key := range slices.SortedFunc(maps.Keys(urls), func(a, b kind) int { return cmp.Or(cmp.Compare(a.site, b.site), cmp.Compare(a.shape, b.shape)) }) {
		s := model.Shape{Example: urls[key][0], Pages: len(urls[key]), Items: items[key]}
		if key.shape != "" && len(urls[key]) > 1 {
			s.Pattern = pattern(urls[key])
		}
		out = append(out, s)
	}
	slices.SortStableFunc(out, func(a, b model.Shape) int { return cmp.Compare(b.Pages, a.Pages) })
	return out[:min(len(out), maxShapes)]
}

// Compare says what changes on known pages when a job gets another spec.
func Compare(was, now model.Spec, shared func(*model.Spec) (model.Library, error), items []Item, samples []Sample) (model.Comparison, error) {
	out := model.Comparison{Lost: []string{}, Changes: []model.ValueChange{}, Filled: map[string]model.Filled{}}
	l := &learner{shared: shared}
	_, before, err := l.compile(was)
	if err != nil {
		return out, err
	}
	_, after, err := l.compile(now)
	if err != nil {
		return out, err
	}
	for _, i := range items {
		if before.Matches(i.URL) && !after.Matches(i.URL) && !slices.Contains(out.Lost, i.URL) {
			out.Lost = append(out.Lost, i.URL)
		}
	}
	for _, s := range samples {
		a, errA := read(before, s)
		b, errB := read(after, s)
		if errA != nil || errB != nil {
			continue
		}
		out.Pages++
		for _, name := range slices.Sorted(maps.Keys(union(a, b))) {
			x, y := a[name], b[name]
			for i := range max(len(x), len(y)) {
				var p, q map[string]any
				if i < len(x) {
					p = x[i]
				}
				if i < len(y) {
					q = y[i]
				}
				for _, prop := range slices.Sorted(maps.Keys(union(p, q))) {
					key := name + "." + prop
					v, had := p[prop]
					w, has := q[prop]
					n := out.Filled[key]
					if had {
						n.Was++
					}
					if has {
						n.Now++
					}
					out.Filled[key] = n
					if !reflect.DeepEqual(v, w) && len(out.Changes) < maxChanged {
						out.Changes = append(out.Changes, model.ValueChange{URL: s.URL, Prop: key, Was: Short(v), Now: Short(w)})
					}
				}
			}
		}
	}
	return out, nil
}

func read(r *extract.Rules, s Sample) (map[string][]map[string]any, error) {
	parse := r.HTML
	if extract.Readable(s.ContentType) == "xml" {
		parse = r.XML
	}
	f, err := parse(s.URL, s.ContentType, s.Body)
	out := map[string][]map[string]any{}
	for _, x := range f.Records {
		out[x.Extractor] = append(out[x.Extractor], x.Values)
	}
	return out, err
}

func union[V any](a, b map[string]V) map[string]bool {
	out := map[string]bool{}
	for k := range a {
		out[k] = true
	}
	for k := range b {
		out[k] = true
	}
	return out
}

// Short cuts long texts and lists, for a value to be looked at.
func Short(v any) any {
	switch v := v.(type) {
	case string:
		if r := []rune(v); len(r) > 200 {
			return string(r[:200]) + "…"
		}
	case []any:
		out := make([]any, 0, 3)
		for _, x := range v[:min(len(v), 3)] {
			out = append(out, Short(x))
		}
		return out
	case map[string]any:
		out := map[string]any{}
		for k, x := range v {
			out[k] = Short(x)
		}
		return out
	}
	return v
}
