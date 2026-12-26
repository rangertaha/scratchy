package store

import (
	"context"
	"errors"
	"fmt"
	"hash/fnv"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
)

func block(t *testing.T, src string) *config.Backend {
	t.Helper()
	var c struct {
		Database *config.Backend `hcl:"database,block"`
	}
	if err := hclsimple.Decode("t.hcl", []byte(src), nil, &c); err != nil {
		t.Fatal(err)
	}
	return c.Database
}

func TestSQLite(t *testing.T) {
	check(t, block(t, `database "sqlite" {}`))
}

// TestPostgres runs when SCRATCHY_TEST_POSTGRES holds a database block.
func TestPostgres(t *testing.T) {
	src := os.Getenv("SCRATCHY_TEST_POSTGRES")
	if src == "" {
		t.Skip("SCRATCHY_TEST_POSTGRES is not set")
	}
	check(t, block(t, src))
}

func TestBadBlocks(t *testing.T) {
	for src, want := range map[string]string{
		`database "oracle" {}`:               "the databases are postgres, sqlite",
		`database "postgres" {}`:             "name",
		"database \"sqlite\" {\nhost = 1\n}": "host",
	} {
		if _, err := Open(block(t, src), t.TempDir()); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
}

// forget deletes a job.
func forget(s *Store, ctx context.Context, name string) error {
	_, err := s.DeleteSaved(ctx, name)
	return err
}

// runID makes the id of a run from a name.
func runID(name string) string {
	h := fnv.New64a()
	_, _ = h.Write([]byte(name))
	return model.ID(h.Sum64() >> 2)
}

func check(t *testing.T, cfg *config.Backend) {
	dir := t.TempDir()
	s, err := Open(cfg, dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = s.Close() }()
	again, err := Open(cfg, dir) // tables that exist are kept
	if err != nil {
		t.Fatal(err)
	}
	_ = again.Close()
	vectors(t, s)
	itemTypes(t, s)
	testCorrections(t, s)
	testRevert(t, s)
	testTopics(t, s)
	testRelations(t, s)
	testStale(t, s)
	testFirstTypes(t, s)
	testMeasure(t, s)

	ctx := context.Background()
	id := model.NewID()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	// Nothing is stored of a run that is not, and an old copy never replaces a new one.
	if err := s.PutStats(ctx, model.Stats{Job: id, Queued: 3}, 9); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("progress of a run that is not there: %v", err)
	}
	if l, err := s.Unknown(ctx, id, id); err != nil || !slices.Equal(l, []string{id}) {
		t.Errorf("unknown: %v, %v", l, err)
	}
	if _, err := s.Job(ctx, id); err == nil || model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("half a job: %v", err)
	}
	fail(s.PutJob(ctx, model.Job{ID: id, Spec: model.Spec{Name: "first" + id}, State: model.Completed, Revision: 5}))
	fail(s.PutStats(ctx, model.Stats{Job: id, Queued: 3}, 9))
	fail(s.PutStats(ctx, model.Stats{Job: id, Queued: 4}, 8))
	fail(s.PutJob(ctx, model.Job{ID: id, Spec: model.Spec{Name: "first" + id}, State: model.Running, Revision: 4}))
	j, err := s.Job(ctx, id)
	fail(err)
	if j.State != model.Completed || j.Stats == nil || j.Stats.Queued != 3 || j.Report != nil {
		t.Errorf("job = %+v", j)
	}
	if l, err := s.Jobs(ctx, "", 1); err != nil || len(l) != 1 || l[0].ID != id {
		t.Errorf("jobs = %v, %v", l, err)
	}
	atOnce(t, s)
	saved(t, s)
	library(t, s)
	fail(s.DeleteJob(ctx, id))
	fail(forget(s, ctx, "first"+id))
	if _, err := s.Job(ctx, id); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("after deletion: %v", err)
	}
}

// atOnce has several stores hear of new runs of new jobs at the same moment.
func atOnce(t *testing.T, s *Store) {
	ctx := t.Context()
	for n := range 10 {
		spec := model.Spec{Name: fmt.Sprint("at once ", n), StartURLs: []string{"https://once.example/"}, Domains: []string{"once.example"}}
		var wg sync.WaitGroup
		for i := range 4 {
			wg.Go(func() {
				j := model.Job{ID: runID(fmt.Sprint(spec.Name, i%2)), Spec: spec, Source: string(model.EncodeSpec(spec)), State: []model.State{model.Running, model.Completed}[i/2], Revision: uint64(1 + i/2)}
				if err := s.PutJob(ctx, j); err != nil {
					t.Error(err)
				}
			})
		}
		wg.Wait()
		if j, err := s.SavedJob(ctx, spec.Name); err != nil || j.Revision != 1 {
			t.Errorf("revision %d, %v", j.Revision, err)
		}
		for i := range 2 {
			id := runID(fmt.Sprint(spec.Name, i))
			if j, err := s.Job(ctx, id); err != nil || j.Revision != 2 {
				t.Errorf("run %d is at %d, %v", i, j.Revision, err)
			}
			if err := s.DeleteJob(ctx, id); err != nil {
				t.Error(err)
			}
		}
		if err := forget(s, ctx, spec.Name); err != nil {
			t.Error(err)
		}
	}
}

func saved(t *testing.T, s *Store) {
	t.Helper()
	ctx := t.Context()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	name := "Job_" + model.NewID()
	src := fmt.Sprintf(`job %q {
  title      = "One"
  topics     = ["tennis", "health", "health"]
  schedule   = "@every 1s"
  start_urls = ["https://a.test/"]
  place { country = "FR" }
  rule {
    id        = "all"
    extractor = "article"
  }
}`, name)
	spec, err := model.DecodeSpec("t", []byte(src))
	fail(err)
	j, err := s.SaveJob(ctx, spec, 0, "")
	fail(err)
	if j.Revision != 1 || !j.Enabled || j.Status != "idle" || j.Next == nil || j.Country != "FR" {
		t.Errorf("saved = %+v", j)
	}
	if j, err = s.SaveJob(ctx, spec, 0, ""); err != nil || j.Revision != 1 {
		t.Errorf("saved again unchanged: revision %d, %v", j.Revision, err)
	}
	spec.Title = "Two"
	if _, err := s.SaveJob(ctx, spec, 7, ""); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("saving over another's change: %v", err)
	}
	if j, err = s.SaveJob(ctx, spec, 1, ""); err != nil || j.Revision != 2 || j.Title != "Two" {
		t.Errorf("changed: %+v, %v", j, err)
	}
	for _, q := range []model.SavedQuery{{Text: strings.ToLower(name)}, {Text: name, Country: "fr", Topic: "health", Status: "idle", Enabled: new(true)}} {
		q.Limit = 10
		if l, err := s.SavedJobs(ctx, q); err != nil || len(l) != 1 {
			t.Errorf("%+v found %v, %v", q, l, err)
		}
	}
	if l, err := s.SavedJobs(ctx, model.SavedQuery{Text: strings.Replace(name, "_", "%", 1), Limit: 10}); err != nil || len(l) != 0 {
		t.Errorf("%% in a search is not a wildcard: %v, %v", l, err)
	}

	// Two instances look for what is due; one of them gets it.
	due := func() (mine []model.Claim) {
		t.Helper()
		for range 2 {
			cs, err := s.ClaimDue(ctx, 1000)
			fail(err)
			for _, c := range cs {
				if c.Spec.Name == name {
					mine = append(mine, c)
				}
			}
		}
		return mine
	}
	makeDue := func() {
		t.Helper()
		fail(s.db.Model(&Job{}).Where("name = ?", name).Update("next", 1).Error)
	}
	makeDue()
	got := due()
	if len(got) != 1 {
		t.Fatalf("claimed %d times", len(got))
	}
	run := model.Job{ID: got[0].Run, Spec: got[0].Spec, State: model.Running, Trigger: model.Scheduled, Created: time.Now(), Revision: 1}
	fail(s.PutJob(ctx, run))
	if v, err := s.SavedJob(ctx, name); err != nil || v.Status != "running" || v.Run != run.ID {
		t.Errorf("under way: %+v, %v", v, err)
	}
	if err := forget(s, ctx, name); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("deleted while it runs: %v", err)
	}
	run.State, run.Revision = model.Completed, 2
	for range 2 { // seen twice, counted once
		fail(s.PutJob(ctx, run))
	}
	if v, err := s.SavedJob(ctx, name); err != nil || v.Status != "idle" || v.RunsOK != 1 || v.Run != "" || v.Last == nil {
		t.Errorf("after a run: %+v, %v", v, err)
	}
	for i := range failLimit {
		makeDue()
		c := due()
		if len(c) != 1 {
			t.Fatalf("failure %d: claimed %d times", i, len(c))
		}
		fail(s.Refuse(ctx, c[0], errors.New("no")))
		if len(due()) != 0 {
			t.Fatal("a failed job ran again at once")
		}
	}
	if v, err := s.SavedJob(ctx, name); err != nil || v.Enabled || v.DisabledReason != "failed" || v.RunsBad != failLimit {
		t.Errorf("after many failures: %+v, %v", v, err)
	}
	if j, err = s.EnableJob(ctx, name, true); err != nil || !j.Enabled || j.DisabledReason != "" {
		t.Errorf("enabled: %+v, %v", j, err)
	}
	fail(forget(s, ctx, name))
	if _, err := s.SavedJob(ctx, name); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("after deletion: %v", err)
	}
}

// library shares patterns and extractors between jobs, many to many.
func library(t *testing.T, s *Store) {
	ctx := t.Context()
	n := model.NewID() // the database may have been used before
	decode := func(src string) model.Library {
		t.Helper()
		l, err := model.DecodeLibrary("l", []byte(strings.ReplaceAll(src, "NAME", n)))
		if err != nil {
			t.Fatal(err)
		}
		return l
	}
	if err := s.SaveLibrary(ctx, decode(`
patterns "tagsNAME" {
  match = ["^/tag/", "^/topic/"]
}
patterns "liveNAME" {
  match = ["^/live/"]
}
extractor "baseNAME" {
  prop "title" {
    required = true
    selector {
      kind  = "css"
      value = "h1"
    }
  }
}
selectors "bylineNAME" {
  selector {
    kind  = "css"
    value = ".by"
  }
  selector {
    kind  = "css"
    value = ".credit"
  }
}
extractor "storyNAME" {
  extends = "baseNAME"
  prop "author" {
    use = ["bylineNAME"]
  }
}`)); err != nil {
		t.Fatal(err)
	}
	job := func(name, deny string) model.Spec {
		t.Helper()
		spec, err := model.DecodeSpec("j", []byte(strings.ReplaceAll(`job "`+name+`NAME" {
  start_urls = ["http://a.example/"]
  rule {
    deny      = [`+deny+`]
    extractors = ["storyNAME", "ownNAME"]
  }
  extractor "ownNAME" {
    prop "writer" {
      use = ["bylineNAME"]
      selector {
        kind  = "css"
        value = ".writer"
      }
    }
  }
}`, "NAME", n)))
		if err != nil {
			t.Fatal(err)
		}
		if _, err := s.SaveJob(ctx, spec, 0, ""); err != nil {
			t.Fatal(err)
		}
		return spec
	}
	one := job("one", `"@tagsNAME", "^/x/", "@liveNAME"`)
	job("two", `"@tagsNAME"`)
	jobs := func(name string) int64 {
		t.Helper()
		all, err := s.Shared(ctx)
		if err != nil {
			t.Fatal(err)
		}
		for _, x := range all {
			if x.Name == name+n {
				return x.Jobs
			}
		}
		return -1
	}
	for name, want := range map[string]int64{"tags": 2, "live": 1, "story": 2, "base": 0, "byline": 2} {
		if got := jobs(name); got != want {
			t.Errorf("%s is used by %d jobs, want %d", name, got, want)
		}
	}
	l, err := s.Library(ctx, &one)
	if err != nil {
		t.Fatal(err)
	}
	full := one
	full.Rules = slices.Clone(one.Rules)
	if err := errors.Join(full.Resolve(l), full.Normalize()); err != nil {
		t.Fatal(err)
	}
	if got := full.Rules[0].Deny; !slices.Equal(got, []string{"^/tag/", "^/topic/", "^/x/", "^/live/"}) {
		t.Errorf("deny = %q", got)
	}
	if e := full.Extractors; len(e) != 2 || len(e[0].Props[0].Selectors) != 3 || e[0].Props[0].Selectors[0].Value != ".writer" ||
		len(e[1].Props) != 2 || !e[1].Props[0].Required || len(e[1].Props[1].Selectors) != 2 {
		t.Errorf("extractors = %+v", e)
	}
	if err := one.Normalize(); err == nil {
		t.Error("a spec with patterns that were not looked up is taken for complete")
	}
	for _, x := range [][2]string{{model.SharedPatterns, "tags"}, {model.SharedExtractor, "story"}, {model.SharedSelectors, "byline"}, {model.SharedExtractor, "base"}} {
		if err := s.DeleteShared(ctx, x[0], x[1]+n); model.AsError(err).Kind != model.KindConflict {
			t.Errorf("deleting %s, which is in use: %v", x[1], err)
		}
	}
	if err := errors.Join(forget(s, ctx, "one"+n), s.DeleteShared(ctx, model.SharedPatterns, "live"+n)); err != nil {
		t.Error(err)
	}
	if err := errors.Join(forget(s, ctx, "two"+n)); err != nil {
		t.Error(err)
	}
	if err := s.DeleteShared(ctx, model.SharedSelectors, "byline"+n); model.AsError(err).Kind != model.KindConflict || !strings.Contains(err.Error(), "story"+n) {
		t.Errorf("deleting selectors that an extractor uses: %v", err)
	}
	if err := errors.Join(s.DeleteShared(ctx, model.SharedExtractor, "story"+n), s.DeleteShared(ctx, model.SharedSelectors, "byline"+n)); err != nil {
		t.Error(err)
	}
	if got := jobs("tags"); got != 0 {
		t.Errorf("after both jobs are gone %d use the tags", got)
	}
}

func testTopics(t *testing.T, s *Store) {
	ctx := t.Context()
	top, err := s.Topics(ctx, "", "", 100)
	if err != nil || len(top) != 17 || top[0].Below == 0 || top[0].Level != 1 {
		t.Fatalf("%d topics at the top, %v", len(top), err)
	}
	if l, err := s.Topics(ctx, "", "tennis", 10); err != nil || len(l) == 0 || l[0].Parent == "" {
		t.Errorf("tennis: %+v, %v", l, err)
	}
	job := func(name string, topics ...string) {
		t.Helper()
		spec := model.Spec{Name: name, Topics: topics, Domains: []string{"www." + name + ".example"}, StartURLs: []string{"https://www." + name + ".example/"}}
		if err := spec.Normalize(); err != nil {
			t.Fatal(err)
		}
		if _, err := s.SaveJob(ctx, spec, 0, ""); err != nil {
			t.Fatal(err)
		}
	}
	job("court", "tennis")
	made := model.Spec{Name: "made-up", Topics: []string{"tennis", "no such topic"}, Domains: []string{"made.example"}, StartURLs: []string{"https://made.example/"}}
	if _, err := s.SaveJob(ctx, made, 0, ""); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("a job with a topic of its own: %v", err)
	}
	if _, err := s.SavedJob(ctx, "made-up"); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("the refused job was saved: %v", err)
	}
	if err := knownTopics(topics.IPTC(), []string{"tennis", "old name"}, []string{"old name"}); err != nil {
		t.Errorf("a job that had the topic before: %v", err)
	}
	job("money", "economy, business and finance")
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "local.hcl"), []byte("topic \"local-news\" {\n  name = \"local news\"\n  parent = \"society\"\n}\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	for range 2 { // as when the program starts again
		if err := s.AddTopics(ctx, dir); err != nil {
			t.Fatal(err)
		}
	}
	job("town", "Local News")
	about := func(site string) (out string) {
		t.Helper()
		x, err := s.Site(ctx, site, 1)
		if err != nil {
			t.Fatal(err)
		}
		for _, p := range x.Topics {
			out += p.Name + ", "
		}
		return out
	}
	names := func(topic string) (out []string) {
		t.Helper()
		l, err := s.Sites(ctx, ".example", "", topic, 100)
		if err != nil {
			t.Fatal(err)
		}
		for _, x := range l {
			out = append(out, x.Name)
		}
		return out
	}
	if got := about("court.example"); got != "tennis, " {
		t.Errorf("court is about %q", got)
	}
	for _, topic := range []string{"sport", "tennis"} {
		if l := names(topic); !slices.Equal(l, []string{"court.example"}) {
			t.Errorf("sites about %s: %v", topic, l)
		}
	}
	if l := names("weather"); len(l) != 0 {
		t.Errorf("sites about weather: %v", l)
	}
	if l, err := s.Topics(ctx, "", "tennis", 10); err != nil || !slices.ContainsFunc(l, func(t model.Topic) bool { return t.Name == "tennis" && t.Sites == 1 }) {
		t.Errorf("tennis: %+v, %v", l, err)
	}
	if l, err := s.Topics(ctx, "", "local news", 10); err != nil || len(l) != 1 || l[0].Level != 2 {
		t.Errorf("local news: %+v, %v", l, err)
	}

	// Each has a vector, but those that were given up.
	waiting := 0
	for {
		l, err := s.TopicsToEmbed(ctx, 500)
		if err != nil {
			t.Fatal(err)
		}
		if len(l) == 0 {
			break
		}
		if waiting += len(l); l[0].Text == "" || waiting > 5000 {
			t.Fatalf("%d topics wait, the first with %q", waiting, l[0].Text)
		}
		v := make([][]float32, len(l))
		for i := range l {
			v[i] = []float32{1, 0}
		}
		if err := s.SetTopicVectors(ctx, "toy", l, v); err != nil {
			t.Fatal(err)
		}
	}
	if waiting < 1000 {
		t.Errorf("only %d topics got a vector", waiting)
	}
	for _, name := range []string{"court", "money", "town"} {
		if err := forget(s, ctx, name); err != nil {
			t.Fatal(err)
		}
	}
}

func testFirstTypes(t *testing.T, s *Store) {
	ctx := t.Context()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	// Opening the database again fills nothing twice, and a type that someone
	// deleted stays away.
	fail(s.DeleteType(ctx, "recipe"))
	fail(firstTypes(s.db))
	if _, err := s.Type(ctx, "recipe"); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("a deleted type: %v", err)
	}
	// A database from before there were more gets them, but not those deleted.
	var event ItemType
	fail(s.db.Where("name = ?", "event").Take(&event).Error)
	fail(s.db.Delete(&event).Error)
	fail(firstTypes(s.db))
	if _, err := s.Type(ctx, "event"); err != nil {
		t.Errorf("a new type: %v", err)
	}
	// Each type has an extractor that all jobs share, until someone changes it.
	shared := func(name string) (model.Shared, bool) {
		t.Helper()
		l, err := s.Shared(ctx)
		fail(err)
		i := slices.IndexFunc(l, func(x model.Shared) bool { return x.Kind == model.SharedExtractor && x.Name == name })
		if i < 0 {
			return model.Shared{}, false
		}
		return l[i], true
	}
	if _, ok := shared("recipe"); ok {
		t.Error("a deleted type left its extractor")
	}
	if _, ok := shared("article"); ok {
		t.Error("article is built in, and shared too")
	}
	// So does an extractor.
	fail(s.DeleteShared(ctx, model.SharedExtractor, "book"))
	fail(firstExtractors(s.db))
	if _, ok := shared("book"); ok {
		t.Error("a deleted extractor came back")
	}
	// Until comment was built in, there was an extractor made from its type.
	fail(saveShared(s.db, "comment", model.Extractor{Name: "comment", ItemType: "comment", Props: []model.Prop{{Name: "body", Selectors: []model.Step{{Kind: "jsonld", Value: "$[0].text"}}}}}, fromType))
	fail(firstExtractors(s.db))
	if _, ok := shared("comment"); ok {
		t.Error("the extractor of an earlier version hides the built-in one")
	}
	hotel := func(props string) {
		t.Helper()
		l, err := model.DecodeTypes("t", []byte("type \"hotel\" {\n standard = \"schema:Hotel\"\n prop \"name\" {\n keys = [\"name\"]\n required = true\n }\n"+props+"}"))
		fail(err)
		fail(s.SaveTypes(ctx, l, ""))
	}
	hotel("")
	first, ok := shared("hotel")
	if !ok || !strings.Contains(first.Source, "Hotel") {
		t.Fatalf("hotel: %+v", first)
	}
	hotel(" prop \"city\" {\n keys = [\"address.addressLocality\"]\n }\n")
	if x, _ := shared("hotel"); x.Revision != 2 || !strings.Contains(x.Source, "addressLocality") {
		t.Errorf("after the type changed: %+v", x)
	}
	job := model.Spec{Name: "stay", StartURLs: []string{"https://stay.example/"}, Rules: []model.Rule{{Extractors: []string{"hotel", "schema:Movie"}}}}
	filled(&job)
	_, err := s.SaveJob(ctx, job, 0, "")
	fail(err)
	if l, err := s.Library(ctx, &job); err != nil || len(l.Extractors) != 2 {
		t.Errorf("library %+v, %v", l, err)
	}
	if err := s.DeleteType(ctx, "hotel"); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("a type whose extractor is in use: %v", err)
	}
	mine := model.Extractor{Name: "hotel", ItemType: "hotel", Props: []model.Prop{{Name: "name", Selectors: []model.Step{{Kind: "css", Value: "h1"}}}}}
	fail(s.SaveLibrary(ctx, model.Library{Extractors: []model.Extractor{mine}}))
	hotel(" prop \"stars\" {\n keys = [\"starRating.ratingValue\"]\n }\n")
	fail(firstExtractors(s.db))
	if x, _ := shared("hotel"); x.Revision != 3 || strings.Contains(x.Source, "starRating") {
		t.Errorf("a changed extractor was written over: %+v", x)
	}
	fail(forget(s, ctx, "stay"))
}

func testMeasure(t *testing.T, s *Store) {
	ctx := t.Context()
	if _, err := addDomains(s.db, []string{"slow.example", "fast.example", "new.example"}); err != nil {
		t.Fatal(err)
	}
	for _, run := range []map[string]model.SiteCounts{
		{"slow.example": {Fetches: 99, Bytes: 999}},
		{"slow.example": {Fetches: 4, CacheHits: 1, Bytes: 100, Millis: 1500, MaxMillis: 800, OK: 2, ServerErrors: 1}, "fast.example": {Fetches: 10, Millis: 100, MaxMillis: 20, OK: 10, Items: 4}, "cdn.example": {Fetches: 1}},
		{},
	} {
		if err := s.Measure(ctx, run); err != nil {
			t.Fatal(err)
		}
	}
	x, err := s.Site(ctx, "slow.example", 0)
	if err != nil || x.Metrics == nil || x.Metrics.Fetches != 4 || x.Metrics.MaxMillis != 800 || x.Metrics.AvgMillis != 500 || x.Metrics.ErrorRate != 0.25 || x.Metrics.Bytes != 100 || x.Metrics.At.IsZero() {
		t.Errorf("%+v, %v", x.Metrics, err)
	}
	if x, err := s.Site(ctx, "new.example", 0); err != nil || x.Metrics != nil {
		t.Errorf("a site without a run: %+v, %v", x.Metrics, err)
	}
	for by, first := range map[string]string{"fetches": "fast.example", "slow": "slow.example", "errors": "slow.example", "items": "fast.example"} {
		if l, err := s.SiteMetrics(ctx, by, 9); err != nil || len(l) != 2 || l[0].Site != first {
			t.Errorf("by %s: %+v, %v", by, l, err)
		}
	}
	if l, err := s.SiteMetrics(ctx, "items", 1); err != nil || len(l) != 1 {
		t.Errorf("one site: %+v, %v", l, err)
	}
	if _, err := s.SiteMetrics(ctx, "name; DROP TABLE item", 2); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("a bad order: %v", err)
	}
}
