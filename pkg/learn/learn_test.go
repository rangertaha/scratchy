package learn

import (
	"fmt"
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/weburl"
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
	better, changes, err := Improve(s, none, pages, samples)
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
	if _, again, err := Improve(better, none, pages, samples); err != nil || len(again) != 0 {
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
	better, changes, err := Improve(s, none, seen, samples)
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
	better, changes, err := Improve(s, none, seen, samples)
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
	better, _, err := Improve(s, none, seen, samples)
	if err != nil || len(better.Rules[0].Deny) != 0 {
		t.Errorf("tags are left out, though a story is found through one: %q, %v", better.Rules[0].Deny, err)
	}
	for k, p := range seen {
		p.Items = 0
		seen[k] = p
	}
	if _, changes, err := Improve(s, none, seen, samples); err != nil || len(changes) != 0 {
		t.Errorf("without items there are changes: %q, %v", changes, err)
	}
	everything := spec(t, "job \"all\" {\n  start_urls = [\"https://news.example/\"]\n}")
	if _, changes, err := Improve(everything, none, seen, samples); err != nil || len(changes) != 0 {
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
