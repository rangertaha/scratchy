package learn

import (
	"fmt"
	"reflect"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Correction is a value that a reviewer put right. Now is nil when the page has
// none.
type Correction struct {
	URL, Extractor, Prop string
	Was, Now             any
}

// correct finds where the right values stand for props that were corrected on
// at least two pages. A selector has to find every one of them, and what
// reviewers left as it was, and then comes before all others.
func (l *learner) correct(map[string]Page) error {
	type key struct{ extractor, prop string }
	var keys []key
	truth := map[key]map[string]any{}
	for _, c := range l.corrections {
		k := key{c.Extractor, c.Prop}
		if truth[k] == nil {
			truth[k] = map[string]any{}
			keys = append(keys, k)
		}
		if fp := weburl.Fingerprint(c.URL); truth[k][fp] == nil && c.Now != nil { // the latest comes first
			truth[k][fp] = c.Now
		}
	}
	slices.SortFunc(keys, func(a, b key) int { return strings.Compare(a.extractor+"\x00"+a.prop, b.extractor+"\x00"+b.prop) })
	for _, k := range keys {
		e := l.extractor(k.extractor)
		if e == nil || e.Root != nil || len(l.changes) >= maxChanges {
			continue
		}
		i := slices.IndexFunc(e.Props, func(p model.Prop) bool { return p.Name == k.prop })
		if i < 0 || e.Props[i].Records != nil {
			continue
		}
		p := e.Props[i]
		for _, x := range l.items {
			if v, ok := x.Values[p.Name]; ok && x.Reviewed && x.Extractor == e.Name {
				if fp := weburl.Fingerprint(x.URL); truth[k][fp] == nil {
					truth[k][fp] = v
				}
			}
		}
		var on []Sample
		var records []map[string]any
		wrong := 0
		for _, s := range l.samples {
			want := truth[k][weburl.Fingerprint(s.URL)]
			if want == nil {
				continue
			}
			found, err := l.rules.Extract(e.Name, s.URL, s.ContentType, s.Body)
			if err != nil || len(found) != 1 {
				continue
			}
			if !reflect.DeepEqual(found[0].Values[p.Name], want) {
				wrong++
			}
			on, records = append(on, s), append(records, map[string]any{p.Name: want})
		}
		if wrong < 2 {
			continue
		}
		for _, c := range induce(p.Name, on, records) {
			if l.finds(p, c, on, records) {
				own := l.own(*e, p)
				for _, o := range slices.Concat(p.Selectors, own.Selectors) {
					c.Priority = max(c.Priority, o.Priority+1)
				}
				own.Selectors = append(own.Selectors, c)
				l.fixed[e.Name+"\x00"+p.Name] = true
				l.changes = append(l.changes, fmt.Sprintf("extractor %s: %s is read with %s %s, which finds the right value on %d pages that were corrected", e.Name, p.Name, c.Kind, c.Value, wrong))
				break
			}
		}
	}
	return nil
}

// finds reports whether a selector alone gives the values that pages are known
// to have.
func (l *learner) finds(p model.Prop, c model.Selector, on []Sample, records []map[string]any) bool {
	_, rules, err := l.compile(model.Spec{
		Name: "trial", StartURLs: []string{"https://site.example/"}, Rules: []model.Rule{{Extractor: "trial"}},
		Extractors: []model.Extractor{{Name: "trial", Props: []model.Prop{{Name: p.Name, Type: p.Type, Selectors: []model.Selector{c}, Transforms: p.Transforms}}}},
	})
	if err != nil {
		return false
	}
	for i, s := range on {
		found, err := rules.Extract("trial", s.URL, s.ContentType, s.Body)
		if err != nil || len(found) != 1 || !reflect.DeepEqual(found[0].Values[p.Name], records[i][p.Name]) {
			return false
		}
	}
	return true
}
