package extract

import (
	"slices"

	"github.com/rangertaha/scratchy/pkg/model"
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

// CheckLibrary checks shared extractors as a job that uses them all would.
func CheckLibrary(l model.Library, shared func(*model.Spec) (model.Library, error)) error {
	if len(l.Extractors) == 0 {
		return nil
	}
	s := model.Spec{Name: "check", StartURLs: []string{"https://site.example/"}}
	for _, e := range l.Extractors {
		s.Rules = append(s.Rules, model.Rule{Extractor: e.Name})
	}
	uses := s
	uses.Extractors = l.Extractors // for what they extend
	kept, err := shared(&uses)
	if err != nil {
		return err
	}
	for _, e := range kept.Extractors {
		if !slices.ContainsFunc(l.Extractors, func(x model.Extractor) bool { return x.Name == e.Name }) {
			l.Extractors = append(l.Extractors, e)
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
