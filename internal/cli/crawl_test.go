package cli

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/app"
	"github.com/rangertaha/scratchy/internal/config"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
)

// TestCrawlCommand crawls a site from the command line with nothing but its
// address and a type.
func TestCrawlCommand(t *testing.T) {
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		if r.URL.Path == "/" {
			fmt.Fprint(w, `<a href="/1">1</a><a href="/2">2</a><a href="/about">about</a>`)
			return
		}
		if r.URL.Path != "/about" {
			fmt.Fprintf(w, `<script type="application/ld+json">{"@type":"Recipe","name":"Soup %s","recipeIngredient":["salt"]}</script>`, r.URL.Path[1:])
		}
	}))
	t.Cleanup(site.Close)
	dir := t.TempDir()
	addr := func() string {
		l, err := net.Listen("tcp", "127.0.0.1:0")
		if err != nil {
			t.Fatal(err)
		}
		defer func() { _ = l.Close() }()
		return l.Addr().String()
	}
	cfg := &config.Config{
		DataDir: dir, JobsDir: filepath.Join(dir, "jobs.d"), TypesDir: filepath.Join(dir, "types.d"), NATS: &config.NATS{Listen: addr()},
		API: &config.API{Listen: addr()}, Downloader: &config.Downloader{AllowPrivate: true, UserAgent: "test/1"},
	}
	if err := cfg.Finish("test/1"); err != nil {
		t.Fatal(err)
	}
	ctx, stop := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() { done <- app.Run(ctx, cfg, "test", slog.New(slog.DiscardHandler), nil) }()
	defer func() {
		stop()
		if err := <-done; err != nil {
			t.Error(err)
		}
	}()
	server := "http://" + cfg.API.Listen
	d := apiclient.New(server, "")
	for i := 0; ; i++ {
		if r, err := http.Get(server + "/healthz"); err == nil {
			_ = r.Body.Close()
			if r.StatusCode == http.StatusOK {
				break
			}
		}
		if i > 300 {
			t.Fatal("the services did not start")
		}
		time.Sleep(100 * time.Millisecond)
	}
	run := func(want int, args ...string) (string, string) {
		t.Helper()
		var out, errOut bytes.Buffer
		if code := Execute(append([]string{"scratchy", "--server", server}, args...), &out, &errOut); code != want {
			t.Fatalf("%v: exit code %d\n%s%s", args, code, &out, &errOut)
		}
		return out.String(), errOut.String()
	}
	out, _ := run(0, "crawl", "-t", "recipe", "--data", site.URL)
	if strings.Count(out, "\n") != 2 || !strings.Contains(out, `"Soup 1"`) || !strings.Contains(out, `"Soup 2"`) {
		t.Errorf("crawl printed %s", out)
	}
	if out, _ = run(0, "crawl", "-t", "schema:Recipe", "--pages", "2", "--save", "soups", site.URL); strings.Count(out, "\n") != 1 {
		t.Errorf("two pages gave %s", out)
	}
	if j, err := d.SavedJob(t.Context(), "soups"); err != nil || len(j.Spec.Extractors) != 1 || len(j.Spec.Extractors[0].Props) != 0 {
		t.Errorf("saved %+v, %v", j.Spec, err)
	}
	if out, _ = run(0, "get", "-t", "recipe", site.URL+"/1"); !strings.Contains(out, `"name": "Soup 1"`) {
		t.Errorf("get printed %s", out)
	}
	if _, msg := run(1, "get", "-t", "recipe", site.URL+"/about"); !strings.Contains(msg, "no recipe on this page") {
		t.Errorf("get of a page without one: %s", msg)
	}
	if _, msg := run(1, "crawl", "-t", "artile", site.URL); !strings.Contains(msg, "scratchy types") {
		t.Errorf("a type there is not: %s", msg)
	}
}
