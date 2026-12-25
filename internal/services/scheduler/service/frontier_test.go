package service

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

func testFrontier(t *testing.T, queue string, hosts ...string) *frontier {
	t.Helper()
	spec := model.Spec{Name: "t", Domains: hosts, Settings: &model.Settings{Concurrency: 100, PerHost: 100}, StartURLs: []string{"http://" + hosts[0] + "/"}}
	if err := spec.Normalize(); err != nil {
		t.Fatal(err)
	}
	before, err := queueNamed(queue)
	if err != nil {
		t.Fatal(err)
	}
	return newFrontier(model.Job{ID: "j", Spec: spec}, before, queue == ByPriority)
}

func add(f *frontier, url string, depth, priority int) *entry {
	e := f.admit(url, depth, 0)
	e.Priority = priority
	f.push(e)
	return e
}

func order(f *frontier, now time.Time) string {
	var out []string
	for e := f.next(now); e != nil; e = f.next(now) {
		out = append(out, e.URL[strings.LastIndexByte(e.URL, '/')+1:])
	}
	return strings.Join(out, " ")
}

func TestQueueOrder(t *testing.T) {
	for queue, want := range map[string]string{ByPriority: "d b c a e", "fifo": "a b c d e", "lifo": "e d c b a"} {
		f := testFrontier(t, queue, "a.example")
		add(f, "http://a.example/a", 2, 0)
		add(f, "http://a.example/b", 1, 0)
		add(f, "http://a.example/c", 1, 0)
		add(f, "http://a.example/d", 3, 5)
		add(f, "http://a.example/e", 0, -1)
		if got := order(f, time.Now()); got != want {
			t.Errorf("%s: %s, want %s", queue, got, want)
		}
	}
	if _, err := queueNamed("x"); err == nil || !strings.Contains(err.Error(), "fifo, lifo, priority") {
		t.Errorf("an unknown queue: %v", err)
	}
}

// TestPriorityAcrossHosts has the pages that matter go first on any host.
func TestPriorityAcrossHosts(t *testing.T) {
	f := testFrontier(t, ByPriority, "a.example", "b.example", "c.example")
	for i := range 9 {
		add(f, fmt.Sprintf("http://%c.example/%d", 'a'+i%3, i), 0, i)
	}
	if got := order(f, time.Now()); got != "8 7 6 5 4 3 2 1 0" {
		t.Errorf("order = %s", got)
	}
}

// TestTakeover hands a frontier over the way another instance reads it.
func TestTakeover(t *testing.T) {
	now := time.Now()
	f := testFrontier(t, "fifo", "a.example")
	for _, p := range []string{"a", "b", "c", "d"} {
		add(f, "http://a.example/"+p, 0, 0)
	}
	first := f.next(now)
	retry := *first
	retry.Attempt++
	retry.NotBefore = now.Add(time.Hour)
	f.settle(first, f.again(retry))

	g := testFrontier(t, "fifo", "a.example")
	for _, e := range f.seen { // in no particular order
		data, err := json.Marshal(e)
		if err != nil {
			t.Fatal(err)
		}
		back := &entry{}
		if err := json.Unmarshal(data, back); err != nil {
			t.Fatal(err)
		}
		g.restore(back)
	}
	add(g, "http://a.example/new", 0, 0)
	if got := order(g, now); got != "b c d new" {
		t.Errorf("order = %s, want the old one, and nothing before its time", got)
	}
	if got := order(g, now.Add(2*time.Hour)); got != "a" {
		t.Errorf("later = %s, want the page that was held back", got)
	}
}

func TestPause(t *testing.T) {
	h := &host{delay: time.Second, crawlDelay: 900 * time.Millisecond}
	seen := map[time.Duration]bool{}
	for range 100 {
		d := h.pause()
		if d < h.crawlDelay || d >= 1500*time.Millisecond {
			t.Fatalf("pause = %s", d)
		}
		seen[d] = true
	}
	if len(seen) < 10 {
		t.Error("the pauses do not vary")
	}
}

func TestConcurrentDomains(t *testing.T) {
	f := testFrontier(t, ByPriority, "a.example", "b.example", "c.example", "d.example")
	f.job.Spec.Settings.ConcurrentDomains = 2
	now := time.Now()
	for _, u := range []string{"http://a.example/1", "http://www.a.example/2", "http://b.example/3", "http://c.example/4", "http://www.c.example/5"} {
		add(f, u, 0, 0)
	}
	add(f, "http://d.example/6", 0, 9)
	var away []*entry
	for e := f.next(now); e != nil; e = f.next(now) {
		away = append(away, e)
	}
	if len(away) != 3 {
		t.Fatalf("%d pages went out, want the 3 of two domains", len(away))
	}
	finish := func(e *entry) string {
		over := *e
		over.State = done
		f.settle(e, over)
		return order(f, now)
	}
	// a.example goes on until both its hosts are done; then the parked
	// domain with the highest priority starts.
	var got []string
	for _, e := range away {
		got = append(got, finish(e))
	}
	if g := strings.Join(got, "|"); g != "||6|4 5" && g != "|6||4 5" && g != "|6|4 5" {
		t.Errorf("started %q", g)
	}
	if st := f.stats(); st.Queued != 0 || f.active != 2 {
		t.Errorf("stats = %+v, %d active", st, f.active)
	}
}

// BenchmarkManyHosts crawls ten pages on each of 17000 domains.
func BenchmarkManyHosts(b *testing.B) {
	names := make([]string, 17000)
	for i := range names {
		names[i] = fmt.Sprintf("site%d.example", i)
	}
	spec := model.Spec{Name: "t", Domains: names, StartURLs: []string{"http://site0.example/"}, Settings: &model.Settings{Concurrency: 500, ConcurrentDomains: 1000, Delay: "1s"}}
	if err := spec.Normalize(); err != nil {
		b.Fatal(err)
	}
	for b.Loop() {
		f := newFrontier(model.Job{ID: "j", Spec: spec}, queues[ByPriority], true)
		for _, n := range names {
			for p := range 10 {
				add(f, fmt.Sprintf("http://%s/%d", n, p), 0, p%3)
			}
		}
		now, n := time.Now(), 0
		for n < 170000 {
			e := f.next(now)
			if e == nil {
				now = now.Add(20 * time.Millisecond)
				continue
			}
			n++
			over := *e
			over.State = done
			f.settle(e, over)
		}
	}
}
