package service

import (
	"cmp"
	"container/heap"
	"math/rand/v2"
	"net/url"
	"slices"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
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
	// Moved is set when all that the page gave was the address of another.
	Moved bool `json:"moved,omitempty"`
	// Gave is set when the page was read and gave an item.
	Gave bool `json:"gave,omitempty"`

	// Seq is the page's place in the order in which pages joined the queue.
	Seq int `json:"seq,omitempty"`
	// NotBefore holds a retry back.
	NotBefore time.Time `json:"not_before,omitzero"`

	host   string
	chance float64
	// odds is where the chance is from, or -1.
	odds int
	// lane is the rule that takes items from the page, or -1.
	lane int
	// sent is when the page was handed out; zero while it waits.
	sent time.Time
}

func (e *entry) waiting() Waiting {
	return Waiting{URL: e.URL, Depth: e.Depth, Priority: e.Priority, Chance: e.chance, Seq: e.Seq}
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
	pages int
	// weak are waiting pages that a better one may take the place of once page_limit is
	// reached, by their chance in tenths. Some have been crawled since.
	weak    [tenths][]*entry
	chances *chances
	// lanes share page_limit out between the rules that take items.
	lanes *lanes
	// gone are the keys of those that lost their place, until they are deleted.
	gone          []string
	ready, asleep hostHeap
	// active is how many domains are under way, when that is limited.
	active   int
	parked   domainHeap
	turns    int
	now      time.Time // when next was last asked
	waiting  int
	finished model.Counts
	moved    int
	seq      int
}

// tenths are from 0 to 10.
const tenths = 11

func newFrontier(j model.Job, before Before, across bool) *frontier {
	f := &frontier{
		job: j, before: before, across: across, domains: weburl.NewDomains(j.Spec.Domains),
		chances: newChances(&j.Spec),
		seen:    map[string]*entry{}, hosts: map[string]*host{}, sites: map[string]*domain{}, away: map[string]*entry{},
	}
	if across && *j.Spec.Settings.PageLimit > 0 {
		f.lanes = newLanes(&j.Spec)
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
		!f.domains.HasURL(link) {
		return nil
	}
	e := &entry{URL: link, FP: fp, Depth: depth, Hops: hops, State: queued}
	f.look(e)
	if *s.PageLimit > 0 && hops == 0 && f.pages >= *s.PageLimit && !f.makeRoom(e) {
		return nil
	}
	f.gone = slices.DeleteFunc(f.gone, func(fp string) bool { return fp == e.FP }) // it is back
	e.Seq = f.turn()
	f.see(e)
	return e
}

// look sets what follows from the address.
func (f *frontier) look(e *entry) {
	e.host = weburl.Host(e.URL)
	e.chance, e.odds = certain, -1
	if e.Depth > 0 && e.Hops == 0 {
		e.odds = f.chances.of(e.URL)
		e.chance = f.chances.odds[e.odds].chance()
	}
	e.lane = f.lanes.of(e.URL)
}

// makeRoom drops a waiting page for a new one: one of the rule with the most pages, if
// the new one's rule has less than it is owed, or else one with a lower chance. The last
// that was found goes first.
func (f *frontier) makeRoom(e *entry) bool {
	if !f.across {
		return false // the queue is to keep the order in which pages were found
	}
	if from := f.lanes.owing(e.lane); from >= 0 && f.drop(&f.lanes.waiting[from], nil) {
		return true
	}
	for p := range tenth(e.chance) {
		if f.drop(&f.weak[p], func(old *entry) bool { return f.lanes.spare(old.lane) || old.lane == e.lane }) {
			return true
		}
	}
	return false
}

// drop takes the last page that may go off a list, and out of the queue.
func (f *frontier) drop(list *[]*entry, may func(*entry) bool) bool {
	for n := len(*list) - 1; n >= 0; n-- {
		e := (*list)[n]
		if f.seen[e.FP] != e || e.State != queued || e.Attempt > 0 || f.away[e.FP] != nil {
			*list = slices.Delete(*list, n, n+1) // it was crawled, or dropped before
			continue
		}
		if may != nil && !may(e) {
			continue
		}
		*list = slices.Delete(*list, n, n+1)
		h := f.hostOf(e.host)
		if !h.queue.remove(e) {
			continue
		}
		f.waiting--
		h.domain.pages--
		f.forget(e)
		f.place(h)
		f.leave(h.domain)
		f.gone = append(f.gone, e.FP)
		return true
	}
	return false
}

// order puts the links of a page with the best chance first, as page_limit may leave the
// others out.
func (f *frontier) order(links []string) []string {
	if !f.across || *f.job.Spec.Settings.PageLimit == 0 {
		return links
	}
	of := make(map[string]float64, len(links))
	for _, l := range links {
		of[l] = f.chances.odds[f.chances.of(l)].chance()
	}
	return slices.SortedStableFunc(slices.Values(links), func(a, b string) int { return cmp.Compare(of[b], of[a]) })
}

// learn notes what a page gave, and orders what waits again when that changes much.
func (f *frontier) learn(e *entry) {
	if e.odds < 0 || e.Moved || !f.chances.saw(e.odds, e.Gave) || !f.across {
		return
	}
	for i, l := range f.weak {
		clear(l)
		f.weak[i] = l[:0]
	}
	for _, h := range f.hosts {
		for _, e := range h.queue.pages {
			if e.odds >= 0 {
				e.chance = f.chances.odds[e.odds].chance()
			}
		}
		heap.Init(&h.queue)
	}
	if *f.job.Spec.Settings.PageLimit > 0 {
		var all []*entry
		for _, h := range f.hosts {
			all = append(all, h.queue.pages...)
		}
		slices.SortFunc(all, func(a, b *entry) int { return a.Seq - b.Seq })
		for _, e := range all {
			f.weaken(e)
		}
	}
}

// weaken lists a page as one that may lose its place.
func (f *frontier) weaken(e *entry) {
	if e.odds >= 0 && e.Priority <= 0 && e.Attempt == 0 {
		f.weak[tenth(e.chance)] = append(f.weak[tenth(e.chance)], e)
	}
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
		f.lanes.count(e.lane, 1)
	}
}

// forget undoes admit.
func (f *frontier) forget(e *entry) {
	delete(f.seen, e.FP)
	if e.Hops == 0 {
		f.pages--
		f.lanes.count(e.lane, -1)
	}
}

// restore adds an entry an earlier owner stored.
func (f *frontier) restore(e *entry) {
	f.look(e)
	f.seq = max(f.seq, e.Seq)
	f.see(e)
	if e.State == queued {
		f.push(e)
		return
	}
	f.count(e)
}

func (f *frontier) count(e *entry) {
	switch e.State {
	case done:
		if e.Moved {
			f.moved++
		}
		f.learn(e)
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
	if f.across && *f.job.Spec.Settings.PageLimit > 0 {
		f.weaken(e)
	}
	if e.Depth > 0 && e.Hops == 0 && e.Priority <= 0 && e.Attempt == 0 {
		f.lanes.push(e)
	}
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
	f.count(e)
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
	return model.Stats{Job: f.job.ID, Counts: f.finished, Moved: f.moved, Rules: f.chances.stats(), Queued: f.waiting, InFlight: len(f.away)}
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
