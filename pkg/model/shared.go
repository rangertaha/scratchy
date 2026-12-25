package model

import (
	"encoding/json"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/hashicorp/hcl/v2/hclwrite"
)

// Library is what jobs share. Any number of jobs can use a pattern set or an
// extractor, and a job any number of them; a change reaches each at its next run.
type Library struct {
	Patterns   []PatternSet `json:"patterns,omitempty" hcl:"patterns,block"`
	Extractors []Extractor  `json:"extractors,omitempty" hcl:"extractor,block"`
}

// PatternSet is a named list of regular expressions, which a rule names in its
// allow or deny as "@name".
type PatternSet struct {
	Name        string   `json:"name" hcl:"name,label"`
	Description string   `json:"description,omitempty" hcl:"description,optional"`
	Match       []string `json:"match" hcl:"match"`
}

// Kinds of what is shared.
const (
	SharedPatterns  = "patterns"
	SharedExtractor = "extractor"
)

// Shared describes one thing in the library.
type Shared struct {
	Kind     string `json:"kind"`
	Name     string `json:"name"`
	Revision int64  `json:"revision"`
	// Jobs is how many saved jobs use it.
	Jobs    int64     `json:"jobs"`
	Updated time.Time `json:"updated"`
	// Source is the block as it would stand in a file.
	Source string `json:"source"`
}

var sharedName = regexp.MustCompile(`^@([a-z0-9][a-z0-9_-]*)$`)

// DecodeLibrary reads a file of patterns and extractor blocks.
func DecodeLibrary(name string, src []byte) (Library, error) {
	var l Library
	if name == "" {
		name = "shared"
	}
	if filepath.Ext(name) != ".hcl" {
		name += ".hcl"
	}
	if err := hclsimple.Decode(name, src, nil, &l); err != nil {
		return l, Invalid("%s", err)
	}
	seen := map[string]bool{}
	for _, p := range l.Patterns {
		if !sharedName.MatchString("@" + p.Name) {
			return l, Invalid("patterns %q: use lower-case letters, digits, - and _", p.Name)
		}
		if len(p.Match) == 0 || seen["@"+p.Name] {
			return l, Invalid("patterns %q: it is empty or there twice", p.Name)
		}
		seen["@"+p.Name] = true
		for _, m := range p.Match {
			if _, err := regexp.Compile(m); err != nil || sharedName.MatchString(m) {
				return l, Invalid("patterns %q: %q is not a regular expression", p.Name, m)
			}
		}
	}
	for _, e := range l.Extractors {
		if seen[e.Name] || e.Name == EverythingExtractor {
			return l, Invalid("extractor %q: the name is taken", e.Name)
		}
		seen[e.Name] = true
	}
	if len(seen) == 0 {
		return l, Invalid("%s: there are no patterns or extractor blocks", name)
	}
	return l, nil
}

// Encode writes the library as a file.
func (l Library) Encode() []byte {
	f := hclwrite.NewEmptyFile()
	for _, p := range l.Patterns {
		encodeBlock(f.Body(), "patterns", reflect.ValueOf(p))
	}
	for _, e := range l.Extractors {
		encodeBlock(f.Body(), "extractor", reflect.ValueOf(e))
	}
	return f.Bytes()
}

func (l Library) extractor(name string) *Extractor {
	i := slices.IndexFunc(l.Extractors, func(e Extractor) bool { return e.Name == name })
	if i < 0 {
		return nil
	}
	return &l.Extractors[i]
}

// Uses names the pattern sets and extractors a spec takes from elsewhere: from
// the library or, for extractors, those built in.
func (s *Spec) Uses() (patterns, extractors []string) {
	own := map[string]bool{"": true, EverythingExtractor: true}
	for _, e := range s.Extractors {
		own[e.Name] = true
		extractors = append(extractors, e.Extends)
	}
	for _, r := range s.Rules {
		for _, p := range slices.Concat(r.Allow, r.Deny) {
			if m := sharedName.FindStringSubmatch(p); m != nil {
				patterns = append(patterns, m[1])
			}
		}
		if !own[r.Extractor] {
			extractors = append(extractors, r.Extractor)
		}
	}
	tidy := func(in []string) []string {
		slices.Sort(in)
		return slices.DeleteFunc(slices.Compact(in), func(n string) bool { return n == "" })
	}
	return tidy(patterns), tidy(extractors)
}

// Resolve puts what the spec uses of the library into it, so that it stands on
// its own but for the built-in extractors.
func (s *Spec) Resolve(l Library) error {
	data, err := json.Marshal(l) // the library is not to be changed through the spec
	if err != nil {
		return err
	}
	l = Library{}
	if err := json.Unmarshal(data, &l); err != nil {
		return err
	}
	expand := func(in []string) ([]string, error) {
		var out []string
		for _, p := range in {
			m := sharedName.FindStringSubmatch(p)
			if m == nil {
				out = append(out, p)
				continue
			}
			i := slices.IndexFunc(l.Patterns, func(p PatternSet) bool { return p.Name == m[1] })
			if i < 0 {
				return nil, noPatterns(m[1])
			}
			out = append(out, l.Patterns[i].Match...)
		}
		return out, nil
	}
	for i := range s.Rules {
		r := &s.Rules[i]
		if r.Allow, err = expand(r.Allow); err != nil {
			return err
		}
		if r.Deny, err = expand(r.Deny); err != nil {
			return err
		}
	}
	_, uses := s.Uses()
	full := map[string]Extractor{}
	for _, name := range uses {
		if l.extractor(name) != nil {
			if full[name], err = l.resolved(name, 0); err != nil {
				return err
			}
		}
	}
	for i := range s.Extractors {
		e := &s.Extractors[i]
		if base, ok := full[e.Extends]; ok {
			if err := e.extend(base); err != nil {
				return err
			}
		}
	}
	own := map[string]bool{}
	for _, e := range s.Extractors {
		own[e.Name] = true
	}
	for _, r := range s.Rules {
		if e, ok := full[r.Extractor]; ok && !own[r.Extractor] {
			own[r.Extractor] = true
			s.Extractors = append(s.Extractors, e)
		}
	}
	return nil
}

func noPatterns(name string) error {
	return Invalid("there are no shared patterns %q", name)
}

// resolved returns a shared extractor with all that it extends.
func (l Library) resolved(name string, depth int) (Extractor, error) {
	e := *l.extractor(name)
	if e.Extends == "" {
		return e, nil
	}
	if depth > 10 {
		return e, Invalid("extractor %q extends itself", name)
	}
	var base Extractor
	if e.Extends != name && l.extractor(e.Extends) != nil {
		var err error
		if base, err = l.resolved(e.Extends, depth+1); err != nil {
			return e, err
		}
	} else {
		known, err := Builtins()
		if err != nil {
			return e, err
		}
		b, ok := known[e.Extends]
		if !ok {
			return e, noBase(e)
		}
		base = b
	}
	return e, e.extend(base)
}

func noBase(e Extractor) error {
	return Invalid("extractor %q extends %q, which is neither shared nor built in", e.Name, e.Extends)
}
