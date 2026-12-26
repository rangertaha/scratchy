package extract

import (
	"bytes"
	"encoding/json"
	"io"
	"net/url"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/antchfx/htmlquery"
	"github.com/antchfx/xmlquery"
	"golang.org/x/net/html"
	"golang.org/x/net/html/charset"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Found is what the rules make of a page.
type Found struct {
	// Matched is false for a page no rule applies to.
	Matched bool
	Links   []string
	// Feeds are those that a page announces, for a job that follows them.
	Feeds   []string
	Records []Record
}

// Record is one extracted record.
type Record struct {
	Extractor string         `json:"extractor"`
	Values    map[string]any `json:"values"`
}

// value is what a selector found: an element, or JSON data, or text.
type value struct {
	html *html.Node
	xml  *xmlquery.Node
	data any
	// page is set for the page itself.
	page *page
}

type page struct {
	base   *url.URL
	doc    value
	ld, md []any
	ldRead bool
	mdRead bool
	nested int // records found within others
}

// HTML applies the rules to a web page. contentType is the response's
// header, which may name a charset.
func (r *Rules) HTML(pageURL, contentType string, body []byte) (Found, error) {
	return r.read(pageURL, contentType, func(p *page) (func(add func(string)), error) {
		var in io.Reader = bytes.NewReader(body)
		if cr, err := charset.NewReader(in, contentType); err == nil {
			in = cr
		}
		doc, err := html.Parse(in)
		if err != nil {
			return nil, err
		}
		p.doc = value{html: doc, page: p}
		nofollow, based := false, false
		walk(doc, func(n *html.Node) {
			switch n.Data {
			case "base":
				if h, ok := attr(n, "href"); ok && !based {
					if u, err := p.base.Parse(strings.TrimSpace(h)); err == nil {
						p.base, based = u, true
					}
				}
			case "meta":
				if name, _ := attr(n, "name"); strings.EqualFold(name, "robots") {
					c, _ := attr(n, "content")
					for d := range strings.SplitSeq(strings.ToLower(c), ",") {
						d = strings.TrimSpace(d) // max-image-preview:none is another matter
						nofollow = nofollow || d == "nofollow" || d == "none"
					}
				}
			}
		})
		return func(add func(string)) {
			if nofollow {
				return
			}
			walk(doc, func(n *html.Node) {
				if n.Data != "a" && n.Data != "area" {
					return
				}
				if rel, _ := attr(n, "rel"); strings.Contains(strings.ToLower(rel), "nofollow") {
					return
				}
				if h, ok := attr(n, "href"); ok {
					add(h)
				}
			})
		}, nil
	})
}

// XML applies the rules to a feed, a sitemap or any other XML document.
func (r *Rules) XML(pageURL, contentType string, body []byte) (Found, error) {
	return r.read(pageURL, contentType, func(p *page) (func(add func(string)), error) {
		doc, err := xmlquery.Parse(bytes.NewReader(body))
		if err != nil {
			return nil, err
		}
		p.doc = value{xml: doc, page: p}
		return func(add func(string)) {
			// Sitemaps (loc), RSS (link) and Atom (link href).
			for _, n := range xmlquery.Find(doc, `//*[local-name()='loc' or local-name()='link']`) {
				if h := n.SelectAttr("href"); h != "" {
					if rel := n.SelectAttr("rel"); rel == "" || rel == "alternate" || rel == "next" {
						add(h)
					}
					continue
				}
				add(n.InnerText())
			}
		}, nil
	})
}

func (r *Rules) read(pageURL, contentType string, parse func(*page) (func(func(string)), error)) (Found, error) {
	var f Found
	u, err := url.Parse(pageURL)
	if err != nil {
		return f, err
	}
	ct := MediaType(contentType)
	var matched []rule
	for _, x := range r.rules {
		if x.at(u) && x.Reads(ct) {
			matched = append(matched, x)
		}
	}
	if len(matched) == 0 && r.feeds && Readable(ct) == "xml" {
		matched = []rule{{Rule: model.Rule{Follow: new(true)}}} // a feed is read for its links
	}
	if f.Matched = len(matched) > 0; !f.Matched {
		return f, nil
	}
	p := &page{base: u}
	links, err := parse(p)
	if err != nil {
		return f, err
	}
	var all []string // every link on the page
	var queue []string
	seen := map[string]bool{}
	links(func(ref string) {
		if strings.TrimSpace(ref) == "" {
			return
		}
		if l, ok := weburl.Resolve(p.base, ref); ok && !seen[l] {
			seen[l] = true
			all = append(all, l)
			if r.follows(l) {
				queue = append(queue, l)
			}
		}
	})
	follow := false
	done := map[string]bool{}
	for _, x := range matched {
		follow = follow || *x.Follow
		for _, e := range x.extractors {
			if done[e.name] {
				continue
			}
			done[e.name] = true
			if e.all {
				f.Records = append(f.Records, Record{Everything, everything(p, all)})
				continue
			}
			f.Records = append(f.Records, e.records(p)...)
		}
	}
	if follow {
		f.Links = queue
		if r.feeds {
			f.Feeds = r.announced(p)
		}
	}
	return f, nil
}

// most is how many of the feeds that a page announces are followed.
const most = 5

// announced lists the feeds of the job's domains that a web page announces.
func (r *Rules) announced(p *page) []string {
	if p.doc.html == nil {
		return nil
	}
	out := slices.DeleteFunc(feeds(p.doc.html, p.base), func(l string) bool { return !r.domains.HasURL(l) })
	return out[:min(len(out), most)]
}

// Extract runs one extractor on a web page, whatever the rules say.
func (r *Rules) Extract(name, pageURL, contentType string, body []byte) ([]Record, error) {
	e := r.extractors[name]
	if e == nil || e.all {
		return nil, model.Invalid("no extractor %q", name)
	}
	only := &Rules{domains: r.domains, rules: []rule{{Rule: model.Rule{Follow: new(false)}, extractors: []*extractor{e}}}}
	f, err := only.HTML(pageURL, contentType, body)
	return f.Records, err
}

// Typed reads a text as a value of a prop's type.
func Typed(kind, text string) (any, bool) { return prop{scalar: kind}.typed(text) }

func (e *extractor) records(p *page) []Record {
	roots := []value{p.doc}
	if e.root != nil {
		roots = nil
		for _, s := range e.root {
			if roots = s.find(p, p.doc); len(roots) > 0 {
				break
			}
		}
		if !e.many && len(roots) > 1 {
			roots = roots[:1]
		}
		for i, v := range roots {
			// The html element is the page, so its JSON-LD is at hand as well.
			if v.html != nil && v.html.Data == "html" && v.html.Parent != nil && v.html.Parent.Type == html.DocumentNode {
				roots[i].page = p
			}
		}
	}
	shared := map[string]any{}
	for _, x := range e.props {
		if x.page {
			if v, ok := x.read(p, p.doc); ok {
				shared[x.name] = v
			}
		}
	}
	var out []Record
	for _, root := range roots {
		own := false
		values := map[string]any{}
		for _, x := range e.props {
			if x.page {
				if v, ok := shared[x.name]; ok {
					values[x.name] = v
				}
				continue
			}
			if v, ok := x.read(p, root); ok {
				values[x.name], own = v, true
			}
		}
		// A root with nothing of its own, such as an advert among the cards,
		// is not a record.
		if own || (e.root == nil && len(values) > 0) {
			out = append(out, Record{e.name, values})
		}
	}
	return out
}

// read finds a prop's value: the first selector, by priority, that yields
// one of the prop's type.
func (x prop) read(p *page, in value) (any, bool) {
	var all []any
	switch {
	case x.records != nil:
		all = x.records.find(p, in, x.list, 1)
	case len(x.fields) > 0:
		all = x.objects(p, in)
	default:
		if x.merge {
			all = x.merged(p, in)
		}
		for _, s := range x.selectors {
			if len(all) > 0 {
				break
			}
			for _, v := range x.tidy(p, s.find(p, in)) {
				if got, ok := x.fit(v); ok {
					if all = append(all, got); !x.list {
						break
					}
				}
			}
		}
		if len(all) == 0 { // a default may have something to say
			for _, v := range x.tidy(p, nil) {
				if got, ok := x.fit(v); ok {
					all = append(all, got)
				}
			}
		}
	}
	if len(all) == 0 {
		return nil, false
	}
	if x.list {
		return all, true
	}
	return all[0], true
}

// tidy runs the prop's own transforms on what a selector found.
func (x prop) tidy(p *page, in []value) []value {
	if len(x.transforms) == 0 {
		return in
	}
	return transformed(p, in, x.transforms)
}

func (x prop) typed(s string) (any, bool) {
	s = strings.TrimSpace(s)
	switch x.scalar {
	case "number":
		return pack(number(s, ".", ","))
	case "bool":
		return pack(boolean(s))
	case "date":
		return pack(date(s, dateLayouts, time.UTC))
	}
	return s, s != ""
}

func pack[T any](v T, ok bool) (any, bool) { return v, ok }

// find runs the selector, the stages nested in it, then its transforms.
func (s selector) find(p *page, in value) []value {
	found := s.match(p, in)
	for _, t := range s.then {
		var next []value
		for _, v := range found {
			next = append(next, t.find(p, v)...)
		}
		found = next
	}
	if len(s.transforms) == 0 {
		return found
	}
	return transformed(p, found, s.transforms)
}

func transformed(p *page, found []value, by []transform) []value {
	var texts []string
	for _, v := range found {
		if t, ok := v.text(); ok {
			texts = append(texts, t)
		}
	}
	for _, t := range by {
		texts = t(p.base, texts)
	}
	found = nil
	for _, t := range texts {
		found = append(found, value{data: t})
	}
	return found
}

func (s selector) match(p *page, in value) (out []value) {
	switch s.kind {
	case css:
		if in.html != nil {
			for _, n := range s.css.MatchAll(in.html) {
				out = append(out, value{html: n})
			}
		}
	case xpathKind:
		if in.html != nil {
			for _, n := range htmlquery.QuerySelectorAll(in.html, s.xpath) {
				out = append(out, value{html: n})
			}
		} else if in.xml != nil {
			for _, n := range xmlquery.QuerySelectorAll(in.xml, s.xpath) {
				out = append(out, value{xml: n})
			}
		}
	case attrKind:
		if in.html != nil {
			nodes := []*html.Node{in.html}
			if s.css != nil {
				nodes = s.css.MatchAll(in.html)
			}
			for _, n := range nodes {
				if v, ok := attr(n, s.attr); ok {
					out = append(out, value{data: v})
				}
			}
		} else if in.xml != nil && s.css == nil {
			for _, a := range in.xml.Attr {
				if a.Name.Local == s.attr || a.Name.Space+":"+a.Name.Local == s.attr {
					out = append(out, value{data: a.Value})
				}
			}
		}
	case regexKind:
		t, ok := in.text()
		if !ok {
			return nil
		}
		for _, m := range s.regex.FindAllStringSubmatch(t, -1) {
			if s.named {
				out = append(out, value{data: s.groups(m)})
				continue
			}
			if len(m) > 1 {
				m = m[1:]
			}
			for _, g := range m {
				if g != "" {
					out = append(out, value{data: g})
				}
			}
		}
	case jsonld, microdata:
		data := in.data
		if in.page != nil {
			if s.kind == jsonld {
				data = p.jsonLD()
			} else {
				data = p.microdata()
			}
		}
		for _, v := range s.path.Select(data) {
			out = append(out, flat(v)...)
		}
	}
	return out
}

// flat takes a list apart into its values.
func flat(v any) []value {
	l, ok := v.([]any)
	if !ok {
		return []value{{data: v}}
	}
	var out []value
	for _, v := range l {
		out = append(out, flat(v)...)
	}
	return out
}

// text is the value as text; an object has none.
func (v value) text() (string, bool) {
	switch {
	case v.html != nil:
		var b strings.Builder
		text(&b, v.html, v.html)
		s := clean(b.String())
		return s, s != ""
	case v.xml != nil:
		s := clean(v.xml.InnerText())
		return s, s != ""
	}
	switch d := v.data.(type) {
	case string:
		s := clean(d)
		return s, s != ""
	case float64:
		return strconv.FormatFloat(d, 'f', -1, 64), true
	case bool:
		return strconv.FormatBool(d), true
	}
	return "", false
}

func text(b *strings.Builder, n, top *html.Node) {
	if n.Type == html.TextNode {
		b.WriteString(n.Data)
		return
	}
	if n != top && n.Type == html.ElementNode {
		switch n.Data {
		case "script", "style", "template", "noscript":
			return
		case "br", "p", "div", "li", "td", "th", "tr", "h1", "h2", "h3", "h4", "h5", "h6":
			b.WriteByte(' ') // these part words on screen
			defer b.WriteByte(' ')
		}
	}
	for c := range n.ChildNodes() {
		text(b, c, top)
	}
}

// jsonLD is the page's JSON-LD blocks as one list, with the members of any
// list or @graph beside the rest.
func (p *page) jsonLD() []any {
	if p.ldRead || p.doc.html == nil {
		return p.ld
	}
	p.ldRead = true
	var add func(any)
	add = func(v any) {
		if l, ok := v.([]any); ok {
			for _, v := range l {
				add(v)
			}
			return
		}
		p.ld = append(p.ld, v)
		if m, ok := v.(map[string]any); ok {
			if g, ok := m["@graph"].([]any); ok {
				add(g)
			}
		}
	}
	walk(p.doc.html, func(n *html.Node) {
		if t, _ := attr(n, "type"); n.Data != "script" || MediaType(t) != "application/ld+json" || n.FirstChild == nil {
			return
		}
		var v any
		if json.Unmarshal([]byte(strings.TrimSpace(n.FirstChild.Data)), &v) == nil {
			add(decoded(v))
		}
	})
	return p.ld
}

// decoded is v without the HTML entities that many programs leave in the texts of JSON-LD.
func decoded(v any) any {
	switch v := v.(type) {
	case string:
		return entity.ReplaceAllStringFunc(v, html.UnescapeString)
	case []any:
		for i := range v {
			v[i] = decoded(v[i])
		}
	case map[string]any:
		for k := range v {
			v[k] = decoded(v[k])
		}
	}
	return v
}

// entity has to end in a semicolon, as "&copy=2" may be a part of an address.
var entity = regexp.MustCompile(`&(#\d+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*);`)

// microdata is the page's top-level microdata items as one list, in the
// shape JSON-LD has.
func (p *page) microdata() []any {
	if p.mdRead || p.doc.html == nil {
		return p.md
	}
	p.mdRead = true
	var item func(*html.Node) map[string]any
	var props func(*html.Node, map[string]any)
	item = func(n *html.Node) map[string]any {
		m := map[string]any{}
		if t, _ := attr(n, "itemtype"); t != "" {
			first := strings.Fields(t)[0]
			m["@type"] = first[strings.LastIndexAny(first, "/#")+1:]
		}
		for c := range n.ChildNodes() {
			props(c, m)
		}
		return m
	}
	props = func(n *html.Node, m map[string]any) {
		if n.Type != html.ElementNode {
			return
		}
		_, scoped := attr(n, "itemscope")
		names, _ := attr(n, "itemprop")
		if names != "" {
			var v any
			if scoped {
				v = item(n)
			} else {
				v = microValue(n)
			}
			for name := range strings.FieldsSeq(names) {
				switch old := m[name].(type) {
				case nil:
					m[name] = v
				case []any:
					m[name] = append(old, v)
				default:
					m[name] = []any{old, v}
				}
			}
		}
		if scoped {
			return
		}
		for c := range n.ChildNodes() {
			props(c, m)
		}
	}
	walk(p.doc.html, func(n *html.Node) {
		_, scoped := attr(n, "itemscope")
		if _, inner := attr(n, "itemprop"); scoped && !inner {
			p.md = append(p.md, item(n))
		}
	})
	return p.md
}

func microValue(n *html.Node) string {
	for _, k := range []string{"content", "datetime", "href", "src"} {
		if v, ok := attr(n, k); ok {
			return v
		}
	}
	s, _ := value{html: n}.text()
	return s
}

// MediaType is a content type without its parameters.
func MediaType(ct string) string {
	ct, _, _ = strings.Cut(ct, ";")
	return strings.ToLower(strings.TrimSpace(ct))
}

// Readable names the spider that reads a content type: "html", "xml" or none.
func Readable(ct string) string {
	switch ct = MediaType(ct); {
	case model.IsHTML(ct):
		return "html"
	case model.IsXML(ct):
		return "xml"
	}
	return ""
}

func attr(n *html.Node, k string) (string, bool) {
	for _, a := range n.Attr {
		if a.Key == k {
			return a.Val, true
		}
	}
	return "", false
}

func walk(n *html.Node, fn func(*html.Node)) {
	if n.Type == html.ElementNode {
		fn(n)
	}
	for c := range n.ChildNodes() {
		walk(c, fn)
	}
}
