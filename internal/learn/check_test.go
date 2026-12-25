package learn

import (
	"fmt"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestDiagnose(t *testing.T) {
	css := []model.Selector{{Kind: "css", Value: "b"}}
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
	found, err := Diagnose(spec, shared, run, items, types, nil, model.Statistical{})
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

	// A good run has nothing wrong with it.
	spec.Rules[0].Extractors, spec.Extractors = []string{"article"}, spec.Extractors[:1]
	for i := range items {
		items[i].Data["title"] = fmt.Sprint("Story ", i)
	}
	run.Report = &model.Report{Fetches: 9, Statuses: map[string]int{"200": 9}, Items: map[string]*model.ItemReport{"article": {Accepted: 8, Filled: map[string]int{"title": 8, "published": 8, "author": 8}}}}
	if found, err = Diagnose(spec, shared, run, items, types, nil, model.Statistical{}); err != nil || len(found) != 0 {
		t.Errorf("%+v, %v", found, err)
	}
}
