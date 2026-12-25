package store

import (
	"context"
	"errors"
	"fmt"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/model"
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
		fail(s.AddItem(ctx, r)) // 0,0,1,1,2: a repeat is stored once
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
  topics     = ["b", "a", "a"]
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
	j, err := s.SaveJob(ctx, spec, 0)
	fail(err)
	if j.Revision != 1 || !j.Enabled || j.Status != "idle" || j.Next == nil || j.Country != "FR" {
		t.Errorf("saved = %+v", j)
	}
	if j, err = s.SaveJob(ctx, spec, 0); err != nil || j.Revision != 1 {
		t.Errorf("saved again unchanged: revision %d, %v", j.Revision, err)
	}
	spec.Title = "Two"
	if _, err := s.SaveJob(ctx, spec, 7); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("saving over another's change: %v", err)
	}
	if j, err = s.SaveJob(ctx, spec, 1); err != nil || j.Revision != 2 || j.Title != "Two" {
		t.Errorf("changed: %+v, %v", j, err)
	}
	var topics, rules, revisions int64
	fail(s.db.Model(&jobTopicRow{}).Where("job = ?", j.ID).Count(&topics).Error)
	fail(s.db.Model(&jobRuleRow{}).Where("job = ? AND id = 'all' AND extractor = 'article'", j.ID).Count(&rules).Error)
	fail(s.db.Model(&revisionRow{}).Where("subject = ?", j.ID).Count(&revisions).Error)
	if topics != 2 || rules != 1 || revisions != 2 {
		t.Errorf("%d topics, %d rules, %d revisions", topics, rules, revisions)
	}
	for _, q := range []SavedQuery{{Text: strings.ToLower(name)}, {Text: name, Country: "fr", Topic: "a", Status: "idle", Enabled: new(true)}} {
		q.Limit = 10
		if l, err := s.SavedJobs(ctx, q); err != nil || len(l) != 1 {
			t.Errorf("%+v found %v, %v", q, l, err)
		}
	}
	if l, err := s.SavedJobs(ctx, SavedQuery{Text: strings.Replace(name, "_", "%", 1), Limit: 10}); err != nil || len(l) != 0 {
		t.Errorf("%% in a search is not a wildcard: %v, %v", l, err)
	}

	// Two instances look for what is due; one of them gets it.
	due := func() (mine []Claim) {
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
extractor "storyNAME" {
  extends = "baseNAME"
  prop "author" {
    selector {
      kind  = "css"
      value = ".by"
    }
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
    extractor = "storyNAME"
  }
}`, "NAME", n)))
		if err != nil {
			t.Fatal(err)
		}
		if _, err := s.SaveJob(ctx, spec, 0); err != nil {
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
	for name, want := range map[string]int64{"tags": 2, "live": 1, "story": 2, "base": 0} {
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
	if e := full.Extractors; len(e) != 1 || len(e[0].Props) != 2 || !e[0].Props[0].Required {
		t.Errorf("extractors = %+v", e)
	}
	if err := one.Normalize(); err == nil {
		t.Error("a spec with patterns that were not looked up is taken for complete")
	}
	for _, x := range [][2]string{{model.SharedPatterns, "tags"}, {model.SharedExtractor, "story"}, {model.SharedExtractor, "base"}} {
		if err := s.DeleteShared(ctx, x[0], x[1]+n); model.AsError(err).Kind != model.KindConflict {
			t.Errorf("deleting %s, which is in use: %v", x[1], err)
		}
	}
	if err := errors.Join(s.DeleteSaved(ctx, "one"+n), s.DeleteShared(ctx, model.SharedPatterns, "live"+n)); err != nil {
		t.Error(err)
	}
	if got := jobs("tags"); got != 1 {
		t.Errorf("after one job is gone %d use the tags", got)
	}
}
