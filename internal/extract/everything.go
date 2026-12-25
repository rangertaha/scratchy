package extract

import (
	"path"
	"strings"

	"github.com/antchfx/xmlquery"
	"golang.org/x/net/html"

	"github.com/rangertaha/scratchy/internal/model"
)

// Everything is the name of the built-in extractor, which takes all there is
// on a page. It is used where a job defines no extractor of its own, and a
// rule can name it.
const Everything = model.EverythingExtractor

// everything reads a page without being told what to look for. A key is left
// out when the page has nothing for it.
func everything(p *page, links []string) map[string]any {
	out := map[string]any{}
	put := func(k string, v any) {
		switch x := v.(type) {
		case string:
			if x == "" {
				return
			}
		case []any:
			if len(x) == 0 {
				return
			}
		case map[string]any:
			if len(x) == 0 {
				return
			}
		}
		out[k] = v
	}
	var l []any
	for _, u := range links {
		l = append(l, u)
	}
	put("links", l)
	if p.doc.xml != nil {
		s, _ := p.doc.text()
		put("text", s)
		if root := rootOf(p.doc.xml); root != nil {
			put("root", root.Data)
			if t := xmlquery.FindOne(root, `.//*[local-name()='title']`); t != nil {
				put("title", clean(t.InnerText()))
			}
			put("entries", feedEntries(root))
		}
		return out
	}

	meta := map[string]any{}
	var headings, images []any
	abs := func(ref string) string {
		u, err := p.base.Parse(strings.TrimSpace(ref))
		if err != nil || ref == "" {
			return ""
		}
		return u.String()
	}
	walk(p.doc.html, func(n *html.Node) {
		switch n.Data {
		case "html":
			if v, _ := attr(n, "lang"); v != "" {
				out["lang"] = v
			}
		case "title":
			if _, ok := out["title"]; !ok && n.Namespace == "" { // not an SVG's
				s, _ := value{html: n}.text()
				put("title", s)
			}
		case "meta":
			name, _ := attr(n, "name")
			if name == "" {
				name, _ = attr(n, "property")
			}
			if v, _ := attr(n, "content"); name != "" && v != "" {
				if _, ok := meta[strings.ToLower(name)]; !ok {
					meta[strings.ToLower(name)] = v
				}
			}
		case "link":
			if rel, _ := attr(n, "rel"); strings.EqualFold(rel, "canonical") {
				h, _ := attr(n, "href")
				put("canonical", abs(h))
			}
		case "h1", "h2", "h3":
			if s, ok := (value{html: n}).text(); ok {
				headings = append(headings, s)
			}
		case "img":
			src, _ := attr(n, "src")
			if u := abs(src); u != "" && !strings.HasPrefix(u, "data:") {
				images = append(images, u)
			}
		case "body":
			s, _ := value{html: n}.text()
			put("text", s)
		}
	})
	if d, ok := meta["description"]; ok {
		out["description"] = d
	}
	put("meta", meta)
	put("headings", headings)
	put("images", images)
	put("jsonld", p.jsonLD())
	put("microdata", p.microdata())
	return out
}

func rootOf(n *xmlquery.Node) *xmlquery.Node {
	for c := n.FirstChild; c != nil; c = c.NextSibling {
		if c.Type == xmlquery.ElementNode {
			return c
		}
	}
	return nil
}

// feedEntries reads the entries of an RSS or Atom feed, or the URLs of a
// sitemap, each as its child elements by name.
func feedEntries(root *xmlquery.Node) []any {
	var out []any
	for _, n := range xmlquery.Find(root, `.//*[local-name()='item' or local-name()='entry' or local-name()='url' or local-name()='sitemap']`) {
		e := map[string]any{}
		for c := n.FirstChild; c != nil; c = c.NextSibling {
			if c.Type != xmlquery.ElementNode {
				continue
			}
			v := clean(c.InnerText())
			if v == "" {
				v = c.SelectAttr("href")
			}
			if _, ok := e[c.Data]; !ok && v != "" {
				e[c.Data] = v
			}
		}
		if len(e) > 0 {
			out = append(out, e)
		}
	}
	return out
}

// ignored are the extensions of files no spider reads.
var ignored = func() map[string]bool {
	m := map[string]bool{}
	for _, e := range strings.Fields(`
		7z 7zip bz2 rar tar tgz xz zip iso dmg apk jar deb rpm exe msi bin
		bmp gif jpg jpeg png tif tiff svg ico webp avif psd ai eps
		mp3 wma ogg wav aac flac m4a mp4 avi mov mpg mpeg wmv webm flv m4v mkv
		xls xlsx ppt pptx doc docx odt ods odp pdf epub
		css js mjs woff woff2 ttf eot`) {
		m["."+e] = true
	}
	return m
}()

// maxURL is the longest link followed. Longer ones are nearly always a trap.
const maxURL = 2083

func readable(link, urlPath string) bool {
	return len(link) <= maxURL && !ignored[strings.ToLower(path.Ext(urlPath))]
}
