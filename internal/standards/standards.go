// Package standards knows the vocabularies in which pages describe themselves
// to search engines and social networks: schema.org, Open Graph, Twitter Cards
// and others.
package standards

import (
	"bufio"
	"cmp"
	_ "embed"
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"sync"
	"unicode"

	"github.com/rangertaha/scratchy/internal/model"
)

//go:embed schema.json
var schemaJSON []byte

//go:embed meta.txt
var metaText string

// Set is all the standards.
type Set struct {
	Standards []model.Standard
	// Types are those of all standards, each with its own props.
	Types []model.StandardType

	at    map[string]int  // by standard:name
	props map[string]bool // by standard and name
}

// All returns the standards.
var All = sync.OnceValue(func() *Set {
	s := &Set{at: map[string]int{}, props: map[string]bool{}}
	if err := s.schema(); err != nil {
		panic("standards: schema.json: " + err.Error())
	}
	if err := s.meta(metaText); err != nil {
		panic("standards: meta.txt: " + err.Error())
	}
	for _, t := range s.Types {
		for _, p := range t.Props {
			s.props[t.Standard+" "+p.Name] = true
		}
	}
	return s
})

func (s *Set) add(t model.StandardType) {
	s.at[t.Standard+":"+t.Name] = len(s.Types)
	s.Types = append(s.Types, t)
}

var plain = map[string]string{
	"Text": "text", "URL": "url", "Date": "date", "DateTime": "date", "Time": "text", "Boolean": "bool",
	"Number": "number", "Integer": "number", "Float": "number", "ImageObject": "image", "Duration": "text",
	"CssSelectorType": "text", "XPathType": "text", "PronounceableText": "text",
}

func (s *Set) schema() error {
	var in struct {
		Types []model.StandardType
		Props []struct {
			Name, Description string
			On, Values        []string
		}
	}
	if err := json.Unmarshal(schemaJSON, &in); err != nil {
		return err
	}
	const name = "schema"
	for _, t := range in.Types {
		t.Standard = name
		s.add(t)
	}
	props := int64(0) // that a type has
	for _, p := range in.Props {
		var values []string
		for _, v := range p.Values {
			if v = cmp.Or(plain[v], v); !slices.Contains(values, v) {
				values = append(values, v)
			}
		}
		if slices.ContainsFunc(p.On, func(on string) bool { _, ok := s.at[name+":"+on]; return ok }) {
			props++
		}
		for _, on := range p.On {
			if i, ok := s.at[name+":"+on]; ok {
				s.Types[i].Props = append(s.Types[i].Props, model.StandardProp{Name: p.Name, Description: p.Description, Values: values})
			}
		}
	}
	s.Standards = append(s.Standards, model.Standard{Name: name, Title: "schema.org", URL: "https://schema.org", How: model.StandardData, Types: int64(len(in.Types)), Props: props})
	return nil
}

func (s *Set) meta(text string) error {
	var props map[string]bool
	lines := bufio.NewScanner(strings.NewReader(text))
	for n := 1; lines.Scan(); n++ {
		line := strings.TrimSpace(lines.Text())
		if line == "" || line[0] == '#' {
			continue
		}
		part := strings.Split(strings.TrimLeft(line, "=+ "), " | ")
		switch {
		case line[0] == '=' && len(part) == 4:
			s.Standards = append(s.Standards, model.Standard{Name: part[0], Title: part[1], URL: part[2], How: part[3]})
			props = map[string]bool{}
		case line[0] == '+' && len(part) == 2:
			st := &s.Standards[len(s.Standards)-1]
			st.Types++
			name, parent, _ := strings.Cut(strings.TrimSuffix(part[0], ")"), " (")
			t := model.StandardType{Standard: st.Name, Name: name, Description: part[1]}
			if parent != "" {
				t.Parents = []string{parent}
			}
			s.add(t)
		case len(part) == 3 && len(s.Types) > 0:
			name, many := strings.CutSuffix(part[0], "*")
			t := &s.Types[len(s.Types)-1]
			t.Props = append(t.Props, model.StandardProp{Name: name, Values: []string{part[1]}, Description: part[2], Many: many})
			if !props[name] {
				props[name] = true
				s.Standards[len(s.Standards)-1].Props++
			}
		default:
			return fmt.Errorf("line %d: %q", n, line)
		}
	}
	return lines.Err()
}

// Standard returns a standard by its name.
func (s *Set) Standard(name string) (model.Standard, error) {
	var names []string
	for _, x := range s.Standards {
		if x.Name == name {
			return x, nil
		}
		names = append(names, x.Name)
	}
	return model.Standard{}, model.Errorf(model.KindNotFound, "no standard %q; there are %s", name, strings.Join(names, ", "))
}

// Type returns a type, given as schema:Recipe, with its own props first and then
// those of the types above it.
func (s *Set) Type(name string) (model.StandardType, error) {
	std, _, _ := strings.Cut(name, ":")
	if _, err := s.Standard(std); err != nil {
		return model.StandardType{}, err
	}
	i, ok := s.at[name]
	if !ok {
		return model.StandardType{}, model.Errorf(model.KindNotFound, "no type %q; write it as schema:Recipe or twitter:player", name)
	}
	out := s.Types[i]
	out.Props = nil
	have := map[string]bool{}
	for _, t := range s.above(name) {
		for _, p := range t.Props {
			if !have[p.Name] {
				have[p.Name] = true
				p.From = t.Name
				out.Props = append(out.Props, p)
			}
		}
	}
	return out, nil
}

// above lists a type and those above it, the nearest first.
func (s *Set) above(name string) (out []model.StandardType) {
	seen := map[string]bool{name: true}
	for next := []string{name}; len(next) > 0; next = next[1:] {
		t := s.Types[s.at[next[0]]]
		out = append(out, t)
		for _, p := range t.Parents {
			if k := t.Standard + ":" + p; !seen[k] {
				if _, ok := s.at[k]; ok {
					seen[k] = true
					next = append(next, k)
				}
			}
		}
	}
	return out
}

// most is how many kinds of a type a selector looks for.
const most = 40

// Kinds lists the names under which pages may have a thing of a type: its own
// and those of the types below it, the nearest ones if there are many.
func (s *Set) Kinds(name string) []string {
	std, own, _ := strings.Cut(name, ":")
	out := []string{own}
	if std != "schema" {
		return out
	}
	for from := 0; from < len(out); {
		level := out[from:]
		from = len(out)
		for _, t := range s.Types {
			if t.Standard == std && !slices.Contains(out, t.Name) && slices.ContainsFunc(t.Parents, func(p string) bool { return slices.Contains(level, p) }) {
				if len(out) == most {
					return out
				}
				out = append(out, t.Name)
			}
		}
	}
	return out
}

// essential are the props of schema.org's general types that say the most of
// anything.
var essential = []string{"name", "headline", "description", "image", "url", "author", "datePublished"}

// ItemType makes an item type of a type of a standard. Without all it has the
// type's own props, and of those above it only what matters for most things.
func (s *Set) ItemType(name string, all bool) (model.ItemType, error) {
	t, err := s.Type(name)
	if err != nil {
		return model.ItemType{}, err
	}
	out := model.ItemType{Name: snake(t.Name), Description: t.Description, Standard: name, Declared: true}
	if t.Standard != "schema" {
		out.Name = t.Standard + "_" + out.Name
	}
	required := -1
	for _, p := range t.Props {
		if t.Standard == "schema" && !all && p.From != t.Name && !slices.Contains(essential, p.Name) {
			continue
		}
		x := model.TypeProp{Name: snake(short(p.Name)), Keys: []string{p.Name}, Description: p.Description, Type: typeOf(p)}
		if slices.ContainsFunc(out.Props, func(o model.TypeProp) bool { return o.Name == x.Name }) {
			if x.Name = snake(p.Name); slices.ContainsFunc(out.Props, func(o model.TypeProp) bool { return o.Name == x.Name }) {
				continue
			}
		}
		if x.Name == "name" || (required < 0 && (x.Name == "title" || x.Name == "headline")) {
			required = len(out.Props)
		}
		out.Props = append(out.Props, x)
	}
	if len(out.Props) == 0 {
		return out, model.Invalid("%s has no properties", name)
	}
	out.Props[max(required, 0)].Required = true
	for i := range out.Props {
		if p := &out.Props[i]; t.Standard == "schema" && !p.Required {
			p.Keys = append(p.Keys, common[p.Keys[0]]...)
		}
	}
	return out, nil
}

// Extractor returns the extractor for a type of a standard, by the name of the
// type: a job can name schema:Hotel without anyone having defined it.
func (s *Set) Extractor(name string) (model.Extractor, error) {
	t, err := s.ItemType(name, false)
	if err != nil {
		return model.Extractor{}, err
	}
	e, ok, err := s.For(t)
	if err != nil {
		return e, err
	}
	if !ok { // a built-in one knows better
		return model.Extractor{Name: name, Extends: t.Name}, nil
	}
	e.Name, e.ItemType = name, ""
	for i := range e.Props {
		p := &e.Props[i]
		j := slices.IndexFunc(t.Props, func(x model.TypeProp) bool { return x.Name == p.Name })
		p.Type, p.Required = t.Props[j].Type, t.Props[j].Required
	}
	return e, nil
}

// Library returns what a spec uses of what comes with scratchy, for when there
// is no database to ask.
func Library(spec *model.Spec) (l model.Library, err error) {
	if l.Types, err = model.FirstTypes(); err != nil {
		return l, err
	}
	_, _, names := spec.Uses()
	for _, n := range names {
		if strings.Contains(n, ":") {
			e, err := All().Extractor(n)
			if err != nil {
				return l, err
			}
			l.Extractors = append(l.Extractors, e)
		} else if i := slices.IndexFunc(l.Types, func(t model.ItemType) bool { return t.Name == n }); i >= 0 {
			e, ok, err := All().For(l.Types[i])
			if err != nil {
				return l, err
			}
			if ok {
				l.Extractors = append(l.Extractors, e)
			}
		}
	}
	return l, nil
}

func typeOf(p model.StandardProp) string {
	t := ""
	for _, v := range p.Values {
		if v == "text" || v == "url" || v == "image" { // can be anything
			t = ""
			break
		}
		if v == "number" || v == "date" || v == "bool" {
			t = v
		}
	}
	if p.Many {
		return "list(" + cmp.Or(t, "string") + ")"
	}
	return t
}

// short leaves out what stands before the name of a property.
func short(name string) string {
	for _, p := range []string{"og:", "twitter:", "article:", "book:", "profile:", "product:", "place:location:", "citation_", "DCTERMS.", "DC.", "parsely-", "sailthru.", "article.", "dt-", "p-", "u-", "e-", "h-"} {
		if rest, ok := strings.CutPrefix(name, p); ok && rest != "" {
			return rest
		}
	}
	return name
}

func snake(s string) string {
	var b strings.Builder
	was := ' '
	for _, r := range s {
		switch {
		case unicode.IsUpper(r):
			if unicode.IsLower(was) || unicode.IsDigit(was) {
				b.WriteByte('_')
			}
			b.WriteRune(unicode.ToLower(r))
		case unicode.IsLower(r) || unicode.IsDigit(r):
			b.WriteRune(r)
		default:
			b.WriteByte('_')
		}
		was = r
	}
	out := strings.Trim(b.String(), "_")
	if out != "" && unicode.IsDigit(rune(out[0])) { // 3DModel
		out = "a_" + out
	}
	return out
}
