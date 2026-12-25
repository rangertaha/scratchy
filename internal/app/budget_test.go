package app

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

// TestByteLimit ends a run once it has downloaded enough.
func TestByteLimit(t *testing.T) {
	t.Parallel()
	const size = 10_000
	var asked atomic.Int32
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/robots.txt" {
			http.NotFound(w, r)
			return
		}
		asked.Add(1)
		w.Header().Set("Content-Type", "text/html")
		page := "<title>x</title>"
		if r.URL.Path == "/" {
			for i := range 50 {
				page += fmt.Sprintf(`<a href="/%d">x</a>`, i)
			}
		}
		fmt.Fprint(w, page+strings.Repeat(" ", size-len(page)))
	}))
	t.Cleanup(site.Close)
	d := start(t, settings(t))
	d.healthy(t)
	run := func(limit string) model.JobView {
		t.Helper()
		asked.Store(0)
		id := d.submit(t, fmt.Sprintf("job \"b\" {\n start_urls = [%q]\n settings {\n concurrency = 2\n cache_ttl = \"0s\"\n %s\n }\n}", site.URL+"/", limit))
		return d.until(t, id, model.Completed)
	}
	// Two at once, so one page more than the ten that fit at most.
	if v := run(`byte_limit = "100KB"`); asked.Load() < 10 || asked.Load() > 11 || v.Stats.Done != int(asked.Load()) || v.Stats.Done+v.Stats.Skipped != 51 {
		t.Errorf("%d pages asked for, %+v", asked.Load(), v.Stats)
	}
	eventually(t, "the numbers of the site", func() bool {
		l, err := d.SiteTotals(t.Context(), 1, "bytes", 5)
		return err == nil && len(l) == 1 && l[0].Bytes == int64(size)*l[0].OK && l[0].OK >= 10 && l[0].Fetches == l[0].OK && l[0].OK+l[0].Skipped == 51 && l[0].Items == l[0].OK
	})
	if v := run(""); asked.Load() != 51 || v.Stats.Done != 51 {
		t.Errorf("without a limit %d pages asked for, %+v", asked.Load(), v.Stats)
	}
}
