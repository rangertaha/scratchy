package app

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/natsctl"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	operatorclient "github.com/rangertaha/scratchy/internal/services/operator/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

func spec(name, start, settings string) string {
	return fmt.Sprintf("job %q {\nstart_urls = [%s]\nsettings {\ndelay = \"0s\"\nobey_robots = false\n%s\n}\n}", name, start, settings)
}

// TestRedirectedStart crawls a page behind a redirect with room for one page.
func TestRedirectedStart(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/" {
			http.Redirect(w, r, "/home", http.StatusMovedPermanently)
			return
		}
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>home</title><a href=/other>x</a>")
	}))
	defer srv.Close()
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, spec("moved", fmt.Sprintf("%q", srv.URL+"/"), "page_limit = 1"))
	d.until(t, id, model.Completed)
	if l := d.items(t, id, ""); len(l) != 1 || l[0].Data["title"] != "home" {
		t.Errorf("items = %v, want the page redirected to and no other", l)
	}
}

// TestLargeSitemap reads a sitemap whose record is larger than a message.
func TestLargeSitemap(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(nil)
	defer srv.Close()
	var b strings.Builder
	b.WriteString("<urlset>")
	for i := range 40000 {
		fmt.Fprintf(&b, "<url><loc>%s/%s/%d</loc></url>", srv.URL, strings.Repeat("section/", 9), i)
	}
	b.WriteString("</urlset>")
	srv.Config.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/sitemap.xml" {
			w.Header().Set("Content-Type", "text/xml")
			fmt.Fprint(w, b.String())
			return
		}
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>page</title>")
	})
	d := start(t, settings(t))
	d.healthy(t)
	id := d.submit(t, spec("big", fmt.Sprintf("%q", srv.URL+"/sitemap.xml"), "page_limit = 20"))
	v := d.until(t, id, model.Completed)
	if v.Stats == nil || v.Stats.Done != 20 || v.Stats.Failed != 0 {
		t.Errorf("stats = %+v, want 20 pages done", v.Stats)
	}
}

// TestSlowTry tries a page that takes longer than an ordinary request may.
func TestSlowTry(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		time.Sleep(11 * time.Second)
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>slow</title>")
	}))
	defer srv.Close()
	d := start(t, settings(t))
	d.healthy(t)
	out, err := d.Try(t.Context(), "t.hcl", spec("slow", fmt.Sprintf("%q", srv.URL+"/"), ""), "")
	if err != nil || len(out.Records) != 1 {
		t.Errorf("tried: %+v, %v", out, err)
	}
}

// TestLostRun runs a saved job again after NATS lost the run it was on.
func TestLostRun(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>x</title><a href=/2>x</a>")
	}))
	defer srv.Close()
	cfg := settings(t)
	d := start(t, cfg)
	d.healthy(t)
	src := strings.Replace(spec("lost", fmt.Sprintf("%q", srv.URL+"/"), ""), "0s", "1h", 1)
	id := d.submit(t, src)
	a, err := natsctl.Dial("nats://"+cfg.NATS.Listen, "")
	if err != nil {
		t.Fatal(err)
	}
	defer a.Close()
	if err := a.Delete(t.Context(), bus.JobsBucket, id); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the saved job to be free", func() bool {
		_, err := d.Run(t.Context(), "lost")
		return err == nil
	})
}

// TestLateItem stores an item that is queued again after its job completed.
func TestLateItem(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		fmt.Fprint(w, "<title>x</title>")
	}))
	defer srv.Close()
	cfg := settings(t)
	d := start(t, cfg)
	d.healthy(t)
	id := d.submit(t, spec("late", fmt.Sprintf("%q", srv.URL+"/"), ""))
	d.until(t, id, model.Completed)
	eventually(t, "the job to be cleaned up", func() bool { v, err := d.Job(t.Context(), id); return err == nil && len(v.Cleanup) == 0 })
	a, err := natsctl.Dial("nats://"+cfg.NATS.Listen, "")
	if err != nil {
		t.Fatal(err)
	}
	defer a.Close()
	raw := fmt.Sprintf(`{"job":%q,"item":"page","url":"http://a.example/","fp":"f","index":0,"fetched_at":"2026-01-01T00:00:00Z","values":{"title":"late"}}`, id)
	if err := a.Publish("scratchy.work.item."+id, []byte(raw)); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the late item", func() bool { return len(d.items(t, id, "")) == 2 })
}

// TestRedrivePage tries failed pages again, during a crawl and after it.
func TestRedrivePage(t *testing.T) {
	t.Parallel()
	var fixed atomic.Bool
	hold := make(chan struct{})
	release := sync.OnceFunc(func() { close(hold) })
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		switch r.URL.Path {
		case "/":
			fmt.Fprint(w, "<title>start</title><a href=/broken>x</a><a href=/hold>x</a>")
		case "/broken":
			if !fixed.Load() {
				http.NotFound(w, r)
				return
			}
			fmt.Fprint(w, "<title>broken</title><a href=/found>x</a>")
		case "/hold":
			<-hold
			fmt.Fprint(w, "<title>hold</title>")
		default:
			fmt.Fprint(w, "<title>found</title>")
		}
	}))
	defer srv.Close()
	defer release()
	cfg := settings(t)
	d := start(t, cfg)
	d.healthy(t)
	a, err := natsctl.Dial("nats://"+cfg.NATS.Listen, "")
	if err != nil {
		t.Fatal(err)
	}
	defer a.Close()
	page := srv.URL + "/broken"
	letter := func(kind, id string) {
		t.Helper()
		f, _ := json.Marshal(downloaderclient.Fetch{Job: id, URL: page, FP: weburl.Fingerprint(page), Depth: 1})
		l, _ := json.Marshal(bus.Letter{Kind: kind, Job: id, Error: "test", At: time.Now(), Data: f})
		if err := a.Publish("scratchy.dead."+kind+"."+id, l); err != nil {
			t.Fatal(err)
		}
		eventually(t, "the letter", func() bool { l, err := d.Dead(t.Context()); return err == nil && len(l) == 1 })
	}
	redrive := func(want operatorclient.Redriven) {
		t.Helper()
		if n, err := d.Redrive(t.Context(), ""); err != nil || n != want {
			t.Fatalf("redrive = %+v, %v, want %+v", n, err, want)
		}
	}
	none := func() bool { l, err := d.Dead(t.Context()); return err == nil && len(l) == 0 }
	failed := func(id string) func() bool {
		return func() bool {
			j, err := d.Job(t.Context(), id)
			return err == nil && j.Stats != nil && j.Stats.Failed == 1
		}
	}
	src := spec("live", fmt.Sprintf("%q", srv.URL+"/"), "cache_ttl = \"0s\"\nconcurrency = 8\nper_host = 8")

	id := d.submit(t, src)
	eventually(t, "the page to fail", failed(id))
	letter("html", id)
	fixed.Store(true)
	redrive(operatorclient.Redriven{Redriven: 1})
	eventually(t, "the page and its link", func() bool { j, err := d.Job(t.Context(), id); return err == nil && j.Stats.Done == 3 })
	release()
	if v := d.until(t, id, model.Completed); v.Stats.Counts != (model.Counts{Done: 4}) {
		t.Errorf("counts = %+v, want 4 done", v.Stats.Counts)
	}
	if n := len(d.items(t, id, "")); n != 4 || !none() {
		t.Errorf("%d items, want 4 and no letter", n)
	}

	fixed.Store(false)
	id = d.submit(t, src)
	d.until(t, id, model.Completed)
	letter("fetch", id)
	redrive(operatorclient.Redriven{Redriven: 1})
	eventually(t, "the page to be set aside again", func() bool {
		l, err := d.Dead(t.Context())
		return err == nil && len(l) == 1 && l[0].Error == "http 404"
	})
	fixed.Store(true)
	redrive(operatorclient.Redriven{Redriven: 1})
	eventually(t, "the late page's item", func() bool { return len(d.items(t, id, "")) == 3 && none() })

	id = d.submit(t, strings.Replace(spec("stopped", fmt.Sprintf("%q", srv.URL+"/"), "cache_ttl = \"0s\""), `delay = "0s"`, `delay = "10s"`, 1)) // slow enough to be cancelled
	if _, err := d.Control(t.Context(), id, "cancel"); err != nil {
		t.Fatal(err)
	}
	letter("fetch", id)
	redrive(operatorclient.Redriven{Kept: 1})
	if none() {
		t.Error("the letter of a cancelled run is gone")
	}
}

// TestNothingRead has crawls that end without a page, and say why.
func TestNothingRead(t *testing.T) {
	t.Parallel()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/robots.txt":
			fmt.Fprint(w, "User-agent: *\nDisallow: /private\n")
		case "/away":
			http.Redirect(w, r, "https://login.example/", http.StatusFound)
		case "/moved":
			http.Redirect(w, r, "/page", http.StatusMovedPermanently)
		default:
			w.Header().Set("Content-Type", "text/html")
			fmt.Fprint(w, "<title>page</title>")
		}
	}))
	defer srv.Close()
	d := start(t, settings(t))
	d.healthy(t)
	for path, want := range map[string]struct {
		state model.State
		skip  string
	}{
		"/away":    {model.Failed, "redirects to login.example"},
		"/private": {model.Failed, "robots.txt"},
		"/moved":   {model.Completed, ""},
	} {
		id := d.submit(t, strings.Replace(spec("start", fmt.Sprintf("%q", srv.URL+path), ""), "obey_robots = false", "", 1))
		d.until(t, id, want.state)
		eventually(t, path+" to say why", func() bool {
			j, err := d.Job(t.Context(), id)
			return err == nil && (want.skip == "" || j.Report != nil && j.Report.Skips[want.skip] == 1)
		})
	}
}
