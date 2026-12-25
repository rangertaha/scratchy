package app

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/natsctl"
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
