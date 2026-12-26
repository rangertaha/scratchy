package tune

import (
	"bytes"
	"fmt"
	"maps"
	"regexp"
	"slices"
	"strings"

	"golang.org/x/net/html"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

const maxCandidates = 60

// place is where on a page a value stands.
type place struct{ Kind, Value string }

// own is the prop in the job's own extractor, which is made if a rule names a
// built-in or shared one.
func (l *tuner) own(e model.Extractor, p model.Prop) *model.Prop {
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

// unstable are class names and ids that a build or a page makes up.
var unstable = regexp.MustCompile(`\d{2,}|[^a-zA-Z0-9_-]|^.{0,2}$|^(css|sc|jsx|jss)-`)

// induce lists selectors for the places where pages show a value they are known
// to have, the most frequent first.
func induce(prop string, on []Sample, records []map[string]any) []model.Step {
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
	var out []model.Step
	for _, c := range order[:min(len(order), maxCandidates/2)] {
		out = append(out, model.Step{Kind: c.Kind, Value: c.Value})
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
