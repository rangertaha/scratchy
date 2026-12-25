package app

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os/exec"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

// TestBrowser crawls a site whose first page is empty until its script has run.
func TestBrowser(t *testing.T) {
	t.Parallel()
	var mu sync.Mutex
	asked := map[string]int{}
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		asked[r.URL.Path]++
		mu.Unlock()
		w.Header().Set("Content-Type", "text/html")
		switch r.URL.Path {
		case "/":
			fmt.Fprint(w, `<div id="app"></div><script>document.getElementById("app").innerHTML = "<h1>made by script</h1><a href=/plain>more</a><a href=/leave>away</a>"</script>`)
		case "/plain":
			fmt.Fprint(w, "<h1>as sent</h1>"+strings.Repeat("words ", 100)+"<script>document.title = 1</script>")
		case "/leave":
			fmt.Fprint(w, `<script>location = "http://localhost:" + location.port + "/elsewhere"</script>`)
		case "/elsewhere":
			fmt.Fprint(w, "<h1>not of the job</h1>")
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(site.Close)
	run := func(t *testing.T, services []string, render string) (titles []string, v model.JobView) {
		cfg := settings(t)
		cfg.Services = services
		d := start(t, cfg)
		d.healthy(t)
		for i := range 2 { // the second time from the cache
			id := d.submit(t, fmt.Sprintf(`job "b" {
  start_urls = [%q]
  rule {
    id        = "all"
    allow     = ["^/"]
    extractor = "page"
  }
  extractor "page" {
    prop "title" {
      selector {
        kind  = "css"
        value = "h1"
      }
    }
  }
  settings {
    %s
    learn = false
  }
}`, site.URL+"/", render))
			v = d.until(t, id, model.Completed)
			items, err := d.Items(t.Context(), id, "", 0, 10)
			if err != nil {
				t.Fatal(err)
			}
			var l []string
			for _, it := range items {
				l = append(l, fmt.Sprint(it.Data["title"]))
			}
			slices.Sort(l)
			if i > 0 && !slices.Equal(l, titles) {
				t.Errorf("from the cache %v, not %v", l, titles)
			}
			titles = l
		}
		return titles, v
	}
	t.Run("with", func(t *testing.T) {
		if _, err := exec.LookPath("chromedriver"); err != nil {
			if _, err := exec.LookPath("geckodriver"); err != nil {
				t.Skip("no driver")
			}
		}
		if l, v := run(t, config.Services, ""); !slices.Equal(l, []string{"as sent", "made by script"}) {
			t.Errorf("items %v, %+v", l, v.Report)
		}
		mu.Lock()
		defer mu.Unlock()
		if asked["/plain"] != 1 {
			t.Errorf("a page with text was asked for %d times", asked["/plain"])
		}
	})
	without := slices.DeleteFunc(slices.Clone(config.Services), func(s string) bool { return s == "webdriver" })
	t.Run("without", func(t *testing.T) {
		if l, v := run(t, without, ""); len(l) != 0 || v.Stats.Done == 0 {
			t.Errorf("items %v, %+v", l, v.Stats)
		}
	})
}
