package extract

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/standards"
)

// TestDraft has a job made from each type read back, as HCL and as JSON, and
// find items in common markup.
func TestDraft(t *testing.T) {
	types, err := model.FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	shared := standards.Library
	for _, of := range append([][]model.ItemType{types[:4]}, types[:1], types[1:2], types[2:3], types[3:4]) {
		d, err := model.Draft("", []string{"https://www.site.example/"}, of)
		if err != nil {
			t.Fatal(err)
		}
		if d.Spec.Name != "site.example" {
			t.Errorf("name %q", d.Spec.Name)
		}
		data, _ := json.Marshal(d.Spec)
		for name, src := range map[string]string{"j.hcl": d.Source, "j.json": string(data)} {
			if _, err := Check(name, []byte(src), shared); err != nil {
				t.Errorf("%s: %v\n%s", name, err, src)
			}
		}
	}
	d, _ := model.Draft("", []string{"https://site.example/"}, types[2:3])
	spec, err := Resolve("j.hcl", []byte(d.Source), shared)
	if err != nil {
		t.Fatal(err)
	}
	rules, err := Compile(&spec)
	if err != nil {
		t.Fatal(err)
	}
	page := `<script type="application/ld+json">{"@type":"Corporation","symbol":"ACME","marketCap":"1200"}</script>
<h1 itemprop="name">Acme</h1><p class="price">12.5</p>`
	found, err := rules.HTML("https://site.example/acme", "text/html", []byte(page))
	if err != nil || len(found.Records) != 1 {
		t.Fatalf("%+v, %v", found.Records, err)
	}
	if v := found.Records[0].Values; v["symbol"] != "ACME" || v["name"] != "Acme" || v["price"] != 12.5 || v["market_cap"] != 1200.0 {
		t.Errorf("%v", v)
	}
	if _, err := model.Draft("", nil, types); err == nil {
		t.Error("a job without a URL")
	}
}

// TestDraftFromStandards has jobs made from types of the standards find items in
// pages marked up in the ways that sites do it.
func TestDraftFromStandards(t *testing.T) {
	first, err := model.FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	of := func(name string) model.ItemType {
		for _, x := range first {
			if x.Name == name {
				return x
			}
		}
		x, err := standards.All().ItemType(name, false)
		if err != nil {
			t.Fatal(err)
		}
		x.Name = name
		return x
	}
	ld := func(s string) string { return `<script type="application/ld+json">` + s + `</script>` }
	for _, tt := range []struct {
		typ, page string
		want      map[string]any
	}{
		{"recipe", ld(`{"@context":"https://schema.org","@graph":[{"@type":"WebSite","name":"Food"},{"@type":["Recipe"],"name":"Soup","author":{"@type":"Person","name":"Ada"},"recipeIngredient":["water","salt"],"recipeInstructions":[{"@type":"HowToStep","text":"Boil."},{"@type":"HowToStep","text":"Eat."}],"aggregateRating":{"ratingValue":"4.5"}}]}`),
			map[string]any{"name": "Soup", "author": "Ada", "ingredients": []any{"water", "salt"}, "steps": []any{"Boil.", "Eat."}, "rating": 4.5}},
		{"product", ld(`{"@type":"Product","name":"Lamp","brand":{"@type":"Brand","name":"Lux"},"image":["https://x.example/a.jpg"],"offers":{"@type":"Offer","price":"19.90","priceCurrency":"EUR"}}`),
			map[string]any{"name": "Lamp", "brand": "Lux", "price": 19.9, "currency": "EUR", "image": "https://x.example/a.jpg"}},
		{"product", `<div itemscope itemtype="https://schema.org/Product"><h1 itemprop="name">Lamp</h1><div itemprop="offers" itemscope><meta itemprop="price" content="19.90"><meta itemprop="priceCurrency" content="EUR"></div></div>`,
			map[string]any{"name": "Lamp", "price": 19.9, "currency": "EUR"}},
		// A concert is an event too.
		{"event", ld(`{"@type":"MusicEvent","name":"Gig","startDate":"2026-12-24T20:00:00Z","location":{"@type":"Place","name":"Hall","address":{"addressLocality":"Oslo"}}}`),
			map[string]any{"name": "Gig", "start": "2026-12-24T20:00:00Z", "location": "Hall", "city": "Oslo"}},
		{"job_posting", ld(`{"@type":"JobPosting","title":"Editor","hiringOrganization":"The Paper","baseSalary":{"currency":"USD","value":{"minValue":100,"maxValue":200}}}`),
			map[string]any{"title": "Editor", "employer": "The Paper", "salary_min": 100.0, "salary_max": 200.0, "currency": "USD"}},
		{"paper", `<meta name="citation_title" content="On crawling"><meta name="citation_author" content="Ada"><meta name="citation_author" content="Bo"><meta name="citation_doi" content="10.1/x">`,
			map[string]any{"title": "On crawling", "authors": []any{"Ada", "Bo"}, "doi": "10.1/x"}},
		// Each prop from the standard that has it.
		{"product", `<meta property="og:title" content="Lamp"><meta property="product:price:amount" content="19.90"><meta property="product:price:currency" content="EUR"><meta name="twitter:image" content="https://x.example/a.jpg"><meta name="description" content="A lamp.">`,
			map[string]any{"name": "Lamp", "price": 19.9, "currency": "EUR", "image": "https://x.example/a.jpg", "description": "A lamp."}},
		{"product", ld(`{"@type":"Product","name":"Lamp","offers":{"price":5}}`) + `<meta property="og:title" content="Lamps and more"><meta property="product:brand" content="Lux">`,
			map[string]any{"name": "Lamp", "price": 5.0, "brand": "Lux"}},
		{"recipe", `<div class="h-recipe"><h1 class="p-name">Soup</h1><li class="p-ingredient">water</li><li class="p-ingredient">salt</li></div>`,
			map[string]any{"name": "Soup", "ingredients": []any{"water", "salt"}}},
		{"paper", ld(`{"@type":"ScholarlyArticle","headline":"On crawling","author":[{"name":"Ada"},{"name":"Bo"}]}`),
			map[string]any{"title": "On crawling", "authors": []any{"Ada", "Bo"}}},
		{"twitter:summary_large_image", `<meta name="twitter:card" content="summary_large_image"><meta property="twitter:title" content="Hi"><meta name="twitter:creator" content="@ada">`,
			map[string]any{"card": "summary_large_image", "title": "Hi", "creator": "@ada"}},
		{"opengraph:video.movie", `<meta property="og:title" content="Film"><meta property="video:director" content="https://x.example/bo">`,
			map[string]any{"title": "Film", "video_director": []any{"https://x.example/bo"}}},
		{"dublincore:resource", `<meta name="dc.title" content="Report"><meta name="DCTERMS.issued" content="2026-12-24">`,
			map[string]any{"title": "Report", "issued": "2026-12-24T00:00:00Z"}},
		{"microformats:h-entry", `<article class="h-entry"><h1 class="p-name">Post</h1><a class="u-url" href="/p/1">#</a><time class="dt-published" datetime="2026-12-24">today</time><div class="e-content">Text.</div></article>`,
			map[string]any{"name": "Post", "url": "/p/1", "published": "2026-12-24T00:00:00Z", "content": "Text."}},
	} {
		typ := of(tt.typ)
		d, err := model.Draft("", []string{"https://x.example/"}, []model.ItemType{typ})
		if err != nil {
			t.Fatal(err)
		}
		spec, err := Resolve("d.hcl", []byte(d.Source), standards.Library)
		if err != nil {
			t.Errorf("%s: %v", tt.typ, err)
			continue
		}
		rules, err := Compile(&spec)
		if err != nil {
			t.Fatal(err)
		}
		page, err := rules.HTML("https://x.example/a", "text/html", []byte("<html><head></head><body>"+tt.page+"</body></html>"))
		if err != nil || len(page.Records) != 1 {
			t.Errorf("%s: %d records, %v", tt.typ, len(page.Records), err)
			continue
		}
		got := page.Records[0].Values
		for k, want := range tt.want {
			g, _ := json.Marshal(got[k])
			w, _ := json.Marshal(want)
			if string(g) != string(w) {
				t.Errorf("%s: %s is %s, not %s", tt.typ, k, g, w)
			}
		}
	}
}

// TestNothingSpecial has a page with no more than what every page says of itself
// be an item of no type but the one for such pages.
func TestNothingSpecial(t *testing.T) {
	types, err := model.FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	page := `<html lang="en"><head><title>Home</title><meta property="og:title" content="Home"><meta property="og:type" content="website"><meta property="og:url" content="https://x.example/"><meta property="og:image" content="https://x.example/a.jpg"><meta property="og:description" content="All about us"><meta name="twitter:title" content="Home"><meta name="author" content="Us"><script type="application/ld+json">{"@type":"WebSite","name":"Home","url":"https://x.example/"}</script></head><body><div class="title">Home</div><div class="name">Us</div><p class="body">Hello</p></body></html>`
	for _, typ := range types {
		if !typ.Declared {
			continue
		}
		d, err := model.Draft("", []string{"https://x.example/"}, []model.ItemType{typ})
		if err != nil {
			t.Fatal(err)
		}
		spec, err := Resolve("d.hcl", []byte(d.Source), standards.Library)
		if err != nil {
			t.Errorf("%s: %v", typ.Name, err)
			continue
		}
		rules, err := Compile(&spec)
		if err != nil {
			t.Errorf("%s: %v", typ.Name, err)
			continue
		}
		got, err := rules.HTML("https://x.example/", "text/html", []byte(page))
		whole := err == nil && len(got.Records) == 1
		for _, p := range spec.Extractors[0].Props {
			if whole && p.Required {
				_, whole = got.Records[0].Values[p.Name]
			}
		}
		if err != nil || whole != (typ.Name == "web_page") {
			t.Errorf("%s: %+v, %v", typ.Name, got.Records, err)
		}
	}
}

// TestMerge weighs what several selectors give.
func TestMerge(t *testing.T) {
	const page = `<meta property="og:title" content="Lamp | The Shop"><meta name="twitter:title" content="Lamp"><h1>Our best offers</h1>
<i class="p1">19.90</i><i class="p2">19.9</i><i class="p3">5</i><b class="t1">home</b><b class="t2">Home</b><b class="t2">light</b>
<time class="d1">2026-12-24</time><time class="d2">2026-12-24T10:30:00Z</time>`
	sel := func(prop, extra string, css ...string) string {
		out := "prop \"" + prop + "\" {\n" + extra + "\n"
		for _, c := range css {
			kind := "css"
			if strings.Contains(c, "@") {
				kind = "attr"
			}
			out += fmt.Sprintf("selector {\nkind = %q\nvalue = %q\n}\n", kind, c)
		}
		return out + "}\n"
	}
	titles := []string{"h1", "meta[property='og:title']@content", "meta[name='twitter:title']@content"}
	read := func(props string) (map[string]any, error) {
		t.Helper()
		spec, err := model.ParseSpec("t", []byte("job \"t\" {\nstart_urls = [\"https://x.example/\"]\nrule {\nextractor = \"x\"\n}\nextractor \"x\" {\n"+props+"}\n}"))
		if err != nil {
			return nil, err
		}
		rules, err := Compile(&spec)
		if err != nil {
			return nil, err
		}
		got, err := rules.HTML("https://x.example/", "text/html", []byte(page))
		if err != nil || len(got.Records) != 1 {
			t.Fatalf("%+v, %v", got, err)
		}
		return got.Records[0].Values, nil
	}
	got, err := read(sel("first", "", titles...) + sel("title", "merge = true", titles...) +
		sel("price", "type = \"number\"\nmerge = true", ".p3", ".p2", ".p1") +
		sel("tags", "type = \"list(string)\"\nmerge = true", ".t1", ".t2") +
		sel("day", "type = \"date\"\nmerge = true", ".d2", ".d1") + sel("none", "merge = true", ".no"))
	if err != nil {
		t.Fatal(err)
	}
	b, _ := json.Marshal(got)
	if want := `{"day":"2026-12-24T10:30:00Z","first":"Our best offers","price":19.9,"tags":["home","light"],"title":"Lamp"}`; string(b) != want {
		t.Errorf("got %s\nwant %s", b, want)
	}
	heavy := strings.Replace(sel("title", "merge = true", titles...), "value = \"h1\"", "value = \"h1\"\nweight = 3", 1)
	if got, err := read(heavy); err != nil || got["title"] != "Our best offers" {
		t.Errorf("a heavy selector: %v, %v", got, err)
	}
	likely := strings.Replace(sel("title", "", titles...), "value = \"h1\"", "value = \"h1\"\nchance = 0.9", 1)
	if got, err := read(likely); err != nil || got["title"] != "Our best offers" {
		t.Errorf("the likeliest selector: %v, %v", got, err)
	}
	for _, bad := range []string{strings.Replace(likely, "chance = 0.9", "chance = 2", 1), strings.Replace(heavy, "weight = 3", "weight = 0", 1), sel("o", "type = \"object\"\nmerge = true", ".x")} {
		if _, err := read(bad); err == nil {
			t.Errorf("no error for %s", bad)
		}
	}
}
