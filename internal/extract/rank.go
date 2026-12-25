package extract

import (
	"slices"

	"github.com/rangertaha/scratchy/internal/model"
)

// Rank sets the order in which selectors are tried on a page, by extractor and
// prop. Without one for a page it is the order of their priority.
func (r *Rules) Rank(by func(pageURL string) map[[2]string][]string) { r.rank = by }

// ranked is a prop with its selectors in the order for the page.
func (p *page) ranked(e *extractor, x prop) prop {
	order := p.rank[[2]string{e.name, x.name}]
	if len(order) == 0 {
		return x
	}
	x.selectors = slices.Clone(x.selectors)
	place := func(s selector) int {
		if i := slices.Index(order, s.key); i >= 0 {
			return i
		}
		return len(order)
	}
	slices.SortStableFunc(x.selectors, func(a, b selector) int { return place(a) - place(b) })
	return x
}

// Each has every selector of an extractor read a page by itself, and returns
// what each gave, by prop and the selector's key. Only props with several
// selectors are read, and none of an extractor that finds many records.
func (r *Rules) Each(name, pageURL, contentType string, body []byte) (map[string]map[string]any, error) {
	e := r.extractors[name]
	if e == nil || e.all || e.many {
		return nil, model.Invalid("no extractor %q for one record of a page", name)
	}
	out := map[string]map[string]any{}
	only := &Rules{domains: r.domains, rules: []rule{{Rule: model.Rule{Follow: new(false)}, extractors: []*extractor{e}}}}
	only.probe = func(p *page, e *extractor) {
		root := p.doc
		if e.root != nil {
			found := []value{}
			for _, s := range e.root {
				if found = s.find(p, p.doc); len(found) > 0 {
					break
				}
			}
			if len(found) == 0 {
				return
			}
			root = found[0]
		}
		for _, x := range e.props {
			if len(x.selectors) < 2 || x.records != nil || len(x.fields) > 0 {
				continue
			}
			in := root
			if x.page {
				in = p.doc
			}
			gave := map[string]any{}
			for _, s := range x.selectors {
				one := x
				one.selectors = []selector{s}
				if v, ok := one.read(p, in); ok {
					gave[s.key] = v
				}
			}
			out[x.name] = gave
		}
	}
	read := only.HTML
	if Readable(contentType) == "xml" {
		read = only.XML
	}
	_, err := read(pageURL, contentType, body)
	return out, err
}
