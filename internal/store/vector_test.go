package store

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"testing"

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
		save func(context.Context, []model.Unembedded, [][]float32) error
	}{
		{func() ([]model.Unembedded, error) { return s.PatternsToEmbed(ctx, 7) }, func(ctx context.Context, l []model.Unembedded, v [][]float32) error {
			return s.SetPatternVectors(ctx, e.Name(), l, v)
		}},
		{func() ([]model.Unembedded, error) { return s.DomainsToEmbed(ctx, 7, 0) }, s.SetDomainVectors},
		{func() ([]model.Unembedded, error) { return s.TypesToEmbed(ctx) }, s.SetTypeVectors},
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
			if err := k.save(ctx, rows, v); err != nil {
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
			if _, err := s.SaveJob(ctx, model.Spec{Name: d, Title: strings.Join(titles, ". "), Domains: []string{d}, StartURLs: []string{"https://www." + d + "/"}}, 0, ""); err != nil {
				t.Fatal(err)
			}
			if err := s.PutJob(ctx, model.Job{ID: runID(d), Spec: model.Spec{Name: d}, State: model.Completed, Revision: 1}); err != nil {
				t.Fatal(err)
			}
		}
		if err := s.PutReport(ctx, model.Report{Job: runID("bank.example"), Shapes: []model.Shape{
			{Pattern: "^/tag/[^/?]+$", Example: "https://www.bank.example/tag/bonds", Pages: 9},
			{Pattern: `^/\d+$`, Example: "https://www.bank.example/1", Pages: 3, Items: 3}, {Example: "https://www.bank.example/", Pages: 1},
		}}, 5); err != nil {
			t.Fatal(err)
		}
		name := embedAll(t, s)

		site, err := s.Site(ctx, "bank.example", 5)
		if err != nil || !slices.Equal(site.Jobs, []string{"bank.example"}) || len(site.Patterns) != 2 || len(site.Similar) == 0 || site.Similar[0].Name != "money.example" {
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
		waiting := func() int {
			t.Helper()
			l, err := s.DomainsToEmbed(ctx, 100, 0)
			if err != nil {
				t.Fatal(err)
			}
			return len(l)
		}
		if n := waiting(); n != 3 {
			t.Errorf("%d sites to make again", n)
		}
		embedAll(t, s)

		// So does the end of a run, for its sites and the types that it looks for.
		if n := waiting(); n != 0 {
			t.Errorf("%d sites wait", n)
		}
		spec := model.Spec{Name: "bank.example", Extractors: []model.Extractor{{Name: "article"}, {Name: "x", ItemType: "price"}}}
		for i, state := range []model.State{model.Running, model.Completed, model.Completed} {
			if err := s.PutJob(ctx, model.Job{ID: runID("bank again"), Spec: spec, State: state, Revision: uint64(i + 1)}); err != nil {
				t.Fatal(err)
			}
			kinds, err := s.TypesToEmbed(ctx)
			if n := waiting(); err != nil || n != min(i, 1) || len(kinds) != 2*min(i, 1) {
				t.Errorf("%d sites and %d types wait when the run is %s, %v", n, len(kinds), state, err)
			}
		}
		embedAll(t, s)
		if err := s.DeleteJob(ctx, runID("bank again")); err != nil {
			t.Fatal(err)
		}

		// A site goes with its last job.
		if err := s.DeleteJob(ctx, runID("goal.example")); err != nil {
			t.Fatal(err)
		}
		if err := forget(s, ctx, "goal.example"); err != nil {
			t.Fatal(err)
		}
		if err := forget(s, ctx, "money.example"); err != nil {
			t.Fatal(err)
		}
		if l, err := s.Sites(ctx, "", "", "", 10); err != nil || len(l) != 1 {
			t.Errorf("sites left = %v, %v", l, err)
		}

		// The rest of the tests start without any of it.
		for _, d := range []string{"bank.example", "money.example"} {
			if err := s.DeleteJob(ctx, runID(d)); err != nil {
				t.Fatal(err)
			}
		}
		if err := forget(s, ctx, "bank.example"); err != nil {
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
	rows := make([]Domain, n)
	for i := range rows {
		v[i%384]++
		rows[i] = Domain{Name: fmt.Sprint(i, ".example"), Vector: blob(embed.Unit(v))}
	}
	if err := s.db.CreateInBatches(rows, 500).Error; err != nil {
		b.Fatal(err)
	}
	for b.Loop() {
		if _, err := s.Site(b.Context(), "7.example", 10); err != nil {
			b.Fatal(err)
		}
	}
}

// testCorrections changes an extractor many times over.
func testCorrections(t *testing.T, s *Store) {
	ctx := t.Context()
	css := func(v string) []model.Step { return []model.Step{{Kind: "css", Value: v}} }
	never := model.Extractor{Name: "never", Props: []model.Prop{{Name: "title", Selectors: css("h2")}}}
	spec := model.Spec{Name: "fixed", StartURLs: []string{"https://fixed.example/"}, Extractors: []model.Extractor{{Name: "story", Props: []model.Prop{{Name: "title", Selectors: css("h1")}, {Name: "author", Selectors: css(".by")}}}, never}}
	j, err := s.SaveJob(ctx, spec, 0, "")
	if err != nil {
		t.Fatal(err)
	}
	list := func() []model.Correction {
		t.Helper()
		l, err := s.Corrections(ctx, j.ID, 100)
		if err != nil {
			t.Fatal(err)
		}
		return l
	}
	if l := list(); len(l) != 0 {
		t.Errorf("a new job was corrected: %+v", l)
	}
	for n := range kept + 3 {
		spec.Extractors[0].Props[0].Selectors = css(fmt.Sprintf(".t%d", n))
		if _, err := s.SaveJob(ctx, spec, 0, model.ByAgent); err != nil {
			t.Fatal(err)
		}
	}
	spec.Extractors[0].Props = spec.Extractors[0].Props[:1]
	if _, err := s.SaveJob(ctx, spec, 0, ""); err != nil {
		t.Fatal(err)
	}
	l := list()
	if len(l) != kept+1 {
		t.Fatalf("%d corrections are kept", len(l))
	}
	if x := l[0]; x.Extractor != "story" || x.Prop != "author" || x.Was == nil || x.Now != nil || x.By != "" {
		t.Errorf("a prop that was taken away: %+v", x)
	}
	if x := l[1]; x.Prop != "title" || x.By != model.ByAgent || !strings.Contains(fmt.Sprint(x.Now), fmt.Sprintf(".t%d", kept+2)) || !strings.Contains(fmt.Sprint(x.Was), fmt.Sprintf(".t%d", kept+1)) {
		t.Errorf("the latest: %+v", x)
	}
	if err := forget(s, ctx, "fixed"); err != nil {
		t.Fatal(err)
	}
	var left int64
	if err := s.db.Model(&Correction{}).Where("field <> 'name'").Count(&left).Error; err != nil || left != 0 {
		t.Errorf("%d corrections of a deleted job, %v", left, err)
	}
}

// testRevert undoes changes of all kinds.
func testRevert(t *testing.T, s *Store) {
	ctx := t.Context()
	css := func(v string) []model.Step { return []model.Step{{Kind: "css", Value: v}} }
	first := func() model.Spec {
		return model.Spec{
			Name: "undone", Title: "Undone", StartURLs: []string{"https://undone.example/"}, Topics: []string{"sport"},
			Rules: []model.Rule{{Allow: []string{"^/a/"}, Extractors: []string{"story", "person"}}},
			Extractors: []model.Extractor{
				{Name: "story", Unique: []string{"title"}, Props: []model.Prop{{Name: "title", Selectors: css("h1")}, {Name: "author", Selectors: css(".by")}}},
				{Name: "person", Props: []model.Prop{{Name: "name", Selectors: css("h2")}}},
			},
		}
	}
	text := func() string {
		t.Helper()
		j, err := s.SavedJob(ctx, "undone")
		if err != nil {
			t.Fatal(err)
		}
		return written(lean(j.Spec))
	}
	save := func(spec model.Spec, by string) model.SavedJob {
		t.Helper()
		j, err := s.SaveJob(ctx, spec, 0, by)
		if err != nil {
			t.Fatal(err)
		}
		return j
	}
	var before, left int64
	if err := s.db.Model(&Correction{}).Count(&before).Error; err != nil {
		t.Fatal(err)
	}
	j := save(first(), "")
	was := text()
	if j = save(first(), ""); j.Revision != 1 {
		t.Errorf("the same spec is revision %d", j.Revision)
	}
	if _, err := s.Revert(ctx, "undone"); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("nothing to undo: %v", err)
	}
	for what, change := range map[string]func(*model.Spec){
		"the rules":            func(x *model.Spec) { x.Rules[0].Deny = []string{"^/tag/"} },
		"the title and topics": func(x *model.Spec) { x.Title, x.Topics = "", nil },
		"the settings":         func(x *model.Spec) { x.Settings = &model.Settings{PageLimit: new(7)} },
		"a prop":               func(x *model.Spec) { x.Extractors[0].Props[0].Selectors = css("h3") },
		"a prop less":          func(x *model.Spec) { x.Extractors[0].Props = x.Extractors[0].Props[:1] },
		"a prop more": func(x *model.Spec) {
			x.Extractors[1].Props = append(x.Extractors[1].Props, model.Prop{Name: "job", Selectors: css("i")})
		},
		"what is unique":    func(x *model.Spec) { x.Extractors[0].Unique = nil },
		"an extractor less": func(x *model.Spec) { x.Extractors, x.Rules[0].Extractors = x.Extractors[:1], []string{"story"} },
		"an extractor more": func(x *model.Spec) {
			x.Rules[0].Extractors = append(x.Rules[0].Extractors, "more")
			x.Extractors = append(x.Extractors, model.Extractor{Name: "more", Props: []model.Prop{{Name: "a", Selectors: css("a")}}})
		},
		"an extractor and more": func(x *model.Spec) { x.Extractors[1].Props[0].Selectors, x.Rules[0].Allow = css("b"), nil },
	} {
		spec := first()
		change(&spec)
		save(spec, model.ByAgent)
		now := text()
		if now == was {
			t.Errorf("%s: nothing changed", what)
		}
		if _, err := s.Revert(ctx, "undone"); err != nil || text() != was {
			t.Errorf("%s: %v\n%s\nwas\n%s", what, err, text(), was)
		}
		if _, err := s.Revert(ctx, "undone"); err != nil || text() != now {
			t.Errorf("%s, undone twice: %v\n%s\nwas\n%s", what, err, text(), now)
		}
		save(first(), "")
	}
	if err := forget(s, ctx, "undone"); err != nil {
		t.Fatal(err)
	}
	if err := s.db.Model(&Correction{}).Count(&left).Error; err != nil || left != before {
		t.Errorf("%d corrections of a deleted job, %v", left-before, err)
	}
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
	add, err := model.DecodeTypes("t", []byte("type \"paint\" {\n  prop \"colour\" {\n    required = true\n    values = [\"blue\"]\n  }\n}"))
	fail(err)
	fail(s.SaveTypes(ctx, add, model.ByAgent))
	all, err := s.Types(ctx)
	fail(err)
	if i := slices.IndexFunc(all, func(x model.SavedType) bool { return x.Name == "paint" }); len(all) != 39 || i < 0 {
		t.Errorf("types = %+v", all)
	}
	embedAll(t, s)
	var with int64
	fail(s.db.Model(&ItemType{}).Where(embedded).Count(&with).Error)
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
	css := func(prop string) model.Step { return model.Step{Prop: prop, Kind: "css", Value: "b"} }
	fail(s.SaveLibrary(ctx, model.Library{Selectors: []model.SelectorSet{{Name: "paints", Selectors: []model.Step{css("colour")}}}}))
	painter.Extractors = []model.Extractor{{Name: "x", ItemType: "paint", Use: []string{"paints"}}}
	saved, err := s.SaveJob(ctx, painter, 0, "")
	fail(err)
	if err := s.SaveLibrary(ctx, model.Library{Selectors: []model.SelectorSet{{Name: "paints", Selectors: []model.Step{css("size")}}}}); model.AsError(err).Kind != model.KindConflict || !strings.Contains(err.Error(), "painter") {
		t.Errorf("shared selectors that a job cannot use: %v", err)
	}
	wrong := painter
	wrong.Extractors = []model.Extractor{{Name: "x", ItemType: "paint", Props: []model.Prop{{Name: "size", Selectors: []model.Step{{Kind: "css", Value: "b"}}}}}}
	if _, err := s.SaveJob(ctx, wrong, 0, ""); err == nil || !strings.Contains(err.Error(), `no property "size"`) {
		t.Errorf("a property that is not there: %v", err)
	}
	if err := s.SaveJobs(ctx, []model.Spec{wrong}); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("among many: %v", err)
	}

	// A run of it is stored all the same.
	fail(s.PutJob(ctx, model.Job{ID: runID("paint1"), Spec: wrong, Source: string(model.EncodeSpec(wrong)), State: model.Completed, Revision: 1}))
	if j, err := s.SavedJob(ctx, "painter"); err != nil || j.Revision != saved.Revision {
		t.Errorf("revision %d, %v", j.Revision, err)
	}
	if _, err := s.Job(ctx, runID("paint1")); err != nil {
		t.Error(err)
	}
	fail(s.DeleteJob(ctx, runID("paint1")))
	fail(forget(s, ctx, "painter"))
	fail(s.DeleteShared(ctx, model.SharedSelectors, "paints"))
	fail(s.DeleteType(ctx, "paint"))
	fail(forget(s, ctx, "typed"))
}

// filled gives every prop a selector, as a job needs to be saved.
func filled(s *model.Spec) {
	for _, e := range s.Extractors {
		for i := range e.Props {
			if len(e.Props[i].Selectors) == 0 {
				e.Props[i].Selectors = []model.Step{{Kind: "css", Value: "b"}}
			}
		}
	}
}
