package service

import (
	"container/heap"
	"net/url"
	"time"

	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
)

var emptyBase = &url.URL{}

// States of a page.
const (
	queued  = "queued"
	done    = "done"
	failed  = "failed"
	skipped = "skipped"
)

// entry is one page of a job. Only what a new owner needs is stored.
type entry struct {
	URL     string `json:"url"`
	FP      string `json:"fp"`
	Depth   int    `json:"depth"`
	Hops    int    `json:"hops,omitempty"`
	Attempt int    `json:"attempt,omitempty"`
	// Priority puts the page before others of its host.
	Priority int    `json:"priority,omitempty"`
	State    string `json:"state"`

	host string
	seq  int
	// notBefore holds a retry back.
	notBefore time.Time
	// sent is when the page was handed out; zero while it waits.
	sent time.Time
}

// pageQueue orders pages by when they may go, then priority, depth and
// age.
type pageQueue []*entry

func (q pageQueue) Len() int { return len(q) }
func (q pageQueue) Less(i, j int) bool {
	a, b := q[i], q[j]
	if !a.notBefore.Equal(b.notBefore) {
		return a.notBefore.Before(b.notBefore)
	}
	if a.Priority != b.Priority {
		return a.Priority > b.Priority
	}
	if a.Depth != b.Depth {
		return a.Depth < b.Depth
	}
	return a.seq < b.seq
}
func (q pageQueue) Swap(i, j int) { q[i], q[j] = q[j], q[i] }
func (q *pageQueue) Push(x any)   { *q = append(*q, x.(*entry)) }
func (q *pageQueue) Pop() any {
	old := *q
	e := old[len(old)-1]
	old[len(old)-1] = nil
	*q = old[:len(old)-1]
	return e
}

type host struct {
	queue    pageQueue
	inFlight int
	delay    time.Duration
	nextAt   time.Time
}

// frontier is every page of one job. It is not safe for concurrent use.
type frontier struct {
	job     model.Job
	domains weburl.Domains
	seen    map[string]*entry
	hosts   map[string]*host
	away    map[string]*entry
	// pages counts what page_limit limits: a page and those it redirects to
	// are one.
	pages    int
	waiting  int
	finished model.Counts
	seq      int
}

func newFrontier(j model.Job) *frontier {
	return &frontier{job: j, domains: weburl.NewDomains(j.Spec.Domains), seen: map[string]*entry{}, hosts: map[string]*host{}, away: map[string]*entry{}}
}

// admit makes an entry for a page the job has not seen and may crawl.
func (f *frontier) admit(link string, depth, hops int) *entry {
	s := f.job.Spec.Settings
	fp := weburl.Fingerprint(link)
	if f.seen[fp] != nil || hops > maxHops ||
		(*s.DepthLimit > 0 && depth > *s.DepthLimit) ||
		(*s.PageLimit > 0 && hops == 0 && f.pages >= *s.PageLimit) ||
		!f.domains.HasURL(link) {
		return nil
	}
	e := &entry{URL: link, FP: fp, Depth: depth, Hops: hops, State: queued, host: weburl.Host(link)}
	f.see(e)
	return e
}

func (f *frontier) see(e *entry) {
	f.seen[e.FP] = e
	if e.Hops == 0 {
		f.pages++
	}
}

// forget undoes admit.
func (f *frontier) forget(e *entry) {
	delete(f.seen, e.FP)
	if e.Hops == 0 {
		f.pages--
	}
}

// restore adds an entry an earlier owner stored.
func (f *frontier) restore(e *entry) {
	e.host = weburl.Host(e.URL)
	f.see(e)
	if e.State == queued {
		f.push(e)
		return
	}
	f.count(e.State)
}

func (f *frontier) count(state string) {
	switch state {
	case done:
		f.finished.Done++
	case failed:
		f.finished.Failed++
	case skipped:
		f.finished.Skipped++
	}
}

func (f *frontier) hostOf(name string) *host {
	h := f.hosts[name]
	if h == nil {
		h = &host{delay: f.job.Spec.Settings.DelayTime()}
		f.hosts[name] = h
	}
	return h
}

func (f *frontier) push(e *entry) {
	f.seq++
	e.seq = f.seq
	heap.Push(&f.hostOf(e.host).queue, e)
	f.waiting++
}

// slow applies a site's own crawl delay when it is longer than the job's.
func (f *frontier) slow(name string, d time.Duration) {
	h := f.hostOf(name)
	h.delay = max(h.delay, d)
}

// next takes a page that may be fetched now, or nil.
func (f *frontier) next(now time.Time) *entry {
	s := f.job.Spec.Settings
	if f.waiting == 0 || len(f.away) >= s.Concurrency {
		return nil
	}
	for _, h := range f.hosts { // in random order, so no host starves another
		if len(h.queue) == 0 || h.inFlight >= s.PerHost || now.Before(h.nextAt) || now.Before(h.queue[0].notBefore) {
			continue
		}
		e := heap.Pop(&h.queue).(*entry)
		f.waiting--
		h.inFlight++
		h.nextAt = now.Add(h.delay)
		e.sent = now
		f.away[e.FP] = e
		return e
	}
	return nil
}

// settle replaces e with what became of it.
func (f *frontier) settle(e *entry, next entry, notBefore time.Time) {
	h := f.hostOf(e.host)
	if f.away[e.FP] != nil {
		delete(f.away, e.FP)
		h.inFlight--
	} else {
		// Reported by a downloader that had it from an earlier owner, while
		// it waits here to go out again.
		for i, q := range h.queue {
			if q == e {
				heap.Remove(&h.queue, i)
				f.waiting--
				break
			}
		}
	}
	*e = next
	e.sent = time.Time{}
	if e.State == queued {
		e.notBefore = notBefore
		f.push(e)
		return
	}
	f.count(e.State)
}

// lost lists pages handed out so long ago that they will not come back.
func (f *frontier) lost(now time.Time) (out []*entry) {
	for _, e := range f.away {
		if now.Sub(e.sent) > lostAfter {
			out = append(out, e)
		}
	}
	return out
}

func (f *frontier) stats() model.Stats {
	return model.Stats{Job: f.job.ID, Counts: f.finished, Queued: f.waiting, InFlight: len(f.away)}
}
