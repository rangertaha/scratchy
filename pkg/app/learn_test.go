package app

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/store"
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
			fmt.Fprintf(w, `<h1>Story %d</h1><div class="credit"><b>Writer %d</b></div>`, n, n)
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
		return err == nil && v.Report != nil && len(v.Report.Learned) == 2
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
