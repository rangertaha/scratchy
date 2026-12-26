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

// TestUnstated has pages that do not say in their metadata that they are an article.
func TestUnstated(t *testing.T) {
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
	const text = `<div class="x"><p>By Ann</p><p>The council agreed on Monday to repair the bridge before the end of the year.</p></div>`
	const more = `<footer><p>All that is on this page may be read by anyone who comes here to read it.</p></footer>
<div class="comments"><p>I have crossed that bridge every day and never saw that it needed a repair.</p></div>`
	for _, x := range []struct {
		name, head, class, body string
		typed                   bool
	}{
		{"og:type as a name", `<meta name="og:type" content="Article">`, "", text, true},
		{"time of publication", `<meta property="article:published_time" content="2026-12-01T08:00:00Z">`, "", text, true},
		{"WordPress", "", "post-template-default single single-post postid-7", text, true},
		{"Drupal", "", "path-node page-node-type-article", text, true},
		{"Blogger", "", "item-view version-1-3-0", text, true},
		{"microdata without a type", "", "", `<div itemprop="articleBody">` + text + `</div>`, true},
		{"one article", "", "", `<article><h1>Bridge</h1><time>December 1</time>` + text + `</article>`, true},
		{"a list", "", "", `<article><h1>Bridge</h1><time>December 1</time>` + text + `</article><article><h2>Road</h2></article>`, false},
		{"a wrapper with the name of a part", "", "", `<div class="has-sidebar"><h1>Bridge</h1>` + text + `</div>`, false},
		{"WordPress page", "", "page-template-default page page-id-7", text, false},
		{"WordPress product", "", "single single-product postid-7", text, false},
		{"website", `<meta property="og:type" content="website">`, "", text, false},
	} {
		f, err := r.HTML("https://a.test/story", "text/html", []byte("<html><head><title>Bridge</title>"+x.head+`</head><body class="`+x.class+`">`+x.body+more+"</body></html>"))
		if err != nil || len(f.Records) != 1 {
			t.Fatal(x.name, err, f.Records)
		}
		d := f.Records[0].Values
		if _, ok := d["type"]; ok != x.typed {
			t.Errorf("%s: type %v", x.name, d["type"])
		}
		if got := fmt.Sprint(d["body"]); got != "[By Ann The council agreed on Monday to repair the bridge before the end of the year.]" {
			t.Errorf("%s: body %s", x.name, got)
		}
	}
}

// TestFrontPage reads pages of sites that mark every page as the front page.
func TestFrontPage(t *testing.T) {
	s, err := model.ParseSpec("t", []byte(`job "news" {
  start_urls = ["https://a.test/"]
  rule {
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
	const root, long = `<link rel="canonical" href="https://a.test/">`, "https://a.test/2026/bridge-is-repaired"
	for _, x := range []struct {
		name, head, class string
		kept              bool
	}{
		{"nothing said", "", "", true},
		{"front page", root, "", false},
		{"front page of WordPress", "", "home wp-theme", false},
		{"front page in a language", root + `<meta property="og:url" content="https://a.test/en/">`, "", false},
		{"wrong canonical", root + `<meta property="og:url" content="` + long + `">`, "", true},
		{"wrong class", `<link rel="canonical" href="` + long + `">`, "home wp-theme", true},
	} {
		page := "<html><head><title>Bridge</title>" + x.head + `</head><body class="` + x.class + `"><div class="story-title">Bridge</div><p>The council agreed on Monday to repair it.</p></body></html>`
		f, err := r.HTML(long, "text/html", []byte(page))
		if err != nil || len(f.Records) == 1 != x.kept {
			t.Fatal(x.name, err, f.Records)
		}
		if x.kept && f.Records[0].Values["title"] != "Bridge" {
			t.Errorf("%s: title %v", x.name, f.Records[0].Values["title"])
		}
	}
	for _, x := range []struct{ name, body, want string }{
		{"below the title", `<h1>Bridge</h1><span class="post-date">December 17, 2026</span><p>Text.</p>`, "2026-12-17T00:00:00Z"},
		{"of an update", `<h1>Bridge</h1><span class="update-date">December 17, 2026</span><p>Text.</p>`, "<nil>"},
		{"of another story", `<h1>Bridge</h1><p>Text.</p><aside><span class="date">December 17, 2026</span></aside>`, "<nil>"},
		{"of today", `<div class="date">December 17, 2026</div><h1>Bridge</h1><p>Text.</p>`, "<nil>"},
	} {
		f, err := r.HTML(long, "text/html", []byte("<html><head><title>Bridge</title></head><body>"+x.body+"</body></html>"))
		if err != nil || len(f.Records) != 1 {
			t.Fatal(x.name, err, f.Records)
		}
		if got := fmt.Sprint(f.Records[0].Values["published"]); got != x.want {
			t.Errorf("date %s: %s, want %s", x.name, got, x.want)
		}
	}
}
