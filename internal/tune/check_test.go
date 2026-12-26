package tune

import (
	"fmt"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestDiagnose(t *testing.T) {
	css := []model.Step{{Kind: "css", Value: "b"}}
	spec := model.Spec{Name: "s", StartURLs: []string{"https://s.example/"}, Rules: []model.Rule{{Extractors: []string{"article", "asset"}}},
		Extractors: []model.Extractor{
			{Name: "article", ItemType: "article", Props: []model.Prop{{Name: "title", Selectors: css}, {Name: "published", Selectors: css}, {Name: "author", Selectors: css}}},
			{Name: "asset", ItemType: "asset", Props: []model.Prop{{Name: "name", Selectors: css}, {Name: "symbol", Selectors: css}}},
		}}
	types, err := model.FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	types[0].Props = append(types[0].Props, model.TypeProp{Name: "author"})
	for i := range types[0].Props {
		if types[0].Props[i].Name == "published" {
			types[0].Props[i].Type = "date"
		}
	}
	for i, p := range types[0].Props {
		if p.Name == "author" && i < len(types[0].Props)-1 {
			types[0].Props = types[0].Props[:len(types[0].Props)-1]
		}
	}
	shared := func(*model.Spec) (model.Library, error) { return model.Library{Types: types}, nil }
	var items []model.Record
	for i := range 8 {
		items = append(items, model.Record{Item: "article", URL: fmt.Sprintf("https://s.example/a/%d", i), Data: map[string]any{"title": "The Site", "published": "2026-01-02T10:00:00Z"}})
	}
	run := model.JobView{Job: model.Job{State: model.Completed}, Report: &model.Report{Fetches: 40, Statuses: map[string]int{"200": 30, "403": 10},
		Items:  map[string]*model.ItemReport{"article": {Accepted: 8, Rejected: 8, Reasons: map[string]int{"no title": 8}, Filled: map[string]int{"title": 8, "published": 8}}},
		Shapes: []model.Shape{{Pattern: "^/tag/", Example: "https://s.example/tag/x", Pages: 12}, {Pattern: "^/a/", Example: "https://s.example/a/1", Pages: 8, Items: 8}}}}
	found, err := Diagnose(spec, shared, run, items, types)
	if err != nil {
		t.Fatal(err)
	}
	var all strings.Builder
	for _, f := range found {
		fmt.Fprintf(&all, "%s %s.%s: %s %v\n", f.Severity, f.Extractor, f.Prop, f.Problem, f.Examples)
		if f.Fix == "" {
			t.Errorf("no fix for %+v", f)
		}
	}
	for _, want := range []string{
		"error .: the site refused 10 of 40", "error article.title: 8 of 16 records were dropped", `error article.title: all 8 items say the same: "The Site"`,
		"error asset.: nothing was extracted", "warning article.author: found in 0 of 16", "warning .: 12 pages like ^/tag/ gave no item",
	} {
		if !strings.Contains(all.String(), want) {
			t.Errorf("no %q in\n%s", want, all.String())
		}
	}

	// All articles may be of one type, and what is never found is worth a look.
	known := spec
	known.Rules, known.Extractors = []model.Rule{{Extractor: "article"}}, []model.Extractor{{Name: "article", ItemType: "article", Extends: "article", Props: []model.Prop{{Name: "type", Required: true}}}}
	whole := run
	whole.Report = &model.Report{Fetches: 9, Items: map[string]*model.ItemReport{"article": {Accepted: 8, Filled: map[string]int{"title": 8, "url": 8, "type": 8, "published": 8, "body": 0}}}}
	for i := range items {
		items[i].Data = map[string]any{"title": fmt.Sprint("Story ", i), "url": items[i].URL, "type": "NewsArticle", "published": "2026-01-02T10:00:00Z"}
	}
	if found, err = Diagnose(known, shared, whole, items, types); err != nil || len(found) != 1 || found[0].Severity != model.Warning || !strings.Contains(found[0].Problem, "body") || len(found[0].Examples) == 0 {
		t.Errorf("%+v, %v", found, err)
	}

	// A good run has nothing wrong with it.
	spec.Rules[0].Extractors, spec.Extractors = []string{"article"}, spec.Extractors[:1]
	for i := range items {
		items[i].Data["title"] = fmt.Sprint("Story ", i)
	}
	run.Report = &model.Report{Fetches: 9, Statuses: map[string]int{"200": 9}, Items: map[string]*model.ItemReport{"article": {Accepted: 8, Filled: map[string]int{"title": 8, "published": 8, "author": 8}}}}
	if found, err = Diagnose(spec, shared, run, items, types); err != nil || len(found) != 0 {
		t.Errorf("%+v, %v", found, err)
	}
}

func TestAlso(t *testing.T) {
	it := &model.ItemReport{Accepted: 10, Rejected: 10, Filled: map[string]int{"name": 20, "price": 14, "sku": 18, "brand": 10}}
	if got := strings.Join(also(it, 10, "price"), " "); got != "name sku" {
		t.Errorf("what records without a price have: %q", got)
	}
}

func TestTypedList(t *testing.T) {
	if v, err := typed(model.Prop{Name: "tags", Type: "list(string)"}, "a"); err == nil {
		t.Errorf("a list was corrected to %v", v)
	}
	if v, err := typed(model.Prop{Name: "price", Type: "number"}, "4.5"); err != nil || v != 4.5 {
		t.Errorf("a number: %v, %v", v, err)
	}
}

func TestExtra(t *testing.T) {
	own := &model.Spec{Extractors: []model.Extractor{{Name: "offer"}}}
	d := diagnosis{report: &model.Report{Items: map[string]*model.ItemReport{"recipe": {Accepted: 3}}}}
	for _, c := range []struct {
		name  string
		rules [][]string
		want  bool
	}{
		{"comment", [][]string{{"recipe", "comment"}}, true},
		{"offer", [][]string{{"recipe", "offer"}}, false}, // the job has it for a reason
		{"comment", [][]string{{"comment"}}, false},
		{"comment", [][]string{{"recipe", "comment"}, {"comment"}}, false},
	} {
		d.full.Rules = nil
		for _, r := range c.rules {
			d.full.Rules = append(d.full.Rules, model.Rule{Extractors: r})
		}
		if got := d.extra(c.name, own); got != c.want {
			t.Errorf("%s in %v: %t", c.name, c.rules, got)
		}
	}
}
