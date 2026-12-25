package learn

import (
	"bytes"
	"fmt"
	"maps"
	"reflect"
	"regexp"
	"slices"
	"strings"

	"golang.org/x/net/html"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const maxCandidates = 60

// place is where on a page a value stands.
type place struct{ Kind, Value string }

// selectors adds selectors for props that many pages lack. Candidates come from
// where the value stands on pages that have it, and from the built-in
// extractors' prop of the same name. A new selector is tried after all others,
// so it only fills gaps.
func (l *learner) selectors(pages map[string]Page) error {
	known, err := model.Builtins()
	if err != nil {
		return err
	}
	for n := range l.full.Extractors {
		e := l.full.Extractors[n]
		if e.Root != nil {
			continue // where its values stand depends on the root
		}
		var on []Sample
		var records []map[string]any
		for _, s := range l.samples {
			if pages[Key(weburl.Fingerprint(s.URL))].Items == 0 || !l.ran(e.Name, s) {
				continue
			}
			found, err := l.rules.Extract(e.Name, s.URL, s.ContentType, s.Body)
			if err == nil && len(found) == 1 && complete(&e, found[0].Values) {
				on, records = append(on, s), append(records, found[0].Values)
			}
		}
		if len(on) < minItems {
			continue
		}
		for _, p := range e.Props {
			if p.Records != nil || strings.Contains(p.Type, "object") || strings.Contains(p.Type, "dict") {
				continue
			}
			have := 0
			for _, r := range records {
				if _, ok := r[p.Name]; ok {
					have++
				}
			}
			if float64(have) >= enough*float64(len(on)) || len(l.changes) >= maxChanges {
				continue
			}
			var candidates []model.Selector
			if have >= minMissed {
				candidates = induce(p.Name, on, records)
			}
			for _, c := range l.common {
				if s, ok := c.selector(); ok && c.Prop == p.Name {
					candidates = append(candidates, s)
				}
			}
			for _, b := range slices.Sorted(maps.Keys(known)) {
				for _, bp := range known[b].Props {
					if bp.Name == p.Name {
						candidates = append(candidates, bp.Selectors...)
					}
				}
			}
			if s, gain := l.best(p, candidates[:min(len(candidates), maxCandidates)], on, records); s != nil {
				l.add(e, p, *s)
				l.lessons = append(l.lessons, lessonOf(p.Name, *s))
				l.changes = append(l.changes, fmt.Sprintf("extractor %s: %s is also read with %s %s, found on %d pages that lacked it", e.Name, p.Name, s.Kind, s.Value, gain))
			}
		}
	}
	return nil
}

func (l *learner) ran(name string, s Sample) bool {
	for i, r := range l.full.Rules {
		if slices.Contains(r.Takes(), name) && l.rules.RuleAt(i, s.URL) {
			return true
		}
	}
	return false
}

// best tries all candidates at once and returns the one that fills the most
// gaps, and how many.
func (l *learner) best(p model.Prop, candidates []model.Selector, on []Sample, records []map[string]any) (*model.Selector, int) {
	if len(candidates) == 0 {
		return nil, 0
	}
	trial := model.Extractor{Name: "trial"}
	for i, c := range candidates {
		c.Priority = 0
		trial.Props = append(trial.Props, model.Prop{Name: fmt.Sprintf("c%d", i), Type: p.Type, Selectors: []model.Selector{c}})
	}
	spec := model.Spec{Name: "trial", StartURLs: []string{"https://site.example/"}, Extractors: []model.Extractor{trial}, Rules: []model.Rule{{Extractor: "trial"}}}
	_, rules, err := l.compile(spec)
	if err != nil {
		return nil, 0
	}
	type score struct {
		right, wrong, gain int
		values             map[string]bool
	}
	scores := make([]score, len(candidates))
	lacking := 0
	for i, s := range on {
		want, has := records[i][p.Name]
		if !has {
			lacking++
		}
		found, err := rules.Extract("trial", s.URL, s.ContentType, s.Body)
		if err != nil || len(found) == 0 {
			continue
		}
		for j := range scores {
			v, ok := found[0].Values[fmt.Sprintf("c%d", j)]
			switch c := &scores[j]; {
			case !ok:
			case !has:
				if c.values == nil {
					c.values = map[string]bool{}
				}
				c.gain++
				c.values[fmt.Sprint(v)] = true
			case reflect.DeepEqual(v, want):
				c.right++
			default:
				c.wrong++
			}
		}
	}
	top := -1
	for j, c := range scores {
		known := len(on) - lacking
		switch {
		case c.gain*2 < lacking || c.gain < 2 || len(c.values) < 2: // the same on every page is no value of the page
			continue
		case known >= minMissed && float64(c.right) < agree*float64(c.right+c.wrong), known >= minMissed && c.right < minMissed:
			continue
		case known < minMissed && (c.wrong > 0 || float64(c.gain) < enough*float64(lacking) || len(c.values)*2 < c.gain):
			continue
		}
		if top < 0 || c.gain > scores[top].gain || (c.gain == scores[top].gain && c.right > scores[top].right) {
			top = j
		}
	}
	if top < 0 {
		return nil, 0
	}
	return &candidates[top], scores[top].gain
}

// own is the prop in the job's own extractor, which is made if a rule names a
// built-in or shared one.
func (l *learner) own(e model.Extractor, p model.Prop) *model.Prop {
	i := slices.IndexFunc(l.spec.Extractors, func(x model.Extractor) bool { return x.Name == e.Name })
	if i < 0 {
		l.spec.Extractors = append(l.spec.Extractors, model.Extractor{Name: e.Name, Extends: e.Name})
		i = len(l.spec.Extractors) - 1
	}
	x := &l.spec.Extractors[i]
	j := slices.IndexFunc(x.Props, func(y model.Prop) bool { return y.Name == p.Name })
	if j < 0 {
		x.Props = append(x.Props, model.Prop{Name: p.Name})
		j = len(x.Props) - 1
	}
	return &x.Props[j]
}

// add puts a selector after all others of a prop.
func (l *learner) add(e model.Extractor, p model.Prop, s model.Selector) {
	own := l.own(e, p)
	s.Priority = -1
	for _, o := range own.Selectors {
		s.Priority = min(s.Priority, o.Priority-1)
	}
	own.Selectors = append(own.Selectors, s)
}

// unstable are class names and ids that a build or a page makes up.
var unstable = regexp.MustCompile(`\d{2,}|[^a-zA-Z0-9_-]|^.{0,2}$|^(css|sc|jsx|jss)-`)

// induce lists selectors for the places where pages show a value they are known
// to have, the most frequent first.
func induce(prop string, on []Sample, records []map[string]any) []model.Selector {
	votes := map[place]int{}
	for i, s := range on {
		v := records[i][prop]
		if list, isList := v.([]any); isList {
			// Where one value stands is clear; several could be anywhere.
			if len(list) != 1 {
				continue
			}
			v = list[0]
		}
		want, ok := v.(string)
		if n, isNumber := v.(float64); isNumber {
			want, ok = fmt.Sprint(n), true
		}
		if !ok || strings.TrimSpace(want) == "" {
			continue
		}
		doc, err := html.Parse(bytes.NewReader(s.Body))
		if err != nil {
			continue
		}
		seen := map[place]bool{}
		for n := range doc.Descendants() {
			if n.Type != html.ElementNode || n.Data == "script" || n.Data == "style" || n.Data == "html" || n.Data == "body" {
				continue
			}
			for _, a := range n.Attr {
				if (a.Key == "content" || a.Key == "datetime" || a.Key == "value" || a.Key == "title" || strings.HasPrefix(a.Key, "data-")) && same(a.Val, want) {
					for _, css := range paths(n) {
						seen[place{Kind: "attr", Value: css + "@" + a.Key}] = true
					}
				}
			}
			if same(content(n), want) {
				for _, css := range paths(n) {
					seen[place{Kind: "css", Value: css}] = true
				}
			}
		}
		for c := range seen {
			votes[c]++
		}
	}
	order := slices.SortedFunc(maps.Keys(votes), func(a, b place) int {
		if votes[a] != votes[b] {
			return votes[b] - votes[a]
		}
		if len(a.Value) != len(b.Value) {
			return len(a.Value) - len(b.Value)
		}
		return strings.Compare(a.Value, b.Value)
	})
	var out []model.Selector
	for _, c := range order[:min(len(order), maxCandidates/2)] {
		out = append(out, model.Selector{Kind: c.Kind, Value: c.Value})
	}
	return out
}

func content(n *html.Node) string {
	var b strings.Builder
	for c := range n.Descendants() {
		if c.Type == html.TextNode {
			b.WriteString(c.Data)
			b.WriteByte(' ')
			if b.Len() > 500 {
				return ""
			}
		}
	}
	return b.String()
}

// same compares a text on the page to a value, which for a date or a number was
// written in another form.
func same(text, want string) bool {
	text = strings.Join(strings.Fields(text), " ")
	if text == "" {
		return false
	}
	if text == want {
		return true
	}
	for _, kind := range []string{"date", "number"} {
		if v, ok := extract.Typed(kind, text); ok && fmt.Sprint(v) == want {
			return true
		}
	}
	return false
}

// paths names an element in a few ways that could hold on other pages.
func paths(n *html.Node) []string {
	own := names(n)
	out := slices.Clone(own)
	if len(own) == 0 {
		own = []string{n.Data}
	}
	for up, p := 0, n.Parent; p != nil && p.Type == html.ElementNode && up < 3; up, p = up+1, p.Parent {
		for _, above := range names(p) {
			for _, me := range own[:min(len(own), 2)] {
				out = append(out, above+" "+me)
			}
		}
	}
	if n.Data == "h1" || n.Data == "time" {
		out = append(out, n.Data)
	}
	return out
}

func names(n *html.Node) (out []string) {
	for _, a := range n.Attr {
		switch a.Key {
		case "class":
			for c := range strings.FieldsSeq(a.Val) {
				if !unstable.MatchString(c) {
					out = append(out, n.Data+"."+c)
				}
			}
		case "id":
			if !unstable.MatchString(a.Val) {
				out = append(out, n.Data+"#"+a.Val)
			}
		case "itemprop", "property", "name", "rel":
			if a.Val != "" && !strings.ContainsAny(a.Val, `'"\`) {
				out = append(out, fmt.Sprintf("%s[%s='%s']", n.Data, a.Key, a.Val))
			}
		}
	}
	return out
}
