package app

import (
	"context"
	"fmt"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
)

// web is an internet of its own: every host has a front page and two more.
type web struct {
	mu    sync.Mutex
	asked int
}

var webs sync.Map

func init() {
	downloader.Register("fake", func(c *config.Downloader) (downloader.Downloader, error) {
		w, _ := webs.Load(c.UserAgent)
		return w.(*web), nil
	})
}

func (w *web) Download(_ context.Context, raw string, _ http.Header) (downloader.Response, error) {
	u, err := url.Parse(raw)
	if err != nil {
		return downloader.Response{}, err
	}
	if u.Path == "/robots.txt" {
		return downloader.Response{Status: 404}, nil
	}
	w.mu.Lock()
	w.asked++
	w.mu.Unlock()
	time.Sleep(2 * time.Millisecond)
	body := "<title>" + raw + "</title>"
	if u.Path == "/" {
		body += "<a href=/a>a</a><a href=/b>b</a>"
	}
	return downloader.Response{Status: 200, ContentType: "text/html", Body: []byte(body)}, nil
}

func fromEnv(name string, n int) int {
	if v, err := strconv.Atoi(os.Getenv(name)); err == nil {
		return v
	}
	return n
}

// TestOneJobManyDomains crawls a list of domains as one job.
// SCRATCHY_TEST_LIST makes the list longer.
func TestOneJobManyDomains(t *testing.T) {
	n := fromEnv("SCRATCHY_TEST_LIST", 300)
	t.Parallel()
	w := &web{}
	webs.Store("one/1", w)
	cfg := settings(t)
	cfg.Downloader = &config.Downloader{Type: "fake", UserAgent: "one/1"}
	d := start(t, cfg)
	d.healthy(t)
	var list strings.Builder
	for i := range n {
		fmt.Fprintf(&list, "site%d.example\n", i)
	}
	if _, err := d.ImportDomains(t.Context(), "all", list.String(), true); err != nil {
		t.Fatal(err)
	}
	began := time.Now()
	id := d.submit(t, "job \"all\" {\n  domain_lists = [\"all\"]\n  settings {\n    concurrency = 64\n    concurrent_domains = 32\n  }\n}")
	var v model.JobView
	for end := time.Now().Add(9 * time.Minute); time.Now().Before(end); time.Sleep(200 * time.Millisecond) {
		var err error
		if v, err = d.Job(t.Context(), id); err == nil && v.State.Terminal() {
			break
		}
	}
	took := time.Since(began)
	t.Logf("%d domains and %d pages in %s: %.0f pages a second", n, w.asked, took, float64(w.asked)/took.Seconds())
	if v.State != model.Completed || v.Stats == nil || v.Stats.Done != 3*n || w.asked != 3*n {
		t.Errorf("%s with %+v, %d pages asked for, want %d", v.State, v.Stats, w.asked, 3*n)
	}
}

// TestManyDomains crawls a list of domains, a job for each, a few at once.
// SCRATCHY_TEST_DOMAINS and SCRATCHY_TEST_AT_ONCE make it larger.
func TestManyDomains(t *testing.T) {
	n, most := fromEnv("SCRATCHY_TEST_DOMAINS", 60), fromEnv("SCRATCHY_TEST_AT_ONCE", 10)
	t.Parallel()
	w := &web{}
	webs.Store("many/1", w)
	cfg := settings(t)
	cfg.Downloader = &config.Downloader{Type: "fake", UserAgent: "many/1"}
	cfg.Scheduler = &config.Scheduler{ConcurrentJobs: most}
	d := start(t, cfg)
	d.healthy(t)
	var list strings.Builder
	for i := range n {
		fmt.Fprintf(&list, "site%d.example\n", i)
	}
	if _, err := d.ImportDomains(t.Context(), "many", list.String(), true); err != nil {
		t.Fatal(err)
	}
	began := time.Now()
	if c, err := d.CrawlDomains(t.Context(), "many", "", "", false); err != nil || c.Jobs != n || c.Queued != n {
		t.Fatalf("crawl = %+v, %v", c, err)
	}
	t.Logf("%d jobs saved in %s", n, time.Since(began))
	busiest, left := 0, n
	for end := time.Now().Add(9 * time.Minute); left > 0 && time.Now().Before(end); time.Sleep(200 * time.Millisecond) {
		w.mu.Lock()
		done := w.asked == 3*n // before the list, which has every job then
		w.mu.Unlock()
		busy, err := d.SavedJobs(t.Context(), url.Values{"status": {"running"}, "limit": {"1000"}})
		if err != nil {
			t.Fatal(err)
		}
		busiest = max(busiest, len(busy))
		if done && len(busy) == 0 {
			left = 0
		}
	}
	took := time.Since(began)
	t.Logf("%d domains and %d pages in %s: %.1f domains a second, %d at once", n, w.asked, took, float64(n)/took.Seconds(), busiest)
	if left > 0 || w.asked != 3*n {
		t.Errorf("%d pages were asked for, want %d", w.asked, 3*n)
	}
	if busiest > most || busiest == 0 {
		t.Errorf("%d domains at once, want %d at most", busiest, most)
	}
	if j, err := d.SavedJob(t.Context(), "site7.example"); err != nil || j.RunsOK != 1 || j.Status != "idle" {
		t.Errorf("a job = %+v, %v", j.SavedJob, err)
	}
	cached, _ := filepath.Glob(filepath.Join(cfg.DataDir, "cache", "*", "*.json"))
	if len(cached) != 3*n {
		t.Errorf("%d pages in the cache folder, want %d", len(cached), 3*n)
	}
	if again, err := d.RunMany(t.Context(), url.Values{"q": {"site7.example"}}); err != nil || again != 1 {
		t.Errorf("queued %d again, %v", again, err)
	}
}
