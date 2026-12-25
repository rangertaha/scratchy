package extract

import (
	"io/fs"
	"os"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestBuiltins(t *testing.T) {
	const spec = `job "news" {
  start_urls = ["https://a.test/"]
  rule {
    allow     = ["^/news/"]
    extractor = "article"
  }
  rule {
    allow     = ["^/staff/"]
    extractor = "person"
  }
  extractor "article" {
    extends = "article"
    prop "type" { required = true }
    prop "title" {
      selector {
        kind  = "css"
        value = "h1.own"
      }
    }
    prop "section" {
      selector {
        kind  = "css"
        value = ".section"
      }
    }
  }
}`
	s, err := model.ParseSpec("t", []byte(spec))
	if err != nil {
		t.Fatal(err)
	}
	before := len(s.Extractors[0].Props)
	if err := s.Normalize(); err != nil || len(s.Extractors) != 2 || len(s.Extractors[0].Props) != before {
		t.Fatalf("a second Normalize changed the spec: %v", err)
	}
	r, err := Compile(&s)
	if err != nil {
		t.Fatal(err)
	}
	read := func(url, body string) []Record {
		t.Helper()
		f, err := r.HTML(url, "text/html; charset=utf-8", []byte(body))
		if err != nil {
			t.Fatal(err)
		}
		return f.Records
	}
	const ld = `<script type="application/ld+json">`
	got := read("https://a.test/news/1", ld+`{"@graph":[{"@type":["NewsArticle"],"headline":"From data","datePublished":"2026-01-02T03:04:05Z",
		"author":[{"@type":"Person","name":"Ann"},{"name":"Bo"}],"image":["https://a.test/i.png"]}]}</script>
		<link rel=canonical href="/news/1"><h1 class=own>From page</h1><i class=section>World</i><article><p>One</p><p>Two</p></article>`)
	want := []Record{{"article", map[string]any{
		"url": "https://a.test/news/1", "type": "NewsArticle", "title": "From page", "section": "World", "published": "2026-01-02T03:04:05Z",
		"authors": []any{"Ann", "Bo"}, "image": "https://a.test/i.png", "body": []any{"One", "Two"},
	}}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("article:\n%v\nwant\n%v", got, want)
	}
	// Without a title of its own the page falls back on the base's selectors.
	got = read("https://a.test/news/2", `<div itemscope itemtype="http://schema.org/Article"><b itemprop=headline>Micro</b></div>`)
	if len(got) != 1 || got[0].Values["title"] != "Micro" || got[0].Values["type"] != "Article" {
		t.Errorf("microdata: %v", got)
	}
	got = read("https://a.test/staff/ann", ld+`{"@type":"ProfilePage","dateModified":"2026-01-02"}</script>`+ld+
		`{"@type":"Person","name":"Ann","worksFor":{"name":"A Test"},"sameAs":["https://b.test/ann"]}</script>`)
	want = []Record{{"person", map[string]any{
		"name": "Ann", "affiliation": "A Test", "same_as": []any{"https://b.test/ann"}, "modified": "2026-01-02T00:00:00Z",
	}}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("person:\n%v\nwant\n%v", got, want)
	}
	if got = read("https://a.test/staff/", `<h1>Our staff</h1>`); len(got) != 0 {
		t.Errorf("a page that states no person: %v", got)
	}
}

func TestBadExtends(t *testing.T) {
	for _, x := range []string{`extends = "nothing"`, "extends = \"article\"\nprop \"body\" { type = \"number\" }"} {
		src := "job \"x\" {\nstart_urls = [\"https://a.test/\"]\nextractor \"e\" {\n" + x + "\n}\n}"
		if _, err := model.ParseSpec("t", []byte(src)); err == nil {
			t.Errorf("%s was accepted", x)
		}
	}
}

// TestJobFiles checks the job files the repository ships: one in 50, or all
// when SCRATCHY_TEST_ALL_JOBS is set, which takes a while.
func TestJobFiles(t *testing.T) {
	step := 50
	if os.Getenv("SCRATCHY_TEST_ALL_JOBS") != "" {
		step = 1
	}
	n := 0
	for _, dir := range []string{"../../jobs", "../../examples"} {
		err := filepath.WalkDir(dir, func(p string, d fs.DirEntry, err error) error {
			if err != nil || filepath.Ext(p) != ".hcl" {
				return err
			}
			if n++; dir == "../../jobs" && n%step != 0 {
				return nil
			}
			src, err := os.ReadFile(p)
			if err != nil {
				return err
			}
			s, err := model.ParseSpec(p, src)
			if err == nil {
				err = s.CheckSize()
			}
			if err == nil {
				_, err = Compile(&s)
			}
			if err != nil {
				t.Errorf("%s: %v", p, err)
			}
			return nil
		})
		if err != nil {
			t.Error(err)
		}
	}
	t.Log(n, "job files")
}
