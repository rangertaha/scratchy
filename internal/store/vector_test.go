package store

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// embedAll does what the embedder service does until nothing waits.
func embedAll(t *testing.T, s *Store) string {
	t.Helper()
	ctx := t.Context()
	e, err := embed.Open(&config.Backend{Type: "builtin"})
	if err != nil {
		t.Fatal(err)
	}
	if err := s.Embedded(ctx, e.Name()); err != nil {
		t.Fatal(err)
	}
	for _, k := range []struct {
		list func() ([]model.Unembedded, error)
		save func(context.Context, string, []model.Unembedded, [][]float32) error
	}{
		{func() ([]model.Unembedded, error) { return s.ItemsToEmbed(ctx, 7) }, s.SetItemVectors},
		{func() ([]model.Unembedded, error) { return s.PatternsToEmbed(ctx, 7) }, s.SetPatternVectors},
		{func() ([]model.Unembedded, error) { return s.DomainsToEmbed(ctx, 7, 0) }, s.SetDomainVectors},
		{func() ([]model.Unembedded, error) { return s.TypesToEmbed(ctx, e.Name()) }, s.SetTypeVectors},
	} {
		for n := 0; ; n++ {
			rows, err := k.list()
			if err != nil {
				t.Fatal(err)
			}
			if len(rows) == 0 {
				break
			}
			if n > 50 {
				t.Fatal("the same rows come again and again")
			}
			texts := make([]string, len(rows))
			for i, r := range rows {
				texts[i] = r.Text
			}
			v, _ := e.Embed(ctx, texts, false)
			if err := k.save(ctx, e.Name(), rows, v); err != nil {
				t.Fatal(err)
			}
		}
	}
	return e.Name()
}

func vectors(t *testing.T, s *Store) {
	{
		ctx := t.Context()
		topics := map[string][]string{
			"bank.example":  {"Central bank raises interest rates", "Inflation slows as interest rates bite", "Bond yields fall after the bank decision"},
			"money.example": {"What higher interest rates mean for savers", "The bank leaves interest rates alone", "Inflation and your savings"},
			"goal.example":  {"Striker scores twice in the cup final", "The cup final goes to penalties", "Goalkeeper signs for a new club"},
		}
		for d, titles := range topics {
			if _, err := s.SaveJob(ctx, model.Spec{Name: d, Title: d, Domains: []string{d}, StartURLs: []string{"https://www." + d + "/"}}, 0, ""); err != nil {
				t.Fatal(err)
			}
			if err := s.PutJob(ctx, model.Job{ID: "run-" + d, Spec: model.Spec{Name: d}, State: model.Completed, Revision: 1}); err != nil {
				t.Fatal(err)
			}
			for i, title := range titles {
				for run := range 2 { // two runs read the same page
					if err := s.AddItems(ctx, []model.Record{{ID: fmt.Sprint(d, i, run), Job: "run-" + d, Item: "article", URL: fmt.Sprintf("https://www.%s/%d", d, i), FetchedAt: time.Now(), Data: map[string]any{"title": title}}}); err != nil {
						t.Fatal(err)
					}
				}
			}
		}
		if err := s.PutReport(ctx, model.Report{Job: "run-bank.example", Shapes: []model.Shape{
			{Pattern: "^/tag/[^/?]+$", Example: "https://www.bank.example/tag/bonds", Pages: 9},
			{Pattern: `^/\d+$`, Example: "https://www.bank.example/1", Pages: 3, Items: 3}, {Example: "https://www.bank.example/", Pages: 1},
		}}, 5); err != nil {
			t.Fatal(err)
		}
		name := embedAll(t, s)

		find := func(text, extractor, domain string) []model.Hit {
			t.Helper()
			e, _ := embed.Open(&config.Backend{Type: "builtin"})
			v, _ := e.Embed(ctx, []string{text}, true)
			l, err := s.SearchItems(ctx, name, v[0], extractor, domain, 4)
			if err != nil {
				t.Fatal(err)
			}
			return l
		}
		hits := find("interest rates of the central bank", "", "")
		if len(hits) != 4 || hits[0].Data["title"] != "Central bank raises interest rates" || hits[0].Score < hits[3].Score || hits[1].URL == hits[0].URL {
			t.Errorf("hits = %+v", hits)
		}
		if l := find("cup final", "article", "bank.example"); slices.ContainsFunc(l, func(h model.Hit) bool { return h.Job != "run-bank.example" }) {
			t.Errorf("of one site: %+v", l)
		}
		if l := find("cup final", "person", ""); len(l) != 0 {
			t.Errorf("of another extractor: %+v", l)
		}

		site, err := s.Site(ctx, "bank.example", 5)
		if err != nil || site.Items != 6 || !slices.Equal(site.Jobs, []string{"bank.example"}) || len(site.Patterns) != 2 || len(site.Similar) == 0 || site.Similar[0].Name != "money.example" {
			t.Errorf("site = %+v, %v", site, err)
		}
		if l, err := s.Sites(ctx, "ex_mple", "", "", 10); err != nil || len(l) != 0 {
			t.Errorf("_ is taken for any letter: %v, %v", l, err)
		}
		if l, err := s.Sites(ctx, "", "bank.example", "", 10); err != nil || len(l) != 2 {
			t.Errorf("sites = %v, %v", l, err)
		}
		e, _ := embed.Open(&config.Backend{Type: "builtin"})
		v, _ := e.Embed(ctx, []string{weburl.URLText("https://other.example/tags/x?page=2")}, true)
		like, err := s.SimilarPatterns(ctx, name, v[0], "other.example", 5)
		if err != nil || len(like) != 1 || like[0].Domain != "bank.example" || like[0].Pages != 9 {
			t.Errorf("patterns = %+v, %v", like, err)
		}

		// Another model starts over.
		if err := s.Embedded(ctx, "other"); err != nil {
			t.Fatal(err)
		}
		if l, err := s.ItemsToEmbed(ctx, 100); err != nil || len(l) != 18 {
			t.Errorf("%d items to make again, %v", len(l), err)
		}
		embedAll(t, s)

		// A site goes with its last job and item.
		if err := s.DeleteJob(ctx, "run-goal.example"); err != nil {
			t.Fatal(err)
		}
		if err := s.DeleteSaved(ctx, "goal.example"); err != nil {
			t.Fatal(err)
		}
		if err := s.DeleteSaved(ctx, "money.example"); err != nil {
			t.Fatal(err)
		}
		if l, err := s.Sites(ctx, "", "", "", 10); err != nil || len(l) != 2 {
			t.Errorf("sites left = %v, %v", l, err)
		}

		// The rest of the tests start without any of it.
		for _, d := range []string{"bank.example", "money.example"} {
			if err := s.DeleteJob(ctx, "run-"+d); err != nil {
				t.Fatal(err)
			}
		}
		if err := s.DeleteSaved(ctx, "bank.example"); err != nil {
			t.Fatal(err)
		}
	}
}

func TestPatternText(t *testing.T) {
	for in, want := range map[string]string{
		`^/tag/[^/?]+$`: "tag", `^/\d+/\d+/story-[^/?]+\.html$`: "story html", `^/\d+$`: "", `^/search\?q=[^&]*&page=[^&]*$`: "search q page",
	} {
		if got := weburl.PatternText(in); got != want {
			t.Errorf("%s = %q, want %q", in, got, want)
		}
	}
}

func BenchmarkNearest(b *testing.B) {
	s, err := Open(&config.Backend{Type: "sqlite"}, b.TempDir())
	if err != nil {
		b.Fatal(err)
	}
	defer func() { _ = s.Close() }()
	v := make([]float32, 384)
	const n = 50000
	rows := make([]itemRow, n)
	for i := range rows {
		v[i%384]++
		rows[i] = itemRow{UID: fmt.Sprint(i), Job: "j", Item: "a", URL: "u", Data: `{"body":"` + fmt.Sprintf("%02000d", i) + `"}`, Embedding: "m", Vector: blob(embed.Unit(v))}
	}
	if err := s.db.CreateInBatches(rows, 500).Error; err != nil {
		b.Fatal(err)
	}
	for b.Loop() {
		if _, err := s.SearchItems(b.Context(), "m", embed.Unit(v), "", "", 10); err != nil {
			b.Fatal(err)
		}
	}
}

func reviews(t *testing.T, s *Store) {
	ctx := t.Context()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	spec := model.Spec{Name: "rev", StartURLs: []string{"https://rev.example/"}, Domains: []string{"rev.example"}, Extractors: []model.Extractor{{Name: "asset", Props: []model.Prop{
		{Name: "name", Required: true}, {Name: "price", Type: "number"}, {Name: "date", Type: "date"}, {Name: "tags", Type: "list(string)"},
	}}}}
	filled(&spec)
	_, err := s.SaveJob(ctx, spec, 0, "")
	fail(err)
	add := func(run string) uint64 {
		t.Helper()
		fail(s.PutJob(ctx, model.Job{ID: run, Spec: spec, State: model.Completed, Revision: 1}))
		fail(s.AddItems(ctx, []model.Record{{ID: "rev-" + run, Job: run, Item: "asset", URL: "https://rev.example/a", FetchedAt: time.Now(), Data: map[string]any{"name": "McDonald", "price": 2.5, "tags": []any{"x"}}}}))
		l, err := s.Items(ctx, run, "", 0, 5)
		fail(err)
		if len(l) != 1 {
			t.Fatalf("%d items", len(l))
		}
		return l[0].Seq
	}
	seq := add("rev1")
	queue := func() int {
		t.Helper()
		l, err := s.ToReview(ctx, model.ReviewFilter{Job: "rev", Domain: "rev.example", Item: "asset", Limit: 10})
		fail(err)
		return len(l)
	}
	if queue() != 1 {
		t.Error("the item is not up for review")
	}
	for _, bad := range []model.Review{
		{}, {Status: "fine"}, {Values: map[string]any{"nme": "x"}}, {Values: map[string]any{"name": nil}}, {Values: map[string]any{"price": "cheap"}}, {Values: map[string]any{"tags": "x"}},
	} {
		if _, err := s.Review(ctx, seq, bad, ""); model.AsError(err).Kind != model.KindInvalid {
			t.Errorf("%+v: %v", bad, err)
		}
	}
	if _, err := s.Review(ctx, 1<<40, model.Review{Status: model.Valid}, ""); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("no such item: %v", err)
	}
	got, err := s.Review(ctx, seq, model.Review{Values: map[string]any{"name": "McDonald's!", "price": "1,250.5", "date": "2026-12-24", "tags": nil}}, Agent)
	fail(err)
	if got.Data["price"] != 1250.5 || got.Data["date"] != "2026-12-24T00:00:00Z" || got.Data["tags"] != nil || got.Status != model.Valid || got.ReviewedBy != Agent || len(got.Corrections) != 4 || got.Types["price"] != "number" {
		t.Errorf("%+v", got)
	}
	// A person goes over it; what the page gave stays on record.
	got, err = s.Review(ctx, seq, model.Review{Values: map[string]any{"name": "McDonald's", "price": 2.5}}, "")
	fail(err)
	if i := slices.IndexFunc(got.Corrections, func(c model.Correction) bool { return c.Prop == "name" }); len(got.Corrections) != 3 || i < 0 || got.Corrections[i].Was != "McDonald" {
		t.Errorf("%+v", got.Corrections)
	}
	if _, err := s.Review(ctx, seq, model.Review{Status: model.Bad}, Agent); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("an agent overruled a person: %v", err)
	}
	if queue() != 0 {
		t.Error("a reviewed item is still up for review")
	}
	// The next run reads the same wrong values.
	next, err := s.Item(ctx, add("rev2"))
	fail(err)
	if next.Data["name"] != "McDonald's" || next.Data["price"] != 2.5 || next.Data["tags"] != nil {
		t.Errorf("the next run has %+v", next.Data)
	}
	fixes, err := s.CorrectionsOf(ctx, "rev2", 10)
	if err != nil || len(fixes) != 3 {
		t.Errorf("corrections = %+v, %v", fixes, err)
	}
	fail(s.Embedded(ctx, "builtin-1"))
	rows, err := s.ItemsToEmbed(ctx, 100)
	fail(err)
	_, err = s.Review(ctx, next.Seq, model.Review{Status: model.Bad}, "")
	fail(err)
	if l, err := s.ItemsOfJob(ctx, "rev2", 10); err != nil || len(l) != 1 || !l[0].Reviewed {
		t.Errorf("to learn from: %+v, %v", l, err)
	}
	fail(s.SetItemVectors(ctx, "builtin-1", rows, make([][]float32, len(rows)))) // made of the item before
	if l, err := s.ItemsToEmbed(ctx, 100); err != nil || len(l) != 1 {
		t.Errorf("%d items wait for a vector, %v", len(l), err)
	}
	for _, run := range []string{"rev1", "rev2"} {
		fail(s.DeleteJob(ctx, run))
	}
	fail(s.DeleteSaved(ctx, "rev"))
}

func itemTypes(t *testing.T, s *Store) {
	ctx := t.Context()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	spec := model.Spec{Name: "typed", StartURLs: []string{"https://typed.example/"}, Extractors: []model.Extractor{
		{Name: "story", Props: []model.Prop{{Name: "title"}, {Name: "published", Type: "date"}, {Name: "authors", Type: "list(string)"}}},
		{Name: "person", ItemType: "profile", Props: []model.Prop{{Name: "name"}}},
		{Name: "row", Props: []model.Prop{{Name: "symbol"}, {Name: "price", Type: "number"}, {Name: "date", Type: "date"}}},
		{Name: "other", Props: []model.Prop{{Name: "colour"}}},
	}}
	filled(&spec)
	_, err := s.SaveJob(ctx, spec, 0, "")
	fail(err)
	fail(s.PutJob(ctx, model.Job{ID: "typed1", Spec: spec, State: model.Completed, Revision: 1}))
	for i, x := range []struct {
		item string
		data map[string]any
	}{
		{"story", map[string]any{"title": "Rates rise", "published": "2026-12-24T00:00:00Z", "authors": []any{"Ann"}}},
		{"person", map[string]any{"job_title": "Editor"}},
		{"row", map[string]any{"symbol": "EURUSD", "price": 1.07, "date": "2026-12-24T00:00:00Z"}},
		{"other", map[string]any{"colour": "red"}},
	} {
		fail(s.AddItems(ctx, []model.Record{{ID: fmt.Sprint("typed", i), Job: "typed1", Item: x.item, URL: fmt.Sprintf("https://typed.example/%d", i), FetchedAt: time.Now(), Data: x.data}}))
	}
	classify := func() []model.Record {
		t.Helper()
		for {
			n, err := s.ClassifyItems(ctx, 3)
			fail(err)
			if n == 0 {
				break
			}
		}
		l, err := s.Items(ctx, "typed1", "", 0, 10)
		fail(err)
		return l
	}
	l := classify()
	for i, want := range [][2]string{{"article", ""}, {"profile", "no name"}, {"price", ""}, {"", ""}} {
		if l[i].Type != want[0] || l[i].Problems != want[1] {
			t.Errorf("%s is %q with %q, want %q", l[i].Item, l[i].Type, l[i].Problems, want)
		}
	}
	if q, err := s.ToReview(ctx, model.ReviewFilter{Problems: true, Type: "profile", Limit: 5}); err != nil || len(q) != 1 {
		t.Errorf("with problems: %+v, %v", q, err)
	}
	// A form made from the type can fill in what the extractor has no prop for.
	if got, err := s.Review(ctx, l[1].Seq, model.Review{Values: map[string]any{"name": "Ann Lee", "affiliation": "Example"}}, ""); err != nil || got.Types["same_as"] != "list(string)" {
		t.Errorf("%+v, %v", got, err)
	}
	if l = classify(); l[1].Problems != "" {
		t.Errorf("a corrected item still has %q", l[1].Problems)
	}
	// A new type is found among the items there are.
	add, err := model.DecodeTypes("t", []byte("type \"paint\" {\n  prop \"colour\" {\n    required = true\n    values = [\"blue\"]\n  }\n}"))
	fail(err)
	fail(s.SaveTypes(ctx, add, Agent))
	if l = classify(); l[3].Type != "paint" || l[3].Problems != "colour cannot be red" {
		t.Errorf("%+v", l[3])
	}
	if _, err := s.Review(ctx, l[3].Seq, model.Review{Values: map[string]any{"colour": "green"}}, ""); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("green: %v", err)
	}
	all, err := s.Types(ctx)
	fail(err)
	if i := slices.IndexFunc(all, func(x model.SavedType) bool { return x.Name == "paint" }); len(all) != 39 || i < 0 || all[i].Items != 1 || all[i].Problems != 1 {
		t.Errorf("types = %+v", all)
	}
	name := embedAll(t, s)
	var with int64
	fail(s.db.Model(&itemTypeRow{}).Where("vector IS NOT NULL AND embedding = ?", name).Count(&with).Error)
	if with != 39 {
		t.Errorf("%d types have a vector", with)
	}
	painter := model.Spec{Name: "painter", StartURLs: []string{"https://typed.example/"}, Extractors: []model.Extractor{{Name: "x", ItemType: "paint", Props: []model.Prop{{Name: "colour"}}}}}
	filled(&painter)
	_, err = s.SaveJob(ctx, painter, 0, "")
	fail(err)
	if l, err := s.Library(ctx, &painter); err != nil || len(l.Types) != 1 || l.Types[0].Name != "paint" {
		t.Errorf("library %+v, %v", l, err)
	}
	less := slices.Clone(add)
	less[0].Props = []model.TypeProp{{Name: "shade", Required: true}}
	for _, err := range []error{s.DeleteType(ctx, "paint"), s.SaveTypes(ctx, less, "")} {
		if model.AsError(err).Kind != model.KindConflict {
			t.Errorf("a type in use: %v", err)
		}
	}
	// Nothing is saved whose selectors fill no property of the type.
	css := func(prop string) model.Selector { return model.Selector{Prop: prop, Kind: "css", Value: "b"} }
	fail(s.SaveLibrary(ctx, model.Library{Selectors: []model.SelectorSet{{Name: "paints", Selectors: []model.Selector{css("colour")}}}}))
	painter.Extractors = []model.Extractor{{Name: "x", ItemType: "paint", Use: []string{"paints"}}}
	saved, err := s.SaveJob(ctx, painter, 0, "")
	fail(err)
	if err := s.SaveLibrary(ctx, model.Library{Selectors: []model.SelectorSet{{Name: "paints", Selectors: []model.Selector{css("size")}}}}); model.AsError(err).Kind != model.KindConflict || !strings.Contains(err.Error(), "painter") {
		t.Errorf("shared selectors that a job cannot use: %v", err)
	}
	wrong := painter
	wrong.Extractors = []model.Extractor{{Name: "x", ItemType: "paint", Props: []model.Prop{{Name: "size", Selectors: []model.Selector{{Kind: "css", Value: "b"}}}}}}
	if _, err := s.SaveJob(ctx, wrong, 0, ""); err == nil || !strings.Contains(err.Error(), `no property "size"`) {
		t.Errorf("a property that is not there: %v", err)
	}
	if err := s.SaveJobs(ctx, []model.Spec{wrong}); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("among many: %v", err)
	}
	if err := s.Learned(ctx, wrong, saved.Revision, true, nil, nil); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("from the analyzer: %v", err)
	}
	// A run of it is stored all the same.
	fail(s.PutJob(ctx, model.Job{ID: "paint1", Spec: wrong, Source: string(model.EncodeSpec(wrong)), State: model.Completed, Revision: 1}))
	if j, err := s.SavedJob(ctx, "painter"); err != nil || j.Revision != saved.Revision {
		t.Errorf("revision %d, %v", j.Revision, err)
	}
	if _, err := s.Job(ctx, "paint1"); err != nil {
		t.Error(err)
	}
	fail(s.DeleteJob(ctx, "paint1"))
	fail(s.DeleteSaved(ctx, "painter"))
	fail(s.DeleteShared(ctx, model.SharedSelectors, "paints"))
	fail(s.DeleteType(ctx, "paint"))
	if l = classify(); l[3].Type != "" || l[3].Problems != "" {
		t.Errorf("%+v", l[3])
	}
	fail(s.DeleteJob(ctx, "typed1"))
	fail(s.DeleteSaved(ctx, "typed"))
}

// filled gives every prop a selector, as a job needs to be saved.
func filled(s *model.Spec) {
	for _, e := range s.Extractors {
		for i := range e.Props {
			if len(e.Props[i].Selectors) == 0 {
				e.Props[i].Selectors = []model.Selector{{Kind: "css", Value: "b"}}
			}
		}
	}
}
