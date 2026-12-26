package model

import (
	"cmp"
	"encoding/json"
	"errors"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strings"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/hashicorp/hcl/v2/hclwrite"
)

// Library is what jobs share. Any number of jobs can use a pattern set, a set of
// selectors or an extractor, and a job any number of them; a change reaches each at its next run.
type Library struct {
	Patterns   []PatternSet  `json:"patterns,omitempty" hcl:"patterns,block"`
	Selectors  []SelectorSet `json:"selectors,omitempty" hcl:"selectors,block"`
	Extractors []Extractor   `json:"extractors,omitempty" hcl:"extractor,block"`
	// Types are the item types that the extractors are of. They are saved apart.
	Types []ItemType `json:"types,omitempty"`
}

// SelectorSet is a named list of selectors, which a prop or a root names in use.
type SelectorSet struct {
	Name        string `json:"name" hcl:"name,label"`
	Description string `json:"description,omitempty" hcl:"description,optional"`
	Selectors   []Step `json:"selectors" hcl:"selector,block"`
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
	SharedSelectors = "selectors"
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
	if err := fold(l.Extractors); err != nil {
		return l, err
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
	sets := map[string]bool{}
	for _, x := range l.Selectors {
		if !sharedName.MatchString("@" + x.Name) {
			return l, Invalid("selectors %q: use lower-case letters, digits, - and _", x.Name)
		}
		if len(x.Selectors) == 0 || sets[x.Name] {
			return l, Invalid("selectors %q: it is empty or there twice", x.Name)
		}
		sets[x.Name] = true
	}
	for _, e := range l.Extractors {
		if err := e.named(); err != nil {
			return l, err
		}
		if seen[e.Name] || e.Name == EverythingExtractor {
			return l, Invalid("extractor %q: the name is taken", e.Name)
		}
		seen[e.Name] = true
	}
	if len(seen)+len(sets) == 0 {
		return l, Invalid("%s: there are no patterns, selectors or extractor blocks", name)
	}
	return l, nil
}

// Encode writes the library as a file.
func (l Library) Encode() []byte {
	f := hclwrite.NewEmptyFile()
	for _, p := range l.Patterns {
		encodeBlock(f.Body(), "patterns", reflect.ValueOf(p))
	}
	for _, x := range l.Selectors {
		encodeBlock(f.Body(), "selectors", reflect.ValueOf(x))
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
func (s *Spec) Uses() (patterns, selectors, extractors []string) {
	own := map[string]bool{"": true, EverythingExtractor: true}
	for _, e := range s.Extractors {
		own[e.Name] = true
		extractors = append(extractors, e.Extends)
		selectors = append(selectors, e.Uses()...)
	}
	for _, r := range s.Rules {
		for _, p := range slices.Concat(r.Allow, r.Deny) {
			if m := sharedName.FindStringSubmatch(p); m != nil {
				patterns = append(patterns, m[1])
			}
		}
		for _, e := range r.Takes() {
			if !own[e] {
				extractors = append(extractors, e)
			}
		}
	}
	tidy := func(in []string) []string {
		slices.Sort(in)
		return slices.DeleteFunc(slices.Compact(in), func(n string) bool { return n == "" })
	}
	return tidy(patterns), tidy(selectors), tidy(extractors)
}

// Uses names the shared selectors an extractor takes, not counting what it
// extends.
func (e *Extractor) Uses() (out []string) {
	if e.Root != nil {
		out = append(out, e.Root.Use...)
	}
	return slices.Concat(out, usedBy(e.Props), e.Use)
}

func usedBy(props []Prop) (out []string) {
	for _, p := range props {
		out = append(out, p.Use...)
		if p.Records != nil {
			if p.Records.Root != nil {
				out = append(out, p.Records.Root.Use...)
			}
			out = append(out, usedBy(p.Records.Props)...)
		}
	}
	return out
}

// ItemTypes names the types that the spec's own extractors say they are of.
func (s *Spec) ItemTypes() (out []string) {
	for _, e := range s.Extractors {
		if e.ItemType != "" && !slices.Contains(out, e.ItemType) {
			out = append(out, e.ItemType)
		}
	}
	return out
}

// typed gives the props of an extractor what its item type says of them: their
// types, and which are required. A prop that neither the type nor what the
// extractor extends has is a mistake, as is a required one that nothing fills.
func (l Library) typed(e *Extractor, base *Extractor) error {
	name := e.ItemType
	if name == "" && base != nil {
		name = base.ItemType
	}
	if name == "" {
		return nil
	}
	i := slices.IndexFunc(l.Types, func(t ItemType) bool { return t.Name == name })
	if i < 0 {
		return Invalid("extractor %q: there is no item type %q", e.Name, name)
	}
	t := l.Types[i]
	for i := range e.Props {
		p := &e.Props[i]
		j := slices.IndexFunc(t.Props, func(x TypeProp) bool { return x.Name == p.Name })
		switch {
		case j >= 0 && p.Type == "":
			p.Type, p.Merge = t.Props[j].Type, p.Merge || t.Props[j].Merge
		case j >= 0 && !sameType(p.Type, t.Props[j].Type):
			return Invalid("extractor %q prop %q: its type is %s in item type %q; leave it out here", e.Name, p.Name, cmp.Or(t.Props[j].Type, "string"), name)
		case j < 0 && (base == nil || !slices.ContainsFunc(base.Props, func(x Prop) bool { return x.Name == p.Name })):
			var has []string
			for _, x := range t.Props {
				has = append(has, x.Name)
			}
			return Invalid("extractor %q: item type %q has no property %q; it has %s", e.Name, name, p.Name, strings.Join(has, ", "))
		}
	}
	for _, x := range t.Props {
		if x.Merge && !x.Required && base != nil && !slices.ContainsFunc(e.Props, func(p Prop) bool { return p.Name == x.Name }) &&
			slices.ContainsFunc(base.Props, func(p Prop) bool { return p.Name == x.Name }) {
			e.Props = append(e.Props, Prop{Name: x.Name, Merge: true})
		}
		if !x.Required {
			continue
		}
		same := func(p Prop) bool { return p.Name == x.Name }
		if i := slices.IndexFunc(e.Props, same); i >= 0 {
			e.Props[i].Required, e.Props[i].Merge = true, e.Props[i].Merge || x.Merge
		} else if base != nil && slices.ContainsFunc(base.Props, same) {
			e.Props = append(e.Props, Prop{Name: x.Name, Required: true, Merge: x.Merge})
		} else {
			return Invalid("extractor %q: item type %q requires %s, which no selector fills", e.Name, name, x.Name)
		}
	}
	return nil
}

func sameType(a, b string) bool {
	plain := func(t string) string { return cmp.Or(strings.ReplaceAll(t, " ", ""), "string") }
	return plain(a) == plain(b)
}

// base finds what an extractor extends, in the library or among those built in.
func (l Library) base(e *Extractor, shared bool) (*Extractor, error) {
	if e.Extends == "" || (e.ItemType == "" && l.extractor(e.Extends) == nil) {
		return nil, nil
	}
	// A shared one named as what it extends means the one built in; a job's own
	// may well extend the shared one of its name.
	if l.extractor(e.Extends) != nil && !(shared && e.Extends == e.Name) {
		b, err := l.resolved(e.Extends, 0)
		return &b, err
	}
	known, err := Builtins()
	if err != nil {
		return nil, err
	}
	b, ok := known[e.Extends]
	if !ok {
		return nil, noBase(*e)
	}
	return &b, nil
}

// fill puts the shared selectors an extractor names after its own.
func (l Library) fill(e *Extractor) error {
	add := func(to *[]Step, use *[]string, prop string) error {
		for _, name := range *use {
			i := slices.IndexFunc(l.Selectors, func(x SelectorSet) bool { return x.Name == name })
			if i < 0 {
				return noSelectors(name)
			}
			n := len(*to)
			for _, s := range l.Selectors[i].Selectors {
				if s.Prop == "" || s.Prop == prop {
					s.Prop = ""
					*to = append(*to, s)
				}
			}
			if len(*to) == n {
				return Invalid("extractor %q: the shared selectors %q have none for %q", e.Name, name, prop)
			}
		}
		*use = nil
		return nil
	}
	root := func(r *Root) error {
		if r == nil {
			return nil
		}
		return add(&r.Selectors, &r.Use, "")
	}
	var fill func([]Prop) error
	fill = func(props []Prop) error {
		for i := range props {
			p := &props[i]
			if err := add(&p.Selectors, &p.Use, p.Name); err != nil {
				return err
			}
			if p.Records == nil {
				continue
			}
			if err := errors.Join(root(p.Records.Root), fill(p.Records.Props)); err != nil {
				return err
			}
		}
		return nil
	}
	if err := errors.Join(root(e.Root), fill(e.Props)); err != nil {
		return err
	}
	for _, name := range e.Use {
		i := slices.IndexFunc(l.Selectors, func(x SelectorSet) bool { return x.Name == name })
		if i < 0 {
			return noSelectors(name)
		}
		if err := e.fold(l.Selectors[i].Selectors); err != nil {
			return Invalid("shared selectors %q: %s", name, AsError(err).Message)
		}
	}
	e.Use = nil
	return nil
}

func noSelectors(name string) error {
	return Invalid("there are no shared selectors %q", name)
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
	for n, all := range [][]Extractor{l.Extractors, s.Extractors} {
		for i := range all {
			if err := l.fill(&all[i]); err != nil {
				return err
			}
		}
		// Those of the library come first, as the spec's may extend them.
		for i := range all {
			base, err := l.base(&all[i], n == 0)
			if err == nil {
				err = l.typed(&all[i], base)
			}
			if err != nil {
				return err
			}
		}
	}
	_, _, uses := s.Uses()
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
		for _, name := range r.Takes() {
			if e, ok := full[name]; ok && !own[name] {
				own[name] = true
				s.Extractors = append(s.Extractors, e)
			}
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
