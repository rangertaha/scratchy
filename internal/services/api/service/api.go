// Package service is the API server: the HTTP front of the other services, and
// the copy of the jobs kept in the database.
package service

import (
	"cmp"
	"context"
	"crypto/subtle"
	"encoding/json"
	"io"
	"mime"
	"net"
	"net/http"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/mcpserver"
	"github.com/rangertaha/scratchy/internal/metrics"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/natsctl"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	instrumentationclient "github.com/rangertaha/scratchy/internal/services/instrumentation/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	managerclient "github.com/rangertaha/scratchy/internal/services/manager/client"
	operatorclient "github.com/rangertaha/scratchy/internal/services/operator/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/standards"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const maxBody = 1 << 20

type api struct {
	// stopping is closed when the service stops, which ends the streams.
	stopping <-chan struct{}
	*micro.Env
	jobs     *jobclient.Client
	manager  *managerclient.Client
	metrics  *instrumentationclient.Client
	operator *operatorclient.Client
	pages    *downloaderclient.Client
	db       *storeclient.Client
}

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	a := &api{ctx.Done(), env, jobclient.New(env.Bus), managerclient.New(env.Bus), instrumentationclient.New(env.Bus), operatorclient.New(env.Bus), downloaderclient.New(env.Bus), storeclient.New(env.Bus)}
	ln, err := net.Listen("tcp", env.Config.API.Listen)
	if err != nil {
		return err
	}
	h, err := Middleware.Wrap(env.Config.Middleware, a.handler(ln.Addr()))
	if err != nil {
		_ = ln.Close()
		return err
	}
	srv := &http.Server{
		Handler: h, ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 30 * time.Second,
		WriteTimeout: 60 * time.Second, IdleTimeout: 2 * time.Minute, MaxHeaderBytes: 64 << 10,
	}
	errs := make(chan error, 1)
	go func() { errs <- srv.Serve(ln) }()
	env.Log.Info("api listening", "address", ln.Addr().String())
	ready()
	select {
	case <-ctx.Done():
		sctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
		defer cancel()
		return srv.Shutdown(sctx)
	case err := <-errs:
		_ = srv.Close()
		if ctx.Err() != nil {
			return nil
		}
		return err
	}
}

type handler func(*http.Request) (any, error)

func (a *api) handler(addr net.Addr) http.Handler {
	mux := http.NewServeMux()
	requests := a.Metrics.Counter("requests_total", "HTTP requests answered.", "route", "class")
	took := a.Metrics.Seconds("request_seconds", "Time taken to answer an HTTP request.", "route")
	for pattern, h := range map[string]handler{
		"POST /v1/try":    a.try,
		"GET /v1/domains": func(r *http.Request) (any, error) { return a.jobs.Lists(r.Context(), "") },
		"GET /v1/domains/{list}": func(r *http.Request) (any, error) {
			l, err := a.jobs.Lists(r.Context(), r.PathValue("list"))
			if err != nil {
				return nil, err
			}
			return l[0], nil
		},
		"POST /v1/domains/{list}":       a.importDomains(false),
		"PUT /v1/domains/{list}":        a.importDomains(true),
		"POST /v1/domains/{list}/crawl": a.crawlList,
		"DELETE /v1/domains/{list}": func(r *http.Request) (any, error) {
			list := r.PathValue("list")
			return map[string]string{"deleted": list}, a.jobs.Forget(r.Context(), list)
		},
		"GET /v1/search":        a.search,
		"GET /v1/review":        a.toReview,
		"GET /v1/types":         func(r *http.Request) (any, error) { return a.db.Types(r.Context()) },
		"POST /v1/types":        a.saveTypes,
		"GET /v1/models":        func(r *http.Request) (any, error) { return a.db.Models(r.Context()) },
		"GET /v1/models/{name}": func(r *http.Request) (any, error) { return a.db.Model(r.Context(), r.PathValue("name")) },
		"PUT /v1/models/{name}": a.saveModel,
		"DELETE /v1/models/{name}": func(r *http.Request) (any, error) {
			return nil, a.db.ResetModel(r.Context(), r.PathValue("name"))
		},
		"GET /v1/types/{name}/schema": func(r *http.Request) (any, error) {
			t, err := a.db.Type(r.Context(), r.PathValue("name"))
			return t.Schema(), err
		},
		"GET /v1/draft":     a.draft,
		"GET /v1/standards": func(r *http.Request) (any, error) { return standards.All().List(), nil },
		"GET /v1/standard-types": func(r *http.Request) (any, error) {
			limit, err := number(r, "limit", 100, 1000)
			if err != nil {
				return nil, err
			}
			return standards.All().Find(r.URL.Query().Get("standard"), r.URL.Query().Get("q"), int(limit)), nil
		},
		"GET /v1/standard-types/{standard}/{type}": a.standardType,
		"DELETE /v1/types/{name}": func(r *http.Request) (any, error) {
			name := r.PathValue("name")
			return map[string]string{"deleted": name}, a.db.DeleteType(r.Context(), name)
		},
		"GET /v1/items/{seq}":         a.item,
		"GET /v1/files/{id}":          func(r *http.Request) (any, error) { return a.db.File(r.Context(), r.PathValue("id")) },
		"POST /v1/items/{seq}/review": a.review,
		"GET /v1/sites": func(r *http.Request) (any, error) {
			limit, err := number(r, "limit", 100, 1000)
			if err != nil {
				return nil, err
			}
			return a.db.Sites(r.Context(), r.URL.Query().Get("q"), r.URL.Query().Get("after"), r.URL.Query().Get("topic"), int(limit))
		},
		"POST /v1/sites/{name}/topics": a.tagSite,
		"GET /v1/sites/{name}/metrics": func(r *http.Request) (any, error) {
			days, err := number(r, "days", 7, 90)
			if err != nil {
				return nil, err
			}
			return a.db.SiteDays(r.Context(), weburl.Site(strings.ToLower(r.PathValue("name"))), int(days))
		},
		"GET /v1/site-metrics": func(r *http.Request) (any, error) {
			days, err := number(r, "days", 7, 90)
			if err != nil {
				return nil, err
			}
			limit, err := number(r, "limit", 20, 1000)
			if err != nil {
				return nil, err
			}
			return a.db.SiteTotals(r.Context(), int(days), cmp.Or(r.URL.Query().Get("sort"), "fetches"), int(limit))
		},
		"GET /v1/topics": func(r *http.Request) (any, error) {
			limit, err := number(r, "limit", 100, 1000)
			if err != nil {
				return nil, err
			}
			return a.db.Topics(r.Context(), r.URL.Query().Get("parent"), r.URL.Query().Get("q"), int(limit))
		},
		"GET /v1/sites/{name}": func(r *http.Request) (any, error) {
			return a.db.Site(r.Context(), weburl.Site(strings.ToLower(r.PathValue("name"))), 10)
		},
		"GET /v1/url-patterns":          a.urlPatterns,
		"POST /v1/jobs":                 a.submit,
		"GET /v1/jobs":                  a.list,
		"GET /v1/jobs/{id}":             a.get,
		"DELETE /v1/jobs/{id}":          a.remove,
		"GET /v1/jobs/{id}/items":       a.items,
		"POST /v1/jobs/{id}/pause":      a.control(jobclient.Pause),
		"POST /v1/jobs/{id}/resume":     a.control(jobclient.Resume),
		"POST /v1/jobs/{id}/cancel":     a.control(jobclient.Cancel),
		"POST /v1/saved":                a.save,
		"POST /v1/saved/batch":          a.saveMany,
		"GET /v1/saved":                 a.saved,
		"GET /v1/saved/{name}":          a.savedJob,
		"POST /v1/saved/{name}/run":     a.run,
		"POST /v1/saved/{name}/revert":  a.revert,
		"GET /v1/saved/{name}/evidence": a.evidence,
		"GET /v1/saved/{name}/check":    a.check,
		"POST /v1/saved/{name}/compare": a.compare,
		"GET /v1/shared":                func(r *http.Request) (any, error) { return a.db.Shared(r.Context()) },
		"POST /v1/shared":               a.share,
		"DELETE /v1/shared/{kind}/{name}": func(r *http.Request) (any, error) {
			return nil, a.db.DeleteShared(r.Context(), r.PathValue("kind"), r.PathValue("name"))
		},
		"POST /v1/saved/run":            a.runMany,
		"POST /v1/saved/{name}/enable":  a.enable(true),
		"POST /v1/saved/{name}/disable": a.enable(false),
		"DELETE /v1/saved/{name}": func(r *http.Request) (any, error) {
			name := r.PathValue("name")
			return map[string]string{"deleted": name}, a.db.DeleteSaved(r.Context(), name)
		},
		"GET /v1/metrics": func(r *http.Request) (any, error) {
			return a.metrics.Values(r.Context(), r.URL.Query().Get("service"))
		},
		"GET /v1/services": func(r *http.Request) (any, error) { return a.manager.Services(r.Context()) },
		"GET /v1/dead":     func(r *http.Request) (any, error) { return a.operator.Dead(r.Context()) },
		"POST /v1/dead/redrive": func(r *http.Request) (any, error) {
			return a.operator.Redrive(r.Context(), r.FormValue("job"))
		},
	} {
		mux.HandleFunc(pattern, func(w http.ResponseWriter, r *http.Request) {
			a.Meter.Busy.Add(1)
			defer a.Meter.Busy.Add(-1)
			start := time.Now()
			out, err := h(r)
			a.Meter.Handled.Add(1)
			took.WithLabelValues(pattern).Observe(time.Since(start).Seconds())
			status := http.StatusOK
			if err != nil {
				status = a.fail(w, err)
			} else {
				reply(w, status, out)
			}
			requests.WithLabelValues(pattern, metrics.Class(status)).Inc()
		})
	}
	mux.HandleFunc("GET /metrics", func(w http.ResponseWriter, r *http.Request) {
		text, err := a.metrics.Metrics(r.Context())
		if err != nil {
			a.fail(w, err)
			return
		}
		w.Header().Set("Content-Type", "text/plain; version=0.0.4; charset=utf-8")
		_, _ = io.WriteString(w, text)
	})
	mux.HandleFunc("GET /v1/files/{id}/content", a.content)
	mux.HandleFunc("GET /v1/items/stream", a.stream)
	// Agents can also reach the MCP server here, without a process of their own.
	self := apiclient.New("http://"+local(addr), a.Config.API.Token)
	agents := mcpserver.New(self, func() (*natsctl.Admin, error) { return natsctl.New(a.Bus.Conn()) }, a.Version)
	mux.Handle("/mcp", mcp.NewStreamableHTTPHandler(func(*http.Request) *mcp.Server { return agents }, &mcp.StreamableHTTPOptions{Stateless: true}))
	// The rest needs the token; a health check does not.
	outer := http.NewServeMux()
	outer.HandleFunc("GET /healthz", func(w http.ResponseWriter, r *http.Request) {
		o, err := a.manager.Services(r.Context())
		switch {
		case err != nil:
			a.fail(w, err)
		case len(o.Missing) > 0:
			reply(w, http.StatusServiceUnavailable, map[string]any{"status": "degraded", "missing": o.Missing})
		default:
			reply(w, http.StatusOK, map[string]any{"status": "ok"})
		}
	})
	outer.Handle("/", a.guard(mux))
	// Browsers may not call the API from another site.
	same := http.NewCrossOriginProtection()
	for _, o := range a.Config.API.Origins {
		if err := same.AddTrustedOrigin(o); err != nil {
			a.Log.Error("trust an origin", "origin", o, "error", err)
		}
	}
	return a.origins(same.Handler(outer))
}

// origins lets the pages of the origins in the settings read the answers.
func (a *api) origins(next http.Handler) http.Handler {
	if len(a.Config.API.Origins) == 0 {
		return next
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h := w.Header()
		h.Add("Vary", "Origin")
		if o := r.Header.Get("Origin"); slices.Contains(a.Config.API.Origins, o) {
			h.Set("Access-Control-Allow-Origin", o)
			if r.Method == http.MethodOptions && r.Header.Get("Access-Control-Request-Method") != "" {
				h.Set("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE")
				h.Set("Access-Control-Allow-Headers", "Authorization, Content-Type")
				h.Set("Access-Control-Max-Age", "600")
				w.WriteHeader(http.StatusNoContent)
				return
			}
		}
		next.ServeHTTP(w, r)
	})
}

func (a *api) guard(next http.Handler) http.Handler {
	token := []byte("Bearer " + a.Config.API.Token)
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if a.Config.API.Token != "" {
			if subtle.ConstantTimeCompare([]byte(r.Header.Get("Authorization")), token) != 1 {
				w.Header().Set("WWW-Authenticate", "Bearer")
				reply(w, http.StatusUnauthorized, model.Errorf("unauthorized", "a valid token is required"))
				return
			}
		} else if host := r.Host; !config.Loopback(withPort(host)) {
			// Without a token only this machine is served. A page whose name was
			// pointed at 127.0.0.1 gives itself away here.
			reply(w, http.StatusForbidden, model.Errorf("forbidden", "host %q is not this machine", host))
			return
		}
		next.ServeHTTP(w, r)
	})
}

// local is an address this process can call itself on.
func local(addr net.Addr) string {
	if t, ok := addr.(*net.TCPAddr); ok && t.IP.IsUnspecified() {
		return net.JoinHostPort("127.0.0.1", strconv.Itoa(t.Port))
	}
	return addr.String()
}

func withPort(host string) string {
	if _, _, err := net.SplitHostPort(host); err != nil {
		return net.JoinHostPort(strings.Trim(host, "[]"), "80")
	}
	return host
}

func reply(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func (a *api) fail(w http.ResponseWriter, err error) int {
	e := model.AsError(err)
	status, ok := map[string]int{
		model.KindInvalid: http.StatusBadRequest, model.KindNotFound: http.StatusNotFound,
		model.KindConflict: http.StatusConflict, model.KindUnavailable: http.StatusServiceUnavailable,
	}[e.Kind]
	if !ok {
		status = http.StatusInternalServerError
		a.Meter.Errors.Add(1)
		a.Log.Error("request failed", "error", err)
		e = model.Errorf(model.KindInternal, "something went wrong; the server's log says what")
	}
	reply(w, status, e)
	return status
}

// spec reads a job spec from the request's body.
func spec(r *http.Request) (string, error) {
	if ct, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type")); ct != apiclient.HCL && ct != "application/json" {
		return "", model.Invalid("send the job spec as HCL, with Content-Type: %s, or as application/json", apiclient.HCL)
	}
	return body(r)
}

func body(r *http.Request) (string, error) {
	b, err := io.ReadAll(io.LimitReader(r.Body, maxBody+1))
	if err != nil {
		return "", model.Invalid("read the body: %s", err)
	}
	if len(b) > maxBody {
		return "", model.Invalid("the body is larger than %d bytes", maxBody)
	}
	return string(b), nil
}

func (a *api) try(r *http.Request) (any, error) {
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	q := r.URL.Query()
	full, err := extract.Resolve(q.Get("file"), []byte(src), a.shared(r))
	if err != nil {
		return nil, err
	}
	return a.pages.Try(r.Context(), downloaderclient.Try{File: q.Get("file"), Source: string(model.EncodeSpec(full)), URL: q.Get("url")})
}

func (a *api) importDomains(replace bool) handler {
	return func(r *http.Request) (any, error) {
		text, err := body(r)
		if err != nil {
			return nil, err
		}
		return a.jobs.Import(r.Context(), jobclient.Import{List: r.PathValue("list"), Text: text, Replace: replace})
	}
}

func (a *api) submit(r *http.Request) (any, error) {
	src, err := spec(r)
	if err != nil {
		return nil, err
	}
	j, err := a.jobs.Create(r.Context(), jobclient.Create{File: r.URL.Query().Get("file"), Source: src})
	if err != nil {
		return nil, err
	}
	return j, a.db.PutJob(r.Context(), j)
}

func (a *api) control(action string) handler {
	return func(r *http.Request) (any, error) {
		j, err := a.jobs.Control(r.Context(), jobclient.Control{Job: r.PathValue("id"), Action: action})
		if err != nil {
			return nil, err
		}
		return j, a.db.PutJob(r.Context(), j)
	}
}

// get serves a job from NATS, which has the latest, and one NATS no longer
// has from the database.
func (a *api) get(r *http.Request) (any, error) {
	ctx, id := r.Context(), r.PathValue("id")
	j, err := jobclient.Load(ctx, a.Bus, id)
	if err != nil {
		if model.AsError(err).Kind != model.KindNotFound {
			return nil, err
		}
		return a.db.Job(ctx, id)
	}
	v := model.JobView{Job: j}
	var s model.Stats
	if ok, err := a.Bus.GetJSON(ctx, bus.StatsBucket, id, &s); err != nil {
		return nil, err
	} else if ok {
		v.Stats = &s
	}
	var rep model.Report
	if ok, err := a.Bus.GetJSON(ctx, bus.ReportsBucket, id, &rep); err != nil {
		return nil, err
	} else if ok {
		v.Report = &rep
	}
	return v, nil
}

func number(r *http.Request, name string, def, most uint64) (uint64, error) {
	s := r.URL.Query().Get(name)
	if s == "" {
		return def, nil
	}
	n, err := strconv.ParseUint(s, 10, 63)
	if err != nil {
		return 0, model.Invalid("%s: %q is not a number", name, s)
	}
	return min(n, most), nil
}

func (a *api) list(r *http.Request) (any, error) {
	limit, err := number(r, "limit", 50, 500)
	if err != nil {
		return nil, err
	}
	return a.db.Jobs(r.Context(), r.URL.Query().Get("before"), int(limit))
}

func (a *api) items(r *http.Request) (any, error) {
	limit, err := number(r, "limit", 100, 1000)
	if err != nil {
		return nil, err
	}
	after, err := number(r, "after", 0, 1<<62)
	if err != nil {
		return nil, err
	}
	id := r.PathValue("id")
	items, err := a.db.Items(r.Context(), id, r.URL.Query().Get("item"), after, int(limit))
	if err == nil && len(items) == 0 {
		_, err = a.get(r) // tell an unknown job from an empty one
	}
	return items, err
}

func (a *api) remove(r *http.Request) (any, error) {
	ctx, id := r.Context(), r.PathValue("id")
	if err := a.jobs.Delete(ctx, id); err != nil {
		if model.AsError(err).Kind != model.KindNotFound {
			return nil, err
		}
		// NATS has forgotten it; the database may not have.
		if _, err := a.db.Job(ctx, id); err != nil {
			return nil, err
		}
	}
	return map[string]string{"deleted": id}, a.db.DeleteJob(ctx, id)
}
