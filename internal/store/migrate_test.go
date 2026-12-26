package store

import (
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

// What is below a site goes when it does, and nothing can be below none.
func testRelations(t *testing.T, s *Store) {
	const site = "relations.example"
	ctx := t.Context()
	spec := model.Spec{Name: "relations", Topics: []string{"tennis"}, Domains: []string{site}, StartURLs: []string{"https://" + site + "/"}}
	if _, err := s.SaveJob(ctx, spec, 0, ""); err != nil {
		t.Fatal(err)
	}
	run := runID("relations")
	for _, err := range []error{
		s.PutJob(ctx, model.Job{ID: run, Spec: spec, State: model.Completed, Revision: 1}),
		s.PutReport(ctx, model.Report{Job: run, Shapes: []model.Shape{{Pattern: "/a/*", Example: "https://" + site + "/a/1", Pages: 2}}}, 1),
	} {
		if err != nil {
			t.Fatal(err)
		}
	}
	x, err := s.Site(ctx, site, 1)
	if err != nil || len(x.Jobs) != 1 || x.Jobs[0] != "relations" || len(x.Patterns) != 1 || len(x.Topics) != 1 {
		t.Errorf("site = %+v, %v", x, err)
	}
	const none = 1 << 40
	for _, row := range []any{&URLPattern{DomainID: none, Pattern: "/"}, &Run{ID: 1, JobID: none}, &Domains{JobID: none, DomainID: none}} {
		if err := s.db.Create(row).Error; err == nil {
			t.Errorf("%T of nothing was stored", row)
		}
	}
	runs, err := s.DeleteSaved(ctx, "relations")
	if err != nil || !slices.Equal(runs, []string{run}) {
		t.Fatalf("deleted with runs %v, %v", runs, err)
	}
	if _, err := s.Site(ctx, site, 1); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("the site is still there: %v", err)
	}
	for _, row := range []any{&Run{}, &URLPattern{}, &Domains{}} {
		var n int64
		if err := s.db.Model(row).Count(&n).Error; err != nil || n != 0 {
			t.Errorf("%d rows of %T are left, %v", n, row, err)
		}
	}
}

func testStale(t *testing.T, s *Store) {
	ctx := t.Context()
	const site = "stale.example"
	waits := func() (out []model.Unembedded) {
		l, err := s.DomainsToEmbed(ctx, 1000, 0)
		if err != nil {
			t.Fatal(err)
		}
		for _, u := range l {
			if u.Name == site {
				out = append(out, u)
			}
		}
		return out
	}
	names, err := addDomains(s.db, []string{site})
	if err != nil {
		t.Fatal(err)
	}
	ids := []uint64{names[site]}
	touch := func() {
		if err := mark(s.db, ids); err != nil {
			t.Fatal(err)
		}
	}
	store := func(l []model.Unembedded) {
		if err := s.SetDomainVectors(ctx, l, [][]float32{{1, 0}}); err != nil {
			t.Fatal(err)
		}
	}
	touch()
	first := waits()
	if len(first) != 1 {
		t.Fatalf("%d of a new site", len(first))
	}
	if l, err := s.DomainsToEmbed(ctx, 1000, time.Hour); err != nil || slices.ContainsFunc(l, func(u model.Unembedded) bool { return u.Name == site }) {
		t.Errorf("a busy site does not wait: %v", err)
	}
	touch() // while the vector is made
	store(first)
	again := waits()
	if len(again) != 1 {
		t.Fatal("what came up meanwhile was lost")
	}
	if err := s.Measure(ctx, map[string]model.SiteCounts{site: {Fetches: 1}}); err != nil {
		t.Fatal(err)
	}
	store(again)
	if len(waits()) != 0 {
		t.Error("the site still waits for a vector")
	}
	if err := s.db.Delete(&Domain{ID: ids[0]}).Error; err != nil {
		t.Fatal(err)
	}
}

// oldDump is a database as version 0.3 had it, with something in each table.
const oldDump = `
CREATE TABLE job (id text PRIMARY KEY, name text NOT NULL, revision integer, created integer, updated integer, by text, spec text, enabled BOOL, priority integer, country text, stext text, status text, queued integer, backoff integer, streak integer, error text, disabled_reason text, last integer, run text, next integer, runs_ok integer, runs_failed integer);
CREATE UNIQUE INDEX idx_job_name ON job(name);
INSERT INTO job VALUES ('j1', 'one', 3, 1000, 2000, 'agent', '{"name":"one","title":"Известия","domains":["a.example"],"start_urls":["https://a.example/"],"topics":["tennis","old name"],"schedule":"@daily","priority":5,"place":{"country":"DE","city":"Bonn"}}', TRUE, 5, 'DE', 'one', 'idle', NULL, 9000, 2, 'no answer', NULL, 1500, NULL, 8000, 7, 2);
INSERT INTO job VALUES ('j2', 'two', 1, 1000, 2000, NULL, '{"name":"two","start_urls":["https://b.example/"]}', FALSE, 0, NULL, 'two', 'idle', NULL, NULL, 10, 'x', 'failed', 1500, NULL, NULL, 0, 10);
CREATE TABLE job_topic (job text, topic text, PRIMARY KEY (job, topic));
INSERT INTO job_topic VALUES ('j1', 'tennis');
CREATE TABLE job_rule (id text);
CREATE TABLE revision (kind text, subject text, revision integer, body text, created integer, by text, PRIMARY KEY (kind, subject, revision));
INSERT INTO revision VALUES ('job', 'j1', 2, '{"name":"one"}', 1000, NULL);
CREATE TABLE selector (name text PRIMARY KEY, revision integer, created integer, updated integer, by text, body text);
INSERT INTO selector VALUES ('heads', 4, 1000, 2000, NULL, '{"name":"heads"}');
CREATE TABLE job_selector (job text, selector text, PRIMARY KEY (job, selector));
INSERT INTO job_selector VALUES ('j1', 'heads'), ('j1', 'gone'), ('gone', 'heads');
CREATE TABLE run (id text PRIMARY KEY, job text, revision integer, status text, trigger text, started integer, finished integer, pages integer, items integer, page_limit integer, error text, data text, data_rev integer, progress text, progress_rev integer, report text, report_rev integer);
INSERT INTO run VALUES ('00065a1b2c3d4e5f', 'j1', 3, 'completed', 'manual', 1000, 2000, 4, 2, 9, NULL, '{"id":"00065a1b2c3d4e5f","spec":{"name":"one"},"state":"completed"}', 6, '{"job":"00065a1b2c3d4e5f","done":4}', 5, '', 0);
INSERT INTO run VALUES ('00065a1b2c3d4e60', NULL, 0, NULL, NULL, NULL, NULL, 1, NULL, NULL, NULL, NULL, 0, '{"job":"00065a1b2c3d4e60","done":1}', 1, NULL, 0);
CREATE TABLE items (seq integer PRIMARY KEY AUTOINCREMENT, uid text NOT NULL, job text, item text, url text, fetched_at datetime, data text, domain text, vector blob, embedding text, status text, reviewed_by text, reviewed integer, fixes text, type text, problems text, typed integer);
INSERT INTO items VALUES (7, 'u7', '00065a1b2c3d4e5f', 'story', 'https://a.example/7', '2026-12-25 12:00:00.250111222-05:00', '{"title":"t\u0000"}', 'a.example', x'0000803f', 'words', 'valid', 'agent', 3000, '[{"prop":"title","was":"x","now":"t"}]', 'article', '', 5000);
INSERT INTO items VALUES (8, 'u8', '00065a1b2c3d4e5f', 'story', 'https://a.example/8', '2026-12-25 12:00:00+00:00', '{}', 'a.example', NULL, '', '', NULL, 0, '', '', '', 5000);
INSERT INTO items VALUES (9, 'u9', '00065a1b2c3d4e5f', 'story', 'https://a.example/9', '2026-12-25 12:00:00+00:00', '{}', 'a.example', NULL, '', '', NULL, 0, '', '', '', 0);
INSERT INTO items (seq, uid) VALUES (20, 'last');
DELETE FROM items WHERE seq = 20;
CREATE TABLE item_type (name text PRIMARY KEY, revision integer, created integer, updated integer, by text, body text, vector blob, embedding text, upto integer);
INSERT INTO item_type VALUES ('article', 1, 1000, 2000, NULL, '{"name":"article"}', NULL, '', 0);
CREATE TABLE domain (name text PRIMARY KEY, seed blob, vector blob, items integer, embedding text, stale BOOL, marks integer, created integer, updated integer);
INSERT INTO domain VALUES ('a.example', x'01', x'0000803f', 7, 'words', FALSE, 3, 1, 2);
CREATE TABLE job_domain (job text, domain text, PRIMARY KEY (job, domain));
INSERT INTO job_domain VALUES ('j1', 'a.example'), ('gone', 'a.example'), ('j2', 'b.example');
CREATE TABLE domain_metric (domain text, day text, fetches integer);
INSERT INTO domain_metric VALUES ('cdn.example', '2026-01-01', 6);
CREATE TABLE url_pattern (domain text, pattern text, example text, pages integer, items integer, updated integer, vector blob, embedding text, PRIMARY KEY (domain, pattern));
INSERT INTO url_pattern VALUES ('a.example', '/x/*', 'https://a.example/x/1', 4, 3, 1000, NULL, ''), ('', '/y', '', 1, 1, 1, NULL, '');
CREATE TABLE file (id text PRIMARY KEY, content_type text, size integer, created integer, width integer, height integer, thumbnail BOOL);
INSERT INTO file VALUES ('f1', 'image/png', 9, 1000, 2, 3, TRUE);
CREATE TABLE file_url (fp text PRIMARY KEY, url text, file text, fetched integer);
INSERT INTO file_url VALUES ('p1', 'https://a.example/f.png', 'f1', 1000);
CREATE TABLE item_file (seq integer PRIMARY KEY AUTOINCREMENT, item text, prop text, fp text, url text, job text, file text, error text);
INSERT INTO item_file VALUES (1, 'u7', 'image', 'p1', 'https://a.example/f.png', '00065a1b2c3d4e5f', 'f1', ''), (2, 'u7', 'image', 'p2', 'https://a.example/g.png', '00065a1b2c3d4e5f', '', '404'), (3, 'nobody', 'image', 'p1', 'https://a.example/f.png', '00065a1b2c3d4e5f', 'f1', '');
CREATE TABLE correction (id text PRIMARY KEY, job text, item text, url text, prop text, was text, now text, by text, created integer);
INSERT INTO correction VALUES ('c1', 'j1', 'story', 'https://a.example/7', 'title', '"x"', '"t"', NULL, 1000);
CREATE TABLE setting (name text PRIMARY KEY, value text);
INSERT INTO setting VALUES ('id', '00065a1b2c3d4e5f'), ('standards', '1'), ('types', 'article asset price profile')`

// A database from before the tables were as they are now keeps what it has.
func TestUpgrade(t *testing.T) {
	dir, block := t.TempDir(), &config.Backend{Type: "sqlite"}
	d, _, err := openSQLite(block, dir)
	if err != nil {
		t.Fatal(err)
	}
	old, err := gorm.Open(d, &gorm.Config{})
	if err != nil {
		t.Fatal(err)
	}
	for q := range strings.SplitSeq(oldDump, ";\n") {
		if err := old.Exec(q).Error; err != nil {
			t.Fatal(q, err)
		}
	}
	sql, _ := old.DB()
	_ = sql.Close()

	ctx := t.Context()
	for range 2 { // the second time there is nothing to do
		s, err := Open(block, dir)
		if err != nil {
			t.Fatal(err)
		}
		fail := func(err error) {
			t.Helper()
			if err != nil {
				t.Fatal(err)
			}
		}
		one, err := s.SavedJob(ctx, "one")
		fail(err)
		if one.Country != "DE" || one.City != "Bonn" || one.RunsOK != 1 || one.RunsBad != 0 || one.Schedule != "@daily" ||
			one.Next == nil || one.Next.UnixMicro() != 9000 || one.Last == nil || one.Last.UnixMicro() != 2000 || !one.Enabled || one.Priority != 5 {
			t.Errorf("one = %+v", one.SavedJob)
		}
		if two, err := s.SavedJob(ctx, "two"); err != nil || two.Enabled || two.Next != nil {
			t.Errorf("two = %+v, %v", two.SavedJob, err)
		}
		if _, err := s.SaveJob(ctx, one.Spec, one.Revision, ""); err != nil {
			t.Errorf("saved as it is: %v", err)
		}
		if again, err := s.SavedJob(ctx, "one"); err != nil || again.Revision != 3 {
			t.Errorf("that made revision %d, %v", again.Revision, err)
		}
		for _, q := range []model.SavedQuery{{Country: "de"}, {Topic: "tennis"}, {Topic: "old name"}, {Text: "ИЗВЕСТ"}, {Text: "A.EXAMPLE"}} {
			q.Limit = 10
			if l, err := s.SavedJobs(ctx, q); err != nil || len(l) != 1 || l[0].Name != "one" {
				t.Errorf("%+v finds %+v, %v", q, l, err)
			}
		}
		run, err := s.Job(ctx, "00065a1b2c3d4e5f")
		if err != nil || run.Revision != 6 || run.Stats == nil || run.Stats.Done != 4 || run.Report != nil || run.Spec.Name != "one" {
			t.Errorf("run = %+v, %v", run, err)
		}
		if l, err := s.Jobs(ctx, "", 10); err != nil || len(l) != 1 {
			t.Errorf("%d runs, %v", len(l), err)
		}
		if l, err := s.Corrections(ctx, one.ID, 9); err != nil || len(l) != 0 {
			t.Errorf("corrections = %+v, %v", l, err)
		}
		a, err := s.Site(ctx, "a.example", 3)
		if err != nil || !slices.Equal(a.Jobs, []string{"one"}) || len(a.Patterns) != 1 || a.Patterns[0].Pages != 4 || a.Patterns[0].Items != 3 {
			t.Errorf("site = %+v, %v", a, err)
		}
		if b, err := s.Site(ctx, "b.example", 3); err != nil || !slices.Equal(b.Jobs, []string{"two"}) {
			t.Errorf("site = %+v, %v", b, err)
		}
		if n, err := s.Shared(ctx); err != nil || !slices.ContainsFunc(n, func(x model.Shared) bool { return x.Name == "heads" && x.Revision == 4 }) {
			t.Errorf("shared = %v", err)
		}
		if id, err := s.ID(ctx); err != nil || id != "c3d4e5f" { // a cluster knows the file by it
			t.Errorf("the id is %s, %v", id, err)
		}
		var tables []string
		fail(s.db.Raw("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").Scan(&tables).Error)
		if len(tables) != 14 {
			t.Errorf("%d tables: %v", len(tables), tables)
		}
		var bad []map[string]any
		if err := s.db.Raw("PRAGMA foreign_key_check").Scan(&bad).Error; err != nil || len(bad) != 0 {
			t.Errorf("broken relations: %v, %v", bad, err)
		}
		if err := s.db.Create(&URLPattern{DomainID: 1 << 40, Pattern: "/"}).Error; err == nil {
			t.Error("the relations are not kept")
		}
		if _, err := s.Type(ctx, "price"); model.AsError(err).Kind != model.KindNotFound {
			t.Errorf("a type that was deleted: %v", err)
		}
		if _, err := s.Type(ctx, "recipe"); err != nil {
			t.Errorf("a type that is new: %v", err)
		}
		next := runID("next")
		fail(s.PutJob(ctx, model.Job{ID: next, Spec: model.Spec{Name: "one"}, State: model.Completed, Revision: 1}))
		fail(s.DeleteJob(ctx, next))
		fail(s.Close())
	}
	if l, err := filepath.Glob(filepath.Join(dir, "*.before-upgrade-*")); err != nil || len(l) != 1 {
		t.Errorf("copies of the database: %v, %v", l, err)
	}
}
