package service

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	client "github.com/rangertaha/scratchy/internal/services/webdriver/client"
)

// each runs a test in every browser there is here.
func each(t *testing.T, allowPrivate bool, fn func(t *testing.T, p *pool, dir string)) {
	for _, name := range []string{"chrome", "firefox"} {
		t.Run(name, func(t *testing.T) {
			t.Parallel()
			cfg := &config.WebDriver{Browser: name, Timeout: "20s"}
			k, err := find(cfg)
			if err != nil {
				t.Skip(err)
			}
			dir := t.TempDir()
			p := &pool{slots: make(chan struct{}, 2)}
			p.open = func(ctx context.Context, agent string) (*browser, error) {
				return open(ctx, k, cfg, allowPrivate, dir, agent)
			}
			t.Cleanup(p.close)
			fn(t, p, dir)
		})
	}
}

func text(t *testing.T, r client.Rendered) string {
	t.Helper()
	z, err := gzip.NewReader(bytes.NewReader(r.HTML))
	if err != nil {
		t.Fatal(err)
	}
	b, err := io.ReadAll(z)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func TestRender(t *testing.T) {
	t.Parallel()
	var mu sync.Mutex
	agents := map[string]bool{}
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		agents[r.UserAgent()] = true
		mu.Unlock()
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		switch r.URL.Path {
		case "/app":
			fmt.Fprint(w, `<div id=root></div><script>
fetch("/data").then(r => r.text()).then(t => setTimeout(() => { document.getElementById("root").innerHTML = "<h1>" + t + "</h1><p>" + (document.cookie + (localStorage.x || "") || "nothing kept") + "</p>"; document.cookie = "a=1"; localStorage.x = "y" }, 200))</script>`)
		case "/data":
			fmt.Fprint(w, "Grüße")
		case "/moves":
			fmt.Fprint(w, `<script>location = "/app"</script>`)
		case "/alert":
			fmt.Fprint(w, `<body><script>alert("x"); document.body.append("after")</script>`)
		case "/big":
			fmt.Fprint(w, `<body><script>document.body.append("x".repeat(3e6))</script>`)
		case "/restless":
			fmt.Fprint(w, `<body><script>setInterval(() => document.body.append("tick"), 50)</script>`)
		default:
			w.WriteHeader(http.StatusForbidden)
			fmt.Fprint(w, "no")
		}
	}))
	t.Cleanup(site.Close)
	each(t, true, func(t *testing.T, p *pool, dir string) {
		get := func(path, agent string) (client.Rendered, error) {
			defer func(at time.Time) { t.Log(path, time.Since(at).Round(time.Millisecond)) }(time.Now())
			return p.render(t.Context(), client.Page{URL: site.URL + path, Agent: agent}, 2<<20)
		}
		// The second time nothing is left of the first.
		for i, agent := range []string{"one/1", "one/1", "two/2"} {
			r, err := get("/app", agent)
			if err != nil {
				t.Fatal(err)
			}
			if h := text(t, r); !strings.Contains(h, "<h1>Grüße</h1>") || !strings.Contains(h, "nothing kept") {
				t.Errorf("%d: %s", i, h)
			}
			if r.Status != 200 || r.Bytes < 300 || r.URL != site.URL+"/app" {
				t.Errorf("%d: status %d, %d bytes, at %s", i, r.Status, r.Bytes, r.URL)
			}
		}
		mu.Lock()
		if !agents["one/1"] || !agents["two/2"] {
			t.Errorf("agents %v", agents)
		}
		mu.Unlock()
		if r, err := get("/moves", ""); err != nil || r.URL != site.URL+"/app" || !strings.Contains(text(t, r), "Grüße") {
			t.Errorf("moved to %s, %v", r.URL, err)
		}
		if r, err := get("/alert", ""); err != nil || !strings.Contains(text(t, r), "after") {
			t.Errorf("alert: %v", err)
		}
		if r, err := get("/none", ""); err != nil || r.Status != 403 {
			t.Errorf("status %d, %v", r.Status, err)
		}
		if _, err := get("/big", ""); err == nil {
			t.Error("a page that is too large came through")
		}
		start := time.Now()
		if _, err := get("/restless", ""); err != nil || time.Since(start) > 30*time.Second {
			t.Errorf("a page that never rests: %v after %s", err, time.Since(start))
		}
		for _, u := range []string{"file:///etc/passwd", "chrome://version", "about:config", "x"} {
			if _, err := p.render(t.Context(), client.Page{URL: u}, 1<<20); err == nil {
				t.Errorf("%s was opened", u)
			}
		}
		p.mu.Lock()
		if len(p.free) != 1 {
			t.Errorf("%d browsers, want the one that was used all along", len(p.free))
		}
		p.mu.Unlock()
		if n := p.tidy(time.Now().Add(2 * idle)); n != 0 {
			t.Errorf("%d idle browsers left", n)
		}
		if l, err := os.ReadDir(dir); err != nil || len(l) != 0 {
			t.Errorf("left on disk: %v, %v", l, err)
		}
	})
}

// TestNoPrivate has a page's scripts try to reach the server's own network. The
// page itself is let through by the test, as nothing public is at hand.
func TestNoPrivate(t *testing.T) {
	t.Parallel()
	var mu sync.Mutex
	var reached []string
	inside := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		reached = append(reached, r.URL.Path)
		mu.Unlock()
	}))
	t.Cleanup(inside.Close)
	at := strings.Replace(inside.URL, "127.0.0.1", "localhost", 1)
	each(t, false, func(t *testing.T, p *pool, _ string) {
		if _, err := p.render(t.Context(), client.Page{URL: inside.URL + "/direct"}, 1<<20); err == nil {
			t.Error("a private page was opened")
		}
		b, err := p.take(t.Context(), "")
		if err != nil {
			t.Fatal(err)
		}
		defer p.put(b, false)
		page := fmt.Sprintf(`<body><img src="%[1]s/img"><iframe src="%[1]s/frame"></iframe><script src="%[2]s/script"></script><script>
fetch("%[1]s/fetch", {mode: "no-cors"}).catch(() => 0); navigator.sendBeacon("%[2]s/beacon"); new WebSocket("%[3]s/socket"); fetch("http://[::1]:%[4]s/six", {mode: "no-cors"}).catch(() => 0)</script>`,
			inside.URL, at, strings.Replace(inside.URL, "http", "ws", 1), inside.URL[strings.LastIndex(inside.URL, ":")+1:])
		if err := b.call(t.Context(), http.MethodPost, b.session+"/url", map[string]string{"url": "data:text/html," + url.PathEscape(page)}, nil); err != nil {
			t.Fatal(err)
		}
		time.Sleep(2 * time.Second)
		mu.Lock()
		defer mu.Unlock()
		if len(reached) > 0 {
			t.Errorf("reached %v", reached)
		}
	})
}

// TestKilled kills a process that has a browser open, which must not outlive it.
func TestKilled(t *testing.T) {
	if name := os.Getenv("TEST_BROWSER"); name != "" { // the process to be killed
		cfg := &config.WebDriver{Browser: name, Timeout: "20s"}
		k, err := find(cfg)
		if err == nil {
			_, err = open(t.Context(), k, cfg, true, os.Getenv("TEST_DIR"), "")
		}
		fmt.Println("open:", err)
		select {}
	}
	t.Parallel()
	each(t, true, func(t *testing.T, _ *pool, _ string) {
		_, name := filepath.Split(t.Name())
		dir := filepath.Join(t.TempDir(), "browsers")
		if err := os.Mkdir(dir, 0o700); err != nil {
			t.Fatal(err)
		}
		cmd := exec.Command(os.Args[0], "-test.run=^TestKilled$", "-test.timeout=60s")
		cmd.Env = append(os.Environ(), "TEST_BROWSER="+name, "TEST_DIR="+dir)
		out, err := cmd.StdoutPipe()
		if err != nil {
			t.Fatal(err)
		}
		if err := cmd.Start(); err != nil {
			t.Fatal(err)
		}
		line, _ := bufio.NewReader(out).ReadString('\n')
		before := using(t, dir)
		_ = cmd.Process.Kill()
		_ = cmd.Wait()
		if line != "open: <nil>\n" || before == 0 {
			t.Fatalf("no browser was open: %q, %d processes", line, before)
		}
		for end := time.Now().Add(15 * time.Second); ; time.Sleep(100 * time.Millisecond) {
			left := using(t, dir)
			_, err := os.Stat(dir)
			if left == 0 && os.IsNotExist(err) {
				return
			}
			if time.Now().After(end) {
				t.Fatalf("%d of %d processes are left, and the folder: %v", left, before, err)
			}
		}
	})
}

// using counts the processes that name a folder in their arguments.
func using(t *testing.T, dir string) int {
	t.Helper()
	l, err := filepath.Glob("/proc/[0-9]*/cmdline")
	if err != nil {
		t.Fatal(err)
	}
	if len(l) == 0 {
		t.Skip("there is no /proc here")
	}
	n := 0
	for _, f := range l {
		if b, err := os.ReadFile(f); err == nil && bytes.Contains(b, []byte(dir)) {
			n++
		}
	}
	return n
}
