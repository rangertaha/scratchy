// Package extract applies a job's rules to a page: which links to follow and
// which records the page holds.
package extract

import (
	"cmp"
	"fmt"
	"net/url"
	"regexp"
	"slices"
	"strings"

	"github.com/andybalholm/cascadia"
	"github.com/antchfx/xpath"
	"github.com/theory/jsonpath"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// Selector kinds.
const (
	css       = "css"
	xpathKind = "xpath"
	attrKind  = "attr"
	regexKind = "regex"
	jsonld    = "jsonld"
	microdata = "microdata"
)

// Rules are a job spec with its patterns and selectors compiled.
type Rules struct {
	domains    weburl.Domains
	rules      []rule
	extractors map[string]*extractor
	// rank is the order of selectors on a page, by extractor and prop.
	rank func(pageURL string) map[[2]string][]string
	// probe replaces the reading of records.
	probe func(*page, *extractor)
}

type rule struct {
	model.Rule
	hosts       weburl.Domains
	allow, deny []*regexp.Regexp
	extractors  []*extractor
}

type extractor struct {
	name string
	// all makes it the built-in extractor.
	all   bool
	many  bool
	root  []selector
	props []prop
}

type prop struct {
	merge      bool // weigh what all selectors give
	name       string
	page       bool
	scalar     string
	list       bool
	required   bool
	selectors  []selector
	transforms []transform
	fields     []field
	records    *records
}

type selector struct {
	weight     float64 // when values are merged
	kind       string
	key        string
	css        cascadia.Selector
	xpath      *xpath.Expr
	attr       string
	regex      *regexp.Regexp
	named      bool // the regex yields its named groups as an object
	path       *jsonpath.Path
	priority   int
	then       []selector
	transforms []transform
}

// Compile checks and prepares a normalized spec.
func Compile(s *model.Spec) (*Rules, error) {
	extractors := map[string]*extractor{Everything: {name: Everything, all: true}}
	out := &Rules{domains: weburl.NewDomains(s.Domains), extractors: extractors}
	active := false
	for _, e := range s.Extractors {
		c, err := compileExtractor(e)
		if err != nil {
			return nil, err
		}
		extractors[e.Name] = c
	}
	for i, r := range s.Rules {
		where := fmt.Sprintf("rule[%d]", i)
		if r.ID != "" {
			where = "rule " + r.ID
		}
		c := rule{Rule: r, hosts: weburl.NewDomains(r.Hosts)}
		var err error
		if c.allow, err = patterns(where+" allow", r.Allow); err != nil {
			return nil, err
		}
		if c.deny, err = patterns(where+" deny", r.Deny); err != nil {
			return nil, err
		}
		for _, name := range r.Takes() {
			e := extractors[name]
			if !e.all && !r.Reads("text/html") {
				if p := e.needsHTML(); p != "" {
					return nil, model.Invalid("%s reads no HTML, but extractor %q finds %s only with selectors for HTML; use xpath or regex", where, name, p)
				}
			}
			c.extractors = append(c.extractors, e)
		}
		out.rules = append(out.rules, c)
		active = active || r.Active()
	}
	if !active {
		return nil, model.Invalid("no rule is active")
	}
	for _, name := range slices.Concat(s.Settings.Images, s.Settings.Files) {
		has := func(e model.Extractor) bool {
			return slices.ContainsFunc(e.Props, func(p model.Prop) bool { return p.Name == name })
		}
		if len(s.Extractors) > 0 && !slices.ContainsFunc(s.Extractors, has) {
			return nil, model.Invalid("settings: no extractor has the prop %q, whose files are to be downloaded", name)
		}
	}
	return out, nil
}

func patterns(where string, in []string) (out []*regexp.Regexp, err error) {
	for _, p := range in {
		if strings.Contains(p, "://") {
			return nil, model.Invalid("%s: %q names a host; patterns match the path and query, hosts go in hosts", where, p)
		}
		re, err := regexp.Compile(p)
		if err != nil {
			return nil, model.Invalid("%s: %s", where, err)
		}
		out = append(out, re)
	}
	return out, nil
}

func compileExtractor(e model.Extractor) (*extractor, error) {
	where := fmt.Sprintf("extractor %q", e.Name)
	out := &extractor{name: e.Name}
	var err error
	if e.Root != nil {
		out.many = e.Root.Many
		if out.root, err = compileSelectors(where+" root", e.Root.Selectors, true); err != nil {
			return nil, err
		}
	}
	if out.props, err = compileProps(where, e.Props, e.Root == nil); err != nil {
		return nil, err
	}
	return out, nil
}

// compileSelectors compiles alternatives and orders them by priority.
func compileSelectors(where string, in []model.Selector, page bool) ([]selector, error) {
	out := make([]selector, 0, len(in))
	for i, s := range in {
		c, err := compileSelector(fmt.Sprintf("%s selector[%d]", where, i), s, page)
		if err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	slices.SortStableFunc(out, func(a, b selector) int { return cmp.Compare(b.priority, a.priority) })
	return out, nil
}

func compileSelector(where string, s model.Selector, page bool) (selector, error) {
	c := selector{kind: s.Kind, key: s.Key(), priority: s.Priority, weight: 1}
	if s.Weight != nil {
		if c.weight = *s.Weight; c.weight <= 0 {
			return c, model.Invalid("%s: weight should be above 0", where)
		}
	}
	bad := func(err error) (selector, error) {
		return c, model.Invalid("%s: %s %q: %s", where, s.Kind, s.Value, err)
	}
	if strings.TrimSpace(s.Value) == "" {
		return c, model.Invalid("%s: value is empty", where)
	}
	var err error
	switch s.Kind {
	case css:
		if c.css, err = cascadia.Compile(s.Value); err != nil {
			return bad(err)
		}
	case xpathKind:
		if c.xpath, err = xpath.Compile(s.Value); err != nil {
			return bad(err)
		}
	case attrKind:
		sel, name := "", s.Value
		if i := strings.LastIndexByte(s.Value, '@'); i >= 0 {
			sel, name = strings.TrimSpace(s.Value[:i]), s.Value[i+1:]
		}
		if c.attr = strings.TrimSpace(name); c.attr == "" {
			return c, model.Invalid("%s: attr %q names no attribute", where, s.Value)
		}
		if sel == "" && page {
			return c, model.Invalid("%s: attr %q on the page needs a CSS selector, as in a.author@href", where, s.Value)
		}
		if sel != "" {
			if c.css, err = cascadia.Compile(sel); err != nil {
				return bad(err)
			}
		}
	case regexKind:
		if c.regex, err = regexp.Compile(s.Value); err != nil {
			return bad(err)
		}
	case jsonld, microdata:
		if c.path, err = jsonpath.Parse(s.Value); err != nil {
			return bad(err)
		}
	default:
		return c, model.Invalid("%s: kind %q should be css, xpath, attr, regex, jsonld or microdata", where, s.Kind)
	}
	for i, t := range s.Then {
		n, err := compileSelector(fmt.Sprintf("%s then[%d]", where, i), t, false)
		if err != nil {
			return c, err
		}
		if (s.Kind == regexKind || s.Kind == attrKind) && t.Kind != regexKind {
			return c, model.Invalid("%s then[%d]: %s cannot read the text %s finds", where, i, t.Kind, s.Kind)
		}
		c.then = append(c.then, n)
	}
	c.transforms, err = compileTransforms(where, s.Transforms)
	return c, err
}

func compileTransforms(where string, in []model.Transform) (out []transform, err error) {
	for _, t := range in {
		n, err := compileTransform(t)
		if err != nil {
			return nil, model.Invalid("%s: transform %q: %s", where, t.Name, err)
		}
		out = append(out, n)
	}
	return out, nil
}

// needsHTML names a part of the extractor that could find nothing in XML.
func (e *extractor) needsHTML() string {
	if len(e.root) > 0 && !anyXML(e.root) {
		return "its root"
	}
	for _, p := range e.props {
		if !p.readsXML() {
			return "prop \"" + p.name + "\""
		}
	}
	return ""
}

// at reports whether the rule applies to a URL.
func (r *rule) at(u *url.URL) bool {
	if !r.Active() || (len(r.hosts) > 0 && !r.hosts.Has(u.Hostname())) {
		return false
	}
	target := u.RequestURI()
	match := func(re *regexp.Regexp) bool { return re.MatchString(target) }
	return (len(r.allow) == 0 || slices.ContainsFunc(r.allow, match)) && !slices.ContainsFunc(r.deny, match)
}

// Target is the part of a URL that allow and deny are matched against.
func Target(raw string) string {
	u, err := url.Parse(raw)
	if err != nil {
		return ""
	}
	return u.RequestURI()
}

// RuleAt reports whether the rule at an index of the spec applies to a URL.
func (r *Rules) RuleAt(i int, raw string) bool {
	u, err := url.Parse(raw)
	return err == nil && i < len(r.rules) && r.rules[i].at(u)
}

// Matches reports whether any rule applies to a URL.
func (r *Rules) Matches(raw string) bool {
	u, err := url.Parse(raw)
	return err == nil && slices.ContainsFunc(r.rules, func(x rule) bool { return x.at(u) })
}

// follows reports whether a link is worth queueing.
func (r *Rules) follows(link string) bool {
	u, err := url.Parse(link)
	return err == nil && readable(link, u.Path) && r.domains.Has(u.Hostname()) &&
		slices.ContainsFunc(r.rules, func(x rule) bool { return x.at(u) })
}
