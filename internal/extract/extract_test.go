package extract

import (
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

func rules(t *testing.T, src string) *Rules {
	t.Helper()
	s, err := model.ParseSpec("t", []byte("job \"t\" {\nstart_urls = [\"https://a.test/\"]\n"+src+"\n}"))
	if err != nil {
		t.Fatal(err)
	}
	r, err := Compile(&s)
	if err != nil {
		t.Fatal(err)
	}
	return r
}

func same(t *testing.T, what string, got, want any) {
	t.Helper()
	if !reflect.DeepEqual(got, want) {
		t.Errorf("%s:\n got %#v\nwant %#v", what, got, want)
	}
}

const shop = `
rule {
  allow = ["^/$", "^/base/"]
}
rule {
  allow     = ["^/p/"]
  deny      = ["draft"]
  extractor = "card"
}
extractor "card" {
  root {
    many = true
    selector {
      kind  = "css"
      value = ".card"
    }
  }
  prop "name" {
    selector {
      kind  = "css"
      value = "h2"
    }
  }
  prop "price" {
    type = "number"
    selector {
      kind     = "attr"
      value    = "data-price"
      priority = 2
    }
    selector {
      kind  = "css"
      value = ".price"
    }
  }
  prop "image" {
    selector {
      kind  = "attr"
      value = "img@src"
      transform "absolute_url" {}
    }
  }
  prop "tags" {
    type = "list(string)"
    selector {
      kind  = "xpath"
      value = ".//li"
      then {
        kind  = "regex"
        value = "#(\\w+)"
      }
      transform "upper" {}
    }
  }
  prop "site" {
    page = true
    selector {
      kind  = "attr"
      value = "meta[property='og:site_name']@content"
    }
  }
}`

func TestHTML(t *testing.T) {
	f, err := rules(t, shop).HTML("https://a.test/p/1", "text/html; charset=iso-8859-1", []byte(`<html><head><base href="/base/"><meta property="og:site_name" content="Shop"></head><body>
<a href="x#frag">x</a><a href="x">dup</a><a href="/p/draft">denied</a><a href="/other">no rule</a><a href="https://b.test/p/2">off site</a>
<a rel="nofollow" href="n">n</a><a href="mailto:a@b">m</a><a href="https://www.a.test/p/3">sub</a>
<div class=card data-price="n/a"><h2> Caf`+"\xe9"+`  <script>bad()</script> table</h2><b class=price>EUR 1,012.50</b><img src="i.png"><li>#a</li><li>#b</li></div>
<div class=card data-price="7"><h2>Second</h2><b class=price>9</b></div>
<div class=card>advert</div></body></html>`))
	if err != nil {
		t.Fatal(err)
	}
	same(t, "links", f.Links, []string{"https://a.test/base/x", "https://www.a.test/p/3"})
	same(t, "records", f.Records, []Record{
		{"card", map[string]any{"name": "Café table", "price": 1012.5, "image": "https://a.test/base/i.png", "tags": []any{"A", "B"}, "site": "Shop"}},
		{"card", map[string]any{"name": "Second", "price": 7.0, "site": "Shop"}},
	})
}

func TestRulesChoosePages(t *testing.T) {
	r := rules(t, shop)
	body := []byte(`<a href="/p/1">x</a><div class=card><h2>A</h2></div>`)
	for url, want := range map[string]struct {
		matched bool
		records int
		links   int
	}{
		"https://a.test/":        {true, 0, 1},
		"https://a.test/p/9":     {true, 1, 1},
		"https://a.test/p/draft": {false, 0, 0},
		"https://a.test/other":   {false, 0, 0},
	} {
		f, err := r.HTML(url, "text/html", body)
		if err != nil || f.Matched != want.matched || len(f.Records) != want.records || len(f.Links) != want.links {
			t.Errorf("%s: %+v, err %v, want %+v", url, f, err, want)
		}
	}
}

func TestMetaNofollow(t *testing.T) {
	f, err := rules(t, "").HTML("https://a.test/", "text/html", []byte(`<meta name="ROBOTS" content="noindex, NoFollow"><a href="/x">x</a>`))
	if err != nil || len(f.Links) != 0 {
		t.Fatalf("links = %v, err = %v", f.Links, err)
	}
}

func TestStructuredData(t *testing.T) {
	r := rules(t, `
extractor "article" {
  root {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'])]"
    }
  }
  prop "title" {
    selector {
      kind  = "jsonld"
      value = "$.headline"
    }
  }
  prop "authors" {
    type = "list(string)"
    selector {
      kind  = "jsonld"
      value = "$.author[*].name"
    }
  }
  prop "published" {
    type = "date"
    selector {
      kind  = "jsonld"
      value = "$.datePublished"
    }
  }
  prop "rating" {
    type = "number"
    page = true
    selector {
      kind  = "microdata"
      value = "$[?@['@type']=='Product'].review.stars"
    }
  }
}`)
	f, err := r.HTML("https://a.test/", "text/html", []byte(`<script type="application/ld+json">{"@graph":[{"@type":"WebSite"},
{"@type":["Thing","NewsArticle"],"headline":"H","author":[{"name":"Ann"},{"name":"Bo"}],"datePublished":"2026-10-28T10:00:00+02:00"}]}</script>
<script type="application/ld+json">{broken</script>
<div itemscope itemtype="https://schema.org/Product"><div itemprop="review" itemscope><i itemprop="stars" content="4.5">x</i></div></div>`))
	if err != nil {
		t.Fatal(err)
	}
	same(t, "records", f.Records, []Record{{"article", map[string]any{
		"title": "H", "authors": []any{"Ann", "Bo"}, "published": "2026-10-28T08:00:00Z", "rating": 4.5,
	}}})
}

func TestXML(t *testing.T) {
	r := rules(t, `
rule {
  content_types = ["application/rss+xml"]
  extractor     = "entry"
}
rule {
  content_types = ["xml"]
  allow         = ["sitemap"]
}
rule {
  content_types = ["html"]
  follow        = true
}
extractor "entry" {
  root {
    many = true
    selector {
      kind  = "xpath"
      value = "//item"
    }
  }
  prop "title" {
    selector {
      kind  = "xpath"
      value = "title"
    }
  }
  prop "id" {
    selector {
      kind  = "xpath"
      value = "guid"
      then {
        kind  = "attr"
        value = "k"
      }
    }
  }
}`)
	rss := `<?xml version="1.0"?><rss><channel><link>https://a.test/</link><item><title>One</title><link>/1</link><guid k="7"/></item><item><title>Two</title></item></channel></rss>`
	f, err := r.XML("https://a.test/feed", "application/rss+xml; charset=utf-8", []byte(rss))
	if err != nil {
		t.Fatal(err)
	}
	same(t, "links", f.Links, []string{"https://a.test/", "https://a.test/1"})
	same(t, "records", f.Records, []Record{{"entry", map[string]any{"title": "One", "id": "7"}}, {"entry", map[string]any{"title": "Two"}}})
	// The same document under another content type has no rule.
	if f, _ = r.XML("https://a.test/feed", "text/xml", []byte(rss)); f.Matched {
		t.Errorf("text/xml matched %+v", f)
	}
	sm := `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc> https://a.test/s </loc></url></urlset>`
	f, _ = r.XML("https://a.test/sitemap.xml", "text/xml", []byte(sm))
	same(t, "sitemap links", f.Links, []string{"https://a.test/s"})
	atom := `<feed xmlns="http://www.w3.org/2005/Atom"><link rel="self" href="/self"/><entry><link href="/e"/></entry></feed>`
	f, _ = r.XML("https://a.test/atom", "application/rss+xml", []byte(atom))
	same(t, "atom links", f.Links, []string{"https://a.test/e"})
}

func TestNoRulesTakesEverything(t *testing.T) {
	r := rules(t, "")
	f, err := r.HTML("https://a.test/any/page", "text/html", []byte(`<html lang="en"><head><title>T</title>
<meta name="description" content="D"><meta property="og:type" content="article"><link rel="canonical" href="/c">
<script type="application/ld+json">{"@type":"Thing"}</script></head>
<body><h1>Head</h1><p>Some text</p><img src="/i.png"><a href="/x">x</a><a href="/f.PDF">pdf</a><a href="https://b.test/">b</a></body></html>`))
	if err != nil {
		t.Fatal(err)
	}
	same(t, "links", f.Links, []string{"https://a.test/x"})
	same(t, "records", f.Records, []Record{{Everything, map[string]any{
		"title": "T", "lang": "en", "description": "D", "canonical": "https://a.test/c", "text": "Head Some text xpdfb",
		"meta": map[string]any{"description": "D", "og:type": "article"}, "headings": []any{"Head"}, "images": []any{"https://a.test/i.png"},
		"links": []any{"https://a.test/x", "https://a.test/f.PDF", "https://b.test/"}, "jsonld": []any{map[string]any{"@type": "Thing"}},
	}}})
	f, err = r.XML("https://a.test/feed", "application/rss+xml", []byte(`<rss><channel><title>F</title><item><title>One</title><link>/1</link></item></channel></rss>`))
	if err != nil {
		t.Fatal(err)
	}
	same(t, "feed links", f.Links, []string{"https://a.test/1"})
	same(t, "feed", f.Records[0].Values["entries"], []any{map[string]any{"title": "One", "link": "/1"}})
}

func TestNumber(t *testing.T) {
	for in, want := range map[string]any{
		"$1,234.50": 1234.5, "1,234,567": 1234567.0, "4,5": nil, "1,2,3": nil, "1234,567": nil, "Item-42": 42.0, "-3": -3.0, "-$5": -5.0, "$-5": -5.0,
		"2 3": 2.0, ".5": 0.5, "$.99": 0.99, "No.5": 5.0, "10.": 10.0, "none": nil, "3, or 4": 3.0,
	} {
		if got, ok := number(in, ".", ","); (ok && got != want) || (!ok && want != nil) {
			t.Errorf("number(%q) = %v, %v; want %v", in, got, ok, want)
		}
	}
	if got, ok := number("1.234,50 €", ",", "."); !ok || got != 1234.5 {
		t.Errorf("decimal comma: %v, %v", got, ok)
	}
}

func TestDate(t *testing.T) {
	for in, want := range map[string]string{
		"2026-10-28": "2026-10-28T00:00:00Z", "2026-10-28 10:00": "2026-10-28T10:00:00Z",
		"Wednesday, 28th October 2026": "2026-10-28T00:00:00Z", "Sept. 28, 2026": "2026-09-28T00:00:00Z",
		"Wed, 28 Oct 2026 10:00:00 GMT": "2026-10-28T10:00:00Z", "Wed, 28 Oct 2026 10:00:00 +0200": "2026-10-28T08:00:00Z",
		"Wed, 28 Oct 2026 10:00:00 XYZ": "", "09/10/2026": "", "today": "",
	} {
		if got, _ := date(in, dateLayouts, time.UTC); got != want {
			t.Errorf("date(%q) = %q, want %q", in, got, want)
		}
	}
	tr, err := compileTransform(model.Transform{Name: "date", Format: "%d/%m/%Y %H:%M", Timezone: "+02:00"})
	if err != nil {
		t.Fatal(err)
	}
	same(t, "format", tr(nil, []string{"09/10/2026 12:30", "x"}), []string{"2026-10-09T10:30:00Z"})
}

func TestTransforms(t *testing.T) {
	for _, c := range []struct {
		t    model.Transform
		in   []string
		want []string
	}{
		{model.Transform{Name: "replace", Pattern: `^By (\w+)`, With: "$1"}, []string{"By Ann"}, []string{"Ann"}},
		{model.Transform{Name: "split", On: "|"}, []string{"a | b||c"}, []string{"a", "b", "c"}},
		{model.Transform{Name: "join", With: "-"}, []string{"a", "b"}, []string{"a-b"}},
		{model.Transform{Name: "strip_html"}, []string{"<p>5 &lt; 10</p><b>x</b>"}, []string{"5 < 10 x"}},
		{model.Transform{Name: "number", Decimal: ","}, []string{"1.234,5"}, []string{"1234.5"}},
		{model.Transform{Name: "bool"}, []string{"Yes", "maybe"}, []string{"true"}},
	} {
		tr, err := compileTransform(c.t)
		if err != nil {
			t.Fatal(err)
		}
		same(t, c.t.Name, tr(nil, c.in), c.want)
	}
}

func TestBadSpecs(t *testing.T) {
	ex := func(body string) string { return "extractor \"a\" {\n" + body + "\n}" }
	sel := func(kind, value string) string {
		return ex("prop \"p\" {\nselector {\nkind = \"" + kind + "\"\nvalue = \"" + value + "\"\n}\n}")
	}
	for name, c := range map[string]struct{ src, want string }{
		"syntax":            {`rule {`, "t.hcl:"},
		"unknown":           {`colour = "red"`, "colour"},
		"css on xml":        {"rule {\ncontent_types = [\"xml\"]\nextractor = \"a\"\n}\n" + sel("css", "a"), "reads no HTML"},
		"bad css":           {sel("css", "a["), "css"},
		"bad xpath":         {sel("xpath", "//["), "xpath"},
		"bad jsonpath":      {sel("jsonld", "$[?"), "jsonld"},
		"bad kind":          {sel("magic", "a"), "kind"},
		"attr without css":  {sel("attr", "href"), "needs a CSS selector"},
		"no selector":       {ex(`prop "p" {}`), "needs a selector"},
		"bad type":          {ex("prop \"p\" {\ntype = \"list(cat)\"\nselector {\nkind = \"css\"\nvalue = \"a\"\n}\n}"), "type"},
		"bad transform":     {ex("prop \"p\" {\nselector {\nkind = \"css\"\nvalue = \"a\"\ntransform \"spin\" {}\n}\n}"), "no such transform"},
		"bad allow":         {"rule {\nallow = [\"(\"]\n}", "allow"},
		"host in allow":     {"rule {\nallow = [\"https://a.test/x\"]\n}", "names a host"},
		"host outside":      {"rule {\nhosts = [\"b.test\"]\n}", "outside"},
		"missing extractor": {"rule {\nextractor = \"z\"\n}", "not defined"},
		"unused extractor":  {"rule {}\n" + sel("css", "a"), "not named by any rule"},
		"idle rule":         {"rule {\nfollow = false\n}", "neither"},
		"bad content type":  {"rule {\ncontent_types = [\"feed\"]\n}", "content type"},
		"bad delay":         {"settings {\ndelay = \"fast\"\n}", "duration"},
	} {
		s, err := model.ParseSpec("t", []byte("job \"t\" {\nstart_urls=[\"https://a.test/\"]\n"+c.src+"\n}"))
		if err == nil {
			_, err = Compile(&s)
		}
		if err == nil || !strings.Contains(err.Error(), c.want) {
			t.Errorf("%s: err = %v, want it to mention %q", name, err, c.want)
		} else if model.AsError(err).Kind != model.KindInvalid {
			t.Errorf("%s: kind = %s", name, model.AsError(err).Kind)
		}
	}
}
