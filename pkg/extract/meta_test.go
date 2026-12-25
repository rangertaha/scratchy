package extract

import (
	"testing"
)

const social = `<html lang="en"><head><title>Page title</title>
<link rel="canonical" href="/story/1?id=7&amp;utm_source=x#top">
<meta name="og:title" content="Tom &amp;amp; Jerry"><meta property="og:type" content="article">
<meta property="og:image" content="/a.png"><meta property="og:image" content="/b.png">
<meta property="twitter:card" content="summary"><meta name="twitter:title" content="On Twitter"><meta name="twitter:site" content="@site">
<meta property="fb:admins" content="1, 2"><meta name="description" content="About it">
<meta name="keywords" content="cats, mice ,"><meta name="robots" content="Index, Follow">
<meta property="article:published_time" content="2026-01-02T03:04:05+01:00"><meta itemprop="name" content="For Google">
<meta property="product:price:amount" content="1,234.50"><meta property="product:price:currency" content="eur">
</head><body><div class="byline">By <b>ANN&nbsp;LEE</b> | Published: 03/04/2026 | <a href="http://b.test/?utm_medium=m&amp;x=1">more</a></div></body></html>`

func TestMetaTags(t *testing.T) {
	for name, want := range map[string]string{
		"metadata":  `{"description":"About it","image":"https://a.test/a.png","language":"en","published":"2026-01-02T02:04:05Z","tags":["cats","mice"],"title":"Tom \u0026 Jerry","type":"article","url":"https://a.test/story/1?id=7"}`,
		"opengraph": `{"currency":"EUR","images":["https://a.test/a.png","https://a.test/b.png"],"price":1234.5,"published":"2026-01-02T02:04:05Z","title":"Tom \u0026 Jerry","type":"article"}`,
		"twitter":   `{"card":"summary","site":"@site","title":"On Twitter"}`,
		"facebook":  `{"admins":["1","2"]}`,
		"google":    `{"description":"About it","keywords":["cats","mice"],"robots":["index","follow"],"title":"For Google"}`,
	} {
		src := "job \"t\" {\n  start_urls = [\"https://a.test/\"]\n  rule {\n    extractor = \"" + name + "\"\n  }\n}"
		if got := run(t, src, "text/html", social); got != want {
			t.Errorf("%s:\n got %s\nwant %s", name, got, want)
		}
	}
}

// TestChain has a site's own selectors go before the tags, and a value go from an
// element through a regular expression and the clean-up.
func TestChain(t *testing.T) {
	src := `job "t" {
  start_urls = ["https://a.test/"]
  extractor "story" {
    extends = "metadata"
    prop "published" {
      selector {
        kind  = "css"
        value = "div.byline"
        then {
          kind  = "regex"
          value = "Published: (\\d+/\\d+/\\d+)"
        }
        transform "date" {
          format   = "%d/%m/%Y"
          timezone = "Europe/Paris"
        }
      }
    }
    prop "authors" {
      selector {
        kind  = "css"
        value = ".byline b"
        transform "lower" {}
        transform "truncate" {
          chars = 3
        }
      }
    }
    prop "section" {
      selector {
        kind  = "css"
        value = ".none"
        transform "default" {
          value = "News"
        }
      }
    }
    prop "url" {
      selector {
        kind  = "attr"
        value = ".byline a@href"
        transform "clean_url" {}
      }
    }
  }
}`
	want := `{"authors":["ann"],"description":"About it","image":"https://a.test/a.png","language":"en","published":"2026-04-02T22:00:00Z","section":"News","tags":["cats","mice"],"title":"Tom \u0026 Jerry","type":"article","url":"http://b.test/?x=1"}`
	if got := run(t, src, "text/html", social); got != want {
		t.Errorf("\n got %s\nwant %s", got, want)
	}
}

func TestCleanUp(t *testing.T) {
	for _, c := range []struct{ name, in, want string }{
		{"sanitize", "\u200b a&amp;lt;b&amp;gt;bold&lt;/b&gt;\u00a0\x07 text\ufeff ", "a bold text"},
		{"sanitize", "3 < 4", "3 < 4"},
		{"unescape", "Q&amp;amp;A", "Q&A"},
	} {
		src := props("prop \"v\" {\n selector {\n kind = \"attr\"\n value = \"p@title\"\n transform \"" + c.name + "\" {}\n }\n}")
		in := ""
		for _, r := range c.in {
			switch r {
			case '<':
				in += "&lt;"
			case '&':
				in += "&amp;"
			default:
				in += string(r)
			}
		}
		want, _ := jsonText(c.want)
		if got := run(t, src, "text/html", `<p title="`+in+`">`); got != `{"v":`+want+`}` {
			t.Errorf("%s of %q: %s, want %s", c.name, c.in, got, want)
		}
	}
}
