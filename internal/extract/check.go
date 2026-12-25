package extract

import (
	"cmp"
	"encoding/json"
	"slices"

	"github.com/rangertaha/scratchy/internal/model"
)

// Check reads a spec that is to be saved. It is returned as it was written,
// without the defaults, once it is known to be sound.
func Check(file string, src []byte, shared func(*model.Spec) (model.Library, error)) (model.Spec, error) {
	s, err := model.DecodeSpec(file, src)
	if err != nil {
		return s, err
	}
	full, err := Resolve(file, src, shared)
	if err != nil {
		return s, err
	}
	if err := full.CheckSize(); err != nil {
		return s, err
	}
	_, err = Compile(&full)
	return s, err
}

// Verify is Check for a spec that was read before: its rules, and its selectors
// with the types of the properties they fill. The spec stays as it is.
func Verify(spec model.Spec, shared func(*model.Spec) (model.Library, error)) error {
	data, err := json.Marshal(spec)
	if err != nil {
		return err
	}
	var full model.Spec
	if err := json.Unmarshal(data, &full); err != nil {
		return err
	}
	if err := Complete(&full, shared); err != nil {
		return err
	}
	if err := full.CheckSize(); err != nil {
		return err
	}
	_, err = Compile(&full)
	return err
}

// Resolve reads a spec with its defaults and what it uses of the library, which
// shared looks up.
func Resolve(file string, src []byte, shared func(*model.Spec) (model.Library, error)) (model.Spec, error) {
	s, err := model.DecodeSpec(file, src)
	if err != nil {
		return s, err
	}
	return s, Complete(&s, shared)
}

// Complete is Resolve for a spec that was read before.
func Complete(s *model.Spec, shared func(*model.Spec) (model.Library, error)) error {
	l, err := shared(s)
	if err != nil {
		return err
	}
	if err := s.Resolve(l); err != nil {
		return err
	}
	return s.Normalize()
}

// CheckLibrary checks shared selectors and extractors as a job that uses them all
// would.
func CheckLibrary(l model.Library, shared func(*model.Spec) (model.Library, error)) error {
	if len(l.Extractors)+len(l.Selectors) == 0 {
		return nil
	}
	s := model.Spec{Name: "check", StartURLs: []string{"https://site.example/"}}
	for _, e := range l.Extractors {
		s.Rules = append(s.Rules, model.Rule{Extractor: e.Name})
	}
	for _, x := range l.Selectors {
		// Below a root, as there any selector is allowed.
		e := model.Extractor{
			Name: "selectors " + x.Name,
			Root: &model.Root{Selectors: []model.Selector{{Kind: css, Value: "html"}}},
		}
		for _, one := range x.Selectors {
			name := cmp.Or(one.Prop, "value")
			i := slices.IndexFunc(e.Props, func(p model.Prop) bool { return p.Name == name })
			if i < 0 {
				i = len(e.Props)
				e.Props = append(e.Props, model.Prop{Name: name, Use: []string{x.Name}})
			}
			if one.Field != "" {
				e.Props[i].Type = "object"
			}
		}
		s.Rules = append(s.Rules, model.Rule{Extractor: e.Name})
		s.Extractors = append(s.Extractors, e)
	}
	uses := s
	uses.Extractors = slices.Concat(s.Extractors, l.Extractors) // for what they take
	kept, err := shared(&uses)
	if err != nil {
		return err
	}
	for _, e := range kept.Extractors {
		if !slices.ContainsFunc(l.Extractors, func(x model.Extractor) bool { return x.Name == e.Name }) {
			l.Extractors = append(l.Extractors, e)
		}
	}
	l.Types = kept.Types
	for _, x := range kept.Selectors {
		if !slices.ContainsFunc(l.Selectors, func(y model.SelectorSet) bool { return y.Name == x.Name }) {
			l.Selectors = append(l.Selectors, x)
		}
	}
	if err := s.Resolve(l); err != nil {
		return err
	}
	if err := s.Normalize(); err != nil {
		return err
	}
	_, err = Compile(&s)
	return err
}
