package learn

import (
	"fmt"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/markov"
	"github.com/rangertaha/scratchy/internal/model"
)

// TestRank follows a site that changes its template: the selector written first
// starts to find a slogan, and two others still find the title.
func TestRank(t *testing.T) {
	css := func(v string, p int) model.Selector { return model.Selector{Kind: "css", Value: v, Priority: p} }
	spec := model.Spec{Name: "s", StartURLs: []string{"https://s.example/"}, Extractors: []model.Extractor{{Name: "story", Props: []model.Prop{
		{Name: "title", Selectors: []model.Selector{css("h1", 3), css(".title", 2), css("title", 1)}},
	}}}, Rules: []model.Rule{{Extractor: "story"}}}
	if err := spec.Normalize(); err != nil {
		t.Fatal(err)
	}
	rules, err := extract.Compile(&spec)
	if err != nil {
		t.Fatal(err)
	}
	pages := func(kind, h1 string, n int) (out []Sample) {
		for i := range n {
			title := fmt.Sprint("Story ", i)
			head := h1
			if head == "" {
				head = title
			}
			out = append(out, Sample{URL: fmt.Sprintf("https://www.s.example/%s/%d", kind, i), ContentType: "text/html",
				Body: fmt.Appendf(nil, `<title>%s</title><h1>%s</h1><p class="title">%[1]s</p>`, title, head)})
		}
		return out
	}
	none := func(*model.Spec) (model.Library, error) { return model.Library{}, nil }
	fit, err := Model(FitModel)
	if err != nil {
		t.Fatal(err)
	}
	known := map[[3]string]model.Belief{}
	run := func(samples []Sample, fixes ...Correction) []model.Ranking {
		seen, err := Sightings(spec, none, samples, fixes)
		if err != nil {
			t.Fatal(err)
		}
		for _, s := range seen {
			k := [3]string{s.Shape, s.Prop, s.Selector}
			b, ok := known[k]
			if !ok {
				b = model.Belief{Site: s.Site, Shape: s.Shape, Prop: s.Prop, Selector: s.Selector, Text: s.Text, Fits: markov.Unknown}
			}
			for _, w := range s.Worked {
				b.Fits, b.Seen = Chain(fit).See(b.Fits, w), b.Seen+1
			}
			known[k] = b
		}
		var all []model.Belief
		for _, b := range known {
			all = append(all, b)
		}
		return Order(spec, all, fit)
	}
	title := func(ranks []model.Ranking, s Sample) any {
		t.Helper()
		rules.Rank(Ranker(ranks))
		defer rules.Rank(nil)
		f, err := rules.HTML(s.URL, s.ContentType, s.Body)
		if err != nil || len(f.Records) != 1 {
			t.Fatalf("%+v, %v", f, err)
		}
		return f.Records[0].Values["title"]
	}

	if r := run(append(pages("news", "", 40), pages("blog", "", 40)...)); len(r) != 0 {
		t.Errorf("an order that differs without a reason: %+v", r)
	}
	odd := pages("news", "Read this!", 1)
	if r := run(odd); len(r) != 0 {
		t.Errorf("one odd page was enough: %+v", r)
	}
	changed := pages("news", "Read this!", 6)
	r := run(changed)
	if len(r) != 1 || r[0].Shape != Shape(changed[0].URL) || r[0].Site != "s.example" {
		t.Fatalf("after the change: %+v", r)
	}
	if v := title(r, changed[2]); v != "Story 2" {
		t.Errorf("title %v", v)
	}
	if v := title(nil, changed[2]); v != "Read this!" {
		t.Errorf("as written: %v", v)
	}
	if v := title(r, pages("blog", "Blog", 1)[0]); v != "Blog" {
		t.Errorf("another kind of page has title %v", v)
	}

	var all []model.Belief
	for _, b := range known {
		all = append(all, b)
	}
	if f := stale(spec, all, fit); len(f) != 1 || !strings.Contains(f[0].Problem, "css h1, no longer fits") {
		t.Errorf("findings %+v", f)
	}

	// What a reviewer says counts for more than what the others say.
	clear(known)
	var fixes []Correction
	for _, s := range changed {
		fixes = append(fixes, Correction{URL: s.URL, Extractor: "story", Prop: "title", Now: "Read this!"})
	}
	if r := run(append(changed, changed...), fixes...); len(r) != 0 {
		t.Errorf("against the reviewer: %+v", r)
	}
}
