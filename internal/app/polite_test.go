package app

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

// A site that is too busy loses no page, though no throttle is set up.
func TestBusySite(t *testing.T) {
	var mu sync.Mutex
	asked := 0
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		if r.URL.Path == "/robots.txt" {
			w.WriteHeader(http.StatusNotFound)
			return
		}
		if asked++; asked > 3 && asked < 7 {
			w.Header().Set("Retry-After", "1")
			w.WriteHeader(http.StatusTooManyRequests)
			return
		}
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>x</title>")
		if r.URL.Path == "/" {
			for i := range 8 {
				fmt.Fprintf(w, "<a href=/%d>x</a>", i)
			}
		}
	}))
	defer srv.Close()
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, fmt.Sprintf(`job "busy" {
  domains    = ["127.0.0.1"]
  start_urls = [%q]
  rule {}
  settings {
    concurrency = 8
    per_host    = 8
    retries     = 3
    cache_ttl   = "0s"
  }
}`, srv.URL+"/"))
	if v := d.until(t, id, model.Completed); v.Stats.Counts != (model.Counts{Done: 9}) {
		t.Errorf("counts = %+v, want 9 done", v.Stats.Counts)
	}
}

func TestAnnouncedFeeds(t *testing.T) {
	big := "<p>" + strings.Repeat("word ", 50000) + "</p>"
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		switch {
		case r.URL.Path == "/":
			fmt.Fprint(w, `<title>Home</title><link rel=alternate type="application/rss+xml" href=/feed>`)
		case r.URL.Path == "/feed":
			w.Header().Set("Content-Type", "application/rss+xml")
			fmt.Fprintf(w, "<rss><channel><title>F</title><item><link>http://%s/thing/1</link></item><item><link>http://%s/thing/2</link></item></channel></rss>", r.Host, r.Host)
		case strings.HasPrefix(r.URL.Path, "/thing/"):
			fmt.Fprintf(w, "<title>%s</title>%s<h2>end</h2>", r.URL.Path, big)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer srv.Close()
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, fmt.Sprintf(`job "things" {
  domains    = ["127.0.0.1"]
  start_urls = [%q]
  rule {
    allow         = ["^/thing/"]
    content_types = ["html"]
    extractor     = "thing"
  }
  rule {
    allow         = ["^/$"]
    content_types = ["html"]
  }
  extractor "thing" {
    prop "name" {
      required = true
      selector {
        kind  = "css"
        value = "title"
      }
    }
    prop "end" {
      selector {
        kind  = "css"
        value = "h2"
      }
    }
  }
  settings {
    feeds     = true
    page_size = "20KB"
  }
}`, srv.URL+"/"))
	v := d.until(t, id, model.Completed)
	if v.Stats.Done != 4 || v.Report.Bytes > 45000 {
		t.Errorf("%+v, %d bytes; want 4 pages of which two are cut", v.Stats.Counts, v.Report.Bytes)
	}
	got := d.items(t, id, "thing")
	if len(got) != 2 {
		t.Fatalf("%d items, want those of the feed", len(got))
	}
	for _, i := range got {
		if i.Data["end"] != nil || i.Data["name"] == nil {
			t.Errorf("a page that was cut: %v", i.Data)
		}
	}
	p, err := d.Probe(t.Context(), srv.URL+"/", "1KB")
	if err != nil || p.Title != "Home" || len(p.Feeds) != 1 || p.Cut {
		t.Errorf("probe: %+v, %v", p, err)
	}
	began := time.Now()
	if p, err := d.Probe(t.Context(), srv.URL+"/thing/1", "1KB"); err != nil || !p.Cut || p.Read != 1000 || time.Since(began) > 10*time.Second {
		t.Errorf("probe of a long page: %+v, %v", p, err)
	}
	if _, err := d.Probe(t.Context(), "nothing", ""); err == nil {
		t.Error("probe of no URL")
	}
}
