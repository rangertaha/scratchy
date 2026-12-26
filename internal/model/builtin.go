package model

import (
	_ "embed"
	"encoding/json"
	"slices"
	"sync"

	"github.com/hashicorp/hcl/v2/hclsimple"
)

//go:embed builtin.hcl
var builtinSource []byte

// BuiltinSource is the built-in extractors as they are written.
func BuiltinSource() string { return string(builtinSource) }

type builtinFile struct {
	Rules      []Rule      `hcl:"rule,block"`
	Extractors []Extractor `hcl:"extractor,block"`
}

var builtin = sync.OnceValues(func() (f builtinFile, err error) {
	return f, hclsimple.Decode("builtin.hcl", builtinSource, nil, &f)
})

// Chances are the rules that say how likely a page is to hold an item when the job's own
// do not. They are only to look at.
func Chances() ([]Rule, error) {
	f, err := builtin()
	return f.Rules, err
}

// builtinJSON is the built-in extractors by name, read once.
var builtinJSON = sync.OnceValues(func() ([]byte, error) {
	f, err := builtin()
	if err != nil {
		return nil, err
	}
	out := map[string]Extractor{}
	for _, e := range f.Extractors {
		out[e.Name] = e
	}
	return json.Marshal(out)
})

// Builtins returns the built-in extractors, a new copy each time.
func Builtins() (out map[string]Extractor, err error) {
	data, err := builtinJSON()
	if err != nil {
		return nil, err
	}
	return out, json.Unmarshal(data, &out)
}

// addBuiltins defines the built-in extractors that rules name, and completes
// the extractors that extend one. The spec stands on its own afterwards.
func (s *Spec) addBuiltins() error {
	defined := map[string]bool{EverythingExtractor: true}
	extends := false
	for _, e := range s.Extractors {
		defined[e.Name] = true
		extends = extends || e.Extends != ""
	}
	named := slices.ContainsFunc(s.Rules, func(r Rule) bool {
		return slices.ContainsFunc(r.Takes(), func(e string) bool { return !defined[e] })
	})
	if !named && !extends {
		return nil
	}
	known, err := Builtins()
	if err != nil {
		return err
	}
	for i := range s.Extractors {
		e := &s.Extractors[i]
		if e.Extends == "" {
			continue
		}
		base, ok := known[e.Extends]
		if !ok {
			return noBase(*e)
		}
		if err := e.extend(base); err != nil {
			return err
		}
	}
	for _, r := range s.Rules {
		for _, name := range r.Takes() {
			if e, ok := known[name]; ok && !defined[name] {
				s.Extractors = append(s.Extractors, e)
				defined[name] = true
			}
		}
	}
	return nil
}

// extend puts e's props over base's.
func (e *Extractor) extend(base Extractor) error {
	props := base.Props
	for _, mine := range e.Props {
		i := slices.IndexFunc(props, func(p Prop) bool { return p.Name == mine.Name })
		if i < 0 {
			props = append(props, mine)
			continue
		}
		p := &props[i]
		if mine.Type != "" && mine.Type != p.Type && (mine.Type != "string" || p.Type != "") {
			return Invalid("extractor %q prop %q: its type in %q is %s", e.Name, mine.Name, e.Extends, p.Type)
		}
		p.Required = p.Required || mine.Required
		p.Page = p.Page || mine.Page
		p.Merge = p.Merge || mine.Merge
		// Mine go above base's, in the order they had, but for those with a
		// negative priority, which are for when base finds nothing.
		low, high := -1, 0
		for _, s := range mine.Selectors {
			if s.Priority >= 0 && (low < 0 || s.Priority < low) {
				low = s.Priority
			}
		}
		for j, s := range p.Selectors {
			if j == 0 || s.Priority > high {
				high = s.Priority
			}
		}
		for j := range mine.Selectors {
			if s := &mine.Selectors[j]; s.Priority >= 0 {
				s.Priority += high - low + 1
			}
		}
		p.Selectors = append(mine.Selectors, p.Selectors...)
		p.Transforms = append(p.Transforms, mine.Transforms...)
		if mine.Records != nil { // they take the place of what base looks for
			p.Records, p.Selectors = mine.Records, mine.Selectors
		}
	}
	if e.Root == nil {
		e.Root = base.Root
	}
	if len(e.Unique) == 0 {
		e.Unique = base.Unique
	}
	if e.ItemType == "" {
		e.ItemType = base.ItemType
	}
	e.Props, e.Extends = props, ""
	return nil
}
