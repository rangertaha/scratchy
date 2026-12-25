package extract

import (
	"reflect"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
)

// Limits on data within data. A page may be made to nest without end.
const (
	maxDepth  = model.MaxNesting
	maxNested = 10000 // records within records, on one page
)

// field is a key of an object, with its selectors.
type field struct {
	name      string
	selectors []selector
}

// records are what a prop holds when each of its values has props too.
type records struct {
	root    []selector
	props   []prop
	recurse string
}

func holdsObjects(scalar string) bool { return scalar == "object" || scalar == "dict" }

// compileProps compiles the props of an extractor or of the records in one.
// inPage says whether they are read from the page rather than from a root.
func compileProps(where string, in []model.Prop, inPage bool) ([]prop, error) {
	var out []prop
	for _, p := range in {
		c, err := compileProp(where+" prop \""+p.Name+"\"", p, inPage || p.Page)
		if err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	return out, nil
}

func compileProp(where string, p model.Prop, inPage bool) (prop, error) {
	c := prop{name: p.Name, page: p.Page, required: p.Required, merge: p.Merge, scalar: strings.ReplaceAll(p.Type, " ", "")}
	if in, ok := strings.CutPrefix(c.scalar, "list("); ok {
		if in, ok = strings.CutSuffix(in, ")"); ok {
			c.scalar, c.list = in, true
		}
	}
	if !slices.Contains([]string{"string", "number", "bool", "date", "object", "dict"}, c.scalar) {
		return c, model.Invalid("%s: type %q should be string, number, bool, date, object, dict or list(...) of one", where, p.Type)
	}
	if c.merge && holdsObjects(c.scalar) {
		return c, model.Invalid("%s: only plain values can be merged, not objects", where)
	}
	var err error
	if c.transforms, err = compileTransforms(where, p.Transforms); err != nil {
		return c, err
	}
	if len(c.transforms) > 0 && holdsObjects(c.scalar) {
		return c, model.Invalid("%s: transforms are for text; put them on the selectors of its fields or the props of its records", where)
	}
	if p.Records != nil {
		if c.scalar != "object" {
			return c, model.Invalid("%s holds records, so its type should be object or list(object)", where)
		}
		c.records = &records{recurse: p.Records.Recurse}
		if c.records.root, err = compileSelectors(where+" root", p.Records.Root.Selectors, inPage); err != nil {
			return c, err
		}
		c.records.props, err = compileProps(where, p.Records.Props, false)
		return c, err
	}
	var whole []model.Selector
	fields := map[string][]model.Selector{}
	var names []string
	for _, s := range p.Selectors {
		if s.Field == "" {
			whole = append(whole, s)
			continue
		}
		if c.scalar != "object" {
			return c, model.Invalid("%s: only a prop of type object or list(object) has fields, such as %q", where, s.Field)
		}
		if fields[s.Field] == nil {
			names = append(names, s.Field)
		}
		fields[s.Field] = append(fields[s.Field], s)
	}
	if c.selectors, err = compileSelectors(where, whole, inPage); err != nil {
		return c, err
	}
	for _, n := range names {
		f := field{name: n}
		if f.selectors, err = compileSelectors(where+" field \""+n+"\"", fields[n], inPage && len(whole) == 0); err != nil {
			return c, err
		}
		c.fields = append(c.fields, f)
	}
	if holdsObjects(c.scalar) && len(c.fields) == 0 {
		for i := range c.selectors {
			if !c.selectors[i].keyed() {
				return c, model.Invalid("%s: selector[%d] finds text, not an object; use jsonld, microdata or a regex with named groups, or give fields", where, i)
			}
		}
	}
	return c, nil
}

// keyed makes a selector whose last stage can yield objects do so, and says
// whether there is one.
func (s *selector) keyed() bool {
	if len(s.transforms) > 0 {
		return false // they make text
	}
	if n := len(s.then); n > 0 {
		return s.then[n-1].keyed()
	}
	if s.kind == regexKind {
		s.named = slices.ContainsFunc(s.regex.SubexpNames(), func(n string) bool { return n != "" })
		return s.named
	}
	return s.kind == jsonld || s.kind == microdata
}

// groups is a regular expression's named groups as an object.
func (s selector) groups(match []string) map[string]any {
	out := map[string]any{}
	for i, n := range s.regex.SubexpNames() {
		if n != "" && strings.TrimSpace(match[i]) != "" {
			out[n] = strings.TrimSpace(match[i])
		}
	}
	return out
}

// fit takes a value as one of the prop's type.
func (x prop) fit(v value) (any, bool) {
	if holdsObjects(x.scalar) {
		m, ok := v.data.(map[string]any)
		if !ok || x.scalar == "object" {
			return m, len(m) > 0
		}
		out := map[string]any{}
		for k, v := range m {
			if t, ok := (value{data: v}).text(); ok {
				out[k] = t
			}
		}
		return out, len(out) > 0
	}
	t, ok := v.text()
	if !ok {
		return nil, false
	}
	return x.typed(t)
}

// objects makes the values of a prop with fields: one of each thing its other
// selectors find, or, without those, of the fields' values in their order.
func (x prop) objects(p *page, in value) []any {
	var out []any
	if len(x.selectors) == 0 {
		found := make([][]any, len(x.fields))
		most := 0
		for i, f := range x.fields {
			found[i] = f.read(p, in)
			most = max(most, len(found[i]))
		}
		for n := range most {
			o := map[string]any{}
			for i, f := range x.fields {
				if n < len(found[i]) {
					o[f.name] = found[i][n]
				}
			}
			out = append(out, o)
		}
		return out
	}
	for _, s := range x.selectors {
		for _, v := range s.find(p, in) {
			o := map[string]any{}
			for _, f := range x.fields {
				switch all := f.read(p, v); len(all) {
				case 0:
				case 1:
					o[f.name] = all[0]
				default:
					o[f.name] = all
				}
			}
			if len(o) > 0 {
				out = append(out, o)
			}
		}
		if len(out) > 0 {
			break
		}
	}
	return out
}

func (f field) read(p *page, in value) (out []any) {
	for _, s := range f.selectors {
		for _, v := range s.find(p, in) {
			if m, ok := v.data.(map[string]any); ok && len(m) > 0 {
				out = append(out, m)
			} else if n, ok := v.data.(float64); ok {
				out = append(out, n)
			} else if b, ok := v.data.(bool); ok {
				out = append(out, b)
			} else if t, ok := v.text(); ok {
				out = append(out, t)
			}
		}
		if len(out) > 0 {
			break
		}
	}
	return out
}

// find reads the records in a page or in another record.
func (r *records) find(p *page, in value, many bool, depth int) []any {
	var roots []value
	for _, s := range r.root {
		if roots = outermost(in, s.find(p, in)); len(roots) > 0 {
			break
		}
	}
	var out []any
	for _, root := range roots {
		if p.nested++; p.nested > maxNested {
			break
		}
		if o := r.one(p, root, depth); o != nil {
			if out = append(out, o); !many {
				break
			}
		}
	}
	return out
}

func (r *records) one(p *page, root value, depth int) map[string]any {
	o := map[string]any{}
	for _, x := range r.props {
		from := root
		if x.page {
			from = p.doc
		}
		if v, ok := x.read(p, from); ok {
			o[x.name] = v
		} else if x.required {
			return nil
		}
	}
	if r.recurse != "" && depth < maxDepth {
		if in := r.find(p, root, true, depth+1); len(in) > 0 {
			o[r.recurse] = in
		}
	}
	if len(o) == 0 {
		return nil
	}
	return o
}

// outermost leaves out what lies within another match, which is for that one to
// find, and what the search started from.
func outermost(in value, found []value) []value {
	nodes := map[any]bool{}
	objects := map[uintptr]bool{} // those within a match
	id := func(m map[string]any) uintptr { return reflect.ValueOf(m).Pointer() }
	var within func(any)
	within = func(v any) {
		switch v := v.(type) {
		case map[string]any:
			if !objects[id(v)] {
				objects[id(v)] = true
				for _, x := range v {
					within(x)
				}
			}
		case []any:
			for _, x := range v {
				within(x)
			}
		}
	}
	if m, ok := in.data.(map[string]any); ok {
		objects[id(m)] = true
	}
	for _, v := range found {
		switch {
		case v.html != nil:
			nodes[v.html] = true
		case v.xml != nil:
			nodes[v.xml] = true
		default:
			if m, ok := v.data.(map[string]any); ok {
				for _, x := range m {
					within(x)
				}
			}
		}
	}
	return slices.DeleteFunc(found, func(v value) bool {
		switch {
		case v.html != nil:
			if v.html == in.html {
				return true
			}
			for n := v.html.Parent; n != nil && n != in.html; n = n.Parent {
				if nodes[n] {
					return true
				}
			}
		case v.xml != nil:
			if v.xml == in.xml {
				return true
			}
			for n := v.xml.Parent; n != nil && n != in.xml; n = n.Parent {
				if nodes[n] {
					return true
				}
			}
		default:
			if m, ok := v.data.(map[string]any); ok {
				return objects[id(m)]
			}
		}
		return false
	})
}

// readsXML reports whether the prop could find something in XML.
func (x prop) readsXML() bool {
	if x.records != nil {
		return anyXML(x.records.root)
	}
	if len(x.selectors) == 0 {
		return slices.ContainsFunc(x.fields, func(f field) bool { return anyXML(f.selectors) })
	}
	return anyXML(x.selectors)
}

func anyXML(ss []selector) bool {
	return slices.ContainsFunc(ss, func(s selector) bool {
		return s.kind == xpathKind || s.kind == regexKind || (s.kind == attrKind && s.css == nil)
	})
}
