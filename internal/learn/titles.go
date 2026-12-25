package learn

import (
	"fmt"
	"maps"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"unicode"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// What parts a site's name from a title. A dash or slash needs space around it,
// and a colon on one side, or they are part of a word.
const mark = `\s*[|»•·]\s*|\s+:\s*|:\s+|\s+[-–—/~]\s+`

var (
	before = regexp.MustCompile(`^(.{2,60}?)(` + mark + `)(\S.*)$`)
	after  = regexp.MustCompile(`^(.*\S)(` + mark + `)(.{2,60})$`)
)

// affix is what a site puts before or after its titles.
type affix struct {
	label, mark string
	front       bool
}

// splitAffix takes a text apart. ok is false for one without such a part.
func splitAffix(text string, front bool) (a affix, rest string, ok bool) {
	if front {
		m := before.FindStringSubmatch(text)
		if m == nil {
			return a, "", false
		}
		return affix{m[1], strings.TrimSpace(m[2]), true}, m[3], true
	}
	m := after.FindStringSubmatch(text)
	if m == nil {
		return a, "", false
	}
	return affix{m[3], strings.TrimSpace(m[2]), false}, m[1], true
}

// pattern matches the affix with a character of the title, which stays: a text
// that is nothing but the affix is left alone.
func (a affix) pattern() *regexp.Regexp {
	label, m := regexp.QuoteMeta(a.label), regexp.QuoteMeta(a.mark)
	if a.front {
		return regexp.MustCompile(`(?i)^` + label + `\s*` + m + `\s*(\S)`)
	}
	return regexp.MustCompile(`(?i)(\S)\s*` + m + `\s*` + label + `$`)
}

// titles removes what a site adds to its titles, or to any other text of one
// value. Either it names the site and most texts have it, or nearly all do.
func (l *learner) titles(map[string]Page) error {
	names := l.siteNames()
	for _, e := range slices.Clone(l.full.Extractors) {
		texts := map[string]map[string][]string{} // by prop and site
		for _, s := range l.samples {
			if !l.ran(e.Name, s) {
				continue
			}
			found, err := l.rules.Extract(e.Name, s.URL, s.ContentType, s.Body)
			if err != nil {
				continue
			}
			for _, r := range found {
				if !complete(&e, r.Values) {
					continue
				}
				for name, v := range r.Values {
					if t, ok := v.(string); ok && !strings.Contains(t, "://") {
						if texts[name] == nil {
							texts[name] = map[string][]string{}
						}
						texts[name][siteOf(s.URL)] = append(texts[name][siteOf(s.URL)], t)
					}
				}
			}
		}
		// The rest of the items, and those of earlier runs, as they would be now.
		sampled := map[string]bool{}
		for _, s := range l.samples {
			sampled[s.URL] = true
		}
		for _, i := range l.items {
			if i.Extractor != e.Name || sampled[i.URL] {
				continue
			}
			sampled[i.URL] = true
			for _, p := range e.Props {
				t, ok := i.Values[p.Name].(string)
				if !ok || strings.Contains(t, "://") {
					continue
				}
				if t, ok = extract.Transformed(p.Transforms, i.URL, t); ok {
					if texts[p.Name] == nil {
						texts[p.Name] = map[string][]string{}
					}
					texts[p.Name][siteOf(i.URL)] = append(texts[p.Name][siteOf(i.URL)], t)
				}
			}
		}
		for _, p := range e.Props {
			if p.Type != "string" {
				continue
			}
			for _, site := range slices.Sorted(maps.Keys(texts[p.Name])) {
				all := texts[p.Name][site]
				for range 3 { // Title | World | Example
					a, n := common(all, names[site])
					if n == 0 || len(l.changes) >= maxChanges {
						break
					}
					re := a.pattern()
					for i, t := range all {
						all[i] = re.ReplaceAllString(t, "$1")
					}
					l.trim(e, p, re)
					where := "end"
					if a.front {
						where = "start"
					}
					l.changes = append(l.changes, fmt.Sprintf("extractor %s: %q is taken off the %s of %s, where %d of %d on %s have it", e.Name, a.label, where, p.Name, n, len(all), site))
				}
			}
		}
	}
	return nil
}

// common finds the affix to remove from texts, and how many have it.
func common(texts, names []string) (affix, int) {
	type group struct {
		affix
		n     int
		rests map[string]bool
	}
	groups := map[string]*group{}
	for _, t := range texts {
		for _, front := range []bool{true, false} {
			a, rest, ok := splitAffix(t, front)
			if !ok {
				continue
			}
			key := fmt.Sprint(front, a.mark, strings.ToLower(a.label))
			if groups[key] == nil {
				groups[key] = &group{affix: a, rests: map[string]bool{}}
			}
			groups[key].n++
			groups[key].rests[rest] = true
		}
	}
	var top *group
	for _, key := range slices.Sorted(maps.Keys(groups)) {
		g := groups[key]
		share := float64(g.n) / float64(len(texts))
		switch {
		case float64(len(g.rests)) < enough*float64(g.n): // the same few texts again and again
			continue
		case g.n >= minItems && share > 0.5 && isName(g.label, names):
		case g.n >= 2*minItems && share >= agree:
		default:
			continue
		}
		if top == nil || g.n > top.n {
			top = g
		}
	}
	if top == nil {
		return affix{}, 0
	}
	return top.affix, top.n
}

// siteNames lists what each site calls itself, for comparison.
func (l *learner) siteNames() map[string][]string {
	out := map[string][]string{}
	add := func(site, name string) {
		if name = bare(name); len(name) > 2 && !slices.Contains(out[site], name) {
			out[site] = append(out[site], name)
		}
	}
	_, rules, err := l.compile(model.Spec{Name: "names", StartURLs: []string{"https://site.example/"}, Rules: []model.Rule{{Extractor: "metadata"}}})
	for _, s := range l.samples {
		site := siteOf(s.URL)
		first, _, _ := strings.Cut(site, ".")
		add(site, first)
		if err != nil {
			continue
		}
		if found, err := rules.Extract("metadata", s.URL, s.ContentType, s.Body); err == nil && len(found) > 0 {
			name, _ := found[0].Values["site_name"].(string)
			add(site, name)
		}
	}
	return out
}

func siteOf(raw string) string {
	u, err := url.Parse(raw)
	if err != nil {
		return ""
	}
	return weburl.Site(u.Hostname())
}

// isName reports whether a label names the site: "BBC News" does on bbc.com.
func isName(label string, names []string) bool {
	label = bare(label)
	return slices.ContainsFunc(names, func(n string) bool {
		return strings.Contains(label, n) || (len(label) > 3 && strings.Contains(n, label))
	})
}

// bare is a name without case, spaces and signs.
func bare(s string) string {
	return strings.Map(func(r rune) rune {
		if unicode.IsLetter(r) || unicode.IsDigit(r) {
			return unicode.ToLower(r)
		}
		return -1
	}, s)
}

// trim has a prop drop what re matches, whichever selector the text is from.
func (l *learner) trim(e model.Extractor, p model.Prop, re *regexp.Regexp) {
	own := l.own(e, p)
	own.Transforms = append(own.Transforms, model.Transform{Name: "replace", Pattern: re.String(), With: "$1"})
	key := e.Name + "\x00" + p.Name
	l.trims[key] = append(l.trims[key], re)
}

// trimmed is what is to become of a prop's old value.
func (l *learner) trimmed(extractor, prop string, v any) any {
	t, ok := v.(string)
	if !ok {
		return v
	}
	for _, re := range l.trims[extractor+"\x00"+prop] {
		t = re.ReplaceAllString(t, "$1")
	}
	return t
}
