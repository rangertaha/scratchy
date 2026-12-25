package app

import (
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	"github.com/rangertaha/scratchy/internal/store"
)

// TestLearning lets a job improve itself, with patterns and an extractor that it
// shares with another.
func TestLearning(t *testing.T) {
	t.Parallel()
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		var n int
		switch {
		case r.URL.Path == "/":
			for i := range 12 {
				fmt.Fprintf(w, `<a href="/2026/story-number-%d-here">x</a><a href="/tag/word%c">t</a><a href="/live/%d">l</a>`, i, 'a'+i, i)
			}
		case strings.HasPrefix(r.URL.Path, "/tag/"):
			fmt.Fprint(w, `<h2>Tag</h2><a href="/2026/story-number-1-here">x</a>`)
		case strings.HasPrefix(r.URL.Path, "/2026/"):
			if _, err := fmt.Sscanf(r.URL.Path, "/2026/story-number-%d-here", &n); err != nil {
				http.NotFound(w, r)
				return
			}
			fmt.Fprintf(w, `<meta property="og:site_name" content="Daily Planet"><h1>Daily Planet : Story %d</h1><div class="credit"><b>Writer %d</b></div>`, n, n)
			if n%2 == 0 {
				fmt.Fprintf(w, `<span class="by">Writer %d</span>`, n)
			}
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(site.Close)
	d := start(t, settings(t))
	d.healthy(t)
	ctx := t.Context()
	if n, err := d.Share(ctx, "l.hcl", `
patterns "live" {
  match = ["^/live/"]
}
extractor "story" {
  prop "title" {
    required = true
    selector {
      kind  = "css"
      value = "h1"
    }
  }
  prop "author" {
    selector {
      kind  = "css"
      value = "span.by"
    }
  }
}`); err != nil || n != 2 {
		t.Fatalf("shared %d, %v", n, err)
	}
	src := func(name, extra string) string {
		return fmt.Sprintf("job %q {\n  start_urls = [%q]\n%s\n  rule {\n    id = \"stories\"\n    deny = [\"@live\"]\n    extractor = \"story\"\n  }\n}", name, site.URL+"/", extra)
	}
	v := d.until(t, d.submit(t, src("news", "")), model.Completed)
	if v.Stats.Done != 25 {
		t.Errorf("%d pages, want 25 without the live ones", v.Stats.Done)
	}
	j, err := d.SavedJob(ctx, "news")
	if err != nil {
		t.Fatal(err)
	}
	if j.Revision != 2 || len(j.Revisions) != 2 || j.Revisions[0].By != store.Analyzer {
		t.Fatalf("revision %d of %+v; learned %q", j.Revision, j.Revisions, v.Report.Learned)
	}
	r := j.Spec.Rules[0]
	if !slices.Contains(r.Deny, "^/tag/[^/?]+$") || !slices.Contains(r.Deny, "@live") || r.Origin != model.Learned {
		t.Errorf("rule = %+v", r)
	}
	eventually(t, "the changes in the run's report", func() bool {
		v, err := d.Job(ctx, v.ID)
		return err == nil && v.Report != nil && len(v.Report.Learned) == 3
	})

	// The next run is shorter and finds more.
	again, err := d.Run(ctx, "news")
	if err != nil {
		t.Fatal(err)
	}
	v = d.until(t, again.ID, model.Completed)
	if v.Stats.Done != 13 || v.Report.Items["story"].Filled["author"] != 12 {
		t.Errorf("%d pages with %+v", v.Stats.Done, v.Report.Items["story"])
	}

	items, err := d.Items(ctx, v.ID, "story", 0, 20)
	if err != nil || len(items) != 12 {
		t.Fatalf("%d items, %v", len(items), err)
	}
	for _, i := range items {
		if title, _ := i.Data["title"].(string); !strings.HasPrefix(title, "Story ") {
			t.Errorf("title = %q", title)
		}
	}

	// Going back holds.
	back, err := d.Revert(ctx, "news", 1)
	if err != nil || back.Revision != 3 {
		t.Fatalf("revert = %+v, %v", back, err)
	}
	if again, err = d.Run(ctx, "news"); err != nil {
		t.Fatal(err)
	}
	if v = d.until(t, again.ID, model.Completed); v.Stats.Done != 25 {
		t.Errorf("%d pages after going back", v.Stats.Done)
	}
	if j, err := d.SavedJob(ctx, "news"); err != nil || j.Revision != 3 || j.Spec.Settings.Learn == nil || *j.Spec.Settings.Learn {
		t.Errorf("after another run the job is at %d, %v", j.Revision, err)
	}

	d.until(t, d.submit(t, src("fixed", "  settings {\n    learn = false\n  }")), model.Completed)
	if j, err := d.SavedJob(ctx, "fixed"); err != nil || j.Revision != 1 {
		t.Errorf("a job that is not to learn is at revision %d, %v", j.Revision, err)
	}
	all, err := d.Shared(ctx)
	all = slices.DeleteFunc(all, func(x model.Shared) bool { return x.Jobs == 0 })
	if err != nil || len(all) != 2 || all[0].Jobs != 2 || all[1].Jobs != 2 {
		t.Errorf("shared = %+v, %v", all, err)
	}
	if err := d.DeleteShared(ctx, "patterns", "live"); err == nil || model.AsError(err).Kind != model.KindConflict {
		t.Errorf("deleting patterns in use: %v", err)
	}
	if _, err := d.Save(ctx, "x.hcl", strings.Replace(src("x", ""), "@live", "@none", 1)); err == nil || !strings.Contains(err.Error(), "none") {
		t.Errorf("patterns there are not: %v", err)
	}
}

// TestSeveralExtractors stores two kinds of item from each page.
func TestSeveralExtractors(t *testing.T) {
	t.Parallel()
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, `<h1>Story</h1><i>Bo<i>Cy</i></i><p class="by">Ann</p><a href="/a">a</a><a href="/b">b</a>`)
	}))
	t.Cleanup(site.Close)
	d := start(t, settings(t))
	d.healthy(t)
	one := func(name, css string) string {
		return fmt.Sprintf("extractor %q {\n  prop \"text\" {\n    selector {\n      kind = \"css\"\n      value = %q\n    }\n  }\n}\n", name, css)
	}
	if _, err := d.Share(t.Context(), "l.hcl", "selectors \"byline\" {\n  selector {\n    kind = \"css\"\n    value = \".by\"\n  }\n}\nextractor \"writer\" {\n  prop \"text\" {\n    use = [\"byline\"]\n  }\n}\n"); err != nil {
		t.Fatal(err)
	}
	v := d.until(t, d.submit(t, fmt.Sprintf("job \"two\" {\n  start_urls = [%q]\n  rule {\n    extractors = [\"story\", \"writer\"]\n  }\n%s}", site.URL+"/", strings.Replace(one("story", "h1"), "{\n", `{
  prop "notes" {
    type = "list(object)"
    records {
      recurse = "in"
      root {
        selector {
          kind  = "css"
          value = "i"
        }
      }
      prop "text" {
        selector {
          kind  = "css"
          value = "i"
        }
      }
    }
  }
`, 1))), model.Completed)
	for _, name := range []string{"story", "writer"} {
		items, err := d.Items(t.Context(), v.ID, name, 0, 10)
		if err != nil || len(items) != 3 {
			t.Errorf("%d items of %s from 3 pages, %v", len(items), name, err)
			continue
		}
		if got := fmt.Sprint(items[0].Data["notes"]); name == "story" && got != "[map[in:[map[text:Cy]] text:BoCy]]" {
			t.Errorf("notes = %s", got)
		}
	}
	all, err := d.Shared(t.Context())
	all = slices.DeleteFunc(all, func(x model.Shared) bool { return x.Kind == model.SharedExtractor && x.Jobs == 0 })
	if err != nil || len(all) != 2 || all[1].Jobs != 1 {
		t.Errorf("shared = %+v, %v", all, err)
	}
	if _, err := d.Share(t.Context(), "l.hcl", "selectors \"bad\" {\n  selector {\n    kind = \"css\"\n    value = \"a[\"\n  }\n}"); err == nil {
		t.Error("a selector that does not compile was saved")
	}
}

// TestSiteChanges has a site change its pages, after which the job's first
// selector finds a slogan. The run after that prefers the one that still fits.
func TestSiteChanges(t *testing.T) {
	t.Parallel()
	var changed atomic.Bool
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		if r.URL.Path == "/" {
			for i := range 10 {
				fmt.Fprintf(w, `<a href="/s/%d">x</a>`, i)
			}
			return
		}
		name := "Story " + strings.TrimPrefix(r.URL.Path, "/s/")
		head := name
		if changed.Load() {
			head = "Subscribe " + name[len(name)-1:]
		}
		fmt.Fprintf(w, `<title>%s</title><h1>%s</h1><p class="t">%[1]s</p>`, name, head)
	}))
	t.Cleanup(site.Close)
	d := start(t, settings(t))
	d.healthy(t)
	ctx := t.Context()
	src := fmt.Sprintf("job \"shift\" {\n  start_urls = [%q]\n  rule {\n    id = \"home\"\n    allow = [\"^/$\"]\n  }\n  rule {\n    id = \"s\"\n    allow = [\"^/s/\"]\n    extractor = \"story\"\n  }\n  extractor \"story\" {\n    prop \"title\" {\n      required = true\n", site.URL+"/")
	for i, css := range []string{"h1", ".t", "title"} {
		src += fmt.Sprintf("      selector {\n        kind = \"css\"\n        value = %q\n        priority = %d\n      }\n", css, 3-i)
	}
	src += "    }\n  }\n  settings {\n    delay = \"0s\"\n    cache_ttl = \"0s\"\n  }\n}"
	title := func(id string) string {
		t.Helper()
		items, err := d.Items(ctx, id, "story", 0, 1)
		if err != nil || len(items) != 1 {
			t.Fatalf("%+v, %v", items, err)
		}
		s, _ := items[0].Data["title"].(string)
		return s
	}
	fits := func(least int) {
		t.Helper()
		eventually(t, "the analyzer to have looked", func() bool {
			e, err := d.Evidence(ctx, "shift")
			return err == nil && len(e.Selectors) == 3 && e.Selectors[0].Seen >= least
		})
	}
	v := d.until(t, d.submit(t, src), model.Completed)
	if got := title(v.ID); !strings.HasPrefix(got, "Story") {
		t.Errorf("title %q", got)
	}
	fits(10)
	changed.Store(true)
	run := func() model.JobView {
		t.Helper()
		j, err := d.Run(ctx, "shift")
		if err != nil {
			t.Fatal(err)
		}
		return d.until(t, j.ID, model.Completed)
	}
	if v = run(); !strings.HasPrefix(title(v.ID), "Subscribe") {
		t.Errorf("title %q before anyone could know", title(v.ID))
	}
	fits(20)
	stream := func(q apiclient.Stream, most int) (out []model.FeedItem) {
		t.Helper()
		enough := errors.New("enough")
		if err := d.Stream(ctx, &q, func(i model.FeedItem) error {
			if out = append(out, i); len(out) == most {
				return enough
			}
			return nil
		}); err != nil && !errors.Is(err, enough) {
			t.Fatal(err)
		}
		return out
	}
	all := stream(apiclient.Stream{Jobs: []string{"shift"}, After: "0", Stop: true}, 0)
	if len(all) != 20 || all[0].JobName != "shift" || all[0].Data["title"] == nil {
		t.Errorf("streamed %d items, the first %+v", len(all), all[0])
	}
	if l := stream(apiclient.Stream{Jobs: []string{v.ID}, After: "0", Stop: true}, 0); len(l) != 10 {
		t.Errorf("streamed %d items of the run", len(l))
	}
	if l := stream(apiclient.Stream{Types: []string{"asset"}, After: "0", Stop: true}, 0); len(l) != 0 {
		t.Errorf("streamed %d assets", len(l))
	}
	for _, q := range []apiclient.Stream{{Jobs: []string{"nope"}}, {Types: []string{"nope"}}} {
		if err := d.Stream(ctx, &q, func(model.FeedItem) error { return nil }); model.AsError(err).Kind != model.KindNotFound || apiclient.Lost(err) {
			t.Errorf("stream of %+v: %v", q, err)
		}
	}
	// One that is open gets the items of the next run, and those alone.
	next := make(chan []model.FeedItem, 1)
	go func() {
		var got []model.FeedItem
		_ = d.Stream(ctx, &apiclient.Stream{Jobs: []string{"shift"}}, func(i model.FeedItem) error {
			if got = append(got, i); len(got) == 10 {
				return errors.New("enough")
			}
			return nil
		})
		next <- got
	}()
	time.Sleep(time.Second)
	// A model that asks for more pages leaves the order alone.
	m := model.Statistical{Name: learn.FitModel, Values: map[string]float64{"pages": 1000}}
	if m, err := d.SaveModel(ctx, m); err != nil || m.Revision != 1 || m.Values["pages"] != 1000 || m.Values["keep"] != 0.99 {
		t.Fatalf("saved model %+v, %v", m, err)
	}
	if v = run(); len(v.Ranks) != 0 {
		t.Errorf("ranks %+v by a model that asks for 1000 pages", v.Ranks)
	}
	select {
	case got := <-next:
		for _, i := range got {
			if i.Job != v.ID {
				t.Errorf("streamed an item of run %s, not of %s", i.Job, v.ID)
			}
		}
		if len(got) != 10 {
			t.Errorf("streamed %d new items", len(got))
		}
	case <-time.After(20 * time.Second):
		t.Error("the new items were not streamed")
	}
	if err := d.ResetModel(ctx, learn.FitModel); err != nil {
		t.Fatal(err)
	}
	fits(30)
	if v = run(); len(v.Ranks) != 1 || !strings.HasPrefix(title(v.ID), "Story") {
		t.Errorf("title %q with ranks %+v", title(v.ID), v.Ranks)
	}
	k, err := d.Check(ctx, "shift")
	if err != nil || !slices.ContainsFunc(k.Findings, func(f model.Finding) bool { return strings.Contains(f.Problem, "no longer fits") }) {
		t.Errorf("check %+v, %v", k, err)
	}
}
