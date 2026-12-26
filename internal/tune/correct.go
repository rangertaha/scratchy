package tune

import (
	"fmt"
	"maps"
	"reflect"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// Correct changes a job so that its extractor finds the values that someone saw on a
// page. For each it looks for a selector that gives the value there, and takes the one
// that finds something on most of the other pages.
func Correct(spec model.Spec, shared func(*model.Spec) (model.Library, error), extractor string, page Sample, values map[string]any, others []Sample) (Result, error) {
	l := &tuner{shared: shared}
	var err error
	if l.spec, err = clone(spec); err != nil {
		return Result{}, err
	}
	if l.full, l.rules, err = l.compile(spec); err != nil {
		return Result{}, err
	}
	e := l.extractor(extractor)
	if e == nil {
		return Result{}, model.Invalid("the job no longer has an extractor %q", extractor)
	}
	if e.Root != nil {
		return Result{}, model.Invalid("extractor %q reads many items of a page, so its selectors have to be changed by hand", extractor)
	}
	found, err := l.rules.Extract(extractor, page.URL, page.ContentType, page.Body)
	if err != nil {
		return Result{}, err
	}
	var now map[string]any
	if len(found) > 0 {
		now = found[0].Values
	}
	want := map[string]any{}
	for _, name := range slices.Sorted(maps.Keys(values)) {
		i := slices.IndexFunc(e.Props, func(p model.Prop) bool { return p.Name == name })
		if i < 0 {
			return Result{}, model.Invalid("extractor %q has no prop %q", extractor, name)
		}
		p := e.Props[i]
		v, err := typed(p, values[name])
		if err != nil {
			return Result{}, err
		}
		if reflect.DeepEqual(now[name], v) {
			continue // the job was put right since
		}
		want[name] = v
		s, on, ok := l.finds(p, v, page, others)
		if !ok {
			return Result{}, model.Invalid("nothing on the page that a selector can name has %q as its %s; copy the value as it stands there, or change the selectors of the job", fmt.Sprint(values[name]), name)
		}
		own := l.own(*e, p)
		for _, o := range slices.Concat(p.Selectors, own.Selectors) {
			s.Priority = max(s.Priority, o.Priority+1)
		}
		own.Selectors = append(own.Selectors, s)
		change := fmt.Sprintf("extractor %s: %s is read with %s %s", extractor, name, s.Kind, s.Value)
		if len(others) > 0 {
			change += fmt.Sprintf(", which finds something on %d of %d other pages", on, len(others))
		}
		l.changes = append(l.changes, change)
	}
	if len(want) == 0 {
		return Result{Spec: spec}, nil
	}
	_, rules, err := l.compile(l.spec)
	if err != nil {
		return Result{}, err
	}
	if found, err = rules.Extract(extractor, page.URL, page.ContentType, page.Body); err != nil {
		return Result{}, err
	}
	for name, v := range want {
		if len(found) == 0 || !reflect.DeepEqual(found[0].Values[name], v) {
			return Result{}, model.Invalid("the transforms of %s keep the job from finding %q; change them in the job", name, fmt.Sprint(v))
		}
	}
	return Result{l.spec, l.changes}, nil
}

// typed is a value as the extractor would give it.
func typed(p model.Prop, v any) (any, error) {
	if v == nil {
		return nil, model.Invalid("a selector cannot be made for a %s that is not on the page; change the selectors of the job", p.Name)
	}
	kind, list := strings.CutPrefix(p.Type, "list(")
	if list || p.Records != nil || strings.Contains(kind, "object") || strings.Contains(kind, "dict") {
		return nil, model.Invalid("%s is a list or has parts, so its selectors have to be changed by hand", p.Name)
	}
	text, ok := v.(string)
	if !ok || kind == "" {
		return v, nil
	}
	x, ok := extract.Typed(kind, text)
	if !ok {
		return nil, model.Invalid("%q is no %s, as %s has to be", text, kind, p.Name)
	}
	return x, nil
}

// finds looks for the selector that gives a value on a page and something on most others.
func (l *tuner) finds(p model.Prop, want any, page Sample, others []Sample) (best model.Step, on int, ok bool) {
	for _, c := range induce(p.Name, []Sample{page}, []map[string]any{{p.Name: want}}) {
		_, rules, err := l.compile(model.Spec{
			Name: "trial", StartURLs: []string{"https://site.example/"}, Rules: []model.Rule{{Extractor: "trial"}},
			Extractors: []model.Extractor{{Name: "trial", Props: []model.Prop{{Name: p.Name, Type: p.Type, Selectors: []model.Step{c}, Transforms: p.Transforms}}}},
		})
		if err != nil {
			continue
		}
		read := func(s Sample) any {
			found, err := rules.Extract("trial", s.URL, s.ContentType, s.Body)
			if err != nil || len(found) != 1 {
				return nil
			}
			return found[0].Values[p.Name]
		}
		if !reflect.DeepEqual(read(page), want) {
			continue
		}
		n := 0
		for _, s := range others {
			if read(s) != nil {
				n++
			}
		}
		if !ok || n > on {
			best, on, ok = c, n, true
		}
	}
	return best, on, ok
}
