// Package service is the webdriver service: it opens pages in a real browser, for
// those that are empty until their scripts have run. It speaks the W3C WebDriver
// protocol to chromedriver or geckodriver.
package service

import (
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"net/url"
	"os"
	"sync"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	client "github.com/rangertaha/scratchy/internal/services/webdriver/client"
)

const (
	// maxPages is how many pages a browser opens before a new one takes over, as
	// they grow.
	maxPages = 100
	// idle is how long one is kept without work.
	idle = time.Minute
)

// Run runs the service. Without a browser it takes no work, and the downloader
// makes do with the pages as they are sent.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	cfg := env.Config.WebDriver
	k, err := find(cfg)
	if err != nil {
		if cfg.Browser != "" || cfg.Driver != "" || cfg.Binary != "" {
			return err // one was asked for
		}
		env.Log.Info("pages are not rendered", "why", err)
		ready()
		<-ctx.Done()
		return nil
	}
	// Not in the data directory: the path of a socket in here has to be short.
	dir, err := os.MkdirTemp("", "scratchy")
	if err != nil {
		return err
	}
	pages := env.Metrics.Counter("pages_total", "Pages opened in a browser, by what came of it.", "result")
	took := env.Metrics.Seconds("render_seconds", "Time taken to open a page and run its scripts.")
	p := &pool{slots: make(chan struct{}, cfg.Pages)}
	p.open = func(ctx context.Context, agent string) (*browser, error) {
		return open(ctx, k, cfg, env.Config.Downloader.AllowPrivate, dir, agent)
	}
	running := env.Metrics.Gauge("browsers", "Browsers that are running.")
	var wg sync.WaitGroup
	wg.Go(func() {
		for {
			running.WithLabelValues().Set(float64(p.tidy(time.Now())))
			select {
			case <-ctx.Done():
				return
			case <-time.After(10 * time.Second):
			}
		}
	})
	defer func() {
		wg.Wait()
		p.close()
		_ = os.RemoveAll(dir)
	}()
	err = bus.ServeSlow(ctx, env.Bus, env.Meter, client.Service, client.MethodRender, func(ctx context.Context, q client.Page) (client.Rendered, error) {
		out, err := p.render(ctx, q, env.Config.Downloader.MaxBody)
		result := "rendered"
		if err != nil {
			result = "failed"
		} else {
			took.WithLabelValues().Observe(float64(out.Millis) / 1000)
		}
		pages.WithLabelValues(result).Inc()
		return out, err
	})
	if err != nil {
		return err
	}
	ready()
	<-ctx.Done()
	return nil
}

// pool keeps browsers running between pages.
type pool struct {
	open  func(ctx context.Context, agent string) (*browser, error)
	slots chan struct{}
	mu    sync.Mutex
	free  []*browser
	busy  int
	over  bool
	wg    sync.WaitGroup
}

func (p *pool) render(ctx context.Context, q client.Page, most int64) (client.Rendered, error) {
	var out client.Rendered
	if u, err := url.Parse(q.URL); err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return out, model.Invalid("%q is not an http or https URL", q.URL)
	}
	select {
	case p.slots <- struct{}{}:
	case <-ctx.Done():
		return out, errors.New("all browsers are busy")
	}
	defer func() { <-p.slots }()
	b, err := p.take(ctx, q.Agent)
	if err != nil {
		return out, model.Errorf(model.KindUnavailable, "start a browser: %s", err)
	}
	out, html, err := b.render(ctx, q, most)
	if err == nil {
		err = b.clean(ctx, out.URL)
	}
	p.put(b, err == nil && b.pages < maxPages)
	if err != nil {
		return client.Rendered{}, err
	}
	var z bytes.Buffer
	w := gzip.NewWriter(&z)
	if _, err := w.Write(html); err != nil {
		return out, err
	}
	if err := w.Close(); err != nil {
		return out, err
	}
	out.HTML = z.Bytes()
	return out, nil
}

func (p *pool) take(ctx context.Context, agent string) (*browser, error) {
	p.mu.Lock()
	if p.over {
		p.mu.Unlock()
		return nil, errors.New("the service is stopping")
	}
	p.busy++
	p.wg.Add(1)
	if n := len(p.free); n > 0 {
		b := p.free[n-1]
		p.free = p.free[:n-1]
		p.mu.Unlock()
		return b, nil
	}
	p.mu.Unlock()
	b, err := p.open(ctx, agent)
	if err != nil {
		p.put(nil, false)
	}
	return b, err
}

func (p *pool) put(b *browser, keep bool) {
	defer p.wg.Done()
	p.mu.Lock()
	p.busy--
	if keep = keep && !p.over; keep {
		b.used = time.Now()
		p.free = append(p.free, b)
	}
	p.mu.Unlock()
	if !keep && b != nil {
		b.close()
	}
}

// tidy ends browsers that have had no work, and returns how many are left.
func (p *pool) tidy(now time.Time) int {
	p.mu.Lock()
	var old []*browser
	for len(p.free) > 0 && now.Sub(p.free[0].used) > idle {
		old, p.free = append(old, p.free[0]), p.free[1:]
	}
	n := len(p.free) + p.busy
	p.mu.Unlock()
	for _, b := range old {
		b.close()
	}
	return n
}

func (p *pool) close() {
	p.mu.Lock()
	p.over = true
	free := p.free
	p.free = nil
	p.mu.Unlock()
	for _, b := range free {
		b.close()
	}
	p.wg.Wait()
}
