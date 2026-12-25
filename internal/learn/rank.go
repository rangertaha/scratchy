package learn

import (
	"cmp"
	"encoding/json"
	"fmt"
	"slices"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Sighting is how a selector did on a run's pages of one kind, in turn.
type Sighting struct {
	Site     string `json:"site"`
	Shape    string `json:"shape"`
	Prop     string `json:"prop"`
	Selector string `json:"selector"`
	// Text is the selector for people to read.
	Text   string `json:"text"`
	Worked []bool `json:"worked"`
}

// Sightings has every selector of a job read the pages of a run. One worked if
// it gave what a reviewer entered, or else what most of the selectors that gave
// something agree on. Where they all disagree nobody knows, so nothing is seen.
func Sightings(spec model.Spec, shared func(*model.Spec) (model.Library, error), samples []Sample, fixes []Correction) ([]Sighting, error) {
	full, err := clone(spec)
	if err != nil {
		return nil, err
	}
	if err := extract.Complete(&full, shared); err != nil {
		return nil, err
	}
	rules, err := extract.Compile(&full)
	if err != nil {
		return nil, err
	}
	right := map[[3]string]string{}
	for _, c := range fixes {
		if c.Now != nil {
			right[[3]string{c.URL, c.Extractor, c.Prop}] = asText(c.Now)
		}
	}
	samples = slices.SortedFunc(slices.Values(samples), func(a, b Sample) int { return cmp.Compare(a.URL, b.URL) })
	at := map[[4]string]int{}
	var out []Sighting
	for _, s := range samples {
		site, shape := weburl.Site(weburl.Host(s.URL)), Shape(s.URL)
		for _, e := range full.Extractors {
			found, err := rules.Each(e.Name, s.URL, s.ContentType, s.Body)
			if err != nil {
				continue
			}
			for _, p := range e.Props {
				values := found[p.Name]
				if len(values) == 0 || len(p.Selectors) < 2 {
					continue
				}
				want, ok := right[[3]string{s.URL, e.Name, p.Name}]
				if !ok {
					want, ok = most(values)
				}
				if !ok {
					continue
				}
				for _, x := range p.Selectors {
					k := [4]string{site, shape, p.Name, x.Key()}
					i, ok := at[k]
					if !ok {
						i = len(out)
						at[k] = i
						out = append(out, Sighting{Site: site, Shape: shape, Prop: p.Name, Selector: x.Key(), Text: x.Kind + " " + x.Value})
					}
					v, gave := values[x.Key()]
					out[i].Worked = append(out[i].Worked, gave && asText(v) == want)
				}
			}
		}
	}
	return out, nil
}

func asText(v any) string {
	b, _ := json.Marshal(v)
	return string(b)
}

// most is the value that more selectors gave than any other. One alone is
// enough if no other gave anything.
func most(values map[string]any) (best string, ok bool) {
	count := map[string]int{}
	for _, v := range values {
		count[asText(v)]++
	}
	n := 0
	for v, c := range count {
		switch {
		case c > n:
			best, n, ok = v, c, true
		case c == n:
			ok = false
		}
	}
	return best, ok
}

// Order says in which order to try selectors where that differs from the order
// they are written in. One goes before another only if it is much more likely to
// fit, so a job's own order stands until its pages say otherwise.
func Order(full model.Spec, known []model.Belief, m model.Statistical) (out []model.Ranking) {
	margin, pages := m.Values["margin"], int(m.Values["pages"])
	type kind struct{ site, shape, prop string }
	by := map[kind]map[string]model.Belief{}
	for _, b := range known {
		k := kind{b.Site, b.Shape, b.Prop}
		if by[k] == nil {
			by[k] = map[string]model.Belief{}
		}
		by[k][b.Selector] = b
	}
	kinds := make([]kind, 0, len(by))
	for k := range by {
		kinds = append(kinds, k)
	}
	slices.SortFunc(kinds, func(a, b kind) int {
		return cmp.Or(cmp.Compare(a.site, b.site), cmp.Compare(a.shape, b.shape), cmp.Compare(a.prop, b.prop))
	})
	for _, k := range kinds {
		for _, e := range full.Extractors {
			for _, p := range e.Props {
				if p.Name != k.prop || len(p.Selectors) < 2 {
					continue
				}
				written := slices.Clone(p.Selectors)
				slices.SortStableFunc(written, func(a, b model.Selector) int { return cmp.Compare(b.Priority, a.Priority) })
				keys := make([]string, len(written))
				for i, s := range written {
					keys[i] = s.Key()
				}
				moved := false
				for i := 1; i < len(keys); i++ {
					for j := i; j > 0; j-- {
						a, b := by[k][keys[j-1]], by[k][keys[j]]
						if a.Seen < pages || b.Seen < pages || b.Fits < a.Fits+margin {
							break
						}
						keys[j-1], keys[j] = keys[j], keys[j-1]
						moved = true
					}
				}
				if moved {
					out = append(out, model.Ranking{Site: k.site, Shape: k.shape, Extractor: e.Name, Prop: p.Name, Order: keys})
				}
			}
		}
	}
	return out
}

// stale says which props have a first selector that hardly fits any more while
// another does.
func stale(full model.Spec, known []model.Belief, m model.Statistical) (out []model.Finding) {
	for _, r := range Order(full, known, m) {
		var first model.Selector
		for _, e := range full.Extractors {
			for _, p := range e.Props {
				if e.Name == r.Extractor && p.Name == r.Prop {
					first = slices.MaxFunc(p.Selectors, func(a, b model.Selector) int { return cmp.Compare(a.Priority, b.Priority) })
				}
			}
		}
		var was, now model.Belief
		for _, b := range known {
			if b.Site == r.Site && b.Shape == r.Shape && b.Prop == r.Prop {
				switch b.Selector {
				case first.Key():
					was = b
				case r.Order[0]:
					now = b
				}
			}
		}
		if was.Selector == "" || now.Selector == "" || was.Fits > 0.1 {
			continue
		}
		out = append(out, model.Finding{Severity: model.Warning, Extractor: r.Extractor, Prop: r.Prop,
			Problem: fmt.Sprintf("the first selector, %s, no longer fits a kind of page on %s (%.0f%% likely, by %d pages); %s does", short(was.Text), r.Site, 100*was.Fits, was.Seen, short(now.Text)),
			Fix:     "Runs already try the one that fits first. Correct or remove the old one, so that the job says so itself."})
	}
	return out
}

// Ranker finds the order for a page, by extractor and prop.
func Ranker(ranks []model.Ranking) func(pageURL string) map[[2]string][]string {
	if len(ranks) == 0 {
		return nil
	}
	by := map[[2]string]map[[2]string][]string{}
	for _, r := range ranks {
		k := [2]string{r.Site, r.Shape}
		if by[k] == nil {
			by[k] = map[[2]string][]string{}
		}
		by[k][[2]string{r.Extractor, r.Prop}] = r.Order
	}
	return func(u string) map[[2]string][]string { return by[[2]string{weburl.Site(weburl.Host(u)), Shape(u)}] }
}
