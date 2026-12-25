// Package topics holds the IPTC Media Topics, a tree of what news is about.
package topics

import (
	_ "embed"
	"encoding/json"
	"slices"
	"strings"
	"sync"

	"github.com/rangertaha/scratchy/internal/model"
)

//go:embed iptc.json
var iptc []byte

// List is the topics of one release, parents before their children.
type List struct {
	Released string        `json:"released"`
	Topics   []model.Topic `json:"topics"`

	byCode   map[string]int
	byName   map[string]string
	children map[string][]string
}

// IPTC returns the topics.
var IPTC = sync.OnceValue(func() *List {
	l := &List{}
	if err := json.Unmarshal(iptc, l); err != nil {
		panic("topics: " + err.Error())
	}
	return index(l)
})

func index(l *List) *List {
	l.byCode, l.byName, l.children = map[string]int{}, map[string]string{}, map[string][]string{}
	add := func(name, code string) {
		if k := key(name); k != "" && l.byName[k] == "" {
			l.byName[k] = code
		}
	}
	for i, t := range l.Topics {
		l.byCode[t.Code] = i
		if t.Retired == "" {
			l.children[t.Parent] = append(l.children[t.Parent], t.Code)
			add(t.Name, t.Code)
		}
	}
	// "politics" and "business" are what sites call "politics and government"
	// and "economy, business and finance".
	for _, t := range l.Topics {
		if t.Level == 1 && !strings.HasPrefix(t.Code, model.OwnTopic) {
			for _, part := range strings.Split(strings.ReplaceAll(t.Name, " and ", ","), ",") {
				add(part, t.Code)
			}
		}
	}
	// A word that names different things in different languages names nothing.
	other := map[string]string{}
	for _, t := range l.Topics {
		if t.Retired != "" {
			continue
		}
		for _, name := range t.Labels {
			k := key(name)
			if was, ok := other[k]; ok && was != t.Code {
				other[k] = ""
			} else {
				other[k] = t.Code
			}
		}
	}
	for k, code := range other {
		if code != "" {
			add(k, code)
		}
	}
	return l
}

func key(s string) string {
	return strings.Join(strings.Fields(strings.ToLower(strings.NewReplacer("-", " ", "_", " ", "&", " and ").Replace(s))), " ")
}

// Get returns the topic of a code.
func (l *List) Get(code string) (model.Topic, bool) {
	i, ok := l.byCode[code]
	if !ok {
		return model.Topic{}, false
	}
	return l.Topics[i], true
}

// Find returns the topic that a text names: by its code, or by its whole name in
// any language.
func (l *List) Find(text string) (model.Topic, bool) {
	text = strings.TrimSpace(text)
	if t, ok := l.Get(text); ok {
		return t, true
	}
	k := key(text)
	code := l.byName[k]
	if code == "" {
		code = l.byName[strings.TrimSuffix(k, "s")] // sports
	}
	return l.Get(code)
}

// Path is a topic with those above it, from the top.
func (l *List) Path(code string) (out []model.TopicLevel) {
	for t, ok := l.Get(code); ok; t, ok = l.Get(t.Parent) {
		out = append(out, model.TopicLevel{Level: t.Level, Code: t.Code, Name: t.Name})
	}
	slices.Reverse(out)
	return out
}

// Under lists a topic's code and those of all topics below it.
func (l *List) Under(code string) []string {
	out := []string{code}
	for i := 0; i < len(out); i++ {
		out = append(out, l.children[out[i]]...)
	}
	return out
}
