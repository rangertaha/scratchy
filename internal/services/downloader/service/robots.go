package service

import (
	"context"
	"errors"
	"fmt"
	"net/url"
	"strings"
	"sync"
	"time"

	"github.com/temoto/robotstxt"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const (
	robotsMax  = 512 << 10
	robotsKeep = 5 * time.Minute
	// A site that is too busy to say what its rules are is asked this often
	// before its pages fail, after a wait that doubles from the first to the last.
	busyTries = 6
	busyFirst = 30 * time.Second
	busyLast  = 15 * time.Minute
)

// busy is the answer of a site that has too many requests for now.
type busy struct {
	status int
	after  time.Duration
}

func (b busy) Error() string { return fmt.Sprintf("http %d", b.status) }

type robotsFile struct {
	Status int    `json:"status"`
	Body   []byte `json:"body"`
}

type robotsEntry struct {
	mu    sync.Mutex
	group *robotstxt.Group
	until time.Time
	// busy counts the times in a row that the site was too busy to answer, and
	// back is when to ask again.
	busy int
	back time.Time
}

// robots answers whether a page may be fetched. The files are cached in a
// NATS bucket, so a site is asked once an hour however many downloaders
// there are.
type robots struct {
	b     *bus.Bus
	d     Downloader
	agent string

	mu    sync.Mutex
	hosts map[string]*robotsEntry
}

func newRobots(b *bus.Bus, d Downloader, userAgent string) *robots {
	agent, _, _ := strings.Cut(userAgent, "/")
	return &robots{b: b, d: d, agent: agent, hosts: map[string]*robotsEntry{}}
}

// allowed waits for turn, if there is one, before it asks the site.
func (r *robots) allowed(ctx context.Context, raw string, turn func(context.Context) error) (bool, time.Duration, error) {
	u, err := url.Parse(raw)
	if err != nil {
		return false, 0, permanent{err}
	}
	site := u.Scheme + "://" + u.Host
	r.mu.Lock()
	e := r.hosts[site]
	if e == nil {
		if len(r.hosts) >= 50000 {
			clear(r.hosts)
		}
		e = &robotsEntry{}
		r.hosts[site] = e
	}
	r.mu.Unlock()

	e.mu.Lock()
	defer e.mu.Unlock()
	if time.Now().After(e.until) {
		if wait := time.Until(e.back); wait > 0 {
			return false, 0, later{wait: wait}
		}
		f, err := r.load(ctx, site, turn)
		if b := (busy{}); errors.As(err, &b) && e.busy < busyTries {
			wait := min(max(b.after, busyFirst<<e.busy), busyLast)
			e.busy++
			e.back = time.Now().Add(wait)
			return false, 0, later{wait: wait, busy: true}
		}
		if err != nil {
			return false, 0, fmt.Errorf("robots.txt: %w", err)
		}
		data, err := robotstxt.FromStatusAndBytes(f.Status, f.Body)
		if err != nil { // unreadable rules forbid nothing
			data, _ = robotstxt.FromStatusAndBytes(404, nil)
		}
		e.busy = 0
		e.group, e.until = data.FindGroup(r.agent), time.Now().Add(robotsKeep)
	}
	return e.group.Test(u.RequestURI()), min(e.group.CrawlDelay, time.Minute), nil
}

func (r *robots) load(ctx context.Context, site string, turn func(context.Context) error) (robotsFile, error) {
	key := weburl.Fingerprint(site)
	var f robotsFile
	if ok, err := r.b.GetJSON(ctx, bus.RobotsBucket, key, &f); err == nil && ok {
		return f, nil
	}
	if turn != nil {
		if err := turn(ctx); err != nil {
			return f, err
		}
	}
	target := site + "/robots.txt"
	for range 6 {
		res, err := r.d.Download(ctx, target, nil)
		if err != nil {
			return f, err
		}
		if res.Status/100 == 3 && res.Location != "" {
			base, err := url.Parse(target)
			if err != nil {
				return f, err
			}
			next, ok := weburl.Resolve(base, res.Location)
			if !ok {
				break
			}
			target = next
			continue
		}
		if res.Status == 429 || res.Status == 503 {
			return f, busy{res.Status, res.RetryAfter}
		}
		// Until a failing site says what its rules are, its pages wait.
		if res.Status >= 500 {
			return f, fmt.Errorf("http %d", res.Status)
		}
		f = robotsFile{Status: res.Status, Body: res.Body[:min(len(res.Body), robotsMax)]}
		_ = r.b.PutJSON(ctx, bus.RobotsBucket, key, f) // only a cache
		return f, nil
	}
	return robotsFile{Status: 404}, nil
}
