package learn

import (
	"fmt"
	"maps"
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/extract"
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

func improve(s model.Spec, pages map[string]Page, samples []Sample) (model.Spec, []string, error) {
	r, err := Improve(s, Evidence{Shared: none, Pages: pages, Samples: samples})
	return r.Spec, r.Changes, err
}

// crawl plays a finished run of a spec over a site: every page is read once.
func crawl(t *testing.T, s model.Spec, site map[string]string) (map[string]Page, []Sample) {
	t.Helper()
	l := &learner{shared: none}
	full, rules, err := l.compile(s)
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
			i := slices.IndexFunc(full.Extractors, func(e model.Extractor) bool { return e.Name == r.Extractor })
			if complete(&full.Extractors[i], r.Values) {
				p.Items++
			}
		}
		for _, link := range f.Links {
			p.Links = append(p.Links, Key(weburl.Fingerprint(link)))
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

func TestImprove(t *testing.T) {
	s := spec(t, plain)
	pages, samples := crawl(t, s, site())
	better, changes, err := improve(s, pages, samples)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 2 {
		t.Fatalf("changes = %q", changes)
	}
	r := better.Rules[0]
	if r.Origin != model.Learned || r.Reason == "" || len(r.Deny) != 1 || r.Deny[0] != "^/tag/[^/?]+$" {
		t.Errorf("rule = %+v", r)
	}
	if len(s.Rules[0].Deny) != 0 {
		t.Error("the old spec was changed")
	}
	full, rules, err := (&learner{shared: none}).compile(better)
	if err != nil {
		t.Fatal(err)
	}
	if !rules.Matches(base+"/") || rules.Matches(base+"/tag/new") || !rules.Matches(base+"/2026/another-story-comes-out") {
		t.Error("the wrong pages are left out")
	}
	found, _ := rules.Extract("story", base+"/2026/x", "text/html", []byte(site()["/2026/story-number-1-here"]))
	if len(found) != 1 || found[0].Values["author"] != "Writer B" {
		t.Errorf("author = %+v with %+v", found, full.Extractors[0].Props[1])
	}

	// A second run has nothing left to teach.
	pages, samples = crawl(t, better, site())
	if _, again, err := improve(better, pages, samples); err != nil || len(again) != 0 {
		t.Errorf("the second time: %q, %v", again, err)
	}
}

func TestImproveBuiltin(t *testing.T) {
	s := spec(t, "job \"news\" {\n  start_urls = [\"https://news.example/\"]\n  rule {\n    extractor = \"article\"\n  }\n}")
	pages := map[string]string{}
	for i := range 8 {
		name := fmt.Sprintf("Writer %c", 'A'+i)
		meta := fmt.Sprintf(`<meta property="og:title" content="Story %d"><meta name="author" content="%s">`, i, name)
		if i > 3 {
			meta = fmt.Sprintf(`<meta property="og:title" content="Story %d">`, i)
		}
		pages[fmt.Sprintf("/story-number-%d-is-here", i)] = meta + `<p class="credit-name">` + name + `</p>`
	}
	seen, samples := crawl(t, s, pages)
	better, changes, err := improve(s, seen, samples)
	if err != nil || len(changes) != 1 || len(better.Extractors) != 1 || better.Extractors[0].Extends != "article" {
		t.Fatalf("%q, %v, %+v", changes, err, better.Extractors)
	}
	_, rules, err := (&learner{shared: none}).compile(better)
	if err != nil {
		t.Fatal(err)
	}
	for i, want := range map[int]string{2: "Writer C", 6: "Writer G"} {
		found, err := rules.Extract("article", base+"/x", "text/html", []byte(pages[fmt.Sprintf("/story-number-%d-is-here", i)]))
		if err != nil || !strings.Contains(fmt.Sprint(found), want) {
			t.Errorf("page %d: %v, %v", i, found, err)
		}
	}
}

func TestInclude(t *testing.T) {
	s := spec(t, strings.Replace(plain, `id        = "stories"`, `id    = "stories"
    allow = ["^/2026/"]`, 1))
	s.Rules = append(s.Rules, model.Rule{ID: "links"})
	pages := site()
	for i := range 5 {
		pages[fmt.Sprintf("/opinion/a-view-on-things-%d", i)] = fmt.Sprintf(`<h1>View %d</h1><span class="by">Critic %d</span>`, i, i)
	}
	seen, samples := crawl(t, s, pages)
	better, changes, err := improve(s, seen, samples)
	if err != nil || !slices.Contains(better.Rules[0].Allow, "^/opinion/[^/?]+$") {
		t.Errorf("allow = %q, changes = %q, %v", better.Rules[0].Allow, changes, err)
	}
}

// TestKeep is about what must not be changed.
func TestKeep(t *testing.T) {
	s := spec(t, plain)
	pages := site()
	pages["/"] = strings.Replace(pages["/"], `<a href="/2026/story-number-3-here">x</a>`, "", 1) // only its tag leads there
	seen, samples := crawl(t, s, pages)
	better, _, err := improve(s, seen, samples)
	if err != nil || len(better.Rules[0].Deny) != 0 {
		t.Errorf("tags are left out, though a story is found through one: %q, %v", better.Rules[0].Deny, err)
	}
	for k, p := range seen {
		p.Items = 0
		seen[k] = p
	}
	if _, changes, err := improve(s, seen, samples); err != nil || len(changes) != 0 {
		t.Errorf("without items there are changes: %q, %v", changes, err)
	}
	everything := spec(t, "job \"all\" {\n  start_urls = [\"https://news.example/\"]\n}")
	if _, changes, err := improve(everything, seen, samples); err != nil || len(changes) != 0 {
		t.Errorf("a job that takes everything: %q, %v", changes, err)
	}
}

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
	if extract.Target(base+"/a?b=1") != "/a?b=1" {
		t.Error("target")
	}
}

// TestTitles takes the site's name off its titles, going by the items of
// earlier runs where a run has few.
func TestTitles(t *testing.T) {
	head := func(title string) string { return "<title>" + title + "</title>" }
	s := spec(t, "job \"news\" {\n  start_urls = [\"https://news.example/\"]\n  rule {\n    extractor = \"metadata\"\n  }\n}")
	pages := map[string]string{}
	for i := range 6 {
		pages[fmt.Sprintf("/story-number-%d-is-here", i)] = head(fmt.Sprintf("news.example : Covid-%d: a report | World | The News", i))
	}
	pages["/plain"] = head("News from here")
	seen, samples := crawl(t, s, pages)
	r, err := Improve(s, Evidence{Shared: none, Pages: seen, Samples: samples})
	if err != nil || len(r.Changes) != 2 {
		t.Fatalf("%q, %v", r.Changes, err)
	}
	title := func(s model.Spec, page string) any {
		_, rules, err := (&learner{shared: none}).compile(s)
		if err != nil {
			t.Fatal(err)
		}
		found, err := rules.Extract("metadata", base+"/x", "text/html", []byte(page))
		if err != nil || len(found) != 1 {
			t.Fatal(found, err)
		}
		return found[0].Values["title"]
	}
	for page, want := range map[string]string{
		"news.example : Covid-9: a report | World | The News": "Covid-9: a report | World",
		"NEWS.EXAMPLE: New":              "New",
		"No such thing":                  "No such thing",
		"news.example :":                 "news.example :",
		"Talk about news.example : what": "Talk about news.example : what",
	} {
		if got := title(r.Spec, head(page)); got != want {
			t.Errorf("%q became %q, want %q", page, got, want)
		}
	}

	// Nothing more to learn, though the old items still have the name.
	var past []Item
	for i := range 12 {
		past = append(past, Item{URL: fmt.Sprintf("%s/old-story-number-%d", base, i), Extractor: "metadata", Values: map[string]any{"title": fmt.Sprintf("Old story %d - News", i)}})
	}
	seen, samples = crawl(t, r.Spec, pages)
	again, err := Improve(r.Spec, Evidence{Shared: none, Pages: seen, Samples: samples, Items: past[:3]})
	if err != nil || len(again.Changes) != 0 {
		t.Errorf("the second time: %q, %v", again.Changes, err)
	}
	few, some := crawl(t, s, map[string]string{"/plain": pages["/plain"]})
	old, err := Improve(s, Evidence{Shared: none, Pages: few, Samples: some, Items: past})
	if err != nil || len(old.Changes) != 1 || title(old.Spec, head("Now - News")) != "Now" {
		t.Errorf("from old items: %q, %v", old.Changes, err)
	}
}

func TestCommonAffix(t *testing.T) {
	names := []string{"example", "exampleherald"}
	list := func(format string, n int) (out []string) {
		for i := range n {
			out = append(out, fmt.Sprintf(format, i))
		}
		return out
	}
	for _, c := range []struct {
		texts []string
		label string
	}{
		{list("Story %d | Example Herald", 6), "Example Herald"},
		{append(list("Story %d - Example", 3), list("Other %d", 6)...), ""}, // most have none
		{list("Opinion: story %d", 8), ""},                                  // not the site's name
		{list("Opinion: story %d", 12), "Opinion"},                          // but on all of many
		{list("Example-%d", 12), ""},
		{append(slices.Repeat([]string{"Example: the same"}, 12), "x"), ""},
	} {
		if a, _ := common(c.texts, names); a.label != c.label {
			t.Errorf("%q: %q, want %q", c.texts[0], a.label, c.label)
		}
	}
}

// TestHistory has earlier runs and other sites weigh in.
func TestHistory(t *testing.T) {
	s := spec(t, plain)
	seen, samples := crawl(t, s, site())
	old := []Item{{URL: base + "/tag/wordz", Extractor: "story", Values: map[string]any{"title": "A tag page once gave this"}}}
	r, err := Improve(s, Evidence{Shared: none, Pages: seen, Samples: samples, Items: old})
	if err != nil || len(r.Spec.Rules[0].Deny) != 0 {
		t.Errorf("a pattern leaves out a page that gave an item: %q, %v", r.Spec.Rules[0].Deny, err)
	}

	pages := site()
	for c := 'd'; c < 'm'; c++ { // three tag pages are left
		delete(pages, fmt.Sprintf("/tag/word%c", c))
	}
	seen, samples = crawl(t, s, pages)
	tags := Lesson{Kind: Deny, Value: "^/tag/[^/?]+$"}
	for _, common := range [][]Lesson{nil, {tags}} {
		r, err := Improve(s, Evidence{Shared: none, Pages: seen, Samples: samples, Common: common})
		if err != nil || (len(r.Spec.Rules[0].Deny) == 1) != (common != nil) {
			t.Errorf("with %v: deny = %q, %v", common, r.Spec.Rules[0].Deny, err)
		}
		if common != nil && !slices.Contains(r.Lessons, tags) {
			t.Errorf("lessons = %+v", r.Lessons)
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

// TestCorrections has two values put right, and finds where the right ones are.
func TestCorrections(t *testing.T) {
	s := spec(t, "job \"news\" {\n  start_urls = [\"https://news.example/\"]\n  rule {\n    extractor = \"story\"\n  }\n  extractor \"story\" {\n    prop \"title\" {\n      required = true\n      selector {\n        kind = \"css\"\n        value = \"h1\"\n      }\n    }\n    prop \"author\" {\n      selector {\n        kind = \"css\"\n        value = \".name\"\n      }\n    }\n  }\n}")
	pages := map[string]string{}
	for i := range 8 {
		pages[fmt.Sprintf("/story-%c-here", 'a'+i)] = fmt.Sprintf(`<h1>Story %d</h1><p class="name">Editor %d</p><p class="byline">Writer %d</p>`, i, i, i)
	}
	seen, samples := crawl(t, s, pages)
	fix := func(n int, now any) Correction {
		return Correction{URL: fmt.Sprintf("%s/story-%c-here", base, 'a'+n), Extractor: "story", Prop: "author", Was: fmt.Sprintf("Editor %d", n), Now: now}
	}
	for _, c := range []struct {
		what  string
		fixes []Correction
		items []Item
		want  bool
	}{
		{"one correction", []Correction{fix(1, "Writer 1")}, nil, false},
		{"two", []Correction{fix(1, "Writer 1"), fix(2, "Writer 2")}, nil, true},
		{"two that are not on the page", []Correction{fix(1, "Someone"), fix(2, "Else")}, nil, false},
		{"two against one found right", []Correction{fix(1, "Writer 1"), fix(2, "Writer 2")}, []Item{{URL: base + "/story-d-here", Extractor: "story", Values: map[string]any{"author": "Editor 3"}, Reviewed: true}}, false},
	} {
		r, err := Improve(s, Evidence{Shared: none, Pages: seen, Samples: samples, Corrections: c.fixes, Items: c.items})
		if err != nil || (len(r.Changes) == 1) != c.want {
			t.Errorf("%s: %q, %v", c.what, r.Changes, err)
			continue
		}
		if !c.want {
			continue
		}
		_, rules, err := (&learner{shared: none}).compile(r.Spec)
		if err != nil {
			t.Fatal(err)
		}
		found, err := rules.Extract("story", base+"/story-g-here", "text/html", []byte(pages["/story-g-here"]))
		if err != nil || found[0].Values["author"] != "Writer 6" {
			t.Errorf("%v, %v", found, err)
		}
	}
}
