package store

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/learn"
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
	reviews(t, s)
	itemTypes(t, s)
	testModels(t, s)
	testFiles(t, s)
	testTopics(t, s)
	testDropUnused(t, s)
	testStandards(t, s)
	testMeasure(t, s)

	ctx := context.Background()
	id := model.NewID()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	// Progress may arrive before the job, and an old copy after a new one.
	fail(s.PutStats(ctx, model.Stats{Job: id, Queued: 3}, 9))
	if _, err := s.Job(ctx, id); err == nil || model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("half a job: %v", err)
	}
	fail(s.PutJob(ctx, model.Job{ID: id, State: model.Completed, Revision: 5}))
	fail(s.PutJob(ctx, model.Job{ID: id, State: model.Running, Revision: 4}))
	j, err := s.Job(ctx, id)
	fail(err)
	if j.State != model.Completed || j.Stats == nil || j.Stats.Queued != 3 || j.Report != nil {
		t.Errorf("job = %+v", j)
	}
	for i := range 5 {
		r := model.Record{ID: fmt.Sprint(id, i/2), Job: id, Item: []string{"a", "b"}[i/2%2], URL: "u", FetchedAt: time.Now(), Data: map[string]any{"n": i}}
		fail(s.AddItems(ctx, []model.Record{r})) // 0,0,1,1,2: a repeat is stored once
	}
	all, err := s.Items(ctx, id, "", 0, 10)
	fail(err)
	if len(all) != 3 || all[1].Data["n"] != 2.0 {
		t.Fatalf("items = %+v", all)
	}
	if b, err := s.Items(ctx, id, "b", 0, 10); err != nil || len(b) != 1 {
		t.Errorf("items of b = %v, %v", b, err)
	}
	if rest, err := s.Items(ctx, id, "", all[0].Seq, 1); err != nil || len(rest) != 1 || rest[0].ID != all[1].ID {
		t.Errorf("next page = %v, %v", rest, err)
	}
	if l, err := s.Jobs(ctx, "", 1); err != nil || len(l) != 1 || l[0].ID != id {
		t.Errorf("jobs = %v, %v", l, err)
	}
	saved(t, s)
	library(t, s)
	fail(s.DeleteJob(ctx, id))
	if left, err := s.Items(ctx, id, "", 0, 10); err != nil || len(left) != 0 {
		t.Errorf("after deletion: %v, %v", left, err)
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
	var topics, revisions int64
	fail(s.db.Model(&jobTopicRow{}).Where("job = ?", j.ID).Count(&topics).Error)
	fail(s.db.Model(&revisionRow{}).Where("subject = ?", j.ID).Count(&revisions).Error)
	if topics != 2 || revisions != 2 {
		t.Errorf("%d topics, %d revisions", topics, revisions)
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
		fail(s.db.Model(&jobRow{}).Where("name = ?", name).Updates(map[string]any{"next": 1, "backoff": nil}).Error)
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
	if err := s.DeleteSaved(ctx, name); model.AsError(err).Kind != model.KindConflict {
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
	if j, err = s.EnableJob(ctx, name, true); err != nil || !j.Enabled || j.Streak != 0 || j.DisabledReason != "" {
		t.Errorf("enabled: %+v, %v", j, err)
	}
	fail(s.DeleteSaved(ctx, name))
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
	if err := errors.Join(s.DeleteSaved(ctx, "one"+n), s.DeleteShared(ctx, model.SharedPatterns, "live"+n)); err != nil {
		t.Error(err)
	}
	if err := errors.Join(s.DeleteSaved(ctx, "two"+n)); err != nil {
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

func testModels(t *testing.T, s *Store) {
	ctx := t.Context()
	m, err := s.Model(ctx, learn.FitModel)
	if err != nil || m.Revision != 0 || m.Values["good"] != 0.95 {
		t.Fatalf("built in: %+v, %v", m, err)
	}
	for _, bad := range []map[string]float64{{"good": 1.5}, {"good": 0.05}, {"keep": 0.01}, {"pages": 0}, {"speed": 1}} {
		if err := s.SaveModel(ctx, model.Statistical{Name: learn.FitModel, Values: bad}, ""); model.AsError(err).Kind != model.KindInvalid {
			t.Errorf("%v gave %v", bad, err)
		}
	}
	if err := s.SaveModel(ctx, model.Statistical{Name: "nope"}, ""); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("an unknown model gave %v", err)
	}
	for i, good := range []float64{0.9, 0.8} {
		if err := s.SaveModel(ctx, model.Statistical{Name: learn.FitModel, Values: map[string]float64{"good": good}}, "ann"); err != nil {
			t.Fatal(err)
		}
		if m, err = s.Model(ctx, learn.FitModel); err != nil || m.Revision != int64(i+1) || m.Values["good"] != good || m.Values["luck"] != 0.1 {
			t.Errorf("saved: %+v, %v", m, err)
		}
	}
	m.Revision = 1
	if err := s.SaveModel(ctx, m, ""); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("an old revision gave %v", err)
	}
	if err := s.ResetModel(ctx, learn.FitModel); err != nil {
		t.Fatal(err)
	}
	if l, err := s.Models(ctx); err != nil || len(l) != 1 || l[0].Revision != 0 || l[0].Values["good"] != 0.95 {
		t.Errorf("after a reset: %+v, %v", l, err)
	}
	if err := s.SaveModel(ctx, model.Statistical{Name: learn.FitModel}, ""); err != nil {
		t.Errorf("save after a reset: %v", err)
	}
}

func testFiles(t *testing.T, s *Store) {
	ctx := t.Context()
	id, other := strings.Repeat("a", 64), strings.Repeat("b", 64)
	link := func(item, prop, url, file, why string, fresh bool) error {
		a := model.Attached{Item: item, Job: "files", Prop: prop, URL: url, Error: why}
		if file != "" {
			a.File = &model.File{ID: file, ContentType: "image/png", Size: 3}
		}
		return s.Attach(ctx, a, fresh)
	}
	for _, i := range []string{"f1", "f2"} {
		if err := s.AddItems(ctx, []model.Record{{ID: i, Job: "files", Item: "x", URL: "https://f.example/" + i, FetchedAt: time.Now(), Data: map[string]any{"n": i}}}); err != nil {
			t.Fatal(err)
		}
	}
	start := time.Now().Add(-time.Second)
	for _, err := range []error{
		link("f1", "image", "https://f.example/a.png", id, "", true),
		link("f2", "image", "https://f.example/a.png", id, "", false),
		link("f2", "doc", "https://f.example/b.pdf", "", "http 404", false),
		link("f2", "doc", "https://f.example/b.pdf", other, "", true), // a later try
		s.SetImage(ctx, model.File{ID: id, Width: 10, Height: 20, Thumbnail: true}),
	} {
		if err != nil {
			t.Fatal(err)
		}
	}
	if err := link("f1", "doc", "https://f.example/c", strings.Repeat("c", 64), "", false); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("a link to a file that is gone gave %v", err)
	}
	items, err := s.Items(ctx, "files", "", 0, 10)
	if err != nil || len(items) != 2 || len(items[0].Files) != 1 || len(items[1].Files) != 2 {
		t.Fatalf("items %+v, %v", items, err)
	}
	if f := items[0].Files[0].File; f == nil || f.ID != id || f.Width != 10 || !f.Thumbnail {
		t.Errorf("file %+v", f)
	}
	if f := items[1].Files[1]; f.Error != "" || f.File == nil || f.File.ID != other {
		t.Errorf("after a later try: %+v", f)
	}
	if f, err := s.FileAt(ctx, "https://f.example/a.png", start); err != nil || f == nil || f.ID != id {
		t.Errorf("file at a URL: %+v, %v", f, err)
	}
	if f, err := s.FileAt(ctx, "https://f.example/a.png", time.Now().Add(time.Hour)); err != nil || f != nil {
		t.Errorf("an old file at a URL: %+v, %v", f, err)
	}
	if _, l, err := s.File(ctx, id, 10); err != nil || len(l) != 2 {
		t.Errorf("items of a file: %+v, %v", l, err)
	}
	later := time.Now().Add(time.Hour)
	if ids, err := s.ForgetFiles(ctx, later, 10); err != nil || len(ids) != 0 {
		t.Errorf("forgot %v that items have, %v", ids, err)
	}
	if err := s.DeleteJob(ctx, "files"); err != nil {
		t.Fatal(err)
	}
	if ids, err := s.ForgetFiles(ctx, start, 10); err != nil || len(ids) != 0 {
		t.Errorf("forgot %v that are new, %v", ids, err)
	}
	if ids, err := s.ForgetFiles(ctx, later, 10); err != nil || len(ids) != 2 {
		t.Errorf("forgot %v, %v", ids, err)
	}
	if f, err := s.FileAt(ctx, "https://f.example/a.png", start); err != nil || f != nil {
		t.Errorf("a file that was forgotten: %+v, %v", f, err)
	}
}

// A database of an older version loses what nothing used, and keeps its jobs.
func testDropUnused(t *testing.T, s *Store) {
	spec := model.Spec{Name: "older", Domains: []string{"older.example"}, StartURLs: []string{"https://older.example/"}}
	if _, err := s.SaveJob(t.Context(), spec, 0, ""); err != nil {
		t.Fatal(err)
	}
	for _, q := range []string{
		"CREATE TABLE job_rule (job text, id text, PRIMARY KEY (job, id))",
		"INSERT INTO job_rule VALUES ('a', 'b')",
		"ALTER TABLE job ADD COLUMN ttl bigint",
		"CREATE INDEX idx_job_ttl ON job (ttl)",
		"ALTER TABLE job ADD COLUMN budget text NOT NULL DEFAULT '{}'",
	} {
		if err := s.db.Exec(q).Error; err != nil {
			t.Fatal(q, err)
		}
	}
	for range 2 {
		if err := dropUnused(s.db); err != nil {
			t.Fatal(err)
		}
	}
	have, err := s.db.Migrator().ColumnTypes(&jobRow{})
	if err != nil || s.db.Migrator().HasTable("job_rule") {
		t.Errorf("job_rule is still there, or %v", err)
	}
	names := map[string]bool{}
	for _, c := range have {
		names[c.Name()] = true
	}
	if names["ttl"] || names["budget"] || !names["status"] || !names["priority"] {
		t.Errorf("columns: %v", names)
	}
	if j, err := s.SavedJob(t.Context(), "older"); err != nil || j.Name != "older" {
		t.Errorf("the job: %+v, %v", j, err)
	}
	if err := s.DeleteSaved(t.Context(), "older"); err != nil {
		t.Fatal(err)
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
			out += p.Levels[0].Name + ">" + p.Name + p.By[0] + " "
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
	if got := about("court.example"); got != "sport>tennisjob " {
		t.Errorf("court is about %q", got)
	}
	if l := names("sport"); !slices.Equal(l, []string{"court.example"}) {
		t.Errorf("sites about sport: %v", l)
	}
	if got := about("town.example"); got != "society>local newsjob " {
		t.Errorf("town is about %q", got)
	}
	if l := names("society"); !slices.Contains(l, "town.example") {
		t.Errorf("sites about society: %v", l)
	}
	if l, err := s.Topics(ctx, "", "local news", 10); err != nil || len(l) != 1 || l[0].Sites != 1 || l[0].Level != 2 {
		t.Errorf("local news: %+v, %v", l, err)
	}
	health, _ := topics.IPTC().Find("health")
	if err := s.TagByItems(ctx, map[string][]model.SiteTopic{"court.example": {{Code: health.Code, Share: 0.4}}}); err != nil {
		t.Fatal(err)
	}
	// An agent overrules the job, and a person the agent.
	for _, x := range []struct {
		by          string
		add, remove []string
		want        []string
	}{
		{model.ByAgent, nil, []string{"tennis"}, nil},
		{"", []string{"tennis"}, nil, []string{"court.example"}},
		{"", nil, []string{"tennis"}, nil},
	} {
		if err := s.TagSite(ctx, "court.example", x.add, x.remove, x.by); err != nil {
			t.Fatal(err)
		}
		if l := names("sport"); !slices.Equal(l, x.want) {
			t.Errorf("after %+v sites about sport: %v", x, l)
		}
	}
	if got := about("court.example"); got != "health>healthitems " {
		t.Errorf("court is about %q", got)
	}
	if err := s.TagSite(ctx, "court.example", []string{"tennis"}, nil, model.ByAgent); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("an agent against a person: %v", err)
	}
	if err := s.TagSite(ctx, "court.example", []string{"no such topic"}, nil, ""); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("an unknown topic: %v", err)
	}
	job("money", "health")
	if got := about("money.example"); got != "health>healthjob " {
		t.Errorf("after the job changed, money is about %q", got)
	}
	if err := s.DeleteSaved(ctx, "money"); err != nil {
		t.Fatal(err)
	}
	if l := names("health"); !slices.Equal(l, []string{"court.example"}) {
		t.Errorf("after the job was deleted: %v", l)
	}
}

func testStandards(t *testing.T, s *Store) {
	ctx := t.Context()
	fail := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	l, err := s.Standards(ctx)
	fail(err)
	if len(l) != 9 {
		t.Errorf("%d standards", len(l))
	}
	for _, x := range l {
		if x.Types == 0 || x.Props == 0 {
			t.Errorf("%s is empty: %+v", x.Name, x)
		}
	}
	types, err := s.StandardTypes(ctx, "schema", "cookTime", 10)
	fail(err)
	if len(types) != 1 || types[0].Name != "Recipe" || len(types[0].Parents) != 1 || types[0].Parents[0] != "HowTo" {
		t.Errorf("with a cooking time: %+v", types)
	}
	if types, err = s.StandardTypes(ctx, "", "_", 10); err != nil || len(types) == 0 {
		t.Errorf("an underscore: %+v, %v", types, err)
	}
	for _, x := range types {
		if x.Standard == "schema" {
			t.Errorf("an underscore found %s", x.Name)
		}
	}
	// Opening the database again fills nothing twice, and a type that someone
	// deleted stays away.
	fail(s.DeleteType(ctx, "recipe"))
	fail(firstStandards(s.db))
	fail(firstTypes(s.db))
	if _, err := s.Type(ctx, "recipe"); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("a deleted type: %v", err)
	}
	// A database from before there were more gets them, but not those deleted.
	fail(s.db.Where("name = ?", "types").Delete(&settingRow{}).Error)
	fail(s.db.Where("name = ?", "event").Delete(&itemTypeRow{}).Error)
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
	_, err = s.SaveJob(ctx, job, 0, "")
	fail(err)
	if l, err := s.Library(ctx, &job); err != nil || len(l.Extractors) != 2 {
		t.Errorf("library %+v, %v", l, err)
	}
	if err := s.DeleteType(ctx, "hotel"); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("a type whose extractor is in use: %v", err)
	}
	mine := model.Extractor{Name: "hotel", ItemType: "hotel", Props: []model.Prop{{Name: "name", Selectors: []model.Selector{{Kind: "css", Value: "h1"}}}}}
	fail(s.SaveLibrary(ctx, model.Library{Extractors: []model.Extractor{mine}}))
	hotel(" prop \"stars\" {\n keys = [\"starRating.ratingValue\"]\n }\n")
	fail(firstExtractors(s.db))
	if x, _ := shared("hotel"); x.Revision != 3 || strings.Contains(x.Source, "starRating") {
		t.Errorf("a changed extractor was written over: %+v", x)
	}
	fail(s.DeleteSaved(ctx, "stay"))
}

func testMeasure(t *testing.T, s *Store) {
	ctx := t.Context()
	old := domainMetricRow{Domain: "slow.example", Day: "2020-01-01", SiteCounts: model.SiteCounts{Fetches: 9}}
	if err := s.db.Create(&old).Error; err != nil {
		t.Fatal(err)
	}
	for _, add := range []map[string]model.SiteCounts{
		{"slow.example": {Fetches: 3, CacheHits: 1, Bytes: 100, Millis: 900, MaxMillis: 800, OK: 1, ServerErrors: 1}, "fast.example": {Fetches: 10, Millis: 100, MaxMillis: 20, OK: 10, Items: 4}},
		{"slow.example": {Fetches: 1, Millis: 600, MaxMillis: 600, OK: 1}},
		{},
	} {
		if err := s.Measure(ctx, add); err != nil {
			t.Fatal(err)
		}
	}
	l, err := s.SiteDays(ctx, "slow.example", 90)
	if err != nil || len(l) != 1 || l[0].Fetches != 4 || l[0].MaxMillis != 800 || l[0].AvgMillis != 500 || l[0].ErrorRate != 0.25 || l[0].Bytes != 100 {
		t.Errorf("by day %+v, %v", l, err)
	}
	var left int64
	if err := s.db.Model(&domainMetricRow{}).Where("day = ?", old.Day).Count(&left).Error; err != nil || left != 0 {
		t.Errorf("%d old rows, %v", left, err)
	}
	for by, first := range map[string]string{"fetches": "fast.example", "slow": "slow.example", "errors": "slow.example", "items": "fast.example"} {
		if l, err := s.SiteTotals(ctx, 7, by, 2); err != nil || len(l) != 2 || l[0].Site != first {
			t.Errorf("by %s: %+v, %v", by, l, err)
		}
	}
	if _, err := s.SiteTotals(ctx, 7, "name; DROP TABLE item", 2); model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("a bad order: %v", err)
	}
}
