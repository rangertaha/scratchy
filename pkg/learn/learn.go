// Package learn improves a job's rules by what a finished run of it showed. It
// leaves out pages that lead nowhere, lets a rule read pages it missed, and adds
// selectors for props that were often not found.
//
// It works from the site alone, with no model and no guesses about the subject,
// and each change has to prove itself on the pages of the run: whatever was
// extracted before still is, with the same values.
package learn

import (
	"encoding/json"
	"fmt"
	"maps"
	"reflect"
	"regexp"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
)

// What it takes to change a rule.
const (
	minItems   = 5   // items of a run, before anything is learned from it
	minPages   = 5   // pages of a shape without an item, to leave it out
	minMissed  = 3   // pages of a shape that a rule missed, to let it in
	enough     = 0.8 // of the pages, for a prop to be left as it is
	agree      = 0.9 // of the known values that a new selector has to find
	maxChanges = 20
)

// Page is what became of one page.
type Page struct {
	URL string
	// Items is how many of its records were accepted.
	Items int
	// Links are the short keys of the pages it links to; see Key.
	Links []string
}

// Key is short for a page's fingerprint.
func Key(fingerprint string) string { return fingerprint[:min(len(fingerprint), 16)] }

// Sample is a page as it was downloaded.
type Sample struct {
	URL         string `json:"url"`
	ContentType string `json:"content_type"`
	Body        []byte `json:"body"`
}

// Wants reports whether there is anything to learn about a job: it needs a rule
// with an extractor other than the one that takes everything.
func Wants(s *model.Spec) bool {
	return slices.ContainsFunc(s.Rules, func(r model.Rule) bool {
		return r.Active() && r.Extractor != "" && r.Extractor != model.EverythingExtractor
	})
}

type learner struct {
	spec    model.Spec // as saved
	full    model.Spec // with its defaults
	rules   *extract.Rules
	pages   []Page
	samples []Sample
	changes []string
	shared  func(*model.Spec) (model.Library, error)
}

// Improve returns the spec with better rules, and what changed in words. With
// nothing to improve there are no changes. pages are keyed by Key, and shared
// looks up what the spec uses of the library.
func Improve(spec model.Spec, shared func(*model.Spec) (model.Library, error), pages map[string]Page, samples []Sample) (model.Spec, []string, error) {
	l := &learner{samples: samples, shared: shared}
	var err error
	if l.spec, err = clone(spec); err != nil {
		return spec, nil, err
	}
	if l.full, l.rules, err = l.compile(spec); err != nil {
		return spec, nil, err
	}
	items := 0
	for _, k := range slices.Sorted(maps.Keys(pages)) {
		l.pages = append(l.pages, pages[k])
		items += pages[k].Items
	}
	if items < minItems || !Wants(&l.full) {
		return spec, nil, nil
	}
	if len(l.spec.Rules) == 0 { // the defaults made them
		l.spec.Rules = l.full.Rules
	}
	for _, step := range []func(map[string]Page) error{l.exclude, l.include, l.selectors} {
		before, err := clone(l.spec)
		if err != nil {
			return spec, nil, err
		}
		n := len(l.changes)
		if err := step(pages); err != nil {
			return spec, nil, err
		}
		if len(l.changes) > n && l.worse() != nil {
			l.spec, l.changes = before, l.changes[:n]
		}
	}
	if len(l.changes) == 0 {
		return spec, nil, nil
	}
	return l.spec, l.changes, nil
}

func clone(s model.Spec) (out model.Spec, err error) {
	data, err := json.Marshal(s)
	if err != nil {
		return out, err
	}
	return out, json.Unmarshal(data, &out)
}

func (l *learner) compile(s model.Spec) (model.Spec, *extract.Rules, error) {
	full, err := clone(s)
	if err != nil {
		return full, nil, err
	}
	if err := extract.Complete(&full, l.shared); err != nil {
		return full, nil, err
	}
	r, err := extract.Compile(&full)
	return full, r, err
}

// touched marks a rule as changed by the analyzer.
func (l *learner) touched(r *model.Rule, format string, args ...any) {
	why := fmt.Sprintf(format, args...)
	r.Origin, r.Reason = model.Learned, why
	name := r.ID
	if name == "" {
		name = r.Extractor
	}
	l.changes = append(l.changes, "rule "+name+": "+why)
}

// exclude denies the shapes whose pages gave no item and led to none that could
// not be reached without them.
func (l *learner) exclude(pages map[string]Page) error {
	shapes := map[string][]Page{}
	for _, p := range l.pages {
		if s := Shape(p.URL); s != "" {
			shapes[s] = append(shapes[s], p)
		}
	}
	item := map[string]bool{}
	reach := map[string]int{} // how many pages link to each item page
	for k, p := range pages {
		item[k] = p.Items > 0
	}
	for _, p := range l.pages {
		for _, k := range p.Links {
			if item[k] {
				reach[k]++
			}
		}
	}
	keys := slices.SortedFunc(maps.Keys(shapes), func(a, b string) int {
		if n := len(shapes[b]) - len(shapes[a]); n != 0 {
			return n
		}
		return strings.Compare(a, b)
	})
	for _, key := range keys {
		group := shapes[key]
		if len(group) < minPages || len(l.changes) >= maxChanges || slices.ContainsFunc(group, func(p Page) bool { return p.Items > 0 }) {
			continue
		}
		from := map[string]int{}
		for _, p := range group {
			for _, k := range p.Links {
				if item[k] {
					from[k]++
				}
			}
		}
		only := false
		for k, n := range from {
			only = only || reach[k] <= n
		}
		if only {
			continue // items are found through these pages
		}
		urls := make([]string, len(group))
		for i, p := range group {
			urls[i] = p.URL
		}
		re, ok := l.usable(pattern(urls), func(p Page) bool { return p.Items > 0 })
		if !ok {
			continue
		}
		denied := false
		for i := range l.spec.Rules {
			r := &l.spec.Rules[i]
			if r.Active() && slices.ContainsFunc(urls, func(u string) bool { return l.rules.RuleAt(i, u) }) {
				r.Deny = append(r.Deny, re.String())
				l.touched(r, "deny %s: %d pages without an item", re, len(group))
				denied = true
			}
		}
		if denied {
			for k, n := range from {
				reach[k] -= n
			}
		}
	}
	return nil
}

// usable compiles a pattern that matches no page it must not, nor a start URL.
func (l *learner) usable(p string, not func(Page) bool) (*regexp.Regexp, bool) {
	re, err := regexp.Compile(p)
	if p == "" || err != nil {
		return nil, false
	}
	for _, u := range l.full.StartURLs {
		if re.MatchString(extract.Target(u)) {
			return nil, false
		}
	}
	for _, x := range l.pages {
		if not(x) && re.MatchString(extract.Target(x.URL)) {
			return nil, false
		}
	}
	return re, true
}

// include allows shapes on which a rule's extractor finds as much as it does on
// the pages the rule names.
func (l *learner) include(pages map[string]Page) error {
	for i := range l.spec.Rules {
		r := &l.spec.Rules[i]
		e := l.extractor(r.Extractor)
		if !r.Active() || len(r.Allow) == 0 || e == nil || (e.Root != nil && e.Root.Many) {
			continue
		}
		usual, n := 0, 0
		groups := map[string][]Sample{}
		values := map[string][]map[string]any{}
		for _, s := range l.samples {
			if !r.Reads(extract.MediaType(s.ContentType)) {
				continue
			}
			found, err := l.rules.Extract(r.Extractor, s.URL, s.ContentType, s.Body)
			if err != nil {
				continue
			}
			if l.rules.RuleAt(i, s.URL) {
				if len(found) == 1 && complete(e, found[0].Values) {
					usual, n = usual+len(found[0].Values), n+1
				}
				continue
			}
			if key := Shape(s.URL); key != "" && pages[Key(weburl.Fingerprint(s.URL))].Items == 0 {
				groups[key] = append(groups[key], s)
				if len(found) == 1 && complete(e, found[0].Values) {
					values[key] = append(values[key], found[0].Values)
				}
			}
		}
		if n < minMissed {
			continue
		}
		for _, key := range slices.Sorted(maps.Keys(groups)) {
			group, good := groups[key], values[key]
			if len(good) < minMissed || float64(len(good)) < enough*float64(len(group)) || len(l.changes) >= maxChanges {
				continue
			}
			filled := 0
			for _, v := range good {
				filled += len(v)
			}
			// As full as usual, and about something else on each page.
			if float64(filled)/float64(len(good)) < agree*float64(usual)/float64(n) || varied(good) < 2 {
				continue
			}
			urls := make([]string, len(group))
			for j, s := range group {
				urls[j] = s.URL
			}
			re, ok := l.usable(pattern(urls), func(p Page) bool { return p.Items > 0 && !l.rules.RuleAt(i, p.URL) })
			if !ok {
				continue
			}
			r.Allow = append(r.Allow, re.String())
			l.touched(r, "allow %s: %d of %d pages read hold a whole %s", re, len(good), len(group), r.Extractor)
		}
	}
	return nil
}

func (l *learner) extractor(name string) *model.Extractor {
	i := slices.IndexFunc(l.full.Extractors, func(e model.Extractor) bool { return e.Name == name })
	if i < 0 {
		return nil
	}
	return &l.full.Extractors[i]
}

// complete reports whether the pipeline would accept a record.
func complete(e *model.Extractor, values map[string]any) bool {
	for _, p := range e.Props {
		if _, ok := values[p.Name]; p.Required && !ok {
			return false
		}
	}
	for _, u := range e.Unique {
		if _, ok := values[u]; !ok {
			return false
		}
	}
	return len(values) > 0
}

// varied counts the props that are different on nearly every page.
func varied(all []map[string]any) (n int) {
	seen := map[string]map[string]bool{}
	for _, values := range all {
		for name, v := range values {
			if seen[name] == nil {
				seen[name] = map[string]bool{}
			}
			seen[name][fmt.Sprint(v)] = true
		}
	}
	for _, s := range seen {
		if float64(len(s)) >= enough*float64(len(all)) {
			n++
		}
	}
	return n
}

// worse says what the changed spec gets wrong that the last one did not.
func (l *learner) worse() error {
	full, rules, err := l.compile(l.spec)
	if err != nil {
		return err
	}
	for _, u := range full.StartURLs {
		if l.rules.Matches(u) && !rules.Matches(u) {
			return fmt.Errorf("start URL %s is left out", u)
		}
	}
	for _, p := range l.pages {
		if p.Items > 0 && !rules.Matches(p.URL) {
			return fmt.Errorf("%s is left out", p.URL)
		}
	}
	for _, s := range l.samples {
		for _, e := range l.full.Extractors {
			was, err := l.rules.Extract(e.Name, s.URL, s.ContentType, s.Body)
			if err != nil {
				continue
			}
			is, err := rules.Extract(e.Name, s.URL, s.ContentType, s.Body)
			if err != nil || len(is) < len(was) {
				return fmt.Errorf("%s has fewer records", s.URL)
			}
			for i, r := range was {
				for name, v := range r.Values {
					if !reflect.DeepEqual(v, is[i].Values[name]) {
						return fmt.Errorf("%s: %s changed", s.URL, name)
					}
				}
			}
		}
	}
	l.full, l.rules = full, rules
	return nil
}
