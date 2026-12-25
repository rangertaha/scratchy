package service

import (
	"container/heap"
	"math/rand/v2"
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
	Priority int `json:"priority,omitempty"`
	// Deferred is how many of the attempts were only put off.
	Deferred int    `json:"deferred,omitempty"`
	State    string `json:"state"`

	// Seq is the page's place in the order in which pages joined the queue.
	Seq int `json:"seq,omitempty"`
	// NotBefore holds a retry back.
	NotBefore time.Time `json:"not_before,omitzero"`

	host string
	// sent is when the page was handed out; zero while it waits.
	sent time.Time
}

func (e *entry) waiting() Waiting {
	return Waiting{URL: e.URL, Depth: e.Depth, Priority: e.Priority, Seq: e.Seq}
}

// frontier is every page of one job. It is not safe for concurrent use.
type frontier struct {
	job    model.Job
	before Before
	// across has the page with the highest priority go first whatever its
	// host.
	across  bool
	domains weburl.Domains
	seen    map[string]*entry
	hosts   map[string]*host
	sites   map[string]*domain
	away    map[string]*entry
	// pages counts what page_limit limits: a page and those it redirects to
	// are one.
	pages         int
	ready, asleep hostHeap
	// active is how many domains are under way, when that is limited.
	active   int
	parked   domainHeap
	turns    int
	now      time.Time // when next was last asked
	waiting  int
	finished model.Counts
	seq      int
}

func newFrontier(j model.Job, before Before, across bool) *frontier {
	f := &frontier{
		job: j, before: before, across: across, domains: weburl.NewDomains(j.Spec.Domains),
		seen: map[string]*entry{}, hosts: map[string]*host{}, sites: map[string]*domain{}, away: map[string]*entry{},
	}
	f.asleep.less = func(a, b *host) bool { return a.wake.Before(b.wake) }
	f.ready.less = func(a, b *host) bool {
		if across && a.priority() != b.priority() {
			return a.priority() > b.priority()
		}
		return a.turn < b.turn // hosts take turns, so none starves another
	}
	f.parked.less = func(a, b *domain) bool {
		if across && a.priority != b.priority {
			return a.priority > b.priority
		}
		return a.turn < b.turn
	}
	return f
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
	e := &entry{URL: link, FP: fp, Depth: depth, Hops: hops, State: queued, Seq: f.turn(), host: weburl.Host(link)}
	f.see(e)
	return e
}

func (f *frontier) turn() int { f.seq++; return f.seq }

// again puts a page that was tried at the end of the line.
func (f *frontier) again(e entry) entry {
	e.State, e.Seq = queued, f.turn()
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
	f.seq = max(f.seq, e.Seq)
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
		site := weburl.Site(name)
		d := f.sites[site]
		if d == nil {
			d = &domain{}
			f.sites[site] = d
		}
		h = &host{domain: d, queue: pageQueue{before: f.before}, delay: f.job.Spec.Settings.DelayTime()}
		d.hosts = append(d.hosts, h)
		f.hosts[name] = h
	}
	return h
}

func (f *frontier) push(e *entry) {
	h := f.hostOf(e.host)
	heap.Push(&h.queue, e)
	h.domain.pages++
	f.waiting++
	f.place(h)
}

// slow notes the delay a site asks for, and says whether that is news.
func (f *frontier) slow(name string, d time.Duration) bool {
	h := f.hostOf(name)
	if d <= h.crawlDelay {
		return false
	}
	h.crawlDelay = d
	return true
}

// next takes a page that may be fetched now, or nil.
func (f *frontier) next(now time.Time) *entry {
	s := f.job.Spec.Settings
	if f.waiting == 0 || len(f.away) >= s.Concurrency {
		return nil
	}
	f.now = now
	f.wakeUp(now)
	if f.ready.Len() == 0 {
		return nil
	}
	h := f.ready.hosts[0]
	e := heap.Pop(&h.queue).(*entry)
	f.waiting--
	h.inFlight++
	h.nextAt = now.Add(h.pause())
	heap.Remove(&f.ready, 0) // to the end of the line
	f.place(h)
	e.sent = now
	f.away[e.FP] = e
	return e
}

// settle replaces e with what became of it.
func (f *frontier) settle(e *entry, next entry) {
	h := f.hostOf(e.host)
	if f.away[e.FP] != nil {
		delete(f.away, e.FP)
		h.inFlight--
	} else {
		// Reported by a downloader that had it from an earlier owner, while
		// it waits here to go out again.
		if h.queue.remove(e) {
			f.waiting--
		}
	}
	h.domain.pages--
	*e = next
	e.sent = time.Time{}
	if e.State == queued {
		f.push(e)
		return
	}
	f.count(e.State)
	f.place(h)
	f.leave(h.domain)
}

// soon lets a host be asked again at once.
func (f *frontier) soon(name string) {
	h := f.hostOf(name)
	h.nextAt = time.Time{}
	f.place(h)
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

// pause is how long to leave the host alone after a request. It varies, as
// Scrapy's does, from half the delay to one and a half; a site that asks for a
// delay gets at least that.
func (h *host) pause() time.Duration {
	d := max(h.delay, h.pace)
	if d > 0 {
		d = d/2 + rand.N(d)
	}
	return max(d, h.crawlDelay)
}
