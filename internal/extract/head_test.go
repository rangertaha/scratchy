package extract

import (
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

const announcing = `<html lang="de"><head><title> The
 site </title><meta name="generator" content="Make 1"><link rel="canonical" href="/home">
<link rel="alternate" type="application/rss+xml" href="/feed"><link rel="alternate" type="application/atom+xml" href="https://other.test/atom">
<link rel="alternate" type="text/html" hreflang="en" href="/en"></head><body><svg><title>logo</title></svg><a href="/p/1">one</a><p>cut he`

func TestReadHead(t *testing.T) {
	h := ReadHead("https://a.test/", "text/html", []byte(announcing))
	same(t, "page", h, Head{Kind: "html", Title: "The site", Language: "de", Canonical: "https://a.test/home", Generator: "Make 1", Feeds: []string{"https://a.test/feed", "https://other.test/atom"}})
	h = ReadHead("https://a.test/feed", "application/rss+xml", []byte(`<rss><channel><title>News</title><item><title>1</title></item><item><title>2</title></item><item><tit`))
	same(t, "feed", h, Head{Kind: "feed", Title: "News", Entries: 3})
	h = ReadHead("https://a.test/s.xml", "text/xml", []byte(`<urlset><url><loc>x</loc></url><url>`))
	same(t, "sitemap", h, Head{Kind: "sitemap", Entries: 2})
	same(t, "neither", ReadHead("https://a.test/x", "image/png", []byte("x")), Head{})
}

func TestFollowFeeds(t *testing.T) {
	feed := `<rss><channel><item><link>https://a.test/p/2</link></item><item><link>https://a.test/x</link></item></channel></rss>`
	for _, on := range []bool{false, true} {
		s := model.Spec{Name: "a", Domains: []string{"a.test"}, StartURLs: []string{"https://a.test/"}, Settings: &model.Settings{Feeds: on},
			Rules: []model.Rule{{Allow: []string{"^/$", "^/p/"}, ContentTypes: []string{"html"}}}}
		if err := s.Normalize(); err != nil {
			t.Fatal(err)
		}
		r, err := Compile(&s)
		if err != nil {
			t.Fatal(err)
		}
		f, err := r.HTML("https://a.test/", "text/html", []byte(announcing))
		if err != nil {
			t.Fatal(err)
		}
		x, err := r.XML("https://a.test/feed", "application/rss+xml", []byte(feed))
		if err != nil {
			t.Fatal(err)
		}
		if got := strings.Join(f.Feeds, " "); (got == "https://a.test/feed") != on || (len(x.Links) == 1) != on || x.Matched != on || len(x.Records) != 0 {
			t.Errorf("feeds = %t: %q, then %+v", on, got, x)
		}
	}
}
