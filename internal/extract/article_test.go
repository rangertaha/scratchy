package extract

import (
	"fmt"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestArticle(t *testing.T) {
	s, err := model.ParseSpec("t", []byte(`job "news" {
  start_urls = ["https://a.test/"]
  rule {
    allow     = ["^/"]
    extractor = "article"
  }
}`))
	if err != nil {
		t.Fatal(err)
	}
	r, err := Compile(&s)
	if err != nil {
		t.Fatal(err)
	}
	const ld = `<script type="application/ld+json">{"@graph":[{"@type":"Article","headline":"Ann&#8217;s &amp; Bo&#039;s","url":"https://a.test/x?a=1&amp;copy=2","author":{"name":%q}}]}</script>`
	page := func(canonical, body, author string) string {
		return `<html lang="en"><head><link rel="canonical" href="` + canonical + `">` + fmt.Sprintf(ld, author) + `</head><body class="` + body + `"><article><p>Text.</p></article></body></html>`
	}
	for _, x := range []struct{ name, page, author string }{
		{"story", page("https://a.test/story", "single wp-singular", "Ann Lee"), "[Ann Lee]"},
		{"byline", page("https://a.test/story", "", "By Ann Lee"), "[Ann Lee]"},
		{"e-mail", page("https://a.test/story", "", "Ann Lee ann@a.test"), "[Ann Lee]"},
		{"only e-mail", page("https://a.test/story", "", "ann@a.test"), "[ann@a.test]"},
		{"address", page("https://a.test/story", "", "https://a.test/ann"), "<nil>"},
		{"name", page("https://a.test/story", "", "Byron Bay"), "[Byron Bay]"},
		{"no address", page("", "", "Ann Lee"), "[Ann Lee]"},
		{"home in a theme", page("https://a.test/story", "home", "Ann Lee"), "[Ann Lee]"},
		{"front page", page("https://a.test/", "", "Ann Lee"), ""},
		{"front page without a slash", page("https://a.test", "", "Ann Lee"), ""},
		{"front page, relative", page("/", "", "Ann Lee"), ""},
		{"front page of WordPress", page("https://a.test/start", "home page wp-singular", "Ann Lee"), ""},
	} {
		f, err := r.HTML("https://a.test/story", "text/html", []byte(x.page))
		if err != nil {
			t.Fatal(err)
		}
		if x.author == "" {
			if len(f.Records) > 0 {
				t.Errorf("%s: %v", x.name, f.Records)
			}
			continue
		}
		if len(f.Records) != 1 {
			t.Errorf("%s: %d records", x.name, len(f.Records))
			continue
		}
		d := f.Records[0].Values
		if got := fmt.Sprint(d["authors"]); got != x.author || d["title"] != "Ann’s & Bo's" {
			t.Errorf("%s: %v by %s", x.name, d["title"], got)
		}
	}
}
