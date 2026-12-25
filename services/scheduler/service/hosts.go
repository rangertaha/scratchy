package service

import (
	"container/heap"
	"time"
)

// A job may have tens of thousands of hosts, so the next page is never looked
// for host by host. A host with waiting pages is in one of three places:
//
//   - ready, when it may be asked now;
//   - asleep, until its delay has passed;
//   - parked with its domain, while concurrent_domains others are under way.
//
// One that has as many pages in progress as it may is in none.
type host struct {
	domain   *domain
	queue    pageQueue
	inFlight int
	// delay is the job's, and crawlDelay the least that the site asks for.
	delay, crawlDelay time.Duration
	// pace is what the throttle last said; unlike crawlDelay it may go down.
	pace   time.Duration
	nextAt time.Time

	in    *hostHeap
	index int
	turn  int
	wake  time.Time
}

func (h *host) priority() int { return h.queue.pages[0].Priority }

// domain is what concurrent_domains counts: a site with all its hosts.
type domain struct {
	hosts []*host
	// pages are those waiting and in progress. A domain is under way from its
	// first until it has none left.
	pages    int
	active   bool
	parked   bool
	index    int
	priority int
	turn     int
}

type hostHeap struct {
	hosts []*host
	less  func(a, b *host) bool
}

func (q *hostHeap) Len() int           { return len(q.hosts) }
func (q *hostHeap) Less(i, j int) bool { return q.less(q.hosts[i], q.hosts[j]) }
func (q *hostHeap) Swap(i, j int) {
	q.hosts[i], q.hosts[j] = q.hosts[j], q.hosts[i]
	q.hosts[i].index, q.hosts[j].index = i, j
}

func (q *hostHeap) Push(x any) {
	h := x.(*host)
	h.in, h.index = q, len(q.hosts)
	q.hosts = append(q.hosts, h)
}

func (q *hostHeap) Pop() any {
	n := len(q.hosts) - 1
	h := q.hosts[n]
	q.hosts[n] = nil
	q.hosts = q.hosts[:n]
	h.in = nil
	return h
}

type domainHeap struct {
	domains []*domain
	less    func(a, b *domain) bool
}

func (q *domainHeap) Len() int           { return len(q.domains) }
func (q *domainHeap) Less(i, j int) bool { return q.less(q.domains[i], q.domains[j]) }
func (q *domainHeap) Swap(i, j int) {
	q.domains[i], q.domains[j] = q.domains[j], q.domains[i]
	q.domains[i].index, q.domains[j].index = i, j
}

func (q *domainHeap) Push(x any) {
	d := x.(*domain)
	d.parked, d.index = true, len(q.domains)
	q.domains = append(q.domains, d)
}

func (q *domainHeap) Pop() any {
	n := len(q.domains) - 1
	d := q.domains[n]
	q.domains[n] = nil
	q.domains = q.domains[:n]
	d.parked = false
	return d
}

// place puts a host where it belongs after anything about it changed.
func (f *frontier) place(h *host) {
	var to *hostHeap
	if h.queue.Len() > 0 && h.inFlight < f.job.Spec.Settings.PerHost && f.admitted(h) {
		to, h.wake = &f.ready, h.nextAt
		if t := h.queue.pages[0].NotBefore; t.After(h.wake) {
			h.wake = t
		}
		if h.wake.After(f.now) {
			to = &f.asleep
		}
	}
	if to != nil && h.in == to { // it keeps its turn
		heap.Fix(to, h.index)
		return
	}
	if h.in != nil {
		heap.Remove(h.in, h.index)
	}
	if to != nil {
		f.turns++
		h.turn = f.turns
		heap.Push(to, h)
	}
}

// admitted says whether a host's domain is under way, and starts it when there
// is room.
func (f *frontier) admitted(h *host) bool {
	d, most := h.domain, f.job.Spec.Settings.ConcurrentDomains
	if d.active || most == 0 {
		return true
	}
	if f.active < most {
		d.active = true
		f.active++
		return true
	}
	if !d.parked {
		f.turns++
		d.turn, d.priority = f.turns, h.priority()
		heap.Push(&f.parked, d)
	} else if p := h.priority(); p > d.priority {
		d.priority = p
		heap.Fix(&f.parked, d.index)
	}
	return false
}

// leave makes room for another domain once this one has no pages left.
func (f *frontier) leave(d *domain) {
	if d.pages > 0 || !d.active {
		return
	}
	d.active = false
	f.active--
	if f.parked.Len() == 0 {
		return
	}
	next := heap.Pop(&f.parked).(*domain)
	next.active = true
	f.active++
	for _, h := range next.hosts {
		f.place(h)
	}
}

// wakeUp moves the hosts whose delay has passed to the ready ones.
func (f *frontier) wakeUp(now time.Time) {
	for f.asleep.Len() > 0 && !f.asleep.hosts[0].wake.After(now) {
		h := heap.Pop(&f.asleep).(*host)
		f.turns++
		h.turn = f.turns
		heap.Push(&f.ready, h)
	}
}
