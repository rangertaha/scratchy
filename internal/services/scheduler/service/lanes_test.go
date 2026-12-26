package service

import (
	"fmt"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

// TestLanes has a start page link to more articles than page_limit has room for, and only
// the articles to their authors.
func TestLanes(t *testing.T) {
	run := func(limit int, authors func(article int) []string, rules ...model.Rule) (pages map[string]int) {
		t.Helper()
		spec := model.Spec{Name: "t", Domains: []string{"a.example"}, StartURLs: []string{"http://a.example/"}, Rules: rules,
			Settings:   &model.Settings{PageLimit: new(limit), DepthLimit: new(3)},
			Extractors: []model.Extractor{{Name: "article", Props: []model.Prop{{Name: "t", Selectors: []model.Step{{Kind: "css", Value: "h1"}}}}}, {Name: "person", Props: []model.Prop{{Name: "t", Selectors: []model.Step{{Kind: "css", Value: "h1"}}}}}}}
		if err := spec.Normalize(); err != nil {
			t.Fatal(err)
		}
		f := newFrontier(model.Job{ID: "j", Spec: spec}, queues[ByPriority], true)
		pages = map[string]int{}
		f.push(f.admit("http://a.example/", 0, 0))
		now := time.Now()
		for e := f.next(now); e != nil; e = f.next(now) {
			var links []string
			var i int
			switch {
			case e.Depth == 0:
				for i := range 100 {
					links = append(links, fmt.Sprintf("http://a.example/2026/12/the-long-title-of-story-%d", i))
				}
			case e.lane < 0:
			default:
				if _, err := fmt.Sscanf(e.URL, "http://a.example/2026/12/the-long-title-of-story-%d", &i); err == nil {
					links = authors(i)
				}
			}
			var fresh []*entry
			for _, l := range f.order(links) {
				if x := f.admit(l, e.Depth+1, 0); x != nil {
					fresh = append(fresh, x)
				}
			}
			for _, x := range fresh {
				f.push(x)
			}
			next := *e
			next.State = done
			f.settle(e, next)
			now = now.Add(time.Hour)
			kind := "none"
			if e.lane >= 0 {
				kind = f.job.Spec.Rules[e.lane].Takes()[0]
			}
			pages[kind]++
		}
		if f.pages > limit {
			t.Errorf("%d pages with a limit of %d", f.pages, limit)
		}
		return pages
	}
	articles := model.Rule{Extractor: "article", Deny: []string{"^/author/"}}
	profiles := model.Rule{Extractor: "person", Allow: []string{"^/author/"}}
	one := func(i int) []string { return []string{fmt.Sprintf("http://a.example/author/ann-%d", i)} }
	if got := run(40, one, articles, profiles); got["person"] != 10 || got["article"] != 30 {
		t.Errorf("with an author each: %v", got)
	}
	if got := run(40, func(int) []string { return nil }, articles, profiles); got["article"] != 40 {
		t.Errorf("without authors: %v", got)
	}
	// One staff page does not push the articles out.
	staff := func(int) (l []string) {
		for i := range 200 {
			l = append(l, fmt.Sprintf("http://a.example/author/bo-%d", i))
		}
		return l
	}
	if got := run(40, staff, articles, profiles); got["person"] != 10 || got["article"] != 30 {
		t.Errorf("with many authors: %v", got)
	}
	if got := run(40, one, model.Rule{Extractor: "article"}, profiles); got["person"] != 10 {
		t.Errorf("with rules that overlap: %v", got)
	}
}

// A page that made room for another and is found again keeps its key.
func TestBack(t *testing.T) {
	spec := model.Spec{Name: "t", Domains: []string{"a.example"}, StartURLs: []string{"http://a.example/"},
		Settings: &model.Settings{PageLimit: new(2)}}
	if err := spec.Normalize(); err != nil {
		t.Fatal(err)
	}
	f := newFrontier(model.Job{ID: "j", Spec: spec}, queues[ByPriority], true)
	f.push(f.admit("http://a.example/", 0, 0))
	weak := f.admit("http://a.example/about", 1, 0)
	f.push(weak)
	if f.push(f.admit("http://a.example/2026/12/a-long-title-of-a-story", 1, 0)); len(f.gone) != 1 {
		t.Fatalf("gone: %v", f.gone)
	}
	*f.job.Spec.Settings.PageLimit = 3
	if f.admit(weak.URL, 1, 0) == nil || len(f.gone) != 0 {
		t.Errorf("still gone: %v", f.gone)
	}
}
