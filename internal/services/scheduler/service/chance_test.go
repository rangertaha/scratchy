package service

import (
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestChances(t *testing.T) {
	const low, high = 0.1, 0.9
	c := newChances(&model.Spec{})
	for link, want := range map[string]float64{
		"https://x.org/": even, "https://x.org/?tag=a": low, "https://x.org/?p=81234": high, "https://x.org/?p=7": high,
		"https://x.org/news": even, "https://x.org/news/local/": even, "https://x.org/news?page=2": even,
		"https://x.org/news/29582,new-ways-to-treat.html": high, "https://x.org/story/mayor-opens-new-bridge": high,
		"https://x.org/2026/12/bridge": high, "https://x.org/2026/bridge": even, "https://x.org/a/1234567": high, "https://x.org/a/123": even,
		"https://x.org/tag/bridge": low, "https://x.org/category/news/page/2": low, "https://x.org/contact.html": low, "https://x.org/tags": low,
		"https://x.org/video/mayor-opens-new-bridge/": high, "https://x.org/mayor-opens-new-bridge/index.html": high,
		"https://x.org/mayor-opens-a-bridge": even, "https://x.org/a-b-c-d-e": even, "https://x.org/one-two-three.html": even,
		"https://x.org/currencies/bitcoin/": even, "https://x.org/%zz": even, "https://x.org/tagged": even,
	} {
		if got := c.odds[c.of(link)].chance(); got != want {
			t.Errorf("%s: %v, want %v", link, got, want)
		}
	}
}

// TestRuleChance has the rules of a job say which pages go first, whatever the common ones
// hold of them, and those that name their pages before one for all.
func TestRuleChance(t *testing.T) {
	spec, err := model.ParseSpec("t", []byte(`job "people" {
  start_urls = ["http://a.example/"]
  rule {
    allow     = ["^/"]
    extractor = "article"
  }
  rule {
    chance = 0.4
  }
  rule {
    id        = "people"
    allow     = ["^/people/"]
    extractor = "person"
    chance    = 0.95
  }
  rule {
    allow  = ["^/old/"]
    chance = 0
  }
}`))
	if err != nil {
		t.Fatal(err)
	}
	before, _ := queueNamed(ByPriority)
	f := newFrontier(model.Job{ID: "j", Spec: spec}, before, true)
	for _, l := range []string{"old/one-two-three-four", "one-two-three-four", "people/ann", "tag"} {
		add(f, "http://a.example/"+l, 1, 0)
	}
	f.job.Spec.Settings.PerHost, f.job.Spec.Settings.Concurrency = 100, 100
	if got := order(f, time.Now()); got != "ann one-two-three-four tag one-two-three-four" {
		t.Errorf("order = %s", got)
	}
	bad := strings.Replace(`job "x" {
  start_urls = ["http://a.example/"]
  rule {
    chance = N
  }
}`, "N", "1.5", 1)
	if _, err := model.ParseSpec("t", []byte(bad)); err == nil || !strings.Contains(err.Error(), "from 0 to 1") {
		t.Errorf("a chance of 1.5: %v", err)
	}
}

// TestLearn has a rule that promises much and gives nothing fall behind.
func TestLearn(t *testing.T) {
	f := testFrontier(t, ByPriority, "a.example")
	f.job.Spec.Settings.PageLimit = new(40)
	f.job.Spec.Settings.PerHost = 1
	for i := range 20 {
		add(f, fmt.Sprintf("http://a.example/promo-of-the-week/%d", 10000+i), 1, 0)
		add(f, fmt.Sprintf("http://a.example/word%c", 'a'+i), 1, 0)
	}
	for i := range 10 {
		e := f.next(time.Now().Add(time.Duration(i) * time.Hour))
		if e == nil || !strings.Contains(e.URL, "promo") {
			t.Fatalf("page %d is %+v", i, e)
		}
		next := *e
		next.State = done
		f.settle(e, next)
	}
	e := f.next(time.Now().Add(20 * time.Hour))
	if e == nil || !strings.Contains(e.URL, "word") {
		t.Errorf("after ten without an item comes %+v", e)
	}
	// A new owner learns the same from what was stored.
	g := testFrontier(t, ByPriority, "a.example")
	g.job.Spec.Settings.PageLimit = new(40)
	for _, e := range f.seen {
		c := *e
		g.restore(&c)
	}
	if e := g.next(time.Now()); e == nil || !strings.Contains(e.URL, "word") {
		t.Errorf("for a new owner comes %+v", e)
	}
}

// TestMakeRoom has a run at its page_limit swap menus for stories, but never what
// has gone out already.
func TestMakeRoom(t *testing.T) {
	f := testFrontier(t, ByPriority, "a.example")
	f.job.Spec.Settings.PageLimit = new(4)
	add(f, "http://a.example/", 0, 0)
	for _, l := range f.order([]string{"http://a.example/tag/x", "http://a.example/news", "http://a.example/one-two-three-four"}) {
		add(f, l, 1, 0)
	}
	if e := f.next(time.Now()); e.Depth != 0 {
		t.Fatalf("%s went before the start URL", e.URL)
	}
	if e := f.admit("http://a.example/sport", 1, 0); e == nil { // for the tag
		t.Fatal("no room for a section")
	} else {
		f.push(e)
	}
	add(f, "http://a.example/five-six-seven-eight", 2, 0)
	add(f, "http://a.example/nine-ten-eleven-twelve", 2, 0)
	if f.admit("http://a.example/more-than-there-is-room", 2, 0) != nil || f.admit("http://a.example/tag/y", 1, 0) != nil {
		t.Error("the limit was passed")
	}
	if s := f.stats(); s.Queued != 3 || s.InFlight != 1 || f.pages != 4 || len(f.gone) != 3 {
		t.Errorf("%+v, %d pages, gone %v", s, f.pages, f.gone)
	}
	if got := order(f, time.Now()); got != "one-two-three-four five-six-seven-eight nine-ten-eleven-twelve" {
		t.Errorf("order = %s", got)
	}
}
