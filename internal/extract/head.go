package extract

import (
	"bytes"
	"encoding/xml"
	"net/url"
	"strings"

	"golang.org/x/net/html"
	"golang.org/x/net/html/charset"

	"github.com/rangertaha/scratchy/internal/weburl"
)

// Head is what the start of a page says of it.
type Head struct {
	// Kind is html, feed, sitemap or xml.
	Kind        string `json:"kind,omitempty"`
	Title       string `json:"title,omitempty"`
	Description string `json:"description,omitempty"`
	Language    string `json:"language,omitempty"`
	Canonical   string `json:"canonical,omitempty"`
	// Generator is the program that made the page, such as WordPress 6.8.
	Generator string `json:"generator,omitempty"`
	// Feeds are those that a page announces.
	Feeds []string `json:"feeds,omitempty"`
	// Entries counts those of a feed or sitemap, as far as it was read.
	Entries int `json:"entries,omitempty"`
}

// ReadHead reads the start of a page, which may break off anywhere.
func ReadHead(pageURL, contentType string, body []byte) Head {
	base, err := url.Parse(pageURL)
	if err != nil {
		return Head{}
	}
	switch Readable(contentType) {
	case "html":
		return htmlHead(base, contentType, body)
	case "xml":
		return xmlHead(body)
	}
	return Head{}
}

func htmlHead(base *url.URL, contentType string, body []byte) Head {
	h := Head{Kind: "html"}
	in, err := charset.NewReader(bytes.NewReader(body), contentType)
	if err != nil {
		return h
	}
	doc, err := html.Parse(in)
	if err != nil {
		return h
	}
	walk(doc, func(n *html.Node) {
		get := func(k string) string { v, _ := attr(n, k); return strings.TrimSpace(v) }
		switch n.Data {
		case "html":
			h.Language = get("lang")
		case "title":
			if h.Title == "" && n.FirstChild != nil && n.Parent != nil && n.Parent.Data == "head" {
				h.Title = strings.Join(strings.Fields(n.FirstChild.Data), " ")
			}
		case "meta":
			switch strings.ToLower(get("name")) {
			case "description":
				h.Description = get("content")
			case "generator":
				h.Generator = get("content")
			}
		case "link":
			if l, ok := weburl.Resolve(base, get("href")); ok && strings.EqualFold(get("rel"), "canonical") {
				h.Canonical = l
			}
		}
	})
	h.Feeds = feeds(doc, base)
	return h
}

func xmlHead(body []byte) Head {
	h := Head{Kind: "xml"}
	d := xml.NewDecoder(bytes.NewReader(body))
	d.Strict, d.CharsetReader = false, charset.NewReaderLabel
	for depth := 0; ; {
		t, err := d.Token()
		if err != nil {
			return h // its end, or where it was cut
		}
		switch t := t.(type) {
		case xml.EndElement:
			depth--
		case xml.StartElement:
			depth++
			switch name := strings.ToLower(t.Name.Local); {
			case depth == 1 && (name == "rss" || name == "feed" || name == "rdf"):
				h.Kind = "feed"
			case depth == 1 && (name == "urlset" || name == "sitemapindex"):
				h.Kind = "sitemap"
			case depth > 1 && (name == "item" || name == "entry" || name == "url" || name == "sitemap"):
				h.Entries++
			case name == "title" && h.Title == "":
				if t, err := d.Token(); err == nil {
					if c, ok := t.(xml.CharData); ok {
						h.Title = strings.Join(strings.Fields(string(c)), " ")
					} else if _, ok := t.(xml.EndElement); ok {
						depth--
					}
				}
			}
		}
	}
}

// feeds lists the RSS and Atom feeds that a web page announces.
func feeds(doc *html.Node, base *url.URL) (out []string) {
	have := map[string]bool{}
	walk(doc, func(n *html.Node) {
		if n.Data != "link" {
			return
		}
		rel, _ := attr(n, "rel")
		kind, _ := attr(n, "type")
		href, _ := attr(n, "href")
		alternate := false
		for r := range strings.FieldsSeq(strings.ToLower(rel)) {
			alternate = alternate || r == "alternate"
		}
		if kind = MediaType(kind); !alternate || kind != "application/rss+xml" && kind != "application/atom+xml" {
			return
		}
		if l, ok := weburl.Resolve(base, href); ok && !have[l] {
			have[l] = true
			out = append(out, l)
		}
	})
	return out
}
