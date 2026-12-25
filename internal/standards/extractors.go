package standards

import (
	"fmt"
	"slices"
	"strings"
	"sync"

	"github.com/rangertaha/scratchy/internal/model"
)

// drawsOn names the built-in extractors that know where many sites keep the
// properties of a type of another name.
var drawsOn = map[string]string{"profile": "person", "web_page": "metadata"}

// builtins are the built-in extractors, only to look at.
var builtins = sync.OnceValues(model.Builtins)

// common are the keys under which pages of any kind have what most types of
// schema.org have too. They say nothing of what kind of page it is.
var common = map[string][]string{
	"name":          {"og:title", "twitter:title", "DC.title"},
	"headline":      {"og:title", "twitter:title", "DC.title"},
	"description":   {"og:description", "twitter:description", "html:description", "DC.description"},
	"image":         {"og:image", "twitter:image"},
	"url":           {"html:canonical", "og:url", "twitter:url"},
	"author":        {"article:author", "html:author", "DC.creator"},
	"datePublished": {"article:published_time", "DCTERMS.issued", "DC.date"},
}

// For makes the extractor that jobs share for a type: selectors for each key of
// each property, the first key before the others, or else for where pages would
// commonly have one of its name. It is false for a type whose name a built-in
// extractor has.
func (s *Set) For(t model.ItemType) (model.Extractor, bool, error) {
	known, err := builtins()
	if err != nil {
		return model.Extractor{}, false, err
	}
	if _, ok := known[t.Name]; ok || t.Name == model.EverythingExtractor {
		return model.Extractor{}, false, nil
	}
	e := model.Extractor{Name: t.Name, ItemType: t.Name, Extends: drawsOn[t.Name]}
	required := 0
	for _, p := range t.Props {
		if p.Required {
			required++
		}
	}
	for _, p := range t.Props {
		if slices.ContainsFunc(known[e.Extends].Props, func(b model.Prop) bool { return b.Name == p.Name }) {
			continue
		}
		var found []model.Selector
		for _, key := range p.Keys {
			at, err := s.at1(t.Standard, key, p)
			if err != nil {
				return e, false, model.Invalid("type %q prop %q: %s", t.Name, p.Name, model.AsError(err).Message)
			}
			found = append(found, at...)
		}
		// A class such as "title" is on pages of every kind, so it cannot be all
		// that makes an item.
		if len(p.Keys) == 0 || !p.Required || required > 1 {
			found = append(found, guesses(p)...)
		}
		for i := range found {
			found[i].Priority = len(found) - i - 1
		}
		if len(found) > 0 {
			e.Props = append(e.Props, model.Prop{Name: p.Name, Selectors: found})
		}
	}
	return e, true, nil
}

// at1 finds what one key stands for. It is a name of the type's own standard,
// where offers.price is the price within the offers; a name that only one of the
// others has, such as og:title; or one with its standard before it, such as
// html:author, schema:Product.name or microformats:h-recipe.p-name.
func (s *Set) at1(standard, key string, p model.TypeProp) ([]model.Selector, error) {
	own, _, _ := strings.Cut(standard, ":")
	if own != "" && s.has(own, key) {
		return s.selectors(standard, key, p), nil
	}
	for _, x := range s.Standards {
		if x.How == model.StandardMeta && x.Name != "html" && s.has(x.Name, key) {
			return s.selectors(x.Name, key, p), nil
		}
	}
	std, rest, _ := strings.Cut(key, ":")
	x, err := s.Standard(std)
	if err == nil && x.How == model.StandardMeta && s.has(std, rest) {
		return s.selectors(std, rest, p), nil
	}
	if err == nil && x.How != model.StandardMeta {
		of, name, ok := strings.Cut(rest, ".")
		if _, there := s.at[std+":"+of]; ok && there && s.has(std, name) {
			return s.selectors(std+":"+of, name, p), nil
		}
	}
	return nil, model.Invalid("no standard has the key %q", key)
}

// has reports whether a standard has a property, and for a path each on it.
func (s *Set) has(standard, key string) bool {
	if s.props[standard+" "+key] {
		return true
	}
	if standard != "schema" {
		return false
	}
	for k := range strings.SplitSeq(key, ".") {
		if !s.props[standard+" "+k] {
			return false
		}
	}
	return true
}

// selectors finds a property where a standard says that pages have it, the best
// place first.
func (s *Set) selectors(standard, key string, p model.TypeProp) (out []model.Selector) {
	add := func(kind, value string) { out = append(out, model.Selector{Kind: kind, Value: value}) }
	std, name, _ := strings.Cut(standard, ":")
	switch std {
	case "schema":
		names := strings.Join(s.Kinds(standard), "|")
		thing := fmt.Sprintf("$[?match(@['@type'], '%[1]s') || @['@type'][?match(@, '%[1]s')]].", names)
		path := strings.Split(key, ".")
		within := strings.Join(path, "..")
		paths := []string{within}
		switch last := path[len(path)-1]; {
		case len(path) > 1 && last == "name":
			// Some give the name alone where others describe the thing.
			paths = append(paths, strings.Join(path[:len(path)-1], ".."))
		case len(path) == 1 && slices.Contains([]string{"image", "logo", "photo", "thumbnail"}, last):
			paths = append(paths, within+"..url", within+"..contentUrl")
		case len(path) == 1 && slices.Contains([]string{"", "string", "list(string)"}, p.Type):
			paths = append(paths, within+"..name")
		}
		for _, kind := range []string{"jsonld", "microdata"} {
			for _, x := range paths {
				add(kind, thing+x)
			}
		}
	case "microformats":
		at := "." + name + " ." + key
		switch {
		case strings.HasPrefix(key, "u-"):
			add("attr", at+"@href")
			add("attr", at+"@src")
		case strings.HasPrefix(key, "dt-"):
			add("attr", at+"@datetime")
		}
		add("css", at)
	case "html":
		switch key {
		case "title":
			add("css", "title")
			return out
		case "canonical":
			add("attr", "link[rel='canonical' i]@href")
			return out
		}
		fallthrough
	default:
		add("attr", fmt.Sprintf("meta[property='%[1]s' i], meta[name='%[1]s' i]@content", key))
	}
	return out
}

// guesses looks for a property under its own name: in a class, and for one that
// no standard is known for, in the data for search engines.
func guesses(p model.TypeProp) (out []model.Selector) {
	words := strings.FieldsFunc(p.Name, func(r rune) bool { return r == '_' || r == '-' })
	camel := words[0]
	for _, w := range words[1:] {
		camel += strings.ToUpper(w[:1]) + w[1:]
	}
	simple := !strings.Contains(p.Type, "object") && !strings.Contains(p.Type, "dict")
	if len(p.Keys) == 0 {
		out = append(out, model.Selector{Kind: "jsonld", Value: "$.." + camel})
		if simple {
			out = append(out, model.Selector{Kind: "css", Value: "[itemprop='" + camel + "']"})
		}
	}
	if simple {
		out = append(out, model.Selector{Kind: "css", Value: "." + strings.Join(words, "-")})
	}
	return out
}
