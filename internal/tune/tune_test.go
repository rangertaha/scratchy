package tune

import (
	"fmt"
	"maps"
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const base = "https://news.example"

func none(*model.Spec) (model.Library, error) { return model.Library{}, nil }

func spec(t *testing.T, src string) model.Spec {
	t.Helper()
	s, err := model.DecodeSpec("t", []byte(src))
	if err != nil {
		t.Fatal(err)
	}
	return s
}

// crawl plays a finished run of a spec over a site: every page is read once.
func crawl(t *testing.T, s model.Spec, site map[string]string) (map[string]Page, []Sample) {
	t.Helper()
	l := &tuner{shared: none}
	_, rules, err := l.compile(s)
	if err != nil {
		t.Fatal(err)
	}
	pages := map[string]Page{}
	var samples []Sample
	for path, body := range site {
		u := base + path
		f, err := rules.HTML(u, "text/html", []byte(body))
		if err != nil {
			t.Fatal(err)
		}
		if !f.Matched {
			continue
		}
		p := Page{URL: u}
		for _, r := range f.Records {
			if r.Values["title"] != nil {
				p.Items++
			}
		}
		pages[Key(weburl.Fingerprint(u))] = p
		samples = append(samples, Sample{URL: u, ContentType: "text/html", Body: []byte(body)})
	}
	return pages, samples
}

// site has a home page that links to all articles, tags that link to a few of
// them, and articles of which every other one gives its author another way.
func site() map[string]string {
	out := map[string]string{}
	var home strings.Builder
	for i := range 12 {
		fmt.Fprintf(&home, `<a href="/2026/story-number-%d-here">x</a><a href="/tag/word%c">t</a>`, i, 'a'+i)
		author := fmt.Sprintf(`<span class="by">Writer %c</span>`, 'A'+i)
		if i%2 == 1 {
			author = fmt.Sprintf(`<div class="credit"><b>Writer %c</b></div>`, 'A'+i)
		} else {
			author += fmt.Sprintf(`<div class="credit"><b>Writer %c</b></div>`, 'A'+i)
		}
		out[fmt.Sprintf("/2026/story-number-%d-here", i)] = fmt.Sprintf(`<h1 class="head">Story %d</h1>%s<p class="same">Our paper</p>`, i, author)
		out[fmt.Sprintf("/tag/word%c", 'a'+i)] = fmt.Sprintf(`<h2>Tag</h2><a href="/2026/story-number-%d-here">x</a>`, i)
	}
	out["/"] = home.String()
	return out
}

const plain = `job "news" {
  start_urls = ["https://news.example/"]
  rule {
    id        = "stories"
    extractor = "story"
  }
  extractor "story" {
    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1"
      }
    }
    prop "author" {
      selector {
        kind  = "css"
        value = "span.by"
      }
    }
  }
}`

func TestPattern(t *testing.T) {
	for want, urls := range map[string][]string{
		`^/tag/[^/?]+$`:           {"/tag/a", "/tag/b"},
		`^/tag/[^/?]+/?$`:         {"/tag/a/", "/tag/b"},
		`^/news/\d+/print$`:       {"/news/12/print", "/news/7/print"},
		`^/list\?page=[^&]*$`:     {"/list?page=1", "/list?page=2"},
		`^/a\.b/[^/?]+\.html$`:    {"/a.b/x.html", "/a.b/y.html"},
		``:                        {"/some-long-slug-one", "/other-long-slug-two"},
		`^/p/x\?a=[^&]*&b=[^&]*$`: {"/p/x?a=1&b=2", "/p/x?a=3&b=4"},
	} {
		full := make([]string, len(urls))
		for i, u := range urls {
			full[i] = base + u
		}
		got := pattern(full)
		if got != want {
			t.Errorf("%q became %q, want %q", urls, got, want)
		}
	}
}

func TestCompare(t *testing.T) {
	was := spec(t, plain)
	seen, samples := crawl(t, was, site())
	var items []Item
	for _, k := range slices.Sorted(maps.Keys(seen)) {
		if seen[k].Items > 0 {
			items = append(items, Item{URL: seen[k].URL, Extractor: "story"})
		}
	}
	now := spec(t, strings.NewReplacer("span.by", ".credit b", "id        = \"stories\"", "id        = \"stories\"\n    deny = [\"number-3-\"]").Replace(plain))
	d, err := Compare(was, now, none, items, samples)
	if err != nil {
		t.Fatal(err)
	}
	if len(d.Lost) != 1 || !strings.Contains(d.Lost[0], "number-3-") || d.Filled["story.author"] != (model.Filled{Was: 6, Now: 11}) || d.Pages != len(samples) {
		t.Errorf("%+v", d)
	}
	if shapes := Shapes(seen); len(shapes) != 3 || shapes[0].Pages != 12 || shapes[0].Items+shapes[1].Items != 12 {
		t.Errorf("shapes = %+v", shapes)
	}
}

// TestCorrect gives the right value of a page, and has it found on the others too.
func TestCorrect(t *testing.T) {
	s := spec(t, "job \"news\" {\n  start_urls = [\"https://news.example/\"]\n  rule {\n    extractor = \"story\"\n  }\n  extractor \"story\" {\n    prop \"title\" {\n      required = true\n      selector {\n        kind = \"css\"\n        value = \"h1\"\n      }\n    }\n    prop \"words\" {\n      type = \"number\"\n      selector {\n        kind = \"css\"\n        value = \".n\"\n      }\n    }\n    prop \"author\" {\n      selector {\n        kind = \"css\"\n        value = \".name\"\n      }\n    }\n  }\n}")
	page := func(i int) Sample {
		special := ""
		if i == 0 { // a place that no other page has comes first in the page, and is not taken
			special = `<i id="only">Writer 0</i>`
		}
		return Sample{URL: fmt.Sprintf("%s/story-%c-here", base, 'a'+i), ContentType: "text/html",
			Body: fmt.Appendf(nil, `<h1>Story %d</h1>%s<p class="name">Editor %d</p><p class="byline">Writer %d</p><b class="count">1,%d00</b>`, i, special, i, i, i+1)}
	}
	var others []Sample
	for i := range 5 {
		others = append(others, page(i+1))
	}
	r, err := Correct(s, none, "story", page(0), map[string]any{"author": "Writer 0", "words": "1100", "title": "Story 0"}, others)
	if err != nil || len(r.Changes) != 2 || !strings.Contains(r.Changes[0], "5 of 5") {
		t.Fatalf("%q, %v", r.Changes, err)
	}
	_, rules, err := (&tuner{shared: none}).compile(r.Spec)
	if err != nil {
		t.Fatal(err)
	}
	for i := range 6 {
		p := page(i)
		found, err := rules.Extract("story", p.URL, p.ContentType, p.Body)
		if err != nil || found[0].Values["author"] != fmt.Sprintf("Writer %d", i) || found[0].Values["words"] != float64(1000+100*(i+1)) {
			t.Errorf("%v, %v", found, err)
		}
	}
	if r, err := Correct(r.Spec, none, "story", page(0), map[string]any{"author": "Writer 0"}, others); err != nil || len(r.Changes) != 0 {
		t.Errorf("one that is right already: %q, %v", r.Changes, err)
	}
	for what, values := range map[string]map[string]any{
		"not on the page": {"author": "Someone"}, "no such prop": {"writer": "Writer 0"}, "no number": {"words": "many"}, "taken away": {"author": nil},
	} {
		if _, err := Correct(s, none, "story", page(0), values, others); model.AsError(err) == nil || model.AsError(err).Kind != model.KindInvalid {
			t.Errorf("%s: %v", what, err)
		}
	}
}
