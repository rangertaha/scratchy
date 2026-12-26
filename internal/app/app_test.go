package app

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/natsctl"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	"github.com/rangertaha/scratchy/internal/store"
)

const products = 30

// site is a shop: a listing in pages, products, a feed and some trouble.
type site struct {
	*httptest.Server
	mu    sync.Mutex
	hits  map[string]int
	delay time.Duration
}

func newSite(t *testing.T) *site {
	s := &site{hits: map[string]int{}}
	s.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		s.mu.Lock()
		s.hits[r.URL.Path]++
		n, delay := s.hits[r.URL.Path], s.delay
		s.mu.Unlock()
		time.Sleep(delay)
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		var id int
		switch {
		case r.URL.Path == "/robots.txt":
			fmt.Fprint(w, "User-agent: *\nDisallow: /secret\n")
		case r.URL.Path == "/":
			fmt.Fprint(w, `<title>Shop</title><a href="/secret">s</a><a href="/missing">m</a><a href="/flaky">f</a><a href="/old">o</a><a href="http://elsewhere.test/">e</a><a href="/feed.xml">feed</a>`)
			for i := range products {
				fmt.Fprintf(w, `<a href="/p/%d#x">p</a>`, i)
			}
		case r.URL.Path == "/old":
			http.Redirect(w, r, "/p/0", http.StatusMovedPermanently)
		case r.URL.Path == "/flaky" && n == 1:
			w.WriteHeader(http.StatusServiceUnavailable)
		case r.URL.Path == "/flaky":
			fmt.Fprint(w, "ok")
		case r.URL.Path == "/feed.xml":
			w.Header().Set("Content-Type", "application/rss+xml")
			fmt.Fprint(w, `<rss><channel><item><title>News</title><link>/p/1</link></item></channel></rss>`)
		default:
			if _, err := fmt.Sscanf(r.URL.Path, "/p/%d", &id); err != nil {
				http.NotFound(w, r)
				return
			}
			fmt.Fprintf(w, `<h1>Product %d</h1><b class="price">$1,%03d.50</b><a href="/">home</a>`, id, id)
		}
	}))
	t.Cleanup(s.Close)
	return s
}

func (s *site) hit(path string) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.hits[path]
}

func (s *site) slow(d time.Duration) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.delay = d
}

func (s *site) spec(name, settings string) string {
	return fmt.Sprintf(`
job "%s" {
  start_urls = ["%s/"]
  rule {
    allow = ["^/$", "^/(secret|missing|flaky|old)$"]
  }
  rule {
    allow     = ["^/p/\\d+$"]
    follow    = false
    extractor = "product"
  }
  rule {
    content_types = ["xml"]
    extractor     = "entry"
  }
  extractor "product" {
    unique = ["name"]
    prop "name" {
      required = true
      selector {
        kind  = "css"
        value = "h1"
      }
    }
    prop "price" {
      type = "number"
      selector {
        kind  = "css"
        value = ".price"
      }
    }
  }
  extractor "entry" {
    root {
      many = true
      selector {
        kind  = "xpath"
        value = "//item"
      }
    }
    prop "title" {
      selector {
        kind  = "xpath"
        value = "title"
      }
    }
  }
  settings {
    concurrency = 16
    per_host    = 16
    %s
  }
}`, name, s.URL, settings)
}

var port atomic.Int32

// freeAddr returns an address nothing listens on. It is below the ports the
// system hands out, or another test's web site could take it first.
func freeAddr(t *testing.T) string {
	t.Helper()
	for range 1000 {
		addr := fmt.Sprintf("127.0.0.1:%d", 20000+os.Getpid()%100*100+int(port.Add(1))%100)
		if l, err := net.Listen("tcp", addr); err == nil {
			_ = l.Close()
			return addr
		}
	}
	t.Fatal("no free port")
	return ""
}

type logs struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (l *logs) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.b.Write(p)
}

type daemonProc struct {
	*apiclient.Client
	cfg    *config.Config
	url    string
	reload chan struct{}
	stop   func()
}

func settings(t *testing.T) *config.Config {
	dir := t.TempDir()
	return &config.Config{
		DataDir: dir, JobsDir: filepath.Join(dir, "jobs.d"), TypesDir: filepath.Join(dir, "types.d"), TopicsDir: filepath.Join(dir, "topics.d"), NATS: &config.NATS{Listen: freeAddr(t)},
		API: &config.API{Listen: freeAddr(t)}, Downloader: &config.Downloader{AllowPrivate: true, UserAgent: "test/1"},
	}
}

// template is a database with all that a new one is filled with. To fill one for
// each test would keep the disk busy.
var template = sync.OnceValues(func() ([]byte, error) {
	dir, err := os.MkdirTemp("", "scratchy")
	if err != nil {
		return nil, err
	}
	defer func() { _ = os.RemoveAll(dir) }()
	s, err := store.Open(&config.Backend{Type: "sqlite"}, dir)
	if err != nil {
		return nil, err
	}
	if err := s.Close(); err != nil {
		return nil, err
	}
	return os.ReadFile(filepath.Join(dir, "scratchy.db"))
})

func seeded(t *testing.T, cfg *config.Config) {
	t.Helper()
	path := filepath.Join(cfg.DataDir, "scratchy.db")
	if _, err := os.Stat(path); err == nil || cfg.Database.Type != "sqlite" {
		return
	}
	data, err := template()
	if err == nil {
		err = errors.Join(os.MkdirAll(cfg.DataDir, 0o700), os.WriteFile(path, data, 0o600))
	}
	if err != nil {
		t.Fatal(err)
	}
}

func start(t *testing.T, cfg *config.Config) *daemonProc {
	t.Helper()
	if err := cfg.Finish("test/1"); err != nil {
		t.Fatal(err)
	}
	seeded(t, cfg)
	ctx, cancel := context.WithCancel(context.Background())
	out := &logs{}
	d := &daemonProc{cfg: cfg, url: "http://" + cfg.API.Listen, reload: make(chan struct{}, 1)}
	d.Client = apiclient.New(d.url, cfg.API.Token)
	done := make(chan error, 1)
	go func() {
		done <- Run(ctx, cfg, "test", slog.New(slog.NewTextHandler(out, &slog.HandlerOptions{Level: slog.LevelInfo})), d.reload)
	}()
	d.stop = sync.OnceFunc(func() {
		cancel()
		select {
		case err := <-done:
			if err != nil {
				t.Errorf("run: %v", err)
			}
		case <-time.After(60 * time.Second): // a busy disk can take long to sync
			buf := make([]byte, 1<<20)
			t.Errorf("did not stop:\n%s", buf[:runtime.Stack(buf, true)])
		}
	})
	t.Cleanup(func() {
		d.stop()
		if t.Failed() {
			out.mu.Lock()
			defer out.mu.Unlock()
			t.Log(out.b.String())
		}
	})
	if slices.Contains(cfg.Services, "api") {
		eventually(t, "the API", func() bool { _, err := d.Jobs(context.Background(), "", 1); return err == nil })
	}
	return d
}

func eventually(t *testing.T, what string, ok func() bool) {
	t.Helper()
	for end := time.Now().Add(40 * time.Second); time.Now().Before(end); time.Sleep(50 * time.Millisecond) {
		if ok() {
			return
		}
	}
	t.Fatalf("timed out waiting for %s", what)
}

func (d *daemonProc) healthy(t *testing.T) {
	t.Helper()
	eventually(t, "health", func() bool {
		r, err := http.Get(d.url + "/healthz")
		if err != nil {
			return false
		}
		_ = r.Body.Close()
		return r.StatusCode == http.StatusOK
	})
}

func (d *daemonProc) submit(t *testing.T, spec string) string {
	t.Helper()
	j, err := d.Submit(t.Context(), "job.hcl", spec)
	if err != nil {
		t.Fatal(err)
	}
	return j.ID
}

func (d *daemonProc) until(t *testing.T, id string, state model.State) model.JobView {
	t.Helper()
	var j model.JobView
	eventually(t, id+" to be "+string(state), func() bool {
		var err error
		if j, err = d.Job(t.Context(), id); err != nil {
			return false
		}
		if j.State.Terminal() && j.State != state {
			t.Fatalf("job is %s (%s), want %s", j.State, j.Reason, state)
		}
		return j.State == state && (!state.Terminal() || len(j.Cleanup) == 0)
	})
	return j
}

func (d *daemonProc) items(t *testing.T, id, extractor string) []model.Record {
	t.Helper()
	r, err := d.Items(t.Context(), id, extractor, 0, 1000)
	if err != nil {
		t.Fatal(err)
	}
	return r
}

func TestCrawl(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, s.spec("shop", "export_file = true"))
	j := d.until(t, id, model.Completed)

	// 1 home, 30 products, flaky, old and the feed; missing fails; secret is
	// kept out by robots.txt.
	if want := (model.Counts{Done: products + 4, Failed: 1, Skipped: 1}); j.Stats == nil || j.Stats.Counts != want || j.Stats.Queued+j.Stats.InFlight != 0 {
		t.Errorf("stats = %+v, want %+v", j.Stats, want)
	}
	if s.hit("/secret") != 0 || s.hit("/flaky") != 2 || s.hit("/p/0") != 1 || s.hit("/robots.txt") != 1 {
		t.Errorf("hits = %v", s.hits)
	}
	got := d.items(t, id, "product")
	prices := map[any]any{}
	for _, r := range got {
		prices[r.Data["name"]] = r.Data["price"]
	}
	if len(got) != products || prices["Product 7"] != 1007.5 {
		t.Errorf("%d products, prices %v", len(got), prices)
	}
	if e := d.items(t, id, "entry"); len(e) != 1 || e[0].Data["title"] != "News" {
		t.Errorf("entries = %v", e)
	}
	r := j.Report
	if r == nil || r.Statuses["200"] != products+3 || r.Statuses["503"] != 1 || r.Errors["http 404"] != 1 || r.Skips["robots.txt"] != 1 ||
		r.Items["product"] == nil || r.Items["product"].Accepted != products || r.Items["product"].Filled["price"] != products {
		t.Errorf("report = %+v", r)
	}
	f, err := os.ReadFile(filepath.Join(d.cfg.DataDir, "files", "exports", id+".jsonl"))
	if err != nil || bytes.Count(f, []byte("\n")) != products+1 {
		t.Errorf("export: %d lines, %v", bytes.Count(f, []byte("\n")), err)
	}

	// A second run reads the same pages from the cache.
	again := d.until(t, d.submit(t, s.spec("again", "")), model.Completed)
	if s.hit("/p/3") != 1 || again.Report.CacheHits < products {
		t.Errorf("second run: /p/3 fetched %d times, %d cache hits", s.hit("/p/3"), again.Report.CacheHits)
	}
	if n := len(d.items(t, again.ID, "product")); n != products {
		t.Errorf("second run stored %d products", n)
	}
	// Once the time is up, or without a cache, they are fetched.
	d.until(t, d.submit(t, s.spec("fresh", `cache_ttl = "1ns"`)), model.Completed)
	if s.hit("/p/3") != 2 {
		t.Errorf("after the ttl /p/3 was fetched %d times", s.hit("/p/3"))
	}

	if err := d.Delete(t.Context(), id); err != nil {
		t.Fatal(err)
	}
	if _, err := d.Job(t.Context(), id); err == nil || model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("deleted job: %v", err)
	}
}

func TestNoRules(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	d := start(t, settings(t))
	id := d.submit(t, fmt.Sprintf("job \"all\" {\nstart_urls = [%q]\n}", s.URL))
	d.until(t, id, model.Completed)
	all := d.items(t, id, "")
	kinds := map[bool]int{}
	for _, r := range all {
		_, xml := r.Data["entries"]
		kinds[xml]++
	}
	if len(all) != products+3 || kinds[true] != 1 {
		t.Errorf("%d records, %v", len(all), kinds)
	}
}

func TestLimitsAndControl(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	d := start(t, settings(t))
	j := d.until(t, d.submit(t, s.spec("few", "page_limit = 5")), model.Completed)
	if n := j.Stats.Done + j.Stats.Failed + j.Stats.Skipped; n != 6 { // the fifth redirects to the sixth
		t.Errorf("page_limit 5 took %d pages, want 5 and one redirected to", n)
	}

	id := d.submit(t, s.spec("slow", "delay = \"200ms\"\n cache_ttl = \"0s\""))
	eventually(t, "progress", func() bool { j, err := d.Job(t.Context(), id); return err == nil && j.Stats != nil && j.Stats.Done > 1 })
	if _, err := d.Control(t.Context(), id, "pause"); err != nil {
		t.Fatal(err)
	}
	time.Sleep(700 * time.Millisecond)
	before, _ := d.Job(t.Context(), id)
	time.Sleep(700 * time.Millisecond)
	after, _ := d.Job(t.Context(), id)
	if before.State != model.Paused || before.Stats.Counts != after.Stats.Counts {
		t.Errorf("went on while paused: %+v then %+v", before.Stats, after.Stats)
	}
	if err := d.Delete(t.Context(), id); err == nil || model.AsError(err).Kind != model.KindConflict {
		t.Errorf("deleting a paused job: %v", err)
	}
	if _, err := d.Control(t.Context(), id, "resume"); err != nil {
		t.Fatal(err)
	}
	eventually(t, "progress after resuming", func() bool { j, _ := d.Job(t.Context(), id); return j.Stats.Done > after.Stats.Done })
	if _, err := d.Control(t.Context(), id, "cancel"); err != nil {
		t.Fatal(err)
	}
	d.until(t, id, model.Cancelled)
	if _, err := d.Control(t.Context(), id, "resume"); err == nil || model.AsError(err).Kind != model.KindConflict {
		t.Errorf("resuming a cancelled job: %v", err)
	}
}

func TestDepthLimit(t *testing.T) {
	t.Parallel()
	// Every page links to the next one, and /2 is also reached by a redirect.
	chain := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/robots.txt" {
			http.NotFound(w, r)
			return
		}
		n := 0
		_, _ = fmt.Sscanf(r.URL.Path, "/%d", &n)
		if r.URL.Path == "/hop" {
			http.Redirect(w, r, "/2", http.StatusFound)
			return
		}
		w.Header().Set("Content-Type", "text/html")
		if n == 1 {
			fmt.Fprint(w, `<a href="/hop">next</a>`)
			return
		}
		fmt.Fprintf(w, `<a href="/%d">next</a>`, n+1)
	}))
	t.Cleanup(chain.Close)
	d := start(t, settings(t))
	for limit, want := range map[int]map[string]int{
		1: {"0": 1, "1": 1},
		// A redirect is not a link: /hop and /2 are both at depth 2.
		3: {"0": 1, "1": 1, "2": 2, "3": 1},
	} {
		id := d.submit(t, fmt.Sprintf("job \"deep\" {\nstart_urls = [%q]\nsettings {\ndepth_limit = %d\n}\n}", chain.URL, limit))
		if j := d.until(t, id, model.Completed); !maps.Equal(j.Report.Depths, want) {
			t.Errorf("depth_limit %d: pages by depth = %v, want %v", limit, j.Report.Depths, want)
		}
	}
}

func TestOperatorPausesFailingJob(t *testing.T) {
	t.Parallel()
	bad := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/" {
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", "text/html")
		for i := range 300 {
			fmt.Fprintf(w, `<a href="/x%d">x</a>`, i)
		}
	}))
	t.Cleanup(bad.Close)
	d := start(t, settings(t))
	id := d.submit(t, fmt.Sprintf("job \"bad\" {\nstart_urls = [%q]\nsettings {\ndelay = \"20ms\"\n}\n}", bad.URL))
	if j := d.until(t, id, model.Paused); !strings.Contains(j.Reason, "pages failed") {
		t.Errorf("reason = %q", j.Reason)
	}
}

func TestRestartKeepsGoing(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	s.slow(200 * time.Millisecond)
	cfg := settings(t)
	d := start(t, cfg)
	id := d.submit(t, strings.Replace(s.spec("long", `cache_ttl = "0s"`), "per_host    = 16", "per_host    = 2", 1))
	eventually(t, "progress", func() bool { j, err := d.Job(t.Context(), id); return err == nil && j.Stats != nil && j.Stats.Done > 5 })
	d.stop()
	s.mu.Lock()
	fetched := len(s.hits)
	s.mu.Unlock()
	if fetched >= products {
		t.Fatal("the crawl was over before the restart")
	}
	j := start(t, cfg).until(t, id, model.Completed)
	if want := (model.Counts{Done: products + 4, Failed: 1, Skipped: 1}); j.Stats.Counts != want {
		t.Errorf("counts = %+v, want %+v", j.Stats.Counts, want)
	}
}

// TestInstancesShareWork runs two copies of the services on one NATS server and
// stops one of them half way.
func TestInstancesShareWork(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	s.slow(100 * time.Millisecond)
	nats := freeAddr(t)
	one := settings(t)
	one.NATS = &config.NATS{Listen: nats, Token: "secret"}
	first := start(t, one)
	first.healthy(t)
	two := settings(t)
	two.NATS = &config.NATS{URL: "nats://" + nats, Token: "secret"}
	// Both run every service, but one SQLite file is used: that of the first.
	second := start(t, two)
	eventually(t, "both instances", func() bool {
		o, err := first.Services(t.Context())
		return err == nil && len(o.Instances) == 2*len(config.Services)-1
	})

	var ids []string
	for i := range 6 {
		ids = append(ids, first.submit(t, strings.Replace(s.spec(fmt.Sprint("job", i), `cache_ttl = "0s"`), "per_host    = 16", "per_host    = 2", 1)))
	}
	busy := func(service string) int {
		r, err := http.Get(first.url + "/metrics")
		if err != nil {
			return 0
		}
		defer func() { _ = r.Body.Close() }()
		text, _ := io.ReadAll(r.Body)
		n := 0
		for line := range strings.Lines(string(text)) {
			if strings.HasPrefix(line, "scratchy_messages_total") && strings.Contains(line, `service="`+service+`"`) && !strings.HasSuffix(line, " 0\n") {
				n++
			}
		}
		return n
	}
	for _, name := range []string{"downloader", "scheduler", "htmlspider"} {
		eventually(t, "both "+name+" instances to work", func() bool { return busy(name) == 2 })
	}
	second.stop()
	for _, id := range ids {
		j := first.until(t, id, model.Completed)
		if want := (model.Counts{Done: products + 4, Failed: 1, Skipped: 1}); j.Stats.Counts != want {
			t.Errorf("%s: counts = %+v, want %+v", j.Spec.Name, j.Stats.Counts, want)
		}
		if n := len(first.items(t, id, "product")); n != products {
			t.Errorf("%s: %d products", j.Spec.Name, n)
		}
	}
}

func TestJobFiles(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	cfg := settings(t)
	if err := os.MkdirAll(cfg.JobsDir, 0o750); err != nil {
		t.Fatal(err)
	}
	write := func(name, src string) {
		if err := os.WriteFile(filepath.Join(cfg.JobsDir, name), []byte(src), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	write("shop.hcl", s.spec("from-file", ""))
	write("broken.hcl", "job {")
	// A type from a file is there for a job from a file.
	if err := os.MkdirAll(cfg.TypesDir, 0o750); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(cfg.TypesDir, "shop.hcl"), []byte("type \"gadget\" {\n  prop \"label\" {\n    required = true\n  }\n}\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	write("typed.hcl", "job \"gadgets\" {\n  enabled = false\n  start_urls = [\"https://g.example/\"]\n  extractor \"g\" {\n    item_type = \"gadget\"\n    selector {\n      prop  = \"label\"\n      kind  = \"css\"\n      value = \"b\"\n    }\n  }\n}\n")
	write("notes.txt", "not a job")
	topic := func(name string) {
		if err := os.MkdirAll(cfg.TopicsDir, 0o750); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(cfg.TopicsDir, name+".hcl"), []byte("topic \""+name+"\" {\n  name = \"my "+name+"\"\n  parent = \"society\"\n}\n"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	mine := func(d *daemonProc) (out []string) {
		l, err := d.Topics(t.Context(), "", "my ", 10)
		if err != nil {
			t.Fatal(err)
		}
		for _, x := range l {
			if strings.HasPrefix(x.Code, model.OwnTopic) {
				out = append(out, x.Name)
			}
		}
		return out
	}
	topic("first")
	count := func(d *daemonProc) int { l, _ := d.Jobs(t.Context(), "", 100); return len(l) }

	d := start(t, cfg)
	eventually(t, "the file's job", func() bool { return count(d) == 1 })
	jobs, _ := d.Jobs(t.Context(), "", 1)
	d.until(t, jobs[0].ID, model.Completed)
	eventually(t, "the job that uses the file's type", func() bool { _, err := d.SavedJob(t.Context(), "gadgets"); return err == nil })
	d.stop()

	d = start(t, cfg) // an unchanged file is not crawled again
	d.healthy(t)
	time.Sleep(500 * time.Millisecond)
	if n := count(d); n != 1 {
		t.Fatalf("%d jobs after a restart", n)
	}
	topic("second")
	write("shop.hcl", s.spec("from-file-2", ""))
	d.reload <- struct{}{}
	eventually(t, "the changed file's job", func() bool { return count(d) == 2 })
	if l := mine(d); !slices.Equal(l, []string{"my first"}) {
		t.Errorf("a reload read the topics again, or the start did not: %v", l)
	}

	// The job lives in the database: what is changed there stays until the
	// file changes again.
	j, err := d.SavedJob(t.Context(), "from-file-2")
	if err != nil || len(j.Runs) != 1 {
		t.Fatalf("job from a file = %+v, %v", j, err)
	}
	if _, err := d.Save(t.Context(), "", strings.Replace(j.Source, "{", "{\n  title = \"mine\"", 1)); err != nil {
		t.Fatal(err)
	}
	write("off.hcl", strings.Replace(s.spec("off", ""), "{", "{\n  enabled = false", 1))
	d.reload <- struct{}{}
	eventually(t, "the disabled job", func() bool { v, err := d.SavedJob(t.Context(), "off"); return err == nil && !v.Enabled })
	time.Sleep(1500 * time.Millisecond) // the scheduler looks every second
	if j, err := d.SavedJob(t.Context(), "from-file-2"); err != nil || j.Title != "mine" || count(d) != 2 {
		t.Errorf("after a reload the job is %+v, %v, with %d runs", j.SavedJob, err, count(d))
	}
}

func TestAPI(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	cfg := settings(t)
	cfg.API.Token = "t0ken"
	d := start(t, cfg)
	d.healthy(t)
	ctx := t.Context()

	if _, err := apiclient.New(d.url, "wrong").Jobs(ctx, "", 1); err == nil {
		t.Error("a wrong token was let in")
	}
	_, err := d.Submit(ctx, "bad.hcl", "job \"x\" {\n  start_urls = 1 +\n}")
	if err == nil || !strings.Contains(err.Error(), "bad.hcl:") {
		t.Errorf("a syntax error should name its line: %v", err)
	}
	if _, err := d.Job(ctx, "nope"); err == nil || model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("unknown job: %v", err)
	}
	if _, err := d.Items(ctx, "nope", "", 0, 1); err == nil || model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("items of an unknown job: %v", err)
	}
	tried, err := d.Try(ctx, "job.hcl", s.spec("try", ""), s.URL+"/p/4")
	if err != nil || len(tried.Records) != 1 || tried.Records[0].Values["price"] != 1004.5 {
		t.Errorf("try = %+v, %v", tried, err)
	}
	if _, err := d.Try(ctx, "job.hcl", s.spec("try", ""), "http://elsewhere.test/"); err == nil || model.AsError(err).Kind != model.KindInvalid {
		t.Errorf("trying a page off the job's domains: %v", err)
	}

	in, err := d.ImportDomains(ctx, "news", "# mine\nhttps://One.example/x\ntwo.example,rank 2\none.example\nnot a domain\n", false)
	if err != nil || in.Added != 2 || in.InvalidCount != 1 {
		t.Fatalf("import = %+v, %v", in, err)
	}
	if in, err = d.ImportDomains(ctx, "news", "three.example", false); err != nil || in.Total != 3 {
		t.Errorf("second import = %+v, %v", in, err)
	}
	c, err := d.CrawlDomains(ctx, "news", "l.hcl", "job \"x\" {\n  enabled = false\n}", false)
	if err != nil || c.Jobs != 3 || c.Saved != 3 || c.Queued != 0 {
		t.Errorf("disabled jobs from a list = %+v, %v", c, err)
	}
	if j, err := d.SavedJob(ctx, "one.example"); err != nil || len(j.Spec.StartURLs) != 1 || j.Spec.StartURLs[0] != "https://one.example/" {
		t.Errorf("a job from a list = %+v, %v", j.Spec, err)
	}
	for src, want := range map[string]string{"job \"x\" {\n  start_urls = [\"http://a.example/\"]\n}": "leave out", "job \"x\" {\n  rule {\n    extractor = \"none\"\n  }\n}": "none"} {
		if _, err := d.CrawlDomains(ctx, "news", "l.hcl", src, false); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
	if _, err := d.CrawlDomains(ctx, "none", "", "", false); err == nil || !strings.Contains(err.Error(), "none") {
		t.Errorf("unknown list: %v", err)
	}
	// A job whose rules were worked on keeps them when its list is crawled.
	mine, err := d.SavedJob(ctx, "one.example")
	if err != nil {
		t.Fatal(err)
	}
	tuned := strings.Replace(mine.Source, "enabled ", "title = \"tuned\"\n  enabled ", 1)
	if v, err := d.Change(ctx, "l.hcl", tuned, mine.Revision); err != nil || v.Revision != 2 || v.Title != "tuned" {
		t.Errorf("changed job = %+v, %v", v, err)
	}
	if _, err := d.Change(ctx, "l.hcl", mine.Source, mine.Revision); err == nil || model.AsError(err).Kind != model.KindConflict {
		t.Errorf("a change based on an old revision: %v", err)
	}
	if c, err := d.CrawlDomains(ctx, "news", "", "", false); err != nil || c.Saved != 0 || c.Queued != 0 {
		t.Errorf("crawling the list again = %+v, %v", c, err)
	}
	if v, err := d.SavedJob(ctx, "one.example"); err != nil || v.Title != "tuned" {
		t.Errorf("the tuned job became %+v, %v", v.SavedJob, err)
	}
	j, err := d.Submit(ctx, "l.hcl", "job \"lists\" {\n  domain_lists = [\"news\"]\n  settings {\n    concurrent_domains = 2\n  }\n}")
	if err != nil || len(j.Spec.StartURLs) != 3 || j.Spec.StartURLs[0] != "https://one.example/" {
		t.Errorf("job from a list = %+v, %v", j.Spec, err)
	}
	// It may be over by now, as there are no such sites.
	if _, err := d.Control(ctx, j.ID, "cancel"); err != nil && model.AsError(err).Kind != model.KindConflict {
		t.Error(err)
	}
	if _, err := d.Submit(ctx, "l.hcl", "job \"lists\" {\n  domain_lists = [\"none\"]\n}"); err == nil || !strings.Contains(err.Error(), "none") {
		t.Errorf("unknown list: %v", err)
	}
}

func TestLocalOnlyWithoutToken(t *testing.T) {
	t.Parallel()
	d := start(t, settings(t))
	d.healthy(t)
	for name, c := range map[string]struct {
		host, origin string
		want         int
	}{
		"local": {"", "", 400}, "rebound name": {"evil.test", "", 403}, "another site": {"", "https://evil.test", 403},
	} {
		req, _ := http.NewRequest(http.MethodPost, d.url+"/v1/jobs", strings.NewReader("x"))
		if c.host != "" {
			req.Host = c.host
		}
		if c.origin != "" {
			req.Header.Set("Origin", c.origin)
		}
		r, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		_ = r.Body.Close()
		if r.StatusCode != c.want {
			t.Errorf("%s: %d, want %d", name, r.StatusCode, c.want)
		}
	}
}

type bearer string

func (b bearer) RoundTrip(r *http.Request) (*http.Response, error) {
	r = r.Clone(r.Context())
	r.Header.Set("Authorization", "Bearer "+string(b))
	return http.DefaultTransport.RoundTrip(r)
}

func TestAgentOverMCP(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	cfg := settings(t)
	cfg.API.Token = "t0ken"
	d := start(t, cfg)
	d.healthy(t)
	c := mcp.NewClient(&mcp.Implementation{Name: "agent", Version: "1"}, nil)
	sess, err := c.Connect(t.Context(), &mcp.StreamableClientTransport{Endpoint: d.url + "/mcp", HTTPClient: &http.Client{Transport: bearer("t0ken")}}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = sess.Close() }()
	call := func(tool string, args, out any) string {
		t.Helper()
		r, err := sess.CallTool(t.Context(), &mcp.CallToolParams{Name: tool, Arguments: args})
		if err != nil {
			t.Fatalf("%s: %v", tool, err)
		}
		text := ""
		if len(r.Content) > 0 {
			text = r.Content[0].(*mcp.TextContent).Text
		}
		if r.IsError {
			return text
		}
		b, _ := json.Marshal(r.StructuredContent)
		if err := json.Unmarshal(b, out); err != nil {
			t.Fatalf("%s: %v", tool, err)
		}
		return ""
	}
	if msg := call("submit_job", map[string]any{"spec": "job {"}, nil); !strings.Contains(msg, "spec.hcl:1") {
		t.Errorf("a broken spec: %q", msg)
	}
	var tried struct{ Records []any }
	if msg := call("try_job", map[string]any{"spec": s.spec("agent", ""), "url": s.URL + "/p/1"}, &tried); msg != "" || len(tried.Records) != 1 {
		t.Errorf("try_job: %v %s", tried, msg)
	}
	var job struct{ ID string }
	if msg := call("submit_job", map[string]any{"spec": s.spec("agent", "")}, &job); msg != "" {
		t.Fatal(msg)
	}
	d.until(t, job.ID, model.Completed)
	// The agent improves the job.
	var proof model.Evidence
	eventually(t, "the shapes of the run", func() bool {
		msg := call("get_job_evidence", map[string]any{"name": "agent"}, &proof)
		return msg == "" && len(proof.Shapes) > 0
	})
	if len(proof.Items) == 0 || proof.Revision < 1 {
		t.Errorf("evidence = %+v", proof)
	}
	changed := strings.Replace(s.spec("agent", ""), `allow     = ["^/p/\\d+$"]`, `allow     = ["^/p/\\d$"]`, 1)
	var diff model.Comparison
	if msg := call("compare_job", map[string]any{"name": "agent", "spec": changed}, &diff); msg != "" || diff.Pages == 0 || changed == s.spec("agent", "") {
		t.Errorf("compare_job = %+v %s", diff, msg)
	}
	var saved model.SavedJob
	if msg := call("save_job", map[string]any{"spec": changed, "revision": proof.Revision + 5}, &saved); msg == "" {
		t.Error("a job that changed in the meantime was saved over")
	}
	if msg := call("save_job", map[string]any{"spec": changed, "revision": proof.Revision}, &saved); msg != "" || saved.Revision != proof.Revision+1 {
		t.Errorf("save_job = %+v %s", saved, msg)
	}
	if j, err := d.SavedJob(t.Context(), "agent"); err != nil || len(j.Corrections) == 0 || j.Corrections[0].By != "agent" {
		t.Errorf("corrections = %+v, %v", j.Corrections, err)
	}
	var items struct{ Items []model.Record }
	if call("get_items", map[string]any{"job": job.ID, "limit": 5}, &items); len(items.Items) != 5 {
		t.Errorf("get_items = %d", len(items.Items))
	}
	var st struct {
		Info    natsctl.Info
		Streams []natsctl.Stream
	}
	if msg := call("nats_status", map[string]any{}, &st); msg != "" || st.Info.Server == "" || len(st.Streams) < 3 {
		t.Errorf("nats_status = %+v %s", st, msg)
	}
	var in struct{ Total int }
	if call("import_domains", map[string]any{"list": "mine", "domains": []string{"a.example", "b.example"}}, &in); in.Total != 2 {
		t.Errorf("import_domains = %+v", in)
	}
}

func TestSavedJobs(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	d := start(t, settings(t))
	ctx := t.Context()
	at := func(name, more string) string {
		return strings.Replace(s.spec(name, ""), "{", "{\n"+more, 1)
	}
	runs := func(name string) (ids []string) {
		l, err := d.Jobs(ctx, "", 100)
		if err != nil {
			t.Fatal(err)
		}
		for _, j := range l {
			if j.Spec.Name == name {
				ids = append(ids, j.ID)
			}
		}
		return ids
	}
	for name, more := range map[string]string{"often": `schedule = "@every 1s"`, "off": "schedule = \"@every 1s\"\nenabled = false", "by-hand": ""} {
		if _, err := d.Save(ctx, "t.hcl", at(name, more)); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := d.Save(ctx, "t.hcl", at("bad", `schedule = "sometimes"`)); err == nil || !strings.Contains(err.Error(), "schedule") {
		t.Errorf("a bad schedule: %v", err)
	}
	many, err := d.SaveMany(ctx, []apiclient.File{{Name: "good.hcl", Source: at("batch", "")}, {Name: "bad.hcl", Source: "job {"}})
	if err != nil || many.Saved != 1 || !strings.Contains(many.Errors["bad.hcl"], "bad.hcl:1") {
		t.Errorf("many at once: %+v, %v", many, err)
	}
	eventually(t, "two scheduled runs", func() bool { return len(runs("often")) >= 2 })
	if _, err := d.Enable(ctx, "often", false); err != nil {
		t.Fatal(err)
	}
	if n := len(runs("off")) + len(runs("by-hand")); n != 0 {
		t.Errorf("%d runs nobody asked for", n)
	}
	refused := func(what string, err error) {
		t.Helper()
		if model.AsError(err).Kind != model.KindConflict || !strings.Contains(err.Error(), "disabled") {
			t.Errorf("%s: %v, want it refused", what, err)
		}
	}
	_, err = d.Run(ctx, "off")
	refused("running a disabled job", err)
	_, err = d.Submit(ctx, "t.hcl", at("off", ""))
	refused("submitting over a disabled job", err)
	_, err = d.Submit(ctx, "t.hcl", at("new", "enabled = false"))
	refused("submitting a disabled job", err)
	if v, err := d.Save(ctx, "t.hcl", at("off", "")); err != nil || v.Enabled {
		t.Errorf("saving over a disabled job: enabled = %v, %v", v.Enabled, err)
	}
	if n := len(runs("off")) + len(runs("new")); n != 0 {
		t.Errorf("%d runs of disabled jobs", n)
	}
	if _, err := d.Enable(ctx, "off", true); err != nil {
		t.Fatal(err)
	}
	if again, err := d.Run(ctx, "off"); err != nil {
		t.Errorf("running it once enabled: %v", err)
	} else {
		d.until(t, again.ID, model.Completed)
	}
	if v, err := d.Save(ctx, "t.hcl", at("off", "enabled = false")); err != nil || v.Enabled {
		t.Errorf("disabling by spec: enabled = %v, %v", v.Enabled, err)
	}
	if v, err := d.Save(ctx, "t.hcl", at("off", "enabled = true")); err != nil || !v.Enabled {
		t.Errorf("enabling by spec: enabled = %v, %v", v.Enabled, err)
	}
	j, err := d.Run(ctx, "by-hand")
	if err != nil {
		t.Fatal(err)
	}
	if v := d.until(t, j.ID, model.Completed); v.Trigger != model.Manual {
		t.Errorf("trigger = %q", v.Trigger)
	}
	eventually(t, "the saved job to count its run", func() bool {
		v, err := d.SavedJob(ctx, "by-hand")
		return err == nil && v.RunsOK == 1 && v.Status == "idle" && v.Last != nil
	})
	if len(d.items(t, j.ID, "")) == 0 {
		t.Error("the run stored no items")
	}
	eventually(t, "the last scheduled run to end", func() bool { v, err := d.SavedJob(ctx, "often"); return err == nil && v.Status == "idle" })
	if err := d.DeleteSaved(ctx, "often"); err != nil {
		t.Error(err)
	}
}

// TestManageNATS uses the connection to NATS that the command line has.
func TestManageNATS(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	cfg := settings(t)
	cfg.NATS.Token = "n"
	d := start(t, cfg)
	d.healthy(t)
	ctx := t.Context()
	if _, err := natsctl.Dial("nats://"+cfg.NATS.Listen, ""); err == nil {
		t.Error("connected without the token")
	}
	a, err := natsctl.Dial("nats://"+cfg.NATS.Listen, "n")
	if err != nil {
		t.Fatal(err)
	}
	defer a.Close()
	id := d.submit(t, s.spec("watched", `delay = "50ms"`))
	fetched, accepted := 0, 0
	var last model.JobView
	err = jobclient.Follow(ctx, a, id, func(j model.JobView, e *jobclient.Event) error {
		last = j
		if e != nil && e.Kind == jobclient.Fetched {
			fetched++
		}
		if e != nil && e.Kind == jobclient.Accepted {
			accepted++
		}
		return nil
	})
	if err != nil || last.State != model.Completed || fetched == 0 || accepted == 0 {
		t.Errorf("followed to %s with %d pages and %d items: %v", last.State, fetched, accepted, err)
	}
	if err := jobclient.Follow(ctx, a, "nothing", nil); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("following no job: %v", err)
	}
	if m, err := a.Last(ctx, bus.EventStream, 3); err != nil || len(m) != 3 || m[0].Seq <= m[2].Seq {
		t.Errorf("last messages = %v, %v", m, err)
	}
	if n, err := a.Purge(ctx, bus.EventStream, bus.EventSubject(id)); err != nil || n == 0 {
		t.Errorf("purged %d, %v", n, err)
	}
	if err := a.Put(ctx, bus.RobotsBucket, "k", []byte("v")); err != nil {
		t.Fatal(err)
	}
	if v, err := a.Get(ctx, bus.RobotsBucket, "k"); err != nil || string(v) != "v" {
		t.Errorf("get %q, %v", v, err)
	}
	if err := a.Delete(ctx, bus.RobotsBucket, "k"); err != nil {
		t.Error(err)
	}
	if keys, _, err := a.Keys(ctx, bus.JobsBucket, 10); err != nil || !slices.Contains(keys, id) {
		t.Errorf("keys = %v, %v", keys, err)
	}
	if c, err := a.Consumers(ctx, bus.WorkStream); err != nil || len(c) == 0 {
		t.Errorf("consumers = %v, %v", c, err)
	}
	if _, err := a.Consumers(ctx, "NONE"); model.AsError(err).Kind != model.KindNotFound {
		t.Errorf("no stream: %v", err)
	}
}

func TestMetrics(t *testing.T) {
	t.Parallel()
	s := newSite(t)
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, s.spec("measured", ""))
	d.until(t, id, model.Completed)
	stored := float64(len(d.items(t, id, "")))
	value := func(l []metrics.Value, name string, labels ...string) (sum float64) {
		for _, v := range l {
			ok := v.Name == "scratchy_"+name
			for i := 0; i < len(labels); i += 2 {
				ok = ok && v.Labels[labels[i]] == labels[i+1]
			}
			if ok {
				sum += v.Value
			}
		}
		return sum
	}
	var all []metrics.Value
	eventually(t, "every service's metrics", func() bool {
		var err error
		if all, err = d.Metrics(t.Context(), ""); err != nil {
			t.Fatal(err)
		}
		return value(all, "exporter_items_stored_total") == stored && value(all, "job_finished_total", "state", "completed") == 1 &&
			value(all, "htmlspider_pages_total", "result", "ok") > 0 && value(all, "downloader_responses_total", "class", "2xx") > 0 &&
			value(all, "scheduler_pages_sent_total") > 0 && value(all, "pipeline_items_total", "result", "accepted") >= stored &&
			value(all, "job_events_total", "kind", "fetched") > 0 && value(all, "api_requests_total", "class", "2xx") > 0 &&
			value(all, "manager_heartbeats_total") > 0 && value(all, "instrumentation_samples_total") > 0
	})
	for _, name := range config.Services {
		if value(all, "uptime_seconds", "service", name) == 0 {
			t.Errorf("%s emits nothing", name)
		}
	}
	one, err := d.Metrics(t.Context(), "downloader")
	if err != nil || len(one) == 0 || slices.ContainsFunc(one, func(v metrics.Value) bool { return v.Labels["service"] != "downloader" }) {
		t.Errorf("the downloader's metrics: %v, %v", one, err)
	}
}
