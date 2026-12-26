package service

import (
	"context"
	"errors"
	"fmt"
	"hash/maphash"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
)

func pages(t *testing.T) (*config.Downloader, *httptest.Server) {
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/old":
			http.Redirect(w, r, "/", http.StatusMovedPermanently)
		case "/round":
			http.Redirect(w, r, "/round", http.StatusFound)
		case "/clip":
			w.Header().Set("Content-Type", "video/mp4")
			_, _ = io.CopyN(w, zero{}, 1<<30)
		case "/feed":
			w.Header().Set("Content-Type", "application/rss+xml")
			_, _ = io.WriteString(w, "<rss><channel>"+strings.Repeat("<item></item>", 5000)+"</channel></rss>")
		default:
			w.Header().Set("Content-Type", "text/html")
			_, _ = io.WriteString(w, "<title>Home</title>"+strings.Repeat("<p>word</p>", 20000))
		}
	}))
	t.Cleanup(s.Close)
	return settings(t).Downloader, s
}

func settings(t *testing.T) *config.Config {
	t.Helper()
	file := filepath.Join(t.TempDir(), "s.hcl")
	if err := os.WriteFile(file, []byte("downloader {\n  allow_private = true\n}\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	c, err := config.Load(file, "x/1")
	if err != nil {
		t.Fatal(err)
	}
	return c
}

func testBus(t *testing.T) *bus.Bus {
	t.Helper()
	b, err := bus.Open(t.Context(), &config.NATS{Listen: config.Off, Replicas: 1}, t.TempDir(), slog.New(slog.DiscardHandler))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(b.Close)
	return b
}

type zero struct{}

func (zero) Read(p []byte) (int, error) { return len(p), nil }

func TestPageSize(t *testing.T) {
	cfg, s := pages(t)
	d := NewHTTP(cfg)
	get := func(path, size string, probe int64) Response {
		t.Helper()
		r := Request{Job: model.Job{Spec: model.Spec{Settings: &model.Settings{PageSize: size}}}, URL: s.URL + path, Header: http.Header{}, probe: probe}
		res, err := r.ask(t.Context(), d)
		if err != nil {
			t.Fatalf("%s: %v", path, err)
		}
		return res
	}
	if res := get("/", "", 0); res.Cut || len(res.Body) < 200000 {
		t.Errorf("without a limit: %d bytes, cut %t", len(res.Body), res.Cut)
	}
	if res := get("/", "10KB", 0); !res.Cut || len(res.Body) != 10000 {
		t.Errorf("with one: %d bytes, cut %t", len(res.Body), res.Cut)
	}
	if res := get("/feed", "10KB", 0); res.Cut || len(res.Body) < 60000 {
		t.Errorf("half a feed is of no use: %d bytes, cut %t", len(res.Body), res.Cut)
	}
	if res := get("/feed", "", 1000); !res.Cut || len(res.Body) != 1000 {
		t.Errorf("a probe of a feed: %d bytes, cut %t", len(res.Body), res.Cut)
	}
	if res := get("/clip", "", 0); res.Status != 200 || len(res.Body) != 0 || res.ContentType != "video/mp4" {
		t.Errorf("a video: %d, %d bytes, %s", res.Status, len(res.Body), res.ContentType)
	}
}

func TestProbe(t *testing.T) {
	_, s := pages(t)
	all := settings(t)
	p, err := Probe(t.Context(), all, downloaderclient.Probe{URL: s.URL + "/old", Bytes: 2000})
	if err != nil || p.Final != s.URL+"/" || p.Status != 200 || p.Read != 2000 || !p.Cut || p.Title != "Home" {
		t.Errorf("%+v, %v", p, err)
	}
	if p, err := Probe(t.Context(), all, downloaderclient.Probe{URL: s.URL + "/feed"}); err != nil || p.Kind != "feed" || p.Entries < 1000 {
		t.Errorf("feed: %+v, %v", p, err)
	}
	for _, u := range []string{s.URL + "/round", "ftp://a.test/", "x"} {
		if p, err := Probe(t.Context(), all, downloaderclient.Probe{URL: u}); err == nil {
			t.Errorf("%s: %+v", u, p)
		}
	}
}

// flaky answers with statuses in turn, and then with 200.
type flaky struct {
	statuses []int
	asked    int
}

func (f *flaky) Download(context.Context, string, http.Header) (Response, error) {
	f.asked++
	if f.asked <= len(f.statuses) {
		return Response{Status: f.statuses[f.asked-1], RetryAfter: 40 * time.Second}, nil
	}
	return Response{Status: 200, Body: []byte("User-agent: *\nDisallow: /no")}, nil
}

func TestBusyRobots(t *testing.T) {
	d := &flaky{statuses: []int{429, 503}}
	r := newRobots(testBus(t), d, "x/1")
	turns := 0
	turn := func(context.Context) error { turns++; return nil }
	for i, want := range []time.Duration{40 * time.Second, time.Minute} {
		var l later
		if _, _, err := r.allowed(t.Context(), "https://a.test/no", turn); !errors.As(err, &l) || !l.busy || l.wait != want {
			t.Fatalf("answer %d: %v, %+v", i, err, l)
		}
		// Another page does not ask again.
		if _, _, err := r.allowed(t.Context(), "https://a.test/2", turn); !errors.As(err, &l) || l.busy || d.asked != i+1 {
			t.Fatalf("while waiting: %v, asked %d times", err, d.asked)
		}
		r.hosts["https://a.test"].back = time.Time{}
	}
	if ok, _, err := r.allowed(t.Context(), "https://a.test/no", turn); ok || err != nil || turns != 3 {
		t.Errorf("once it answers: %t, %v, %d turns", ok, err, turns)
	}
	d = &flaky{statuses: make([]int, 20)}
	for i := range d.statuses {
		d.statuses[i] = 429
	}
	r = newRobots(testBus(t), d, "x/1")
	for i := range busyTries + 1 {
		_, _, err := r.allowed(t.Context(), "https://b.test/", nil)
		if got := errors.As(err, new(later)); got != (i < busyTries) {
			t.Fatal(fmt.Errorf("try %d: %w", i, err))
		}
		r.hosts["https://b.test"].back = time.Time{}
	}
}

func TestSharedPace(t *testing.T) {
	b := testBus(t)
	th := &throttle{seed: maphash.MakeSeed(), most: time.Minute, start: time.Second, concurrency: 1}
	look := func() (p pace) {
		p, err := th.change(t.Context(), b, "a.test", true, func(*pace) bool { return false })
		if err != nil {
			t.Fatal(err)
		}
		return p
	}
	share := func(res Response) {
		if err := th.share(t.Context(), b, "a.test", res); err != nil {
			t.Fatal(err)
		}
	}
	share(Response{Status: 200})
	if p := look(); p.Delay != 0 {
		t.Errorf("before any refusal: %+v", p)
	}
	share(Response{Status: 429, RetryAfter: 30 * time.Second})
	share(Response{Status: 429})
	if p := look(); p.Delay != time.Second || time.Until(p.Until) < 25*time.Second {
		t.Errorf("after two at once: %+v", p)
	}
	if _, err := th.change(t.Context(), b, "a.test", true, func(p *pace) bool { p.Until = time.Now(); return true }); err != nil {
		t.Fatal(err)
	}
	share(Response{Status: 429})
	if p := look(); p.Delay != 2*time.Second {
		t.Errorf("after another: %+v", p)
	}
	for range 60 {
		share(Response{Status: 200})
	}
	if p := look(); p.Delay != 0 {
		t.Errorf("after many answers: %+v", p)
	}
}
