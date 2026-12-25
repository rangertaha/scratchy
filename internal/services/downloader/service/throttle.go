package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"hash/maphash"
	"math/rand/v2"
	"net/http"
	"sync"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/weburl"
)

func init() { Middleware.Register("throttle", newThrottle) }

const (
	// A download that would have to wait longer than this goes back to the
	// scheduler, so that a slow site does not keep every worker waiting.
	longestWait = 5 * time.Second
	// patience is the same for what no scheduler can bring back.
	patience = 20 * time.Second
)

// throttle spaces out the requests to each host, over all jobs and all
// downloaders, and adapts the pace to how fast the host answers. The rule is
// that of Scrapy's AutoThrottle.
type throttle struct {
	least, most, start time.Duration
	concurrency        float64
	randomize          bool

	seed  maphash.Seed
	locks [64]sync.Mutex
}

// pace is what the downloaders share about a host.
type pace struct {
	Delay time.Duration `json:"delay"`
	// Next is when the next request may go.
	Next time.Time `json:"next"`
	// Until is how long the host asked to be left alone.
	Until time.Time `json:"until"`
}

func newThrottle(b *config.Middleware) (func(Handler) Handler, error) {
	cfg := struct {
		MinDelay    string  `hcl:"min_delay,optional"`
		MaxDelay    string  `hcl:"max_delay,optional"`
		StartDelay  string  `hcl:"start_delay,optional"`
		Concurrency float64 `hcl:"concurrency,optional"`
		Randomize   bool    `hcl:"randomize,optional"`
	}{"0s", "60s", "1s", 1, true}
	if err := b.Decode(&cfg); err != nil {
		return nil, err
	}
	t := &throttle{concurrency: cfg.Concurrency, randomize: cfg.Randomize, seed: maphash.MakeSeed()}
	for _, v := range []struct {
		name, text string
		to         *time.Duration
	}{{"min_delay", cfg.MinDelay, &t.least}, {"max_delay", cfg.MaxDelay, &t.most}, {"start_delay", cfg.StartDelay, &t.start}} {
		d, err := time.ParseDuration(v.text)
		if err != nil || d < 0 || d > bus.PaceTTL/2 {
			return nil, fmt.Errorf("%s: %q is not a duration of at most %s", v.name, v.text, bus.PaceTTL/2)
		}
		*v.to = d
	}
	if t.least > t.most {
		return nil, errors.New("min_delay is longer than max_delay")
	}
	if t.concurrency <= 0 {
		return nil, errors.New("concurrency must be more than 0")
	}
	return t.wrap, nil
}

func (t *throttle) wrap(next Handler) Handler {
	return func(ctx context.Context, r *Request) (Response, error) {
		if r.svc == nil { // a preview, without a server to share with
			return next(ctx, r)
		}
		var host string
		r.Before(func(ctx context.Context) error {
			host = weburl.Host(r.URL)
			start := time.Now()
			err := t.wait(ctx, r, host)
			r.svc.waited.WithLabelValues().Observe(time.Since(start).Seconds())
			return err
		})
		res, err := next(ctx, r)
		if err != nil || res.Cached || host == "" {
			return res, err
		}
		p, err := t.change(ctx, r.svc.Bus, host, func(p *pace) bool {
			was := *p
			p.Delay = t.adjust(p.Delay, res, r.crawlDelay)
			if res.Status == http.StatusTooManyRequests || res.Status == http.StatusServiceUnavailable {
				if until := time.Now().Add(max(res.RetryAfter, p.Delay)); until.After(p.Until) {
					p.Until = until
				}
			}
			// Small changes are not worth a write.
			return p.Until != was.Until || (p.Delay-was.Delay).Abs() > was.Delay/20
		})
		if err != nil {
			r.svc.Log.Warn("adjust the pace of a host", "host", host, "error", err)
			return res, nil
		}
		res.pace = p.Delay
		return res, nil
	}
}

// adjust works out the delay that suits a host which answered as res says.
func (t *throttle) adjust(old time.Duration, res Response, crawlDelay time.Duration) time.Duration {
	target := time.Duration(float64(res.Took) / t.concurrency)
	d := max(target, (old+target)/2)
	switch {
	case res.Status == http.StatusTooManyRequests || res.Status == http.StatusServiceUnavailable:
		d = max(d, 2*old)
	case res.Status != http.StatusOK && d < old:
		d = old // errors and redirects are quick, and say nothing of the load
	}
	return t.clamp(d, crawlDelay)
}

func (t *throttle) clamp(d, crawlDelay time.Duration) time.Duration {
	return max(min(max(d, t.least), t.most), crawlDelay)
}

// gap is the time to the next request: the delay, or from half to one and a
// half times that. robots.txt sets the least.
func (t *throttle) gap(d, crawlDelay time.Duration) time.Duration {
	if t.randomize && d > 0 {
		d = d/2 + rand.N(d)
	}
	return max(d, crawlDelay)
}

// wait returns when the host may be asked. Each caller takes a turn of its own.
func (t *throttle) wait(ctx context.Context, r *Request, host string) error {
	limit := longestWait
	if r.fetch.Job == "" || r.fetch.Redrive != 0 {
		limit = patience
	}
	for {
		var turn time.Time
		var late time.Duration
		now := time.Now()
		p, err := t.change(ctx, r.svc.Bus, host, func(p *pace) bool {
			p.Delay = t.clamp(p.Delay, r.crawlDelay)
			turn, late = now, 0
			for _, at := range []time.Time{p.Next, p.Until} {
				if at.After(turn) {
					turn = at
				}
			}
			if late = turn.Sub(now); late > limit {
				return false
			}
			p.Next = turn.Add(t.gap(p.Delay, r.crawlDelay))
			return true
		})
		if err != nil {
			return ownError{err}
		}
		if late > limit {
			return later{wait: late, pace: p.Delay}
		}
		if late == 0 {
			return nil
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(late):
		}
		// The host may have asked for a break in the meantime.
		if ok, err := r.svc.Bus.GetJSON(ctx, bus.PaceBucket, weburl.Fingerprint(host), &p); err != nil {
			return ownError{err}
		} else if !ok || !p.Until.After(time.Now()) {
			return nil
		}
	}
}

// change applies fn to a host's pace, again when another downloader was
// first. Nothing is stored when fn returns false.
func (t *throttle) change(ctx context.Context, b *bus.Bus, host string, fn func(*pace) bool) (pace, error) {
	key := weburl.Fingerprint(host)
	// The workers here queue up, so only other processes get in the way.
	l := &t.locks[maphash.String(t.seed, host)%uint64(len(t.locks))]
	l.Lock()
	defer l.Unlock()
	kv := b.KV(bus.PaceBucket)
	for {
		p, rev := pace{Delay: t.start}, uint64(0)
		e, err := kv.Get(ctx, key)
		switch {
		case err == nil:
			rev = e.Revision()
			if err := json.Unmarshal(e.Value(), &p); err != nil {
				return p, err
			}
		case !bus.NotFound(err):
			return p, err
		}
		if !fn(&p) {
			return p, nil
		}
		data, err := json.Marshal(p)
		if err != nil {
			return p, err
		}
		if rev == 0 {
			_, err = kv.Create(ctx, key, data)
		} else {
			_, err = kv.Update(ctx, key, data, rev)
		}
		if !bus.Conflict(err) {
			return p, err
		}
		select {
		case <-ctx.Done():
			return p, ctx.Err()
		case <-time.After(rand.N(10 * time.Millisecond)):
		}
	}
}

// later puts a page off without counting it as a failed try.
type later struct{ wait, pace time.Duration }

func (l later) Error() string {
	return "the site has too many requests waiting; try again in " + l.wait.Round(time.Second).String()
}
