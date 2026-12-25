package service

import (
	"testing"
	"time"
)

func TestPromise(t *testing.T) {
	for link, want := range map[string]int{
		"https://x.org/": 1, "https://x.org/?tag=a": 0, "https://x.org/?p=81234": 2,
		"https://x.org/news": 1, "https://x.org/news/local/": 1,
		"https://x.org/news/29582,new-ways-to-treat.html": 2, "https://x.org/story/mayor-opens-new-bridge": 2,
		"https://x.org/2026/12/bridge": 2, "https://x.org/2026/bridge": 1, "https://x.org/a/1234567": 2, "https://x.org/a/123": 1,
		"https://x.org/tag/bridge": 0, "https://x.org/category/news/page/2": 0, "https://x.org/contact.html": 0,
		"https://x.org/video/mayor-opens-new-bridge/": 2, "https://x.org/mayor-opens-new-bridge/index.html": 2,
		"https://x.org/currencies/bitcoin/": 1, "https://x.org/%zz": 1,
	} {
		if got := promise(link); got != want {
			t.Errorf("%s: %d, want %d", link, got, want)
		}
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
