package extract

import (
	"strconv"

	"github.com/rangertaha/scratchy/internal/model"
)

// Vote is what one selector of a property found on a page. Selectors that say the same
// have the same Says, and one that found nothing has none.
type Vote struct {
	Prop, Kind, Value, Says string
}

// Votes tries every selector of an extractor on the first item of a page, in the order
// they are tried. Lists and nested values, and properties with one selector, are left out.
func (r *Rules) Votes(name, pageURL, contentType string, body []byte) ([]Vote, error) {
	e := r.extractors[name]
	if e == nil || e.all {
		return nil, model.Invalid("no extractor %q", name)
	}
	var out []Vote
	alone := *e
	alone.props = nil
	for _, x := range e.props {
		if x.list || x.records != nil || len(x.fields) > 0 || len(x.selectors) < 2 {
			continue
		}
		for _, s := range x.selectors {
			one := x
			one.name, one.selectors = strconv.Itoa(len(out)), []selector{s}
			alone.props = append(alone.props, one)
			out = append(out, Vote{Prop: x.name, Kind: s.kind, Value: s.value})
		}
	}
	if len(out) == 0 {
		return nil, nil
	}
	only := &Rules{domains: r.domains, rules: []rule{{Rule: model.Rule{Follow: new(false)}, extractors: []*extractor{&alone}}}}
	f, err := only.HTML(pageURL, contentType, body)
	if err != nil || len(f.Records) == 0 {
		return nil, err
	}
	for i := range out {
		if v, ok := f.Records[0].Values[strconv.Itoa(i)]; ok {
			out[i].Says = gist(v)
		}
	}
	return out, nil
}
