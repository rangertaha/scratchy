package app

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/middleware"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/spider"
	api "github.com/rangertaha/scratchy/services/api/service"
	downloader "github.com/rangertaha/scratchy/services/downloader/service"
	exporter "github.com/rangertaha/scratchy/services/exporter/service"
	pipeline "github.com/rangertaha/scratchy/services/pipeline/service"
	scheduler "github.com/rangertaha/scratchy/services/scheduler/service"
)

var sent sync.Map

// One middleware for each stage, as a program with its own would add them.
func init() {
	api.Middleware.Register("teapot", func(*config.Middleware) (func(http.Handler) http.Handler, error) {
		return func(next http.Handler) http.Handler {
			return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.URL.Path == "/teapot" {
					w.WriteHeader(http.StatusTeapot)
					return
				}
				next.ServeHTTP(w, r)
			})
		}, nil
	})
	scheduler.Middleware.Register("picky", func(*config.Middleware) (func(scheduler.Handler) scheduler.Handler, error) {
		return func(next scheduler.Handler) scheduler.Handler {
			return func(ctx context.Context, r *scheduler.Request) (bool, error) {
				switch {
				case strings.HasSuffix(r.URL, "/unwanted"):
					return false, middleware.Ignore("unwanted")
				case strings.HasSuffix(r.URL, "/panic"):
					panic("test")
				}
				return next(ctx, r)
			}
		}, nil
	})
	downloader.Middleware.Register("rewrite", func(*config.Middleware) (func(downloader.Handler) downloader.Handler, error) {
		return func(next downloader.Handler) downloader.Handler {
			return func(ctx context.Context, r *downloader.Request) (downloader.Response, error) {
				if strings.HasSuffix(r.URL, "/refused") {
					return downloader.Response{}, middleware.Ignore("refused")
				}
				res, err := next(ctx, r)
				res.Body = []byte(strings.ReplaceAll(string(res.Body), "draft", "final"))
				return res, err
			}
		}, nil
	})
	spider.Middleware.Register("more", func(*config.Middleware) (func(spider.Handler) spider.Handler, error) {
		return func(next spider.Handler) spider.Handler {
			return func(ctx context.Context, r *spider.Response) (extract.Found, error) {
				found, err := next(ctx, r)
				if r.Depth == 0 {
					found.Links = append(found.Links, strings.TrimSuffix(r.URL, "/")+"/hidden")
				}
				return found, err
			}
		}, nil
	})
	pipeline.Middleware.Register("tidy", func(*config.Middleware) (func(pipeline.Handler) pipeline.Handler, error) {
		return func(next pipeline.Handler) pipeline.Handler {
			return func(ctx context.Context, i *pipeline.Item) (struct{}, error) {
				if i.Values["title"] == "dull" {
					return struct{}{}, middleware.Ignore("dull")
				}
				i.Values["seen"] = true
				if i.Values["title"] == "twins" {
					if _, err := next(ctx, i); err != nil {
						return struct{}{}, err
					}
				}
				return next(ctx, i)
			}
		}, nil
	})
	exporter.Middleware.Register("send", func(*config.Middleware) (func(exporter.Handler) exporter.Handler, error) {
		var once sync.Once
		return func(next exporter.Handler) exporter.Handler {
			return func(ctx context.Context, r *exporter.Record) (struct{}, error) {
				err := error(nil)
				once.Do(func() { err = errors.New("not yet") })
				if err != nil {
					return struct{}{}, err // it comes again
				}
				sent.Store(r.Job.Spec.Name+" "+r.ID, true)
				return next(ctx, r)
			}
		}, nil
	})
}

func TestMiddleware(t *testing.T) {
	t.Parallel()
	var mu sync.Mutex
	var order []string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/robots.txt" {
			http.NotFound(w, r)
			return
		}
		user, _, _ := r.BasicAuth()
		mu.Lock()
		order = append(order, r.URL.RequestURI()+" "+r.Header.Get("X-Test")+" "+user)
		mu.Unlock()
		w.Header().Set("Content-Type", "text/html")
		switch r.URL.Path {
		case "/":
			fmt.Fprintf(w, "<title>draft</title><a href=/%s>x</a>", strings.Repeat("l", 300))
			for _, p := range []string{"later", "dull", "twins", "unwanted", "panic", "refused", "a?utm_source=x", "a?utm_medium=y", "first"} {
				fmt.Fprintf(w, "<a href='/%s'>x</a>", p)
			}
		default:
			fmt.Fprintf(w, "<title>%s</title>", r.URL.Path[1:])
		}
	}))
	defer srv.Close()
	cfg := settings(t)
	if err := hclsimple.Decode("t.hcl", []byte(`
middleware "api" "teapot" {}
middleware "job" "limits" {
  page_limit  = 9
  obey_robots = true
}
middleware "scheduler" "strip_params" {}
middleware "scheduler" "url_length" {
  max = 200
}
middleware "scheduler" "picky" {}
middleware "scheduler" "priority" {
  match "/first$" {
    priority = 10
  }
  match "/later$" {
    priority = -1
  }
}
middleware "downloader" "headers" {
  headers = { X-Test = "yes" }
}
middleware "downloader" "http_auth" {
  domains  = ["127.0.0.1"]
  user     = "me"
  password = "secret"
}
middleware "downloader" "rewrite" {
  jobs = ["mw*"]
}
middleware "spider" "more" {
  jobs = ["mw*"]
}
middleware "pipeline" "tidy" {}
middleware "exporter" "send" {}
`), nil, cfg); err != nil {
		t.Fatal(err)
	}
	d := start(t, cfg)
	d.healthy(t)
	if r, err := http.Get(d.url + "/teapot"); err != nil || r.StatusCode != http.StatusTeapot {
		t.Errorf("teapot: %v, %v", r, err)
	}
	src := spec("mw", fmt.Sprintf("%q", srv.URL+"/"), "per_host = 1\ncache_ttl = \"0s\"")
	if out, err := d.Try(t.Context(), "t.hcl", src, ""); err != nil || out.Records[0].Values["title"] != "final" || !slices.Contains(out.Links, srv.URL+"/hidden") {
		t.Errorf("try: %+v, %v", out, err)
	}
	mu.Lock()
	order = nil
	mu.Unlock()
	id := d.submit(t, src)
	v := d.until(t, id, model.Completed)
	if want := (model.Counts{Done: 7, Skipped: 1}); v.Stats.Counts != want {
		t.Errorf("counts = %+v, want %+v", v.Stats.Counts, want)
	}
	if s := v.Spec.Settings; *s.PageLimit != 9 || !*s.ObeyRobots {
		t.Errorf("limits: page_limit %d, obey_robots %v", *s.PageLimit, *s.ObeyRobots)
	}
	mu.Lock()
	got := strings.Join(order, ",")
	mu.Unlock()
	if want := "/ yes me,/first yes me,/dull yes me,/twins yes me,/a yes me,/hidden yes me,/later yes me"; got != want {
		t.Errorf("asked for %s\nwant %s", got, want)
	}
	titles := map[any]int{}
	for _, r := range d.items(t, id, "") {
		titles[r.Data["title"]]++
		if r.Data["seen"] != true {
			t.Errorf("%v was not seen by the pipeline's middleware", r.Data["title"])
		}
		if _, ok := sent.Load("mw " + r.ID); !ok {
			t.Errorf("%v was not seen by the exporter's middleware", r.Data["title"])
		}
	}
	if fmt.Sprint(titles) != "map[a:1 final:1 first:1 hidden:1 later:1 twins:2]" {
		t.Errorf("titles = %v", titles)
	}
	if v.Report == nil || v.Report.Items["page"].Reasons["dull"] != 1 || v.Report.Skips["refused"] != 1 {
		t.Errorf("report = %+v", v.Report)
	}
}

func TestUnknownMiddleware(t *testing.T) {
	t.Parallel()
	cfg := settings(t)
	cfg.Middleware = []*config.Middleware{{Stage: "nowhere", Name: "x"}}
	if err := cfg.Finish("t/1"); err == nil || !strings.Contains(err.Error(), "no stage") {
		t.Errorf("a stage that does not exist: %v", err)
	}
}
