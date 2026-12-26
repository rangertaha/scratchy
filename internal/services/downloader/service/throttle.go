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
	// least is the shortest delay between the hosts of a platform.
	least = 50 * time.Millisecond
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

// heed keeps to what sites ask for when there is no throttle in the settings: it
// spaces out the requests to a site only after it had too many.
func heed(next Handler) Handler {
	t := &throttle{most: time.Minute, start: time.Second, randomize: true, seed: maphash.MakeSeed()}
	return func(ctx context.Context, r *Request) (Response, error) {
		name := weburl.Platform(weburl.Host(r.URL))
		r.turn = func(ctx context.Context) error { return t.wait(ctx, r, name, true) }
		r.Before(r.turn)
		res, err := next(ctx, r)
		seen := res
		if l := new(later); errors.As(err, l) && l.busy {
			seen = Response{Status: http.StatusTooManyRequests, RetryAfter: l.wait}
		} else if err != nil || res.Cached {
			return res, err
		}
		if err := t.share(ctx, r.svc.Bus, name, seen); err != nil {
			r.svc.Log.Warn("adjust the pace of a site", "site", name, "error", err)
		}
		return res, err
	}
}

func (t *throttle) wrap(next Handler) Handler {
	return func(ctx context.Context, r *Request) (Response, error) {
		if r.svc == nil { // a preview, without a server to share with
			return next(ctx, r)
		}
		var host string
		platform := weburl.Platform(weburl.Host(r.URL))
		alone := platform == weburl.Host(r.URL)
		r.turn = func(ctx context.Context) error {
			if alone {
				return nil
			}
			return t.wait(ctx, r, platform, true)
		}
		r.Before(func(ctx context.Context) error {
			host = weburl.Host(r.URL)
			start := time.Now()
			err := r.turn(ctx)
			if err == nil {
				err = t.wait(ctx, r, host, false)
			}
			r.svc.waited.WithLabelValues().Observe(time.Since(start).Seconds())
			return err
		})
		res, err := next(ctx, r)
		if l := new(later); errors.As(err, l) && l.busy && !alone {
			if err := t.share(ctx, r.svc.Bus, platform, Response{Status: http.StatusTooManyRequests, RetryAfter: l.wait}); err != nil {
				r.svc.Log.Warn("adjust the pace of a platform", "platform", platform, "error", err)
			}
		}
		if err != nil || res.Cached || host == "" {
			return res, err
		}
		if !alone {
			if err := t.share(ctx, r.svc.Bus, platform, res); err != nil {
				r.svc.Log.Warn("adjust the pace of a platform", "platform", platform, "error", err)
			}
		}
		p, err := t.change(ctx, r.svc.Bus, host, false, func(p *pace) bool {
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

// share slows all hosts of a platform down once one of them had too many
// requests, as each job sees only its own. It wears off with every answer.
func (t *throttle) share(ctx context.Context, b *bus.Bus, name string, res Response) error {
	_, err := t.change(ctx, b, name, true, func(p *pace) bool {
		if res.Status != http.StatusTooManyRequests {
			if p.Delay == 0 {
				return false
			}
			if p.Delay = p.Delay * 9 / 10; p.Delay < least {
				p.Delay = 0
			}
			return true
		}
		// Requests that were under way together count as one.
		if time.Now().After(p.Until) {
			p.Delay = min(max(2*p.Delay, t.start, least), t.most)
		}
		until := time.Now().Add(max(res.RetryAfter, p.Delay))
		if !until.After(p.Until) {
			return false
		}
		p.Until = until
		return true
	})
	return err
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
// A platform makes callers wait only after it had too many requests.
func (t *throttle) wait(ctx context.Context, r *Request, host string, platform bool) error {
	limit := longestWait
	if r.fetch.Job == "" || r.fetch.Redrive != 0 {
		limit = patience
	}
	for {
		var turn time.Time
		var late time.Duration
		now := time.Now()
		p, err := t.change(ctx, r.svc.Bus, host, platform, func(p *pace) bool {
			turn, late = now, 0
			crawlDelay := r.crawlDelay
			if platform {
				if p.Delay == 0 {
					return false
				}
				crawlDelay = 0
			} else {
				p.Delay = t.clamp(p.Delay, crawlDelay)
			}
			for _, at := range []time.Time{p.Next, p.Until} {
				if at.After(turn) {
					turn = at
				}
			}
			if late = turn.Sub(now); late > limit {
				return false
			}
			p.Next = turn.Add(t.gap(p.Delay, crawlDelay))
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
		if ok, err := r.svc.Bus.GetJSON(ctx, bus.PaceBucket, paceKey(host, platform), &p); err != nil {
			return ownError{err}
		} else if !ok || !p.Until.After(time.Now()) {
			return nil
		}
	}
}

// paceKey tells a platform from the host of the same name.
func paceKey(host string, platform bool) string {
	if platform {
		host = "*." + host
	}
	return weburl.Fingerprint(host)
}

// change applies fn to a host's pace, again when another downloader was
// first. Nothing is stored when fn returns false.
func (t *throttle) change(ctx context.Context, b *bus.Bus, host string, platform bool, fn func(*pace) bool) (pace, error) {
	key := paceKey(host, platform)
	// The workers here queue up, so only other processes get in the way.
	l := &t.locks[maphash.String(t.seed, host)%uint64(len(t.locks))]
	l.Lock()
	defer l.Unlock()
	kv := b.KV(bus.PaceBucket)
	for {
		p, rev := pace{}, uint64(0)
		if !platform {
			p.Delay = t.start
		}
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
type later struct {
	wait, pace time.Duration
	// busy is set when it was the site that asked for a break.
	busy bool
}

func (l later) Error() string {
	return "the site has too many requests waiting; try again in " + l.wait.Round(time.Second).String()
}
